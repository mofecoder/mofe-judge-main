//! 共通の流れ（pipeline::execute）を、記録するだけの Reporter と wiremock の go-judge で確かめる。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mofe_judge_worker::gojudge::Client;
use mofe_judge_worker::judge::capture::{Capture, Captured};
use mofe_judge_worker::judge::job::{Reporter, Stage};
use mofe_judge_worker::judge::knockout::Knockout;
use mofe_judge_worker::judge::method::{Batch, Case, CaseResult, Interactive, JudgeMethod};
use mofe_judge_worker::judge::pipeline::{Plan, Slot, execute};
use mofe_judge_worker::judge::runner::{Cancel, JudgeError, Runner};
use mofe_judge_worker::judge::scoring::{AggregateType, TestcaseSet};
use mofe_judge_worker::judge::status::JudgeStatus;
use mofe_judge_worker::lang::LanguagesFile;
use mofe_judge_worker::lang::request::RunLimits;
use mofe_judge_worker::slot::CorePool;
use serde_json::{Value, json};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[derive(Default)]
struct Recorder(Vec<String>);

impl Reporter for Recorder {
    async fn stage(&mut self, stage: Stage) -> Result<(), JudgeError> {
        self.0.push(format!("stage {stage:?}"));
        Ok(())
    }
    async fn testcase(
        &mut self,
        case: &Case,
        r: &CaseResult,
        outputs: &[Captured],
    ) -> Result<(), JudgeError> {
        self.0.push(format!(
            "testcase {} {} {:?} {}ms {}KB",
            case.name, r.status, r.score, r.time_ms, r.memory_kb
        ));
        for c in outputs {
            self.0.push(format!(
                "  {} {:?} size={:?} truncated={}",
                c.stream.as_str(),
                c.data.as_deref().map(String::from_utf8_lossy),
                c.size,
                c.truncated
            ));
        }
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
                    "memory":2_048_000,"files":{"stderr":format!("err{n}")},
                    "fileIds":{"stdout":format!("OUT{n}")}}])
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
    // 提出の stdout（デバッグ提出で先頭を読む）。
    Mock::given(method("GET"))
        .respond_with(|req: &wiremock::Request| {
            let id = req.url.path().trim_start_matches("/file/");
            ResponseTemplate::new(200).set_body_string(format!("stdout of {id}"))
        })
        .mount(&server)
        .await;
    server
}

/// Plan に持たせるメモリの予約（テストでは使わない）。
fn memory() -> OwnedSemaphorePermit {
    Arc::new(Semaphore::new(16))
        .try_acquire_many_owned(16)
        .unwrap()
}

fn batch_plan<'a>(langs: &'a LanguagesFile, capture: Capture) -> Plan<'a> {
    Plan {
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
        capture,
        problem_tle_knockout: None,
        memory: memory(),
    }
}

/// `/run` のうち提出の実行（copyOutCached が stdout）のリクエスト。
async fn run_requests(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|q| q.url.path() == "/run")
        .map(|q| serde_json::from_slice::<Value>(&q.body).unwrap())
        .filter(|b| b["cmd"][0]["copyOutCached"] == json!(["stdout"]))
        .collect()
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
        capture: Capture::none(),
        problem_tle_knockout: None,
        memory: memory(),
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
        None,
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

