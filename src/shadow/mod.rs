//! shadow 比較: 旧ジャッジがジャッジした提出を新しい worker でジャッジし直し、結果を JSONL に書く。
//!
//! DB には書かない（読み取り専用のユーザーで動かす）。lease を取らず、judge_workers にも登録しない。
//! 1件ごとに1行を書いて flush するので、途中で止めてもそこまでは残る（続きは `--from` で再開する）。
//! 分け方は [`report`]（`shadow-report` サブコマンド）。

pub mod report;

use std::collections::{BTreeSet, HashSet};
use std::io::Write;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::db::{Db, ShadowSubmission, ShadowTestcaseResult};
use crate::judge::capture::{Capture, Captured};
use crate::judge::job::{Reporter, Stage, summarize};
use crate::judge::method::{Case, CaseResult};
use crate::judge::pipeline::{Judge, Slot, execute, prepare_plan, reserve_memory};
use crate::judge::runner::{Cancel, CancelReason, JudgeError, Runner};
use crate::judge::scoring::{AggregateType, TestcaseSet};
use crate::judge::status::JudgeStatus;
use crate::lang::LanguagesFile;
use crate::memory::MemoryBudget;
use crate::notify::Notifier;
use crate::slot::CorePool;
use crate::text::to_utf8mb3;
use crate::worker::{build_judge, resolve_slots, shutdown_signal};

/// 1回に読む提出の数。
const BATCH: i64 = 1_000;
/// JSONL に残すコンパイルエラーの長さ。
pub const COMPILE_ERROR_KEEP: usize = 2_000;
/// ジャッジし直さない旧ジャッジの status（ジャッジし終えていないか、失敗した）。
pub const UNCOMPARED_STATUSES: [&str; 5] = ["IE", "WJ", "WR", "CP", "WIP"];

/// JSONL の1行（提出1件）。`shadow-report` も同じ型で読む。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShadowLine {
    pub id: i64,
    /// submissions.lang
    pub lang: String,
    /// languages.toml の key（引けなければ null）
    #[serde(default)]
    pub key: Option<String>,
    pub problem_id: i64,
    /// ジャッジし直したときの TL（ms）
    #[serde(default)]
    pub time_limit_ms: Option<u64>,
    /// 問題に集計が Min の testcase_set があるか
    #[serde(default)]
    pub aggregate_min: bool,
    /// ジャッジし直さなかった理由
    #[serde(default)]
    pub skip: Option<SkipReason>,
    /// ジャッジし直せなかった（go-judge や GCS の失敗など）。そのとき `new` は null
    #[serde(default)]
    pub error: Option<String>,
    pub old: OldResult,
    #[serde(default)]
    pub new: Option<NewResult>,
}

/// ジャッジし直さなかった理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    /// 旧ジャッジの status が IE、WJ、WR、CP、WIP（[`UNCOMPARED_STATUSES`]）か、未知の値
    OldStatus,
    /// lang が languages.toml で引けないか、inactive（旧言語と未知の値）
    Lang,
    /// 旧ジャッジの testcase_results のテストケースと、今のテストケースが違う
    TestcasesChanged,
    /// TLE ノックアウトを選んだ提出（新しい worker だけがジャッジする。shadow は全部のケースを実行する）
    TleKnockout,
}

impl SkipReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OldStatus => "old_status",
            Self::Lang => "lang",
            Self::TestcasesChanged => "testcases_changed",
            Self::TleKnockout => "tle_knockout",
        }
    }
}

/// 旧ジャッジの結果（DB の submissions と testcase_results）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OldResult {
    pub status: String,
    pub point: Option<i32>,
    pub time_ms: Option<i32>,
    pub memory_kb: Option<i32>,
    #[serde(default)]
    pub cases: Vec<OldCase>,
}

/// 旧ジャッジのテストケース1件の結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OldCase {
    pub testcase_id: i64,
    pub status: String,
    pub time_ms: i32,
    pub memory_kb: i32,
}

/// 新しい worker のジャッジ結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewResult {
    pub status: String,
    pub point: Option<i32>,
    pub time_ms: Option<i32>,
    pub memory_kb: Option<i32>,
    /// CE のときのメッセージ（先頭 [`COMPILE_ERROR_KEEP`] バイト）
    #[serde(default)]
    pub compile_error: Option<String>,
    #[serde(default)]
    pub cases: Vec<NewCase>,
}

