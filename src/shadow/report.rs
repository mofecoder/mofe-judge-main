//! shadow 比較の結果（JSONL）を分けて Markdown にする（`shadow-report` サブコマンド）。
//!
//! 分け方は decisions.md の「shadow の差分の分け方」と同じ順で決める。
//! 1. skip があれば「比べない」、error があれば「エラー」
//! 2. status と point が同じなら「一致」
//! 3. 言語のバージョン（A7）: CE かどうかが変わった
//! 4. 実行環境: A1（時間の境目）、A2（新が OLE）、A3（旧 WA → 新 IE）、score と Min
//! 5. それ以外（受け入れのリストにあれば、その分類に数える）

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::io::BufRead;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use super::{NewResult, OldResult, ShadowLine, SkipReason};
use crate::judge::status::JudgeStatus;

/// 差分の分類（受け入れのリストの `class` と同じ名前）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
pub enum Diff {
    /// 片方だけ TLE で、もう一方の時間が TL の 1/2 以上（コアの固定など）
    A1,
    /// 新が OLE（出力の上限 64 MiB）
    A2,
    /// 旧 WA → 新 IE（checker の終了コード 3）
    A3,
    /// テストケース間のファイル（受け入れのリストでしか入らない）
    A5,
    /// 言語のバージョン
    A7,
    /// score と Min
    #[serde(rename = "min")]
    Min,
}

impl Diff {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::A1 => "A1",
            Self::A2 => "A2",
            Self::A3 => "A3",
            Self::A5 => "A5",
            Self::A7 => "A7",
            Self::Min => "min",
        }
    }
}

/// 提出1件の分類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Skip(SkipReason),
    Error,
    Match,
    Diff(Diff),
    /// どれにも当たらない
    Other,
}

fn status(s: &str) -> Option<JudgeStatus> {
    s.parse().ok()
}

fn is(s: &str, j: JudgeStatus) -> bool {
    s == j.as_str()
}

/// status と point が同じか（CE どうしは point によらず同じ）。
pub fn same_result(old: &OldResult, new: &NewResult) -> bool {
    if old.status != new.status {
        return false;
    }
    is(&old.status, JudgeStatus::CE) || old.point.unwrap_or(0) == new.point.unwrap_or(0)
}

/// 提出1件を分ける（受け入れのリストは見ない）。
pub fn classify(line: &ShadowLine) -> Class {
    if let Some(r) = line.skip {
        return Class::Skip(r);
    }
    let Some(new) = (match &line.error {
        Some(_) => None,
        None => line.new.as_ref(),
    }) else {
        return Class::Error;
    };
    let old = &line.old;
    if same_result(old, new) {
        return Class::Match;
    }
    // 言語のバージョン（A7）: CE かどうかが変わった。
    if is(&old.status, JudgeStatus::CE) != is(&new.status, JudgeStatus::CE) {
        return Class::Diff(Diff::A7);
    }
    // A1: 片方だけ TLE で、もう一方の時間が TL の 1/2 以上。
    let old_tle = is(&old.status, JudgeStatus::TLE);
    let new_tle = is(&new.status, JudgeStatus::TLE);
    if old_tle != new_tle {
        let other = if old_tle { new.time_ms } else { old.time_ms };
        if let (Some(t), Some(tl)) = (other, line.time_limit_ms)
            && i64::from(t) * 2 >= i64::try_from(tl).unwrap_or(i64::MAX)
        {
            return Class::Diff(Diff::A1);
        }
    }
    // A2: 新が OLE。
    if is(&new.status, JudgeStatus::OLE) {
        return Class::Diff(Diff::A2);
    }
    // A3: 旧 WA → 新 IE。新のケースの IE は checker の結果（終了コード 3 など）だけ。
    if is(&old.status, JudgeStatus::WA)
        && is(&new.status, JudgeStatus::IE)
        && new.cases.iter().any(|c| is(&c.status, JudgeStatus::IE))
    {
        return Class::Diff(Diff::A3);
    }
    // score と Min: status が同じで point だけ違い、集計が Min の集合があり、
    // TLE / MLE / OLE / RE のケースがある。
    if old.status == new.status && line.aggregate_min {
        let zero = |s: &str| status(s).is_some_and(JudgeStatus::zero_score);
        if old.cases.iter().any(|c| zero(&c.status)) || new.cases.iter().any(|c| zero(&c.status)) {
            return Class::Diff(Diff::Min);
        }
    }
    Class::Other
}

