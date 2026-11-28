//! go-judge クライアントの HTTP の扱い（wiremock）。

use mofe_judge_worker::gojudge::{Client, Error, Request, Status};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/gojudge/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[tokio::test]
async fn run_200_with_bearer() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/run"))
        .and(header("authorization", "Bearer tok"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(fixture("accepted.json"), "application/json"),
        )
        .expect(1)
        .mount(&server)
        .await;
    let c = Client::new(format!("{}/", server.uri()), Some("tok".into()));
    let r = c.run(&Request::default()).await.unwrap();
    assert_eq!(r[0].status, Status::Accepted);
}

#[tokio::test]
async fn no_token_no_header() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/version"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(fixture("version.json"), "application/json"),
        )
        .mount(&server)
        .await;
    let c = Client::new(server.uri(), None);
    assert_eq!(c.version().await.unwrap().build_version, "v1.14.2");
    let reqs = server.received_requests().await.unwrap();
    assert!(reqs[0].headers.get("authorization").is_none());
}

#[tokio::test]
async fn run_404_is_file_not_found() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/run"))
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_raw(fixture("file_not_found_http404.json"), "application/json"),
        )
        .mount(&server)
        .await;
    let c = Client::new(server.uri(), None);
    match c.run(&Request::default()).await {
        Err(Error::FileNotFound(m)) => assert!(m.contains("SQ4XYJMX")),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn non_json_404_is_http() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404).set_body_string("404 page not found"))
        .mount(&server)
        .await;
    let c = Client::new(server.uri(), None);
    match c.get_file("X").await {
        Err(Error::Http { status, body }) => {
            assert_eq!(status.as_u16(), 404);
            assert_eq!(body, "404 page not found");
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn run_500_is_http() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500).set_body_string("boom"))
        .mount(&server)
        .await;
    let c = Client::new(server.uri(), None);
    match c.run(&Request::default()).await {
        Err(Error::Http { status, body }) => {
            assert_eq!(status.as_u16(), 500);
            assert_eq!(body, "boom");
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn bad_json_is_decode() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string("{"))
        .mount(&server)
        .await;
    let c = Client::new(server.uri(), None);
    assert!(matches!(
        c.run(&Request::default()).await,
        Err(Error::Decode(_))
    ));
}

#[tokio::test]
async fn get_and_delete_file() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/file/ABC"))
        .and(header("authorization", "Bearer t"))
        .respond_with(ResponseTemplate::new(200).set_body_string("data"))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/file/ABC"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let c = Client::new(server.uri(), Some("t".into()));
    assert_eq!(c.get_file("ABC").await.unwrap(), b"data");
    c.delete_file("ABC").await.unwrap();
}

#[tokio::test]
async fn connection_refused_is_transport() {
    let c = Client::new("http://127.0.0.1:1", None);
    assert!(matches!(c.version().await, Err(Error::Transport(_))));
}

/// デバッグ提出（S7b）: 先頭だけ読み、Content-Length を元の大きさにする。
#[tokio::test]
async fn get_file_head_truncates() {
    let server = MockServer::start().await;
    let body = vec![b'x'; 100_000];
    Mock::given(method("GET"))
        .and(path("/file/BIG"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/file/SMALL"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"c\xffd".to_vec()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/file/GONE"))
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_raw(fixture("file_not_found_http404.json"), "application/json"),
        )
        .mount(&server)
        .await;
    let c = Client::new(server.uri(), None);

    let h = c.get_file_head("BIG", 1000).await.unwrap();
    assert_eq!(h.data.len(), 1000);
    assert_eq!(h.size, Some(100_000));
    assert!(h.truncated);

    // UTF-8 でないバイトもそのまま。
    let h = c.get_file_head("SMALL", 1000).await.unwrap();
    assert_eq!(&h.data[..], b"c\xffd");
    assert_eq!(h.size, Some(3));
    assert!(!h.truncated);

    // ちょうど上限の大きさは途中までではない。
    let h = c.get_file_head("SMALL", 3).await.unwrap();
    assert_eq!(&h.data[..], b"c\xffd");
    assert!(!h.truncated);

    assert!(matches!(
        c.get_file_head("GONE", 10).await,
        Err(Error::FileNotFound(_))
    ));
}

#[tokio::test]
async fn list_files_reads_map_and_empty() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/file"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"432KWJJN":"stdout","MDM2YO4C":"out"}"#,
            "application/json",
        ))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/file"))
        .respond_with(ResponseTemplate::new(200).set_body_raw("{}", "application/json"))
        .mount(&server)
        .await;
    let c = Client::new(server.uri(), None);
    let files = c.list_files().await.unwrap();
    assert_eq!(
        files.into_iter().collect::<Vec<_>>(),
        vec![
            ("432KWJJN".to_string(), "stdout".to_string()),
            ("MDM2YO4C".to_string(), "out".to_string())
        ]
    );
    assert!(c.list_files().await.unwrap().is_empty());
}