/// インタラクティブ: 1回の `/run` に提出と interactor。01 は AC（tout の点数）、02 は
/// interactor の終了コード 3 で IE、03 は提出の RE と interactor の WA で WA。デバッグ提出では
/// 提出の stderr と interactor の tout、stderr を保存する（提出の stdout は無い）。
#[tokio::test]
async fn interactive_cases() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/run"))
        .respond_with(|req: &wiremock::Request| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(body["cmd"].as_array().unwrap().len(), 2);
            assert_eq!(body["pipeMapping"].as_array().unwrap().len(), 2);
            let itr = &body["cmd"][1];
            assert_eq!(itr["args"][0], "./interactor");
            assert_eq!(itr["copyIn"]["interactor"]["src"], "/cache/checker/itr");
            // interactor は提出と同じコア。
            assert_eq!(body["cmd"][0]["cpuSetLimit"], "3");
            assert_eq!(itr["cpuSetLimit"], "3");
            let input = itr["copyIn"]["in.txt"]["src"].as_str().unwrap();
            let user = |status: &str, exit: i64| {
                json!({"status":status,"exitStatus":exit,"time":3_000_000,"runTime":7_000_000,
                       "memory":2_048_000,"files":{"stderr":"user err"}})
            };
            let resp = if input.contains("/01.") {
                json!([user("Accepted", 0), {"status":"Accepted","exitStatus":0,
                        "files":{"out.txt":"MofeJudge::Score(70)\n","stderr":"ok 8 queries"}}])
            } else if input.contains("/02.") {
                json!([user("Accepted", 0), {"status":"Nonzero Exit Status","exitStatus":3,
                        "files":{"stderr":"FAIL bad test"}}])
            } else {
                json!([user("Nonzero Exit Status", 1), {"status":"Nonzero Exit Status","exitStatus":1,
                        "files":{"out.txt":"","stderr":"wrong answer unexpected EOF"}}])
            };
            ResponseTemplate::new(200).set_body_json(resp)
        })
        .mount(&server)
        .await;
    let langs = languages();
    let mut plan = batch_plan(&langs, Capture::all(1024));
    plan.method = JudgeMethod::Interactive(Interactive {
        interactor: "/cache/checker/itr".into(),
    });
    let pool = CorePool::new([]);
    let slot = Slot {
        core: 3,
        pool: &pool,
    };
    let runner = Runner::new(Client::new(server.uri(), None), Cancel::default());
    let mut rec = Recorder::default();
    execute(&runner, &slot, &plan, None, &mut rec)
        .await
        .unwrap();
    assert_eq!(
        rec.0,
        [
            "stage Running",
            "testcase 01 AC Some(70) 7ms 2000KB",
            "  user_stderr Some(\"user err\") size=Some(8) truncated=false",
            "  interactor_stdout Some(\"MofeJudge::Score(70)\\n\") size=Some(21) truncated=false",
            "  interactor_stderr Some(\"ok 8 queries\") size=Some(12) truncated=false",
            "testcase 02 IE None 7ms 2000KB",
            "  user_stderr Some(\"user err\") size=Some(8) truncated=false",
            "  interactor_stdout Some(\"\") size=Some(0) truncated=false",
            "  interactor_stderr Some(\"FAIL bad test\") size=Some(13) truncated=false",
            "provisional IE",
            "testcase 03 WA None 7ms 2000KB",
            "  user_stderr Some(\"user err\") size=Some(8) truncated=false",
            "  interactor_stdout Some(\"\") size=Some(0) truncated=false",
            "  interactor_stderr Some(\"wrong answer unexpected EOF\") size=Some(27) truncated=false",
            "finish 3",
        ]
    );
    // fileId は作らないので消すものも無い。
    assert_eq!(deleted(&server).await, Vec::<String>::new());
    assert_eq!(runner.tracked(), 0);
}

/// TLE ノックアウト: 02 が TLE。04 だけを含む集合は 02 も含むので飛ばし、03 は実行する。
#[tokio::test]
async fn knockout_skips_cases_that_cannot_score() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/run"))
        .respond_with(|req: &wiremock::Request| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            let cmd = &body["cmd"][0];
            let resp = if cmd["args"][0] == "./checker" {
                json!([{"status":"Accepted","exitStatus":0,
                        "files":{"stdout":"","stderr":"ok"}}])
            } else if cmd["files"][0]["src"].as_str().unwrap().contains("/02.") {
                json!([{"status":"Time Limit Exceeded","exitStatus":0,"time":1_100_000_000,
                        "runTime":1_100_000_000,"memory":2_048_000,"files":{"stderr":""},
                        "fileIds":{"stdout":"OUT"}}])
            } else {
                json!([{"status":"Accepted","exitStatus":0,"time":3_000_000,"runTime":3_000_000,
                        "memory":2_048_000,"files":{"stderr":""},"fileIds":{"stdout":"OUT"}}])
            };
            ResponseTemplate::new(200).set_body_json(resp)
        })
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let langs = languages();
    let mut plan = batch_plan(&langs, Capture::none());
    plan.cases.push(Case {
        testcase_id: 4,
        name: "04".into(),
        input: "/cache/tc/u/04.1.in".into(),
        answer: "/cache/tc/u/04.1.out".into(),
    });
    let set = |points, ids: &[i64]| TestcaseSet {
        id: 0,
        points,
        aggregate: AggregateType::None,
        testcase_ids: ids.to_vec(),
    };
    let sets = [set(50, &[1, 2, 4]), set(50, &[1, 3])];
    let pool = CorePool::new([]);
    let slot = Slot {
        core: 3,
        pool: &pool,
    };
    let runner = Runner::new(Client::new(server.uri(), None), Cancel::default());
    let mut rec = Recorder::default();
    execute(&runner, &slot, &plan, Some(Knockout::new(&sets)), &mut rec)
        .await
        .unwrap();
    assert_eq!(
        rec.0,
        [
            "stage Running",
            "testcase 01 AC None 3ms 2000KB",
            "testcase 02 TLE Some(0) 1100ms 2000KB",
            "provisional TLE",
            "testcase 03 AC None 3ms 2000KB",
            "finish 3",
        ]
    );
    // ノックアウトしなければ全部実行する。
    let mut rec = Recorder::default();
    execute(&runner, &slot, &plan, None, &mut rec)
        .await
        .unwrap();
    assert_eq!(rec.0.last().unwrap(), "finish 4");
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
        capture: Capture::none(),
        problem_tle_knockout: None,
        memory: memory(),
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
        None,
        &mut rec,
    )
    .await
    .unwrap();
    assert_eq!(rec.0, ["compile_error Main.cpp:1: error: x"]);
}

