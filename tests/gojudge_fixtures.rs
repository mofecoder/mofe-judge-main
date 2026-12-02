//! gojudge-facts.md の確認で保存した go-judge の実際のレスポンス（tests/fixtures/gojudge/）を読めること。

use mofe_judge_worker::gojudge::{RunResult, Status, Version};

fn load(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/gojudge/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn one(name: &str) -> RunResult {
    let mut v: Vec<RunResult> = serde_json::from_str(&load(name)).unwrap();
    assert_eq!(v.len(), 1, "{name}");
    v.remove(0)
}

#[test]
fn accepted() {
    let r = one("accepted.json");
    assert_eq!(r.status, Status::Accepted);
    assert_eq!(r.exit_status, 0);
    assert_eq!(r.time, 651000);
    assert_eq!(r.run_time, 571583);
    assert_eq!(r.memory, 262144);
    assert_eq!(r.proc_peak, Some(1));
    assert_eq!(r.files["stdout"], "Hello, World!\n");
    assert!(r.file_ids.is_empty());
    assert_eq!(r.judge_time(), 651000);
}

#[test]
fn accepted_collector_cached() {
    let r = one("accepted_collector_cached.json");
    assert_eq!(r.status, Status::Accepted);
    assert_eq!(r.file_ids["stdout"], "SQ4XYJMX");
    assert!(!r.files.contains_key("stdout"));
}

#[test]
fn accepted_copyout_cached() {
    let r = one("accepted_copyout_cached.json");
    assert_eq!(r.file_ids["hello"], "L35NRCB3");
    assert_eq!(r.proc_peak, Some(3));
}

#[test]
fn accepted_localfile() {
    let r = one("accepted_localfile.json");
    assert_eq!(r.status, Status::Accepted);
    assert_eq!(r.files["stdout"], "line1\n3 4\n---\nline1\n3 4\n");
}

#[test]
fn internal_error() {
    let r = one("internal_error.json");
    assert_eq!(r.status, Status::InternalError);
    assert!(r.error.unwrap().starts_with("execve: start: /no/such/bin"));
    assert_eq!(r.run_time, 0);
}

#[test]
fn memory_limit_exceeded() {
    let r = one("memory_limit_exceeded.json");
    assert_eq!(r.status, Status::MemoryLimitExceeded);
    assert_eq!(r.exit_status, 9);
    assert_eq!(r.memory, 536887296);
}

#[test]
fn nonzero_exit_status() {
    let r = one("nonzero_exit_status.json");
    assert_eq!(r.status, Status::NonzeroExitStatus);
    assert_eq!(r.exit_status, 1);
}

#[test]
fn output_limit_exceeded() {
    let r = one("output_limit_exceeded.json");
    assert_eq!(r.status, Status::OutputLimitExceeded);
    assert_eq!(r.error.as_deref(), Some("Output Limit Exceeded"));
}

#[test]
fn signalled() {
    let r = one("signalled.json");
    assert_eq!(r.status, Status::Signalled);
    assert_eq!(r.exit_status, 11);
}

#[test]
fn time_limit_exceeded() {
    let r = one("time_limit_exceeded.json");
    assert_eq!(r.status, Status::TimeLimitExceeded);
    assert_eq!(r.judge_time(), 510565667);
}

#[test]
fn file_not_found_is_json_string() {
    let s: String = serde_json::from_str(&load("file_not_found_http404.json")).unwrap();
    assert_eq!(
        s,
        "file does not exist with id \"SQ4XYJMX\": file not found"
    );
}

#[test]
fn version() {
    let v: Version = serde_json::from_str(&load("version.json")).unwrap();
    assert_eq!(v.build_version, "v1.14.2");
    assert_eq!(v.platform.as_deref(), Some("arm64"));
    assert_eq!(v.features["procPeak"], serde_json::Value::Bool(true));
}

#[test]
fn unknown_status_is_kept() {
    let r: RunResult = serde_json::from_str(r#"{"status":"Something New"}"#).unwrap();
    assert_eq!(r.status, Status::Unknown("Something New".into()));
    assert_eq!(r.status.to_string(), "Something New");
}

#[test]
fn dangerous_syscall() {
    let r: RunResult = serde_json::from_str(r#"{"status":"Dangerous Syscall"}"#).unwrap();
    assert_eq!(r.status, Status::DangerousSyscall);
    assert_eq!(r.status.to_string(), "Dangerous Syscall");
}

fn two(name: &str) -> (RunResult, RunResult) {
    let mut v: Vec<RunResult> = serde_json::from_str(&load(name)).unwrap();
    assert_eq!(v.len(), 2, "{name}");
    let b = v.pop().unwrap();
    (v.pop().unwrap(), b)
}

/// 結果は cmd の順（0 が提出、1 が interactor）。
#[test]
fn interactive_pipe_accepted() {
    let (sub, inter) = two("interactive_pipe_accepted.json");
    assert_eq!(sub.status, Status::Accepted);
    assert_eq!(inter.status, Status::Accepted);
    assert_eq!(inter.files["stderr"], "ok 8 queries\n");
}

/// 提出が TLE になると、interactor は EOF を読んで WA（終了コード 1）で終わる。
#[test]
fn interactive_pipe_tle() {
    let (sub, inter) = two("interactive_pipe_tle.json");
    assert_eq!(sub.status, Status::TimeLimitExceeded);
    assert_eq!(inter.status, Status::NonzeroExitStatus);
    assert_eq!(inter.exit_status, 1);
    assert_eq!(inter.files["stderr"], "wrong answer unexpected EOF\n");
}

#[test]
fn interactive_pipe_re() {
    let (sub, inter) = two("interactive_pipe_re.json");
    assert_eq!(sub.status, Status::NonzeroExitStatus);
    assert_eq!(inter.status, Status::NonzeroExitStatus);
    assert_eq!(inter.files["stderr"], "wrong answer unexpected EOF\n");
}

/// インタラクティブ: 本番と同じ形（`./itr in.txt out.txt ans.txt`、tout は `copyOut: ["out.txt?"]` と
/// `copyOutMax` 64 KiB）で確かめた結果（gojudge-facts.md の「インタラクティブ」）。
#[test]
fn interactive_s12() {
    // tout は files の out.txt に入る。
    let (sub, inter) = two("interactive_s12_ac.json");
    assert_eq!(sub.status, Status::Accepted);
    assert_eq!(inter.files["out.txt"], "MofeJudge::Score(92)\n");
    assert_eq!(inter.files["stderr"], "ok 8 queries\n");

    // tout を作らなければキーが無いだけ。
    let (_, inter) = two("interactive_s12_tout_none.json");
    assert_eq!(inter.status, Status::Accepted);
    assert!(!inter.files.contains_key("out.txt"));

    // copyOutMax を超えると File Error（fileError に CopyOutSizeExceeded）。
    let (_, inter) = two("interactive_s12_tout_exceeded.json");
    assert_eq!(inter.status, Status::FileError);
    assert_eq!(inter.exit_status, 0);
    assert!(!inter.files.contains_key("out.txt"));
    assert_eq!(inter.file_error[0].name, "out.txt");
    assert_eq!(inter.file_error[0].kind, "CopyOutSizeExceeded");

    // interactor が先に終わると、読む提出は EOF、書き続ける提出は SIGPIPE。
    let (sub, inter) = two("interactive_s12_early_read.json");
    assert_eq!(sub.status, Status::NonzeroExitStatus);
    assert_eq!(inter.files["out.txt"], "MofeJudge::Status(QLE)\n");
    let (sub, _) = two("interactive_s12_early_sigpipe.json");
    assert_eq!((sub.status, sub.exit_status), (Status::Signalled, 13));
    let (sub, inter) = two("interactive_s12_flood_qle.json");
    assert_eq!((sub.status, sub.exit_status), (Status::Signalled, 13));
    assert_eq!(inter.exit_status, 1);

    // 提出が先に終わると、書いている interactor が SIGPIPE。
    let (sub, inter) = two("interactive_s12_user_exit_sigpipe.json");
    assert_eq!(
        (sub.status, sub.exit_status),
        (Status::NonzeroExitStatus, 1)
    );
    assert_eq!((inter.status, inter.exit_status), (Status::Signalled, 13));

    // flush を忘れて両方が待つと、提出は clockLimit（2 s）で TLE、interactor は EOF。
    let (sub, inter) = two("interactive_s12_noflush.json");
    assert_eq!(sub.status, Status::TimeLimitExceeded);
    assert!(sub.run_time >= 2_000_000_000, "{}", sub.run_time);
    assert_eq!(inter.files["stderr"], "wrong answer unexpected EOF\n");

    // proxy: パイプの中身は in の側の cmd の files[name]。max で切れる。
    let (sub, inter) = two("interactive_s12_proxy.json");
    assert!(sub.files["to_interactor"].ends_with("! 777\n"));
    assert_eq!(inter.files["to_user"], "<\n<\n>\n>\n>\n<\n<\n=\n");
    let (sub, _) = two("interactive_s12_proxy_max.json");
    assert_eq!(sub.files["to_interactor"], "? 500\n? 750\n? 87");
    assert!(sub.file_error.is_empty());
    // proxy はジャッジ結果を変える: interactor が先に終わっても SIGPIPE にならず TLE。
    let (sub, _) = two("interactive_s12_proxy_early_flood.json");
    assert_eq!(sub.status, Status::TimeLimitExceeded);
}

#[test]
fn every_fixture_is_covered() {
    let n = std::fs::read_dir(format!(
        "{}/tests/fixtures/gojudge",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
    .count();
    assert_eq!(n, 45);
}

/// collector が上限を超えても、プロセスは最後まで動き、fileError に名前が出る。
#[test]
fn collector_exceeded() {
    let r = one("compile_output_limit_exceeded_with_artifact.json");
    assert_eq!(r.status, Status::OutputLimitExceeded);
    assert_eq!(r.exit_status, 0);
    assert_eq!(r.file_ids["Main"], "CY4UEX7Y");
    assert_eq!(r.exceeded_collectors().collect::<Vec<_>>(), ["stderr"]);

    let r = one("compile_nonzero_output_exceeded.json");
    assert_eq!(r.status, Status::NonzeroExitStatus);
    assert!(r.file_ids.is_empty(), "fileIds: null");
    assert_eq!(r.file_error[0].kind, "CopyOutOpen");
    assert_eq!(r.exceeded_collectors().collect::<Vec<_>>(), ["stderr"]);

    let r = one("run_stderr_exceeded.json");
    assert_eq!(r.status, Status::OutputLimitExceeded);
    assert_eq!(r.exit_status, 0);
    assert!(r.file_ids.contains_key("stdout"));

    let r = one("run_stderr_exceeded_nonzero.json");
    assert_eq!(r.status, Status::NonzeroExitStatus);
    assert_eq!(r.exit_status, 3);
    assert_eq!(r.exceeded_collectors().collect::<Vec<_>>(), ["stderr"]);

    let r = one("run_stdout_and_stderr_exceeded.json");
    assert_eq!(
        r.exceeded_collectors().collect::<Vec<_>>(),
        ["stderr", "stdout"]
    );
}

/// デバッグ提出: stderr の collector の max を 1 MiB にしたときと、異常終了のときも
/// stdout の fileId と stderr が返る。UTF-8 でない stderr のバイトは U+FFFD になる。
#[test]
fn capture_outputs() {
    for (name, status) in [
        ("run_capture_tle.json", Status::TimeLimitExceeded),
        ("run_capture_mle.json", Status::MemoryLimitExceeded),
        ("run_capture_re.json", Status::NonzeroExitStatus),
    ] {
        let r = one(name);
        assert_eq!(r.status, status, "{name}");
        assert!(r.file_ids.contains_key("stdout"), "{name}");
        assert_eq!(r.files["stderr"], "err\n", "{name}");
        assert!(r.file_error.is_empty(), "{name}");
    }

    let r = one("run_capture_ole.json");
    assert_eq!(r.status, Status::OutputLimitExceeded);
    assert!(r.file_ids.contains_key("stdout"));
    assert_eq!(r.exceeded_collectors().collect::<Vec<_>>(), ["stdout"]);

    let r = one("run_capture_stderr_1m.json");
    assert_eq!(r.status, Status::OutputLimitExceeded);
    assert_eq!(r.exit_status, 0);
    assert_eq!(r.exceeded_collectors().collect::<Vec<_>>(), ["stderr"]);

    let r = one("run_capture_binary.json");
    assert_eq!(r.files["stderr"], "a\u{FFFD}\u{FFFD}b");
}

/// experiments/gojudge/requests/interactive_pipe.json と同じ形にシリアライズできる。
#[test]
fn pipe_request_round_trip() {
    use mofe_judge_worker::gojudge::{PipeMap, Request};
    let text = std::fs::read_to_string(format!(
        "{}/experiments/gojudge/requests/interactive_pipe.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let req: Request = serde_json::from_str(&text).unwrap();
    assert_eq!(req.cmd.len(), 2);
    assert_eq!(req.cmd[0].files[0], None);
    assert_eq!(req.cmd[0].files[1], None);
    assert!(req.cmd[0].files[2].is_some());
    assert_eq!(
        req.pipe_mapping,
        vec![
            PipeMap::stdout_to_stdin(0, 1),
            PipeMap::stdout_to_stdin(1, 0)
        ]
    );
    let back: serde_json::Value = serde_json::to_value(&req).unwrap();
    let orig: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(back, orig);
}

/// コードテスト: stdout と stderr（`pipe: true`）の両方を copyOutCached にした結果。
#[test]
fn code_test_outputs() {
    for name in [
        "code_test_both.json",
        "code_test_empty.json",
        "code_test_re.json",
        "code_test_signalled.json",
        "code_test_tle.json",
        "code_test_mle.json",
        "code_test_stderr_over.json",
        "code_test_stdout_over.json",
    ] {
        let r = one(name);
        assert!(r.file_ids.contains_key("stdout"), "{name}");
        assert!(r.file_ids.contains_key("stderr"), "{name}");
        assert!(r.files.is_empty(), "{name}");
    }

    let r = one("code_test_both.json");
    assert_eq!(r.status, Status::Accepted);
    assert!(r.exceeded_collectors().next().is_none());

    let r = one("code_test_signalled.json");
    assert_eq!(r.status, Status::Signalled);
    assert_eq!(r.exit_status, 11);

    let r = one("code_test_re.json");
    assert_eq!(r.status, Status::NonzeroExitStatus);
    assert_eq!(r.exit_status, 3);

    // stderr に 200 MiB 書いても、pipe の collector はメモリに数えられない。
    let r = one("code_test_stderr_over.json");
    assert_eq!(r.status, Status::OutputLimitExceeded);
    assert_eq!(r.exceeded_collectors().collect::<Vec<_>>(), ["stderr"]);
    assert!(r.memory < 16 * 1024 * 1024, "{}", r.memory);

    let r = one("code_test_stdout_over.json");
    assert_eq!(r.status, Status::OutputLimitExceeded);
    assert_eq!(r.exceeded_collectors().collect::<Vec<_>>(), ["stdout"]);
}