/// 新しい worker のテストケース1件の結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewCase {
    pub testcase_id: i64,
    pub name: String,
    pub status: String,
    pub time_ms: i32,
    pub memory_kb: i32,
    pub score: Option<i64>,
}

impl ShadowLine {
    fn new(s: &ShadowSubmission) -> Self {
        Self {
            id: s.id,
            lang: s.lang.clone(),
            key: None,
            problem_id: s.problem_id,
            time_limit_ms: None,
            aggregate_min: false,
            skip: None,
            error: None,
            old: OldResult {
                status: s.status.clone(),
                point: s.point,
                time_ms: s.execution_time,
                memory_kb: s.execution_memory,
                cases: Vec::new(),
            },
            new: None,
        }
    }
}

/// 旧ジャッジの status を比べられるか（最終結果で、IE でない）。
pub fn comparable_status(status: &str) -> bool {
    !UNCOMPARED_STATUSES.contains(&status) && JudgeStatus::from_str(status).is_ok()
}

/// 旧ジャッジの testcase_results と今のテストケースが合っているか（集合として同じ）。
/// CE の提出は testcase_results が無いので、いつも合っているとみなす。
pub fn testcases_match(old_status: &str, old: &[ShadowTestcaseResult], current: &[i64]) -> bool {
    if old_status == JudgeStatus::CE.as_str() {
        return true;
    }
    let old: HashSet<i64> = old.iter().map(|r| r.testcase_id).collect();
    let current: HashSet<i64> = current.iter().copied().collect();
    old == current
}

/// DB に書かない [`Reporter`]。ケースの結果を貯め、最後に [`summarize`] で最終結果を作る。
pub struct ShadowReporter {
    sets: Vec<TestcaseSet>,
    cases: Vec<NewCase>,
    result: Option<NewResult>,
}

impl ShadowReporter {
    pub fn new(sets: Vec<TestcaseSet>) -> Self {
        Self {
            sets,
            cases: Vec::new(),
            result: None,
        }
    }

    /// ジャッジが最後まで行けば Some。
    pub fn into_result(self) -> Option<NewResult> {
        self.result
    }
}

impl Reporter for ShadowReporter {
    async fn stage(&mut self, _stage: Stage) -> Result<(), JudgeError> {
        Ok(())
    }

    async fn testcase(
        &mut self,
        case: &Case,
        r: &CaseResult,
        _outputs: &[Captured],
    ) -> Result<(), JudgeError> {
        self.cases.push(NewCase {
            testcase_id: case.testcase_id,
            name: case.name.clone(),
            status: r.status.as_str().into(),
            time_ms: r.time_ms,
            memory_kb: r.memory_kb,
            score: r.score,
        });
        Ok(())
    }

    async fn provisional(&mut self, _worst: JudgeStatus) -> Result<(), JudgeError> {
        Ok(())
    }

    async fn compile_error(&mut self, message: &str) -> Result<(), JudgeError> {
        self.result = Some(NewResult {
            status: JudgeStatus::CE.as_str().into(),
            point: Some(0),
            time_ms: None,
            memory_kb: None,
            compile_error: Some(to_utf8mb3(message, COMPILE_ERROR_KEEP)),
            cases: Vec::new(),
        });
        Ok(())
    }

    async fn finish(&mut self, results: &[(Case, CaseResult)]) -> Result<(), JudgeError> {
        let v = summarize(&self.sets, results);
        self.result = Some(NewResult {
            status: v.status,
            point: v.point,
            time_ms: v.execution_time,
            memory_kb: v.execution_memory,
            compile_error: None,
            cases: std::mem::take(&mut self.cases),
        });
        Ok(())
    }
}

/// `shadow` サブコマンドの引数。
#[derive(Debug, Clone, clap::Args)]
pub struct Options {
    /// 最初の提出 ID（含む）
    #[arg(long)]
    pub from: i64,
    /// 最後の提出 ID（含む）
    #[arg(long)]
    pub to: i64,
    /// JSONL の書き先（追記する）。省くと標準出力（ログは標準エラー）
    #[arg(long)]
    pub out: Option<PathBuf>,
}

type Out = Arc<Mutex<Box<dyn Write + Send>>>;