/// コンパイルの成果物はジャッジの最後まで残し、cleanup で消す。compile_cores の分だけコアを借りる。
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
        capture: Capture::none(),
        problem_tle_knockout: None,
        memory: memory(),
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
        None,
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

/// デバッグ提出: 方針 all なら、ケースごとに提出と checker のストリームが Reporter に渡る。
/// stderr の上限は保存の上限まで上がり、stdout は fileId を消す前に読む。
#[tokio::test]
async fn capture_all_passes_streams() {
    let server = server(json!(null)).await;
    let langs = languages();
    let plan = batch_plan(&langs, Capture::all(6));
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
        None,
        &mut rec,
    )
    .await
    .unwrap();
    assert_eq!(
        rec.0[..7],
        [
            "stage Running",
            "testcase 01 AC Some(10) 5ms 2000KB",
            // 「stdout of OUT1」の先頭 6 バイト。大きさは Content-Length。
            r#"  user_stdout Some("stdout") size=Some(14) truncated=true"#,
            r#"  user_stderr Some("err1") size=Some(4) truncated=false"#,
            r#"  checker_stdout Some("MofeJu") size=Some(21) truncated=true"#,
            r#"  checker_stderr Some("ok 1 n") size=Some(11) truncated=true"#,
            "testcase 02 WA None 5ms 2000KB",
        ]
    );
    assert_eq!(rec.0.last().unwrap(), "finish 3");
    for r in run_requests(&server).await {
        assert_eq!(r["cmd"][0]["files"][2]["max"], 6, "stderr の上限");
    }
    assert_eq!(deleted(&server).await, ["OUT1", "OUT2", "OUT3"]);
    assert_eq!(runner.tracked(), 0);
}

/// 通常の提出（方針 NULL）は何も取り出さない。stderr の上限は 4 KiB のまま、stdout も読まない。
#[tokio::test]
async fn capture_none_takes_nothing() {
    let server = server(json!(null)).await;
    let langs = languages();
    let plan = batch_plan(&langs, Capture::from_column(None, 1024 * 1024));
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
        None,
        &mut rec,
    )
    .await
    .unwrap();
    assert!(rec.0.iter().all(|l| !l.starts_with("  ")), "{:?}", rec.0);
    for r in run_requests(&server).await {
        assert_eq!(r["cmd"][0]["files"][2]["max"], 4096);
    }
    let gets = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|q| q.method.as_str() == "GET")
        .count();
    assert_eq!(gets, 0);
}

// ---- コードテスト ----

mod code_test {
    use mofe_judge_worker::judge::code_test::{self, CodeTestReporter, CodeTestResult};

    use super::*;

    #[derive(Default)]
    struct Rec(Vec<String>);

    impl CodeTestReporter for Rec {
        async fn stage(&mut self, stage: Stage) -> Result<(), JudgeError> {
            self.0.push(format!("stage {stage:?}"));
            Ok(())
        }
        async fn compile_error(&mut self, message: &str) -> Result<(), JudgeError> {
            self.0.push(format!("compile_error {}", message.trim()));
            Ok(())
        }
        async fn finish(&mut self, r: &CodeTestResult) -> Result<(), JudgeError> {
            self.0.push(format!(
                "finish {} exit={:?} {}ms {}KB stdout={:?}/{:?} stderr={:?}/{:?}",
                r.status,
                r.exit_code,
                r.time_ms,
                r.memory_kb,
                r.stdout.text,
                r.stdout.size,
                r.stderr.text,
                r.stderr.size
            ));
            Ok(())
        }
    }