/// 受け入れのリスト（`docs/go-judge/shadow-accepted.toml`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptList {
    #[serde(default)]
    pub accept: Vec<Accepted>,
}

/// 受け入れのリストの1件（`[[accept]]`）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accepted {
    pub id: i64,
    pub class: Diff,
    pub reason: String,
}

impl AcceptList {
    pub fn parse(text: &str) -> Result<Self> {
        let list: Self = toml::from_str(text)?;
        let mut seen = HashSet::new();
        for a in &list.accept {
            if !seen.insert(a.id) {
                bail!("提出 {} が2回ある", a.id);
            }
            if a.reason.trim().is_empty() {
                bail!("提出 {} の reason が空", a.id);
            }
        }
        Ok(list)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("{} を開けない", path.display()))?;
        Self::parse(&text).with_context(|| format!("{} を読めない", path.display()))
    }
}

/// JSONL を読む。`-` は標準入力。同じ id は後のものを使う。
pub fn read_lines(paths: &[std::path::PathBuf]) -> Result<Vec<ShadowLine>> {
    let mut by_id: BTreeMap<i64, ShadowLine> = BTreeMap::new();
    for p in paths {
        let reader: Box<dyn BufRead> = if p.as_os_str() == "-" {
            Box::new(std::io::stdin().lock())
        } else {
            Box::new(std::io::BufReader::new(
                std::fs::File::open(p).with_context(|| format!("{} を開けない", p.display()))?,
            ))
        };
        for (i, l) in reader.lines().enumerate() {
            let l = l?;
            if l.trim().is_empty() {
                continue;
            }
            let line: ShadowLine = serde_json::from_str(&l)
                .with_context(|| format!("{}:{}: JSONL を読めない", p.display(), i + 1))?;
            by_id.insert(line.id, line);
        }
    }
    Ok(by_id.into_values().collect())
}

/// 言語ごとの時間の比（新 / 旧）。
#[derive(Debug, Clone, PartialEq)]
pub struct TimeRatio {
    pub count: usize,
    pub median: f64,
    pub max: f64,
}

/// 時間の比に使う提出か: 旧と新の status が同じで、CE でも TLE でもなく、旧の時間が 10 ms 以上。
pub fn time_ratio_of(line: &ShadowLine) -> Option<f64> {
    if line.skip.is_some() || line.error.is_some() {
        return None;
    }
    let new = line.new.as_ref()?;
    let old = &line.old;
    if old.status != new.status
        || is(&old.status, JudgeStatus::CE)
        || is(&old.status, JudgeStatus::TLE)
    {
        return None;
    }
    let (o, n) = (old.time_ms?, new.time_ms?);
    if o < 10 {
        return None;
    }
    Some(f64::from(n) / f64::from(o))
}

pub fn summarize_ratios(mut v: Vec<f64>) -> Option<TimeRatio> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let median = if n % 2 == 1 {
        v[n / 2]
    } else {
        f64::midpoint(v[n / 2 - 1], v[n / 2])
    };
    Some(TimeRatio {
        count: n,
        median,
        max: v[n - 1],
    })
}

