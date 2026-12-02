//! ジャッジの go-judge 呼び出し（再試行と fileId のクリーンアップ）。wiremock を使う。

use std::time::Duration;

use mofe_judge_worker::gojudge::{Client, Request, Status};
use mofe_judge_worker::judge::runner::{Cancel, CancelReason, JudgeError, Runner};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/gojudge/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn json(name: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(fixture(name), "application/json")
}

fn runner(server: &MockServer, cancel: Cancel) -> Runner {
    Runner::new(Client::new(server.uri(), None), cancel).with_retry_wait(Duration::from_millis(1))
}

async fn run_calls(server: &MockServer) -> usize {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/run")
        .count()
}

#[tokio::test]
async fn server_error_is_retried_twice() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/run"))
        .respond_with(ResponseTemplate::new(500))
        .up_to_n_times(2)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/run"))
        .respond_with(json("accepted.json"))
        .mount(&server)
        .await;
    let r = runner(&server, Cancel::default())
        .run(&Request::default())
        .await
        .unwrap();
    assert_eq!(r[0].status, Status::Accepted);
    assert_eq!(run_calls(&server).await, 3);
}

#[tokio::test]
async fn server_error_three_times_is_retry() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/run"))
        .respond_with(ResponseTemplate::new(502))
        .mount(&server)
        .await;
    let e = runner(&server, Cancel::default())
        .run(&Request::default())
        .await
        .unwrap_err();
    assert!(matches!(e, JudgeError::Retry(_)), "{e:?}");
    assert_eq!(run_calls(&server).await, 3);
}

/// Internal Error の結果も2回まで送り直し、それでもだめなら結果を返す（status.rs が Retry にする）。
#[tokio::test]
async fn internal_error_result_is_retried() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/run"))
        .respond_with(json("internal_error.json"))
        .mount(&server)
        .await;
    let r = runner(&server, Cancel::default())
        .run(&Request::default())
        .await
        .unwrap();
    assert_eq!(r[0].status, Status::InternalError);
    assert_eq!(run_calls(&server).await, 3);
}

/// fileId が無い（go-judge の再起動）はすぐやり直しに回す。
#[tokio::test]
async fn file_not_found_is_retry_without_resend() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/run"))
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_raw(fixture("file_not_found_http404.json"), "application/json"),
        )
        .mount(&server)
        .await;
    let e = runner(&server, Cancel::default())
        .run(&Request::default())
        .await
        .unwrap_err();
    assert!(
        matches!(e, JudgeError::Retry(ref m) if m.contains("fileId が無い")),
        "{e:?}"
    );
    assert_eq!(run_calls(&server).await, 1);
}

#[tokio::test]
async fn connection_refused_is_retry() {
    let r = Runner::new(Client::new("http://127.0.0.1:9", None), Cancel::default())
        .with_retry_wait(Duration::from_millis(1));
    assert!(matches!(
        r.run(&Request::default()).await,
        Err(JudgeError::Retry(_))
    ));
}

/// 作った fileId を覚えておき、cleanup で消す。delete で消したものは二度消さない。
#[tokio::test]
async fn cleanup_deletes_tracked_files() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/run"))
        .respond_with(json("accepted_collector_cached.json"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/run"))
        .respond_with(json("accepted_copyout_cached.json"))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let r = runner(&server, Cancel::default());
    r.run(&Request::default()).await.unwrap(); // stdout: SQ4XYJMX
    r.run(&Request::default()).await.unwrap(); // hello: L35NRCB3
    assert_eq!(r.tracked(), 2);
    r.delete("SQ4XYJMX").await;
    assert_eq!(r.tracked(), 1);
    r.cleanup().await;
    assert_eq!(r.tracked(), 0);
    let deleted: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|q| q.method.as_str() == "DELETE")
        .map(|q| q.url.path().to_string())
        .collect();
    assert_eq!(deleted, ["/file/SQ4XYJMX", "/file/L35NRCB3"]);
}

#[tokio::test]
async fn cancelled_runner_does_not_call() {
    let server = MockServer::start().await;
    let cancel = Cancel::default();
    let r = runner(&server, cancel.clone());
    cancel.cancel(CancelReason::LostLease);
    cancel.cancel(CancelReason::Shutdown); // 最初の理由のまま
    assert!(matches!(
        r.run(&Request::default()).await,
        Err(JudgeError::LostLease)
    ));
    assert_eq!(run_calls(&server).await, 0);

    let cancel = Cancel::default();
    cancel.cancel(CancelReason::Shutdown);
    assert!(matches!(
        runner(&server, cancel).run(&Request::default()).await,
        Err(JudgeError::Retry(_))
    ));
}
