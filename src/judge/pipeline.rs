//! ジャッジの共通の流れ。
//!
//! 準備 → コンパイル → 判定方式ごとの実行 → 書き先へ記録 → クリーンアップ。
//! ジョブの種類ごとに違うのは「準備」（[`Plan`] と [`Reporter`] を作る）だけ。

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, watch};

use super::capture::Capture;
use super::code_test;
use super::job::{CodeTestDbReporter, Reporter, Stage, SubmissionReporter};
use super::knockout::{self, Knockout};
use super::method::{Batch, Case, CaseContext, CaseResult, Interactive, JudgeMethod};
use super::program;
use super::runner::{Cancel, CancelReason, JudgeError, Runner};
use super::status::{CompileOutcome, JudgeStatus, compile_outcome};
use crate::db::{CodeTestJob, Db, DbError, JudgeType, Lease, Problem, SubmissionJob, Verdict};
use crate::gojudge::{Client, CmdFile};
use crate::lang::request::{self, RunLimits};
use crate::lang::{Language, LanguagesFile, Testlib};
use crate::memory::{MemoryGate, code_test_permits, permits_for};
use crate::notify::Notifier;
use crate::slot::{CoreLease, CorePool, cpu_set};
use crate::storage::{Cache, Gcs, OutputStore, sync_testcases};

/// lease を延ばす間隔。
pub const EXTEND_INTERVAL: Duration = Duration::from_secs(30);
/// worker を止めるとき（SIGTERM）の abandon の上限。Spot の回収の猶予（30 秒）に収めるため。
pub const SHUTDOWN_ABANDON_TIMEOUT: Duration = Duration::from_secs(5);
/// worker を止めるときの、知っている fileId のクリーンアップの上限（ベストエフォート）。
pub const SHUTDOWN_CLEANUP_TIMEOUT: Duration = Duration::from_secs(5);

/// ジャッジに使うもの（worker 全体で共有する）。
pub struct Judge {
    pub client: Client,
    pub db: Db,
    pub gcs: Gcs,
    pub cache: Cache,
    pub languages: LanguagesFile,
    pub testlib: Testlib,
    /// 判定用プログラムのコンパイラのバージョン（キャッシュのキーに混ぜる）
    pub toolchain: String,
    pub source_bucket: String,
    pub testcase_bucket: String,
    /// デバッグ提出の出力の保存先（無ければ保存しない）
    pub outputs: Option<OutputStore>,
    /// ストリーム1つにつき保存する上限
    pub output_max_bytes: u64,
    /// IE とジャッジ待ちの詰まりの通知
    pub notifier: Notifier,
    /// ホストのメモリ予算（全 slot で共有する）
    pub memory: MemoryGate,
}

/// 提出が IE になったことを知らせる。問題がコンテストに属していれば提出の画面へのリンクを付ける。
pub async fn notify_internal_error(
    judge: &Judge,
    submission_id: i64,
    problem_id: i64,
    reason: &str,
) {
    if !judge.notifier.is_enabled() {
        return;
    }
    let slug = match judge.db.contest_slug_of_problem(problem_id).await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(problem_id, "コンテストを読めない（リンクを付けない）: {e}");
            None
        }
    };
    judge
        .notifier
        .internal_error(submission_id, Some(problem_id), slug.as_deref(), reason);
}

/// ジャッジする slot（自分のコアと、コンパイルのときに借りるコアのプール）。
pub struct Slot<'a> {
    pub core: u32,
    pub pool: &'a Arc<CorePool>,
}

/// ジョブの種類が準備するもの。
pub struct Plan<'a> {
    pub lang: &'a Language,
    pub source: String,
    pub limits: RunLimits,
    pub cases: Vec<Case>,
    pub method: JudgeMethod,
    /// 何を保存するか
    pub capture: Capture,
    /// 問題の TLE ノックアウトの設定（`problems.tle_knockout`。NULL はデフォルト）
    pub problem_tle_knockout: Option<bool>,
    /// メモリの予約。持っているだけで、Plan を捨てると返る（全ケースの実行が終わるまで持つ）。
    pub memory: OwnedSemaphorePermit,
}

/// メモリを予約した問題。[`prepare_plan`] に渡す。
pub struct ReservedProblem {
    pub problem: Problem,
    pub memory: OwnedSemaphorePermit,
}