/// 分けた結果。
#[derive(Debug, Default)]
pub struct Report {
    pub total: usize,
    pub compared: usize,
    pub skipped: BTreeMap<SkipReason, usize>,
    pub errors: Vec<(i64, String)>,
    pub matched: usize,
    /// 実行環境（A1、A2、A3、A5、min）の分類ごとの件数
    pub env: BTreeMap<Diff, usize>,
    /// A7 の言語（key）ごとの件数
    pub a7: BTreeMap<String, usize>,
    /// 受け入れのリストで分類を移した件数
    pub accepted: usize,
    /// それ以外: (id, key か lang, 旧, 新)
    pub other: Vec<(i64, String, String, String)>,
    /// status の不一致（旧 → 新）の件数
    pub status_changes: BTreeMap<(String, String), usize>,
    /// status が同じで point だけ違う件数
    pub point_only: usize,
    pub ratios: BTreeMap<String, TimeRatio>,
    /// 受け入れのリストにあるのに「それ以外」でなかった id
    pub warnings: Vec<String>,
}

fn describe(status: &str, point: Option<i32>) -> String {
    match point {
        Some(p) => format!("{status} {p}"),
        None => status.to_string(),
    }
}

pub fn build(lines: &[ShadowLine], accept: &AcceptList) -> Report {
    let accepted: HashMap<i64, &Accepted> = accept.accept.iter().map(|a| (a.id, a)).collect();
    let mut r = Report {
        total: lines.len(),
        ..Report::default()
    };
    let mut ratios: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut seen_accept = std::collections::HashSet::new();
    for line in lines {
        let key = line.key.clone().unwrap_or_else(|| line.lang.clone());
        let mut class = classify(line);
        if let Some(a) = accepted.get(&line.id) {
            seen_accept.insert(line.id);
            if class == Class::Other {
                class = Class::Diff(a.class);
                r.accepted += 1;
            } else {
                r.warnings.push(format!(
                    "提出 {} は受け入れのリスト（{}）にあるが、{} だった",
                    line.id,
                    a.class.as_str(),
                    class_name(class)
                ));
            }
        }
        match class {
            Class::Skip(reason) => {
                *r.skipped.entry(reason).or_default() += 1;
                continue;
            }
            Class::Error => {
                r.errors
                    .push((line.id, line.error.clone().unwrap_or_default()));
                continue;
            }
            _ => {}
        }
        r.compared += 1;
        let new = line.new.as_ref().expect("比べた提出には new がある");
        if line.old.status != new.status {
            *r.status_changes
                .entry((line.old.status.clone(), new.status.clone()))
                .or_default() += 1;
        } else if !same_result(&line.old, new) {
            r.point_only += 1;
        }
        match class {
            Class::Match => r.matched += 1,
            Class::Diff(Diff::A7) => *r.a7.entry(key.clone()).or_default() += 1,
            Class::Diff(d) => *r.env.entry(d).or_default() += 1,
            Class::Other => r.other.push((
                line.id,
                key.clone(),
                describe(&line.old.status, line.old.point),
                describe(&new.status, new.point),
            )),
            Class::Skip(_) | Class::Error => unreachable!(),
        }
        if let Some(x) = time_ratio_of(line) {
            ratios.entry(key).or_default().push(x);
        }
    }
    for a in &accept.accept {
        if !seen_accept.contains(&a.id) {
            r.warnings.push(format!(
                "提出 {} は受け入れのリストにあるが、JSONL に無い",
                a.id
            ));
        }
    }
    r.ratios = ratios
        .into_iter()
        .filter_map(|(k, v)| summarize_ratios(v).map(|s| (k, s)))
        .collect();
    r
}

fn class_name(c: Class) -> String {
    match c {
        Class::Skip(r) => format!("比べない（{}）", r.as_str()),
        Class::Error => "エラー".into(),
        Class::Match => "一致".into(),
        Class::Diff(d) => d.as_str().into(),
        Class::Other => "それ以外".into(),
    }
}

/// 「それ以外」の一覧に出す上限。
const OTHER_LIST_MAX: usize = 200;

