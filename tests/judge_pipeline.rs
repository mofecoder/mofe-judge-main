//! 共通の流れ（pipeline::execute）を、記録するだけの Reporter と wiremock の go-judge で確かめる。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mofe_judge_worker::gojudge::Client;
use mofe_judge_worker::judge::job::{Reporter, Stage};
use mofe_judge_worker::judge::method::{Batch, Case, CaseResult, JudgeMethod};
use mofe_judge_worker::judge::pipeline::{Plan, Slot, execute};
use mofe_judge_worker::judge::runner::{Cancel, JudgeError, Runner};
use mofe_judge_worker::judge::status::JudgeStatus;
use mofe_judge_worker::lang::LanguagesFile;
use mofe_judge_worker::lang::request::RunLimits;
use mofe_judge_worker::slot::CorePool;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[derive(Default)]
struct Recorder(Vec<String>);

impl Reporter for Recorder {
    async fn stage(&mut self, stage: Stage) -> Result<(), JudgeError> {
        self.0.push(format!("stage {stage:?}"));
        Ok(())
    }
    async fn testcase(&mut self, case: &Case, r: &CaseResult) -> Result<(), JudgeError> {
        self.0.push(format!(
            "testcase {} {} {:?} {}ms {}KB",
            case.name, r.status, r.score, r.time_ms, r.memory_kb
        ));
        Ok(())
    }
    async fn provisional(&mut self, worst: JudgeStatus) -> Result<(), JudgeError> {
        self.0.push(format!("provisional {worst}"));
        Ok(())
    }
    async fn compile_error(&mut self, message: &str) -> Result<(), JudgeError> {
        self.0.push(format!(
            "compile_error {}",
            message.lines().next().unwrap_or("")
        ));
        Ok(())
    }
    async fn finish(&mut self, results: &[(Case, CaseResult)]) -> Result<(), JudgeError> {
        self.0.push(format!("finish {}", results.len()));
        Ok(())
    }
}

fn languages() -> LanguagesFile {
    LanguagesFile::load_checked(&PathBuf::from(format!(
        "{}/languages.toml",
        env!("CARGO_MANIFEST_DIR")
    )))
    .unwrap()
}

fn cases() -> Vec<Case> {
    ["01", "02", "03"]
        .iter()
        .enumerate()
        .map(|(i, n)| Case {
            testcase_id: i as i64 + 1,
            name: n.to_string(),
            input: format!("/cache/tc/u/{n}.1.in").into(),
            answer: format!("/cache/tc/u/{n}.1.out").into(),
        })
        .collect()
}

/// go-judge の代わり。checker は in.txt のパスで結果を変える（02 だけ WA）。
fn fake_gojudge(compile: Value) -> impl Fn(&wiremock::Request) -> ResponseTemplate {
    let n = Arc::new(Mutex::new(0u32));
    move |req: &wiremock::Request| {
        let body: Value = serde_json::from_slice(&req.body).unwrap();
        let cmd = &body["cmd"][0];
        let args0 = cmd["args"][0].as_str().unwrap();
        let resp = if args0 == "./checker" {
            let input = cmd["copyIn"]["in.txt"]["src"].as_str().unwrap();
            assert!(
                cmd["copyIn"]["out.txt"]["fileId"]
                    .as_str()
                    .unwrap()
                    .starts_with("OUT")
            );
            if input.contains("/02.") {
                json!([{"status":"Nonzero Exit Status","exitStatus":1,
                        "files":{"stdout":"","stderr":"wrong answer differ"}}])
            } else {
                json!([{"status":"Accepted","exitStatus":0,
                        "files":{"stdout":"MofeJudge::Score(10)\n","stderr":"ok 1 number"}}])
            }
        } else if cmd["copyOutCached"] == json!(["stdout"]) {
            let mut n = n.lock().unwrap();
            *n += 1;
            json!([{"status":"Accepted","exitStatus":0,"time":3_000_000,"runTime":5_500_000,
                    "memory":2_048_000,"fileIds":{"stdout":format!("OUT{n}")}}])
        } else {
            compile.clone()
        };
        ResponseTemplate::new(200).set_body_json(resp)
    }
}

async fn server(compile: Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/run"))
        .respond_with(fake_gojudge(compile))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    server
}

async fn deleted(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|q| q.method.as_str() == "DELETE")
        .map(|q| q.url.path().trim_start_matches("/file/").to_string())
        .collect()
}