/// 問題のメモリ上限と判定方式から予約量を決め、空くまで待って一括で予約する。
/// コンパイルや判定用プログラムの準備、追加のコアの取得より前に呼ぶ（待っている間も lease は延ばす）。
/// `id` はログに出す提出の ID。
pub async fn reserve_memory(
    judge: &Judge,
    runner: &Runner,
    problem: Problem,
    id: i64,
) -> Result<ReservedProblem, JudgeError> {
    let interactive = problem.judge_type == JudgeType::Interactive;
    let n = permits_for(problem.memory_limit, interactive);
    let memory = judge.memory.reserve(n, id, runner.cancel()).await?;
    Ok(ReservedProblem { problem, memory })
}

/// 1件のジャッジがどう終わったか（ログとテスト用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobOutcome {
    /// 最終結果か CE を書いて解放した。
    Released,
    /// lease を失ったので何もしなかった。
    LostLease,
    /// やり直しに回した（abandon）。
    Abandoned(String),
    /// IE で解放した。
    InternalError(String),
}

/// 提出1件をジャッジする。lease の延長、エラーの分類、クリーンアップまで行う。
pub async fn judge_submission(
    judge: &Judge,
    slot: Slot<'_>,
    job: SubmissionJob,
    shutdown: watch::Receiver<bool>,
) -> JobOutcome {
    let (outcome, final_ie) = run_leased(judge, &job.lease, shutdown, async |runner| {
        run_submission(judge, &slot, &job, runner).await
    })
    .await;
    // IE で解放した（Fatal）か、最終結果が IE（checker の終了コード 3 など）なら知らせる。
    let reason = match &outcome {
        JobOutcome::InternalError(m) => Some(m.as_str()),
        _ => final_ie.as_ref().and_then(|r| r.as_deref()),
    };
    if let Some(reason) = reason {
        notify_internal_error(judge, job.lease.id, job.problem_id, reason).await;
    }
    outcome
}

/// コードテスト1件を実行する。lease の延長、エラーの分類、クリーンアップは提出と同じ。
pub async fn judge_code_test(
    judge: &Judge,
    slot: Slot<'_>,
    job: CodeTestJob,
    shutdown: watch::Receiver<bool>,
) -> JobOutcome {
    let (outcome, _) = run_leased(judge, &job.lease, shutdown, async |runner| {
        run_code_test(judge, &slot, &job, runner).await
    })
    .await;
    if let JobOutcome::InternalError(m) = &outcome {
        judge.notifier.code_test_internal_error(job.lease.id, m);
    }
    outcome
}

/// lease を延ばしながら `work` を動かし、結果を lease に反映してクリーンアップする（ジョブの種類によらない）。
/// `work` が成功したときだけ、その値を返す。
async fn run_leased<T>(
    judge: &Judge,
    lease: &Lease,
    shutdown: watch::Receiver<bool>,
    work: impl AsyncFnOnce(&Runner) -> Result<T, JudgeError>,
) -> (JobOutcome, Option<T>) {
    let cancel = Cancel::default();
    let mut stop = shutdown.clone();
    let extender = tokio::spawn(extend_lease(
        judge.db.clone(),
        lease.clone(),
        cancel.clone(),
        shutdown,
    ));
    let runner = Runner::new(judge.client.clone(), cancel.clone());
    // worker を止めるとき（SIGTERM）は、実行中の `/run` を待たずにジャッジを捨てる。
    // コンパイルは最大 30 秒かかり、Spot の回収の猶予（30 秒）に収まらないため（decisions.md の「止め方」）。
    let result = tokio::select! {
        r = work(&runner) => r,
        () = shutdown_requested(&mut stop) => {
            extender.abort();
            cancel.cancel(CancelReason::Shutdown);
            return (abandon_on_shutdown(&judge.db, lease, &runner).await, None);
        }
    };
    extender.abort();
    runner.cleanup().await;
    let (result, value) = match result {
        Ok(v) => (Ok(()), Some(v)),
        Err(e) => (Err(e), None),
    };
    (finish(&judge.db, lease, result).await, value)
}