/// `shadow` サブコマンド。
pub async fn run(config: Config, opts: Options) -> Result<()> {
    anyhow::ensure!(opts.from <= opts.to, "--from は --to 以下にする");
    let languages = LanguagesFile::load_checked(&config.worker.languages)?;
    let slots = resolve_slots(&config)?;
    // 予算は shadow のプロセスだけのもの（同じホストの worker とは共有しない）。
    let budget = MemoryBudget::from_config(&config.worker, slots.len())?;
    let db_url = config
        .db
        .url
        .clone()
        .context("DB の URL（MOFE_DB_URL）が無い")?;
    // worker_id は書き込みに使うだけなので、shadow では使わない。
    let db = Db::connect(&db_url, "shadow".into(), slots.len() as u32 * 2 + 2).await?;
    let judge = Arc::new(
        build_judge(
            &config,
            db,
            languages,
            &slots,
            Notifier::disabled(),
            None,
            &budget,
        )
        .await?,
    );
    let out: Out = Arc::new(Mutex::new(match &opts.out {
        Some(p) => Box::new(std::io::BufWriter::new(
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .with_context(|| format!("{} を開けない", p.display()))?,
        )),
        None => Box::new(std::io::BufWriter::new(std::io::stdout())),
    }));
    tracing::info!(
        from = opts.from,
        to = opts.to,
        ?slots,
        "shadow 比較を始める"
    );

    // Ctrl-C（と SIGTERM）でジャッジ中のものをやめる（書かない）。
    let cancel = Cancel::default();
    tokio::spawn({
        let cancel = cancel.clone();
        async move {
            shutdown_signal().await;
            tracing::warn!("止める合図を受けた。ジャッジ中の提出は書かずにやめる");
            cancel.cancel(CancelReason::Shutdown);
        }
    });

    let pool = CorePool::new(slots.iter().copied());
    // ジャッジを始めて、まだ書いていない提出（止めたときの再開の位置に使う）。
    let pending: Arc<Mutex<BTreeSet<i64>>> = Arc::default();
    let mut tasks = tokio::task::JoinSet::new();
    let mut next = opts.from;
    let mut counts = Counts::default();
    'outer: while next <= opts.to {
        let subs = judge.db.shadow_submissions(next, opts.to, BATCH).await?;
        let Some(last) = subs.last().map(|s| s.id) else {
            break;
        };
        for s in subs {
            let core = pool.acquire().await;
            while let Some(r) = tasks.try_join_next() {
                counts.add(r??);
            }
            if cancel.reason().is_some() {
                next = s.id;
                break 'outer;
            }
            pending.lock().expect("pending").insert(s.id);
            let (judge, pool, out, pending, cancel) = (
                judge.clone(),
                pool.clone(),
                out.clone(),
                pending.clone(),
                cancel.clone(),
            );
            tasks.spawn(async move {
                let slot = Slot {
                    core: core.core(),
                    pool: &pool,
                };
                let id = s.id;
                let line = shadow_one(&judge, slot, s, cancel).await;
                drop(core);
                let written = match line {
                    Some(line) => {
                        let c = Counts::of(&line);
                        write_line(&out, &line)?;
                        Some(c)
                    }
                    None => None,
                };
                if written.is_some() {
                    pending.lock().expect("pending").remove(&id);
                }
                anyhow::Ok(written.unwrap_or_default())
            });
        }
        next = last + 1;
    }
    while let Some(r) = tasks.join_next().await {
        counts.add(r??);
    }
    out.lock().expect("out").flush()?;
    let resume = pending.lock().expect("pending").first().copied();
    if cancel.reason().is_some() {
        let from = resume.unwrap_or(next).min(next);
        tracing::warn!(
            judged = counts.judged,
            skipped = counts.skipped,
            errors = counts.errors,
            "途中でやめた。続きは --from {from} で再開する"
        );
    } else {
        tracing::info!(
            judged = counts.judged,
            skipped = counts.skipped,
            errors = counts.errors,
            "shadow 比較を終えた"
        );
    }
    Ok(())
}

#[derive(Debug, Default, Clone, Copy)]
struct Counts {
    judged: u64,
    skipped: u64,
    errors: u64,
}