impl Report {
    pub fn markdown(&self) -> String {
        let mut s = String::new();
        let skipped: usize = self.skipped.values().sum();
        let env: usize = self.env.values().sum();
        let a7: usize = self.a7.values().sum();
        let _ = writeln!(s, "## shadow 比較\n");
        let _ = writeln!(s, "| | 件数 |\n|---|---:|");
        let _ = writeln!(s, "| 全体 | {} |", self.total);
        let _ = writeln!(s, "| 比べた | {} |", self.compared);
        for (reason, n) in &self.skipped {
            let _ = writeln!(s, "| 比べない（{}） | {n} |", reason.as_str());
        }
        if skipped == 0 {
            let _ = writeln!(s, "| 比べない | 0 |");
        }
        let _ = writeln!(s, "| エラー | {} |", self.errors.len());
        let _ = writeln!(s);
        let _ = writeln!(s, "| 分類 | 件数 |\n|---|---:|");
        let _ = writeln!(s, "| 一致 | {} |", self.matched);
        let _ = writeln!(s, "| 実行環境 | {env} |");
        for d in [Diff::A1, Diff::A2, Diff::A3, Diff::A5, Diff::Min] {
            let _ = writeln!(
                s,
                "| 　{} | {} |",
                d.as_str(),
                self.env.get(&d).copied().unwrap_or(0)
            );
        }
        let _ = writeln!(s, "| 言語のバージョン（A7） | {a7} |");
        for (k, n) in &self.a7 {
            let _ = writeln!(s, "| 　{k} | {n} |");
        }
        let _ = writeln!(s, "| **それ以外** | **{}** |", self.other.len());
        if self.accepted > 0 {
            let _ = writeln!(
                s,
                "\n（受け入れのリストで「それ以外」から移した: {} 件）",
                self.accepted
            );
        }
        if !self.other.is_empty() {
            let _ = writeln!(
                s,
                "\n### それ以外\n\n| id | 言語 | 旧 | 新 |\n|---:|---|---|---|"
            );
            for (id, k, o, n) in self.other.iter().take(OTHER_LIST_MAX) {
                let _ = writeln!(s, "| {id} | {k} | {o} | {n} |");
            }
            if self.other.len() > OTHER_LIST_MAX {
                let _ = writeln!(s, "\n（ほか {} 件）", self.other.len() - OTHER_LIST_MAX);
            }
        }
        if !self.errors.is_empty() {
            let _ = writeln!(s, "\n### エラー（やり直す）\n");
            let ids: Vec<String> = self.errors.iter().map(|(id, _)| id.to_string()).collect();
            let _ = writeln!(s, "id: {}\n", ids.join(", "));
            for (id, m) in self.errors.iter().take(20) {
                let _ = writeln!(s, "- {id}: {}", m.replace('\n', " "));
            }
        }
        let _ = writeln!(s, "\n### status の不一致（旧 → 新）\n");
        if self.status_changes.is_empty() {
            let _ = writeln!(s, "なし");
        } else {
            let _ = writeln!(s, "| 旧 | 新 | 件数 |\n|---|---|---:|");
            for ((o, n), c) in &self.status_changes {
                let _ = writeln!(s, "| {o} | {n} | {c} |");
            }
        }
        let _ = writeln!(
            s,
            "\nstatus が同じで point だけ違う: {} 件",
            self.point_only
        );
        let _ = writeln!(
            s,
            "\n### 時間の比（新 / 旧）\n\n旧と新の status が同じで、CE でも TLE でもなく、旧の時間が 10 ms 以上の提出。\n"
        );
        if self.ratios.is_empty() {
            let _ = writeln!(s, "なし");
        } else {
            let _ = writeln!(s, "| 言語 | 件数 | 中央値 | 最大 |\n|---|---:|---:|---:|");
            for (k, t) in &self.ratios {
                let _ = writeln!(s, "| {k} | {} | {:.2} | {:.2} |", t.count, t.median, t.max);
            }
        }
        if !self.warnings.is_empty() {
            let _ = writeln!(s, "\n### 受け入れのリストの警告\n");
            for w in &self.warnings {
                let _ = writeln!(s, "- {w}");
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::super::{NewCase, OldCase};
    use super::*;

    fn line(old: &str, old_point: i32, new: &str, new_point: i32) -> ShadowLine {
        ShadowLine {
            id: 1,
            lang: "cpp23_gcc:12.2.0".into(),
            key: Some("cpp23".into()),
            problem_id: 5,
            time_limit_ms: Some(2000),
            aggregate_min: false,
            skip: None,
            error: None,
            old: OldResult {
                status: old.into(),
                point: Some(old_point),
                time_ms: Some(100),
                memory_kb: Some(3000),
                cases: vec![],
            },
            new: Some(NewResult {
                status: new.into(),
                point: Some(new_point),
                time_ms: Some(100),
                memory_kb: Some(3000),
                compile_error: None,
                cases: vec![],
            }),
        }
    }

    fn new_case(status: &str) -> NewCase {
        NewCase {
            testcase_id: 1,
            name: "01".into(),
            status: status.into(),
            time_ms: 1,
            memory_kb: 1,
            score: None,
        }
    }

    fn old_case(status: &str) -> OldCase {
        OldCase {
            testcase_id: 1,
            status: status.into(),
            time_ms: 1,
            memory_kb: 1,
        }
    }

    #[test]
    fn skip_and_error() {
        let mut l = line("WJ", 0, "AC", 100);
        l.skip = Some(SkipReason::OldStatus);
        l.new = None;
        assert_eq!(classify(&l), Class::Skip(SkipReason::OldStatus));
        let mut l = line("AC", 100, "AC", 100);
        l.error = Some("go-judge".into());
        l.new = None;
        assert_eq!(classify(&l), Class::Error);
    }

    #[test]
    fn matched() {
        assert_eq!(classify(&line("AC", 100, "AC", 100)), Class::Match);
        // CE どうしは point によらず一致。
        let mut l = line("CE", 0, "CE", 0);
        l.old.point = None;
        assert_eq!(classify(&l), Class::Match);
        // point の NULL は 0 とみなす。
        let mut l = line("WA", 0, "WA", 0);
        l.old.point = None;
        assert_eq!(classify(&l), Class::Match);
    }

    #[test]
    fn a7_compile_error_changed() {
        assert_eq!(classify(&line("CE", 0, "AC", 100)), Class::Diff(Diff::A7));
        assert_eq!(classify(&line("AC", 100, "CE", 0)), Class::Diff(Diff::A7));
    }

    #[test]
    fn a1_boundary() {
        // 旧 TLE → 新 AC。新の時間が TL（2000）の 1/2 以上なら A1。
        let mut l = line("TLE", 0, "AC", 100);
        l.new.as_mut().unwrap().time_ms = Some(1000);
        assert_eq!(classify(&l), Class::Diff(Diff::A1));
        l.new.as_mut().unwrap().time_ms = Some(999);
        assert_eq!(classify(&l), Class::Other);
        // 旧 AC → 新 TLE。旧の時間を見る。
        let mut l = line("AC", 100, "TLE", 0);
        l.old.time_ms = Some(1000);
        assert_eq!(classify(&l), Class::Diff(Diff::A1));
        l.old.time_ms = Some(999);
        assert_eq!(classify(&l), Class::Other);
        // 奇数の TL: 1001 の 1/2 以上は 501 から。
        l.time_limit_ms = Some(1001);
        l.old.time_ms = Some(500);
        assert_eq!(classify(&l), Class::Other);
        l.old.time_ms = Some(501);
        assert_eq!(classify(&l), Class::Diff(Diff::A1));
    }

    #[test]
    fn a2_new_ole() {
        assert_eq!(classify(&line("AC", 100, "OLE", 0)), Class::Diff(Diff::A2));
        assert_eq!(classify(&line("WA", 0, "OLE", 0)), Class::Diff(Diff::A2));
    }

    #[test]
    fn a3_checker_exit_3() {
        let mut l = line("WA", 0, "IE", 0);
        l.new.as_mut().unwrap().cases = vec![new_case("AC"), new_case("IE")];
        assert_eq!(classify(&l), Class::Diff(Diff::A3));
        // ケースに IE が無ければ A3 ではない。
        l.new.as_mut().unwrap().cases = vec![new_case("AC")];
        assert_eq!(classify(&l), Class::Other);
        // 旧が WA でなければ A3 ではない。
        let mut l = line("AC", 100, "IE", 0);
        l.new.as_mut().unwrap().cases = vec![new_case("IE")];
        assert_eq!(classify(&l), Class::Other);
    }

    #[test]
    fn min_aggregate() {
        let mut l = line("WA", 30, "WA", 0);
        l.aggregate_min = true;
        l.old.cases = vec![old_case("TLE")];
        assert_eq!(classify(&l), Class::Diff(Diff::Min));
        // 新のケースに RE があってもよい。
        l.old.cases = vec![old_case("WA")];
        l.new.as_mut().unwrap().cases = vec![new_case("RE")];
        assert_eq!(classify(&l), Class::Diff(Diff::Min));
        // TLE などのケースが無ければ min ではない。
        l.new.as_mut().unwrap().cases = vec![new_case("WA")];
        assert_eq!(classify(&l), Class::Other);
        // Min の集合が無ければ min ではない。
        l.aggregate_min = false;
        l.old.cases = vec![old_case("TLE")];
        assert_eq!(classify(&l), Class::Other);
    }

    #[test]
    fn other() {
        assert_eq!(classify(&line("AC", 100, "WA", 0)), Class::Other);
        assert_eq!(classify(&line("WA", 30, "WA", 60)), Class::Other);
    }

    #[test]
    fn accept_moves_other() {
        let list = AcceptList::parse(
            r#"
[[accept]]
id = 1
class = "A7"
reason = "未定義動作"

[[accept]]
id = 2
class = "A5"
reason = "ファイル"

[[accept]]
id = 3
class = "min"
reason = "一致したもの"
"#,
        )
        .unwrap();
        let mut a = line("AC", 100, "WA", 0);
        a.id = 1;
        let mut b = line("AC", 100, "RE", 0);
        b.id = 2;
        b.key = Some("python".into());
        let mut c = line("AC", 100, "AC", 100);
        c.id = 3;
        let r = build(&[a, b, c], &list);
        assert_eq!(r.other.len(), 0);
        assert_eq!(r.accepted, 2);
        assert_eq!(r.a7.get("cpp23"), Some(&1));
        assert_eq!(r.env.get(&Diff::A5), Some(&1));
        assert_eq!(r.matched, 1);
        assert_eq!(r.warnings.len(), 1, "{:?}", r.warnings);
        assert!(r.warnings[0].contains("提出 3"));
    }

    #[test]
    fn accept_list_rejects_bad() {
        assert!(AcceptList::parse("").unwrap().accept.is_empty());
        assert!(AcceptList::parse("[[accept]]\nid = 1\nclass = \"A4\"\nreason = \"x\"").is_err());
        assert!(AcceptList::parse("[[accept]]\nid = 1\nclass = \"A1\"\nreason = \"\"").is_err());
        assert!(
            AcceptList::parse(
                "[[accept]]\nid = 1\nclass = \"A1\"\nreason = \"x\"\n[[accept]]\nid = 1\nclass = \"A2\"\nreason = \"y\""
            )
            .is_err()
        );
    }

    #[test]
    fn jsonl_round_trip() {
        let mut l = line("AC", 100, "AC", 100);
        l.old.cases = vec![old_case("AC")];
        l.new.as_mut().unwrap().cases = vec![new_case("AC")];
        let text = serde_json::to_string(&l).unwrap();
        assert!(!text.contains('\n'));
        assert_eq!(serde_json::from_str::<ShadowLine>(&text).unwrap(), l);
        // skip の行（new が null）も読める。
        let skip = r#"{"id":7,"lang":"cpp","key":null,"problem_id":1,"time_limit_ms":null,"aggregate_min":false,"skip":"testcases_changed","error":null,"old":{"status":"AC","point":100,"time_ms":1,"memory_kb":1,"cases":[]},"new":null}"#;
        let s: ShadowLine = serde_json::from_str(skip).unwrap();
        assert_eq!(s.skip, Some(SkipReason::TestcasesChanged));
        assert_eq!(classify(&s), Class::Skip(SkipReason::TestcasesChanged));
    }

    #[test]
    fn read_lines_later_wins() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = line("AC", 100, "AC", 100);
        let p1 = dir.path().join("a.jsonl");
        a.error = Some("x".into());
        std::fs::write(&p1, serde_json::to_string(&a).unwrap() + "\n\n").unwrap();
        a.error = None;
        let p2 = dir.path().join("b.jsonl");
        std::fs::write(&p2, serde_json::to_string(&a).unwrap() + "\n").unwrap();
        let lines = read_lines(&[p1, p2]).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(classify(&lines[0]), Class::Match);
    }

    #[test]
    fn time_ratio() {
        let mut l = line("AC", 100, "AC", 100);
        l.old.time_ms = Some(20);
        l.new.as_mut().unwrap().time_ms = Some(30);
        assert_eq!(time_ratio_of(&l), Some(1.5));
        // 旧が 10 ms 未満、TLE、CE、status が違う提出は使わない。
        l.old.time_ms = Some(9);
        assert_eq!(time_ratio_of(&l), None);
        let mut t = line("TLE", 0, "TLE", 0);
        t.old.time_ms = Some(2000);
        assert_eq!(time_ratio_of(&t), None);
        assert_eq!(time_ratio_of(&line("AC", 100, "WA", 0)), None);

        let s = summarize_ratios(vec![2.0, 1.0, 4.0, 3.0]).unwrap();
        assert_eq!(s.count, 4);
        assert_eq!(s.median, 2.5);
        assert_eq!(s.max, 4.0);
        assert_eq!(summarize_ratios(vec![1.0, 9.0, 2.0]).unwrap().median, 2.0);
        assert_eq!(summarize_ratios(vec![]), None);
    }

    #[test]
    fn report_counts() {
        let mut skip = line("IE", 0, "AC", 100);
        skip.id = 10;
        skip.skip = Some(SkipReason::OldStatus);
        skip.new = None;
        let mut err = line("AC", 100, "AC", 100);
        err.id = 11;
        err.error = Some("go-judge".into());
        err.new = None;
        let mut other = line("AC", 100, "WA", 0);
        other.id = 12;
        let mut point = line("WA", 30, "WA", 60);
        point.id = 13;
        let r = build(
            &[
                skip,
                err,
                other,
                point,
                line("AC", 100, "AC", 100),
                line("CE", 0, "AC", 100),
            ],
            &AcceptList::default(),
        );
        assert_eq!(r.total, 6);
        assert_eq!(r.compared, 4);
        assert_eq!(r.skipped.get(&SkipReason::OldStatus), Some(&1));
        assert_eq!(r.errors.len(), 1);
        assert_eq!(r.matched, 1);
        assert_eq!(r.a7.get("cpp23"), Some(&1));
        assert_eq!(r.other.len(), 2);
        assert_eq!(r.point_only, 1);
        assert_eq!(
            r.status_changes.get(&("AC".to_string(), "WA".to_string())),
            Some(&1)
        );
        let md = r.markdown();
        assert!(md.contains("| **それ以外** | **2** |"), "{md}");
        assert!(md.contains("| 12 | cpp23 | AC 100 | WA 0 |"), "{md}");
    }
}