/// ジャッジの結果を lease に反映する（Retry は abandon、Fatal は IE で解放）。
pub async fn finish(db: &Db, lease: &Lease, result: Result<(), JudgeError>) -> JobOutcome {
    match result {
        Ok(()) => JobOutcome::Released,
        Err(JudgeError::LostLease) => {
            tracing::info!(id = lease.id, "lease を失ったのでジャッジをやめた");
            JobOutcome::LostLease
        }
        Err(JudgeError::Retry(m)) => {
            tracing::warn!(id = lease.id, "やり直しに回す: {m}");
            match db.abandon(lease).await {
                Ok(()) => {}
                Err(DbError::LostLease) => return JobOutcome::LostLease,
                Err(e) => tracing::error!(
                    id = lease.id,
                    "abandon できない（lease 切れで回収される）: {e}"
                ),
            }
            JobOutcome::Abandoned(m)
        }
        Err(JudgeError::Fatal(m)) => {
            tracing::error!(id = lease.id, "IE にする: {m}");
            match db
                .release(lease, &Verdict::status(JudgeStatus::IE.as_str()))
                .await
            {
                Ok(()) => {}
                // リジャッジや削除の後なので IE は書いていない（通知もしない）。
                Err(DbError::LostLease) => return JobOutcome::LostLease,
                Err(e) => tracing::error!(id = lease.id, "IE を書けない: {e}"),
            }
            JobOutcome::InternalError(m)
        }
    }
}

