//! GCS クライアントの再試行（wiremock）。

use mofe_judge_worker::config::GcsConfig;
use mofe_judge_worker::storage::{Gcs, GcsError};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn gcs(server: &MockServer) -> Gcs {
    Gcs::new(&GcsConfig {
        endpoint: server.uri(),
        ..Default::default()
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn retries_server_errors() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/storage/v1/b/b/o/a%2Fb.txt"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/storage/v1/b/b/o/a%2Fb.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes("ok"))
        .expect(1)
        .mount(&server)
        .await;
    let body = gcs(&server)
        .await
        .get("b", "a/b.txt", Some(3))
        .await
        .unwrap();
    assert_eq!(&body[..], b"ok");
}

#[tokio::test]
async fn gives_up_after_three_retries() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .expect(4)
        .mount(&server)
        .await;
    let r = gcs(&server).await.get("b", "x", None).await;
    assert!(matches!(r, Err(GcsError::Http { .. })), "{r:?}");
}

#[tokio::test]
async fn does_not_retry_404() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .expect(1)
        .mount(&server)
        .await;
    let r = gcs(&server).await.list("b", "p/").await;
    assert!(matches!(r, Err(GcsError::NotFound(_))), "{r:?}");
}

#[tokio::test]
async fn follows_pages() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(wiremock::matchers::query_param("pageToken", "t2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "items": [{"name": "p/b", "generation": "2", "size": "20"}]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "items": [{"name": "p/a", "generation": "1", "size": "10"}],
            "nextPageToken": "t2"
        })))
        .mount(&server)
        .await;
    let objs = gcs(&server).await.list("b", "p/").await.unwrap();
    let names: Vec<_> = objs
        .iter()
        .map(|o| (o.name.as_str(), o.generation, o.size))
        .collect();
    assert_eq!(names, [("p/a", 1, 10), ("p/b", 2, 20)]);
}