impl Counts {
    fn of(line: &ShadowLine) -> Self {
        let mut c = Self::default();
        if line.skip.is_some() {
            c.skipped = 1;
        } else if line.error.is_some() {
            c.errors = 1;
        } else {
            c.judged = 1;
        }
        c
    }

    fn add(&mut self, o: Self) {
        self.judged += o.judged;
        self.skipped += o.skipped;
        self.errors += o.errors;
    }
}

fn write_line(out: &Out, line: &ShadowLine) -> Result<()> {
    let text = serde_json::to_string(line)?;
    let mut w = out.lock().expect("out");
    writeln!(w, "{text}")?;
    w.flush()?;
    Ok(())
}

/// 提出1件をジャッジし直す。止める合図でジャッジをやめたら None（書かない）。
async fn shadow_one(
    judge: &Judge,
    slot: Slot<'_>,
    s: ShadowSubmission,
    cancel: Cancel,
) -> Option<ShadowLine> {
    let mut line = ShadowLine::new(&s);
    if !comparable_status(&s.status) {
        line.skip = Some(SkipReason::OldStatus);
        return Some(line);
    }
    if s.tle_knockout {
        line.skip = Some(SkipReason::TleKnockout);
        return Some(line);
    }
    let Some(lang) = judge.languages.find(&s.lang).filter(|l| l.active) else {
        line.skip = Some(SkipReason::Lang);
        return Some(line);
    };
    line.key = Some(lang.key.clone());

    let runner = Runner::new(judge.client.clone(), cancel.clone());
    let result = async {
        let old_cases = judge.db.shadow_testcase_results(s.id).await?;
        line.old.cases = old_cases
            .iter()
            .map(|r| OldCase {
                testcase_id: r.testcase_id,
                status: r.status.clone(),
                time_ms: r.execution_time,
                memory_kb: r.execution_memory,
            })
            .collect();
        let current: Vec<i64> = judge
            .db
            .testcases(s.problem_id)
            .await?
            .iter()
            .map(|t| t.id)
            .collect();
        if !testcases_match(&s.status, &old_cases, &current) {
            line.skip = Some(SkipReason::TestcasesChanged);
            return Ok(None);
        }
        let sets = judge.db.testcase_sets(s.problem_id).await?;
        line.aggregate_min = sets.iter().any(|t| t.aggregate == AggregateType::Min);
        let problem = judge.db.problem(s.problem_id).await?;
        let reserved = reserve_memory(judge, &runner, problem, s.id).await?;
        let plan = prepare_plan(
            judge,
            &runner,
            &slot,
            reserved,
            &s.lang,
            &s.path,
            Capture::none(),
        )
        .await?;
        line.time_limit_ms = Some(plan.limits.time_limit_ms);
        let mut reporter = ShadowReporter::new(sets);
        execute(&runner, &slot, &plan, None, &mut reporter).await?;
        Ok::<_, JudgeError>(reporter.into_result())
    }
    .await;
    runner.cleanup().await;
    if cancel.reason().is_some() {
        return None;
    }
    match result {
        Ok(new) => line.new = new,
        Err(e) => {
            tracing::warn!(id = s.id, "ジャッジし直せない: {e}");
            line.error = Some(e.to_string());
        }
    }
    if line.skip.is_none() && line.error.is_none() && line.new.is_none() {
        line.error = Some("ジャッジの結果が無い".into());
    }
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparable() {
        for s in ["AC", "WA", "TLE", "MLE", "OLE", "RE", "CE"] {
            assert!(comparable_status(s), "{s}");
        }
        for s in ["IE", "WJ", "WR", "CP", "WIP", "", "XX"] {
            assert!(!comparable_status(s), "{s}");
        }
    }

    fn tr(id: i64) -> ShadowTestcaseResult {
        ShadowTestcaseResult {
            testcase_id: id,
            status: "AC".into(),
            execution_time: 1,
            execution_memory: 1,
        }
    }

    #[test]
    fn testcases_changed() {
        assert!(testcases_match("AC", &[tr(2), tr(1)], &[1, 2]));
        assert!(!testcases_match("AC", &[tr(1)], &[1, 2]));
        assert!(!testcases_match("WA", &[tr(1), tr(2), tr(3)], &[1, 2]));
        // CE は testcase_results が無いので比べる。
        assert!(testcases_match("CE", &[], &[1, 2]));
    }
}