/// `shutdown` が true になるまで待つ。送り手が先に無くなったら、ずっと待つ。
async fn shutdown_requested(shutdown: &mut watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow_and_update() {
            return;
        }
        if shutdown.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// worker を止めるときのやり直し。ジャッジの future は捨ててあるので、`/run` の結果は待たない。
/// abandon に [`SHUTDOWN_ABANDON_TIMEOUT`]、知っている fileId のクリーンアップに
/// [`SHUTDOWN_CLEANUP_TIMEOUT`] をかける。abandon できなければ lease 切れ（90 秒）で回収される。
async fn abandon_on_shutdown(db: &Db, lease: &Lease, runner: &Runner) -> JobOutcome {
    let reason = "worker を止める（ジャッジの途中で捨てた）".to_string();
    tracing::warn!(id = lease.id, "やり直しに回す: {reason}");
    let outcome = match tokio::time::timeout(SHUTDOWN_ABANDON_TIMEOUT, db.abandon(lease)).await {
        Ok(Ok(())) => JobOutcome::Abandoned(reason),
        Ok(Err(DbError::LostLease)) => JobOutcome::LostLease,
        Ok(Err(e)) => {
            tracing::error!(
                id = lease.id,
                "abandon できない（lease 切れで回収される）: {e}"
            );
            JobOutcome::Abandoned(reason)
        }
        Err(_) => {
            tracing::error!(
                id = lease.id,
                "abandon が {SHUTDOWN_ABANDON_TIMEOUT:?} で終わらない（lease 切れで回収される）"
            );
            JobOutcome::Abandoned(reason)
        }
    };
    if tokio::time::timeout(SHUTDOWN_CLEANUP_TIMEOUT, runner.cleanup())
        .await
        .is_err()
    {
        tracing::warn!(
            id = lease.id,
            "fileId のクリーンアップが終わらない（go-judge に残る）"
        );
    }
    outcome
}

/// 30 秒ごとに lease を延ばす。0行ならジャッジを中断させる。worker を止めるときも中断させる。
async fn extend_lease(db: Db, lease: Lease, cancel: Cancel, mut shutdown: watch::Receiver<bool>) {
    loop {
        tokio::select! {
            _ = tokio::time::sleep(EXTEND_INTERVAL) => {}
            r = shutdown.changed() => {
                if r.is_err() || *shutdown.borrow() {
                    cancel.cancel(CancelReason::Shutdown);
                    return;
                }
                continue;
            }
        }
        match db.extend(&lease).await {
            Ok(()) => {}
            Err(DbError::LostLease) => {
                cancel.cancel(CancelReason::LostLease);
                return;
            }
            Err(e) => tracing::warn!(id = lease.id, "lease を延ばせない（次で試す）: {e}"),
        }
    }
}

/// コードテストを実行する。言語を引き、ソースを取ってきて、コンパイルと1回の実行。
async fn run_code_test(
    judge: &Judge,
    slot: &Slot<'_>,
    job: &CodeTestJob,
    runner: &Runner,
) -> Result<(), JudgeError> {
    let lang = judge
        .languages
        .find(&job.lang)
        .filter(|l| l.active)
        .ok_or_else(|| JudgeError::Fatal(format!("言語 `{}` が無いか、使えない", job.lang)))?;
    // コンパイルより前に予約し、終わるまで持つ。
    let _memory = judge
        .memory
        .reserve(code_test_permits(), job.lease.id, runner.cancel())
        .await?;
    let source = judge.gcs.get(&judge.source_bucket, &job.path, None).await?;
    let source = String::from_utf8_lossy(&source);
    let mut reporter = CodeTestDbReporter::new(&judge.db, &job.lease);
    code_test::execute(runner, slot, lang, &source, &job.standard_in, &mut reporter).await
}

/// 提出をジャッジする。最終結果が IE で解放したら、その理由を返す。
async fn run_submission(
    judge: &Judge,
    slot: &Slot<'_>,
    job: &SubmissionJob,
    runner: &Runner,
) -> Result<Option<String>, JudgeError> {
    let sets = judge.db.testcase_sets(job.problem_id).await?;
    let knockout_sets = job.tle_knockout.then(|| sets.clone());
    let mut reporter = SubmissionReporter::new(&judge.db, &job.lease, sets, judge.outputs.as_ref());
    // 予約を待つ間は WJ / WR のまま（stage を書かない）。
    let problem = judge.db.problem(job.problem_id).await?;
    let reserved = reserve_memory(judge, runner, problem, job.lease.id).await?;
    reporter.stage(Stage::Compiling).await?;
    // 保存先が無ければ、列の値によらず保存しない。
    let capture = match judge.outputs {
        Some(_) => Capture::from_column(job.output_capture.as_deref(), judge.output_max_bytes),
        None => Capture::none(),
    };
    let plan = prepare_plan(judge, runner, slot, reserved, &job.lang, &job.path, capture).await?;
    let knockout = knockout_sets
        .filter(|sets| knockout::enabled(job.tle_knockout, plan.problem_tle_knockout, sets))
        .map(|sets| Knockout::new(&sets));
    execute(runner, slot, &plan, knockout, &mut reporter).await?;
    Ok(reporter.internal_error().map(str::to_string))
}

/// 提出のジャッジの準備: 言語を引き、テストケースを読み、ソースとテストケースを取ってきて、
/// 判定方式（checker のコンパイル）を作る。問題は [`reserve_memory`] で予約したもの。
/// worker と shadow 比較で同じものを使う。
pub async fn prepare_plan<'a>(
    judge: &'a Judge,
    runner: &Runner,
    slot: &Slot<'_>,
    reserved: ReservedProblem,
    lang: &str,
    path: &str,
    capture: Capture,
) -> Result<Plan<'a>, JudgeError> {
    let db = &judge.db;
    let ReservedProblem { problem, memory } = reserved;
    let problem_id = problem.id;
    let lang = judge
        .languages
        .find(lang)
        .filter(|l| l.active)
        .ok_or_else(|| JudgeError::Fatal(format!("言語 `{lang}` が無いか、使えない")))?;
    let testcases = db.testcases(problem_id).await?;
    if testcases.is_empty() {
        return Err(JudgeError::Fatal(format!(
            "問題 {problem_id} にテストケースが無い"
        )));
    }

    let source = judge.gcs.get(&judge.source_bucket, path, None).await?;
    let source = String::from_utf8_lossy(&source).into_owned();
    let names: Vec<String> = testcases.iter().map(|t| t.name.clone()).collect();
    let files = sync_testcases(
        &judge.gcs,
        &judge.cache,
        &judge.testcase_bucket,
        &problem.uuid,
        &names,
    )
    .await?;
    let cases = testcases
        .iter()
        .zip(files)
        .map(|(t, f)| Case {
            testcase_id: t.id,
            name: t.name.clone(),
            input: f.input,
            answer: f.output,
        })
        .collect();
    let method = method_for(judge, runner, &problem, &cpu_set(&[slot.core])).await?;

    Ok(Plan {
        lang,
        source,
        limits: RunLimits {
            time_limit_ms: u64::try_from(problem.execution_time_limit).unwrap_or(0),
            // 提出の実行（通常、インタラクティブの提出側）と MLE の判定（status.rs）が同じ値を使う
            memory_limit: problem.memory_limit,
        },
        cases,
        method,
        capture,
        problem_tle_knockout: problem.tle_knockout,
        memory,
    })
}