    /// `/run` は `run` を返し、`GET /file/<id>` は id ごとの本文を返す go-judge。
    async fn server(run: Value, files: &[(&str, &str)]) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/run"))
            .respond_with(ResponseTemplate::new(200).set_body_json(run))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        for (id, body) in files {
            Mock::given(method("GET"))
                .and(path(format!("/file/{id}")))
                .respond_with(ResponseTemplate::new(200).set_body_string(body.to_string()))
                .mount(&server)
                .await;
        }
        server
    }

    async fn run(server: &MockServer, lang: &str, source: &str) -> (Rec, Runner) {
        let langs = languages();
        let pool = CorePool::new([]);
        let runner = Runner::new(Client::new(server.uri(), None), Cancel::default());
        let mut rec = Rec::default();
        code_test::execute(
            &runner,
            &Slot {
                core: 2,
                pool: &pool,
            },
            langs.find(lang).unwrap(),
            source,
            "1 2\n",
            &mut rec,
        )
        .await
        .unwrap();
        (rec, runner)
    }

    #[tokio::test]
    async fn runs_once_and_reads_both_outputs() {
        let server = server(
            json!([{"status":"Nonzero Exit Status","exitStatus":3,"time":3_000_000,
                    "runTime":7_500_000,"memory":2_048_000,
                    "fileIds":{"stdout":"OUT","stderr":"ERR"}}]),
            &[("OUT", "3\n"), ("ERR", "あ")],
        )
        .await;
        let (rec, runner) = run(&server, "python", "print(1)").await;
        assert_eq!(
            rec.0,
            [
                "stage Compiling",
                "stage Running",
                r#"finish RE exit=Some(3) 7ms 2000KB stdout="3\n"/Some(2) stderr="あ"/Some(3)"#,
            ]
        );
        let reqs = server.received_requests().await.unwrap();
        let body: Value = serde_json::from_slice(&reqs[0].body).unwrap();
        let cmd = &body["cmd"][0];
        assert_eq!(cmd["files"][0], json!({"content": "1 2\n"}));
        assert_eq!(cmd["copyOutCached"], json!(["stdout", "stderr"]));
        assert_eq!(cmd["cpuSetLimit"], "2");
        assert_eq!(cmd["copyIn"], json!({"Main.py": {"content": "print(1)"}}));
        let mut del = deleted(&server).await;
        del.sort();
        assert_eq!(del, ["ERR", "OUT"]);
        assert_eq!(runner.tracked(), 0);
    }

    /// stdout が上限を超えたら OLE、大きさは分からない（ファイルは max + 1 バイト）。
    #[tokio::test]
    async fn stdout_over_limit_has_no_size() {
        let server = server(
            json!([{"status":"Output Limit Exceeded","exitStatus":0,
                    "fileIds":{"stdout":"OUT","stderr":"ERR"},
                    "fileError":[{"name":"stdout","type":"CollectSizeExceeded"}]}]),
            &[("OUT", "xxxx"), ("ERR", "")],
        )
        .await;
        let (rec, _) = run(&server, "python", "").await;
        assert_eq!(
            rec.0[2],
            r#"finish OLE exit=None 0ms 0KB stdout="xxxx"/None stderr=""/Some(0)"#
        );
    }

    #[tokio::test]
    async fn compile_error_does_not_run() {
        let server = server(
            json!([{"status":"Nonzero Exit Status","exitStatus":1,
                    "files":{"stdout":"","stderr":"Main.cpp:1: error: x\n"}}]),
            &[],
        )
        .await;
        let (rec, _) = run(&server, "cpp23", "int main(){").await;
        assert_eq!(
            rec.0,
            ["stage Compiling", "compile_error Main.cpp:1: error: x"]
        );
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    /// 出力を読めないのは go-judge の不調なので、やり直しに回す。
    #[tokio::test]
    async fn missing_output_is_retry() {
        let server = server(
            json!([{"status":"Accepted","exitStatus":0,"fileIds":{"stdout":"OUT"}}]),
            &[("OUT", "")],
        )
        .await;
        let langs = languages();
        let pool = CorePool::new([]);
        let runner = Runner::new(Client::new(server.uri(), None), Cancel::default());
        let mut rec = Rec::default();
        let e = code_test::execute(
            &runner,
            &Slot {
                core: 2,
                pool: &pool,
            },
            langs.find("python").unwrap(),
            "",
            "",
            &mut rec,
        )
        .await
        .unwrap_err();
        assert!(matches!(e, JudgeError::Retry(_)), "{e:?}");
        assert_eq!(deleted(&server).await, ["OUT"]);
    }
}
