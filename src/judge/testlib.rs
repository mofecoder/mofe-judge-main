//! 判定用プログラム（checker、interactor）の出力の解釈。旧ジャッジの `checker.rs` と同じ規則。
//!
//! - 終了コード 3（testlib の `_fail`）は IE（D3）。
//! - stderr が `ok` で始まれば AC。
//! - それ以外は stdout の `MofeJudge::Status(WA|QLE|OLE)`、無ければ WA。
//! - `MofeJudge::Score(n)` はどちらの場合も点数として読む（最初に現れたもの）。

use super::status::JudgeStatus;

/// testlib の `_fail` の終了コード。
pub const EXIT_FAIL: i64 = 3;

/// 判定用プログラムの出力から決めた結果と点数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramResult {
    pub status: JudgeStatus,
    pub score: Option<i64>,
}

pub fn interpret(exit_status: i64, stdout: &str, stderr: &str) -> ProgramResult {
    let score = find_score(stdout);
    let status = if exit_status == EXIT_FAIL {
        JudgeStatus::IE
    } else if stderr.starts_with("ok") {
        JudgeStatus::AC
    } else {
        find_status(stdout).unwrap_or(JudgeStatus::WA)
    };
    ProgramResult { status, score }
}

/// `MofeJudge::Score\(([-+]?\d{1,16})\)` の最初の一致。
fn find_score(s: &str) -> Option<i64> {
    const KEY: &str = "MofeJudge::Score(";
    let mut rest = s;
    while let Some(i) = rest.find(KEY) {
        rest = &rest[i + KEY.len()..];
        if let Some(n) = parse_score(rest) {
            return Some(n);
        }
    }
    None
}

fn parse_score(s: &str) -> Option<i64> {
    let end = s.find(')')?;
    let body = &s[..end];
    let digits = body.strip_prefix(['+', '-']).unwrap_or(body);
    if digits.is_empty() || digits.len() > 16 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    body.parse().ok()
}

/// `MofeJudge::Status\((WA|QLE|OLE)\)` の最初の一致。
fn find_status(s: &str) -> Option<JudgeStatus> {
    const KEY: &str = "MofeJudge::Status(";
    let mut rest = s;
    while let Some(i) = rest.find(KEY) {
        rest = &rest[i + KEY.len()..];
        for (name, st) in [
            ("WA)", JudgeStatus::WA),
            ("QLE)", JudgeStatus::QLE),
            ("OLE)", JudgeStatus::OLE),
        ] {
            if rest.starts_with(name) {
                return Some(st);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use JudgeStatus::*;

    fn v(status: JudgeStatus, score: Option<i64>) -> ProgramResult {
        ProgramResult { status, score }
    }

    /// 旧 checker のテスト（stderr が "ok" なら AC、それ以外は WA。score は無し）。
    #[test]
    fn old_checker_tests() {
        assert_eq!(interpret(0, "", "ok\n"), v(AC, None));
        assert_eq!(interpret(1, "", "wa\n"), v(WA, None));
    }

    #[test]
    fn testlib_messages() {
        assert_eq!(interpret(0, "", "ok 3 numbers\n"), v(AC, None));
        assert_eq!(
            interpret(1, "", "wrong answer 1st numbers differ\n"),
            v(WA, None)
        );
        assert_eq!(
            interpret(2, "", "wrong output format Unexpected EOF\n"),
            v(WA, None)
        );
        assert_eq!(interpret(0, "", ""), v(WA, None));
    }

    /// D3: 終了コード 3 は IE（stderr や Status より優先）。
    #[test]
    fn fail_is_ie() {
        assert_eq!(interpret(3, "", "FAIL answer is wrong\n"), v(IE, None));
        assert_eq!(interpret(3, "MofeJudge::Status(WA)", ""), v(IE, None));
    }

    #[test]
    fn status_from_stdout() {
        assert_eq!(
            interpret(1, "MofeJudge::Status(QLE)\n", "wrong answer"),
            v(QLE, None)
        );
        assert_eq!(interpret(1, "x MofeJudge::Status(OLE) y", ""), v(OLE, None));
        assert_eq!(interpret(1, "MofeJudge::Status(WA)", ""), v(WA, None));
        // 知らない値は飛ばして次を探す。
        assert_eq!(
            interpret(1, "MofeJudge::Status(TLE) MofeJudge::Status(QLE)", ""),
            v(QLE, None)
        );
        // ok なら Status は見ない。
        assert_eq!(interpret(0, "MofeJudge::Status(WA)", "ok"), v(AC, None));
    }

    #[test]
    fn score_is_read_in_both_cases() {
        assert_eq!(
            interpret(0, "MofeJudge::Score(100)\n", "ok\n"),
            v(AC, Some(100))
        );
        assert_eq!(
            interpret(1, "MofeJudge::Score(30)\n", "wrong answer"),
            v(WA, Some(30))
        );
        assert_eq!(interpret(0, "MofeJudge::Score(-5)", "ok"), v(AC, Some(-5)));
        assert_eq!(interpret(0, "MofeJudge::Score(+7)", "ok"), v(AC, Some(7)));
        assert_eq!(interpret(3, "MofeJudge::Score(7)", ""), v(IE, Some(7)));
    }

    #[test]
    fn score_format_matches_old_regex() {
        // 最初に一致したもの。
        assert_eq!(
            find_score("MofeJudge::Score(1) MofeJudge::Score(2)"),
            Some(1)
        );
        // 16 桁まで。17 桁は一致しない（旧: \d{1,16}）。
        assert_eq!(
            find_score("MofeJudge::Score(1234567890123456)"),
            Some(1234567890123456)
        );
        assert_eq!(find_score("MofeJudge::Score(12345678901234567)"), None);
        // 一致しないものは飛ばして次を探す。
        assert_eq!(
            find_score("MofeJudge::Score(x) MofeJudge::Score(9)"),
            Some(9)
        );
        for bad in [
            "MofeJudge::Score()",
            "MofeJudge::Score(-)",
            "MofeJudge::Score(1",
            "Score(1)",
        ] {
            assert_eq!(find_score(bad), None, "{bad}");
        }
    }
}