#[tokio::test]
async fn batch_cases_are_reported_in_order() {
    let server = server(json!(null)).await;
    let langs = languages();
    let plan = Plan {
        lang: langs.find("python").unwrap(),
        source: "print(1)".into(),
        limits: RunLimits {
            time_limit_ms: 1000,
            memory_limit: 1_024_000 * 1024,
        },
        cases: cases(),
        method: JudgeMethod::Batch(Batch {
            checker: "/cache/checker/abc".into(),
        }),
    };
    let pool = CorePool::new([]);
    let runner = Runner::new(Client::new(server.uri(), None), Cancel::default());
    let mut rec = Recorder::default();
    execute(
        &runner,
        &Slot {
            core: 3,
            pool: &pool,
        },
        &plan,
        &mut rec,
    )
    .await
    .unwrap();
    assert_eq!(
        rec.0,
        [
            "stage Running",
            "testcase 01 AC Some(10) 5ms 2000KB",
            "testcase 02 WA None 5ms 2000KB",
            "provisional WA",
            "testcase 03 AC Some(10) 5ms 2000KB",
            "finish 3",
        ]
    );
    // ユーザーの出力はケースごとにすぐ消す。
    assert_eq!(deleted(&server).await, ["OUT1", "OUT2", "OUT3"]);
    assert_eq!(runner.tracked(), 0);
}

#[tokio::test]
async fn compile_error_stops_before_running() {
    let server = server(json!([{"status":"Nonzero Exit Status","exitStatus":1,
        "files":{"stdout":"","stderr":"Main.cpp:1: error: x\n"}}]))
    .await;
    let langs = languages();
    let plan = Plan {
        lang: langs.find("cpp23").unwrap(),
        source: "int main(){".into(),
        limits: RunLimits {
            time_limit_ms: 1000,
            memory_limit: 1_024_000 * 1024,
        },
        cases: cases(),
        method: JudgeMethod::Batch(Batch {
            checker: "/cache/checker/abc".into(),
        }),
    };
    let pool = CorePool::new([]);
    let runner = Runner::new(Client::new(server.uri(), None), Cancel::default())
        .with_retry_wait(Duration::from_millis(1));
    let mut rec = Recorder::default();
    execute(
        &runner,
        &Slot {
            core: 3,
            pool: &pool,
        },
        &plan,
        &mut rec,
    )
    .await
    .unwrap();
    assert_eq!(rec.0, ["compile_error Main.cpp:1: error: x"]);
}

/// コンパイルの成果物は判定の最後まで残し、cleanup で消す。compile_cores の分だけコアを借りる。
#[tokio::test]
async fn compile_artifacts_are_kept_until_cleanup() {
    let server = server(json!([{"status":"Accepted","exitStatus":0,
        "files":{"stdout":"","stderr":""},"fileIds":{"Main":"BIN1"}}]))
    .await;
    let mut langs = languages();
    let lang = langs
        .languages
        .iter_mut()
        .find(|l| l.key == "cpp23")
        .unwrap();
    lang.compile_cores = Some(2);
    let plan = Plan {
        lang: langs.find("cpp23").unwrap(),
        source: "int main(){}".into(),
        limits: RunLimits {
            time_limit_ms: 1000,
            memory_limit: 1_024_000 * 1024,
        },
        cases: cases(),
        method: JudgeMethod::Batch(Batch {
            checker: "/cache/checker/abc".into(),
        }),
    };
    let pool = CorePool::new([5]);
    let runner = Runner::new(Client::new(server.uri(), None), Cancel::default());
    let mut rec = Recorder::default();
    execute(
        &runner,
        &Slot {
            core: 3,
            pool: &pool,
        },
        &plan,
        &mut rec,
    )
    .await
    .unwrap();
    assert_eq!(rec.0.last().unwrap(), "finish 3");
    assert_eq!(pool.available(), 1, "借りたコアは返す");
    let reqs = server.received_requests().await.unwrap();
    let compile: Value = serde_json::from_slice(&reqs[0].body).unwrap();
    assert_eq!(compile["cmd"][0]["cpuSetLimit"], "3,5");
    assert_eq!(compile["cmd"][0]["cpuLimit"], 60_000_000_000u64);
    let run: Value = serde_json::from_slice(&reqs[1].body).unwrap();
    assert_eq!(run["cmd"][0]["cpuSetLimit"], "3");
    assert_eq!(run["cmd"][0]["copyIn"]["Main"]["fileId"], "BIN1");
    assert!(!deleted(&server).await.contains(&"BIN1".to_string()));
    runner.cleanup().await;
    assert!(deleted(&server).await.contains(&"BIN1".to_string()));
}