/// 問題から判定方式を作る。`judge_type` が batch なら checker、interactive なら interactor を
/// コンパイルする（どちらも同じキャッシュ）。
async fn method_for(
    judge: &Judge,
    runner: &Runner,
    problem: &Problem,
    cpu: &str,
) -> Result<JudgeMethod, JudgeError> {
    let path = match problem.judge_type {
        JudgeType::Batch => &problem.checker_path,
        JudgeType::Interactive => problem.interactor_path.as_ref().ok_or_else(|| {
            JudgeError::Fatal(format!(
                "インタラクティブの問題（uuid {}）に interactor が無い",
                problem.uuid
            ))
        })?,
    };
    let source = judge.gcs.get(&judge.source_bucket, path, None).await?;
    let program = program::ensure_program(
        runner,
        &judge.cache,
        &judge.testlib,
        &judge.toolchain,
        &source,
        Some(cpu),
    )
    .await?;
    Ok(match problem.judge_type {
        JudgeType::Batch => JudgeMethod::Batch(Batch { checker: program }),
        JudgeType::Interactive => JudgeMethod::Interactive(Interactive {
            interactor: program,
        }),
    })
}

/// コンパイルの結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Compiled {
    /// 実行時の copyIn（コンパイル言語は成果物の fileId、インタプリタ言語はソース）
    Run(BTreeMap<String, CmdFile>),
    /// compile_error に書く文字列
    CE(String),
}

/// ソースをコンパイルする（インタプリタ言語はそのまま）。提出とコードテストで共有する。
/// 成果物の fileId は `runner` が覚え、クリーンアップで消す。
pub async fn compile_source(
    runner: &Runner,
    slot: &Slot<'_>,
    lang: &Language,
    source: &str,
) -> Result<Compiled, JudgeError> {
    if lang.compile.is_none() {
        return Ok(Compiled::Run(request::run_copy_in(
            lang,
            source,
            &BTreeMap::new(),
        )));
    }
    // compile_cores が 2 以上なら、空いているコアを待たずに借りる（借りられた分だけ使う）。
    let extra: Vec<_> = (1..lang.compile_cores())
        .map_while(|_| slot.pool.try_acquire())
        .collect();
    let mut cores = vec![slot.core];
    cores.extend(extra.iter().map(CoreLease::core));
    let n = u32::try_from(cores.len()).unwrap_or(1);
    let req = request::compile(lang, source, Some(&cpu_set(&cores)), n)
        .expect("compile があるのでリクエストがある");
    let results = runner.run(&req).await;
    drop(extra);
    let r = results?
        .into_iter()
        .next()
        .ok_or_else(|| JudgeError::Retry("go-judge の結果が空".into()))?;
    match compile_outcome(&r, &lang.artifacts) {
        CompileOutcome::Ok(ids) => Ok(Compiled::Run(request::run_copy_in(lang, source, &ids))),
        CompileOutcome::CE(m) => Ok(Compiled::CE(m)),
        CompileOutcome::Retry(m) => Err(JudgeError::Retry(m)),
    }
}

/// コンパイル → ケースごとの実行と記録 → finish。ジョブの種類によらない。
/// `knockout` があれば、TLE の後は部分点が得られなくなったケースを飛ばす（結果を書かない）。
pub async fn execute<R: Reporter>(
    runner: &Runner,
    slot: &Slot<'_>,
    plan: &Plan<'_>,
    mut knockout: Option<Knockout>,
    reporter: &mut R,
) -> Result<(), JudgeError> {
    let lang = plan.lang;
    let core_set = cpu_set(&[slot.core]);

    let copy_in = match compile_source(runner, slot, lang, &plan.source).await? {
        Compiled::Run(copy_in) => copy_in,
        Compiled::CE(m) => return reporter.compile_error(&m).await,
    };

    reporter.stage(Stage::Running).await?;
    let cx = CaseContext {
        runner,
        lang,
        copy_in: &copy_in,
        limits: plan.limits,
        cpu_set: &core_set,
        capture: &plan.capture,
    };
    let mut results: Vec<(Case, CaseResult)> = Vec::with_capacity(plan.cases.len());
    let mut worst = JudgeStatus::AC;
    let mut skipped = 0usize;
    for case in &plan.cases {
        if knockout
            .as_ref()
            .is_some_and(|k| !k.should_run(case.testcase_id))
        {
            skipped += 1;
            continue;
        }
        let outcome = plan.method.execute(&cx, case).await?;
        let r = outcome.result;
        if let Some(k) = &mut knockout {
            k.record(case.testcase_id, r.status);
        }
        reporter.testcase(case, &r, &outcome.outputs).await?;
        let next = worst.worse(r.status);
        if next != worst {
            worst = next;
            reporter.provisional(worst).await?;
        }
        results.push((case.clone(), r));
    }
    if skipped > 0 {
        tracing::info!(
            skipped,
            ran = results.len(),
            "TLE ノックアウトでテストケースを飛ばした"
        );
    }
    reporter.finish(&results).await
}
