//! S1 で保存した go-judge の実際のレスポンス（tests/fixtures/gojudge/）を読めること。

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
    let r: RunResult = serde_json::from_str(r#"{"status":"Dangerous Syscall"}"#).unwrap();
    assert_eq!(r.status, Status::Unknown("Dangerous Syscall".into()));
    assert_eq!(r.status.to_string(), "Dangerous Syscall");
}

#[test]
fn every_fixture_is_covered() {
    let n = std::fs::read_dir(format!(
        "{}/tests/fixtures/gojudge",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
    .count();
    assert_eq!(n, 12);
}
