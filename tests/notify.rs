//! 通知（S7c）: Discord の webhook と Healthchecks.io（wiremock）、集約（時計を止めて）。

use std::sync::{Arc, Mutex};
use std::time::Duration;

use mofe_judge_worker::gojudge::Client;
use mofe_judge_worker::notify::{
    BATCH_WINDOW, Discord, Embed, Healthcheck, Message, Notifier, Sink,
};
use serde_json::{Value, json};
use tokio::time::Instant;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

// ---- Discord ----

fn msg(content: &str) -> Message {
    Message {
        content: content.into(),
        embeds: vec![],
    }
}

fn body_of(req: &wiremock::Request) -> Value {
    serde_json::from_slice(&req.body).unwrap()
}

#[tokio::test]
async fn discord_posts_content_without_mentions() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/hook"))
        .respond_with(ResponseTemplate::new(204))
        .expect(2)
        .mount(&server)
        .await;
    let d = Discord::new(format!("{}/hook", server.uri()));
    d.post(&msg("@everyone IE")).await.unwrap();
    d.post(&Message {
        content: "あ".repeat(2500),
        embeds: vec![Embed {
            title: "t".into(),
            description: Some("d".repeat(5000)),
            ..Default::default()
        }],
    })
    .await
    .unwrap();

    let reqs = server.received_requests().await.unwrap();
    let first = body_of(&reqs[0]);
    assert_eq!(first["content"], "@everyone IE");
    // メンションは無効にする（理由の文にユーザーが決められる文字列が入りうる）。
    assert_eq!(first["allowed_mentions"], json!({ "parse": [] }));
    let long = body_of(&reqs[1])["content"].as_str().unwrap().to_string();
    assert_eq!(long.chars().count(), 2000);
    assert!(long.ends_with("あ…"));
    // Embed も Discord の上限（description は 4,096 文字）で切る。
    let desc = body_of(&reqs[1])["embeds"][0]["description"]
        .as_str()
        .unwrap()
        .chars()
        .count();
    assert_eq!(desc, 4096);
}

#[tokio::test]
async fn discord_waits_retry_after_on_429() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(429).set_body_json(
            json!({"message": "You are being rate limited.", "retry_after": 0.3, "global": false}),
        ))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let d = Discord::new(server.uri());
    let started = std::time::Instant::now();
    d.post(&msg("x")).await.unwrap();
    assert!(
        started.elapsed() >= Duration::from_millis(300),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn discord_retry_after_header_when_no_body() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0.2"))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let started = std::time::Instant::now();
    Discord::new(server.uri()).post(&msg("x")).await.unwrap();
    assert!(started.elapsed() >= Duration::from_millis(200));
}

#[tokio::test]
async fn discord_retries_5xx_twice_then_gives_up() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(502).set_body_string("bad gateway"))
        .expect(3)
        .mount(&server)
        .await;
    let e = Discord::new(server.uri())
        .post(&msg("x"))
        .await
        .unwrap_err();
    assert!(e.to_string().contains("502"), "{e}");
}

#[tokio::test]
async fn discord_5xx_then_ok() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    Discord::new(server.uri()).post(&msg("x")).await.unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn discord_4xx_is_not_retried() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(404).set_body_string("Unknown Webhook"))
        .expect(1)
        .mount(&server)
        .await;
    let e = Discord::new(server.uri())
        .post(&msg("x"))
        .await
        .unwrap_err();
    assert!(e.to_string().contains("Unknown Webhook"), "{e}");
}

// ---- Healthchecks.io ----

async fn gojudge(status: u16) -> MockServer {
    let server = MockServer::start().await;
    let version = std::fs::read_to_string(format!(
        "{}/tests/fixtures/gojudge/version.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    Mock::given(method("GET"))
        .and(path("/version"))
        .respond_with(ResponseTemplate::new(status).set_body_raw(version, "application/json"))
        .mount(&server)
        .await;
    server
}

async fn healthchecks(expect: u64) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/ping/abc"))
        .respond_with(ResponseTemplate::new(200).set_body_string("OK"))
        .expect(expect)
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn healthcheck_pings_when_db_and_gojudge_are_ok() {
    let gj = gojudge(200).await;
    let hc_server = healthchecks(1).await;
    let hc = Healthcheck::new(&format!("{}/ping/abc", hc_server.uri())).unwrap();
    assert!(hc.report(true, &Client::new(gj.uri(), None)).await);
}

#[tokio::test]
async fn healthcheck_does_not_ping_when_db_failed() {
    let gj = gojudge(200).await;
    let hc_server = healthchecks(0).await;
    let hc = Healthcheck::new(&format!("{}/ping/abc", hc_server.uri())).unwrap();
    assert!(!hc.report(false, &Client::new(gj.uri(), None)).await);
}

#[tokio::test]
async fn healthcheck_does_not_ping_when_gojudge_failed() {
    let gj = gojudge(500).await;
    let hc_server = healthchecks(0).await;
    let hc = Healthcheck::new(&format!("{}/ping/abc", hc_server.uri())).unwrap();
    assert!(!hc.report(true, &Client::new(gj.uri(), None)).await);
    // go-judge に繋がらない（ポートが閉じている）ときも送らない。
    let closed = Client::new("http://127.0.0.1:1", None);
    assert!(!hc.report(true, &closed).await);
}

#[test]
fn healthcheck_empty_url_is_disabled() {
    assert!(Healthcheck::new("").is_none());
}

// ---- 集約（時計を止めて確かめる） ----

/// 送った時刻（開始からの経過）と1通を記録する。
#[derive(Clone)]
struct Recorder {
    start: Instant,
    sent: Arc<Mutex<Vec<(Duration, Message)>>>,
}

impl Recorder {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            sent: Arc::default(),
        }
    }
    fn sent(&self) -> Vec<(Duration, Message)> {
        self.sent.lock().unwrap().clone()
    }
}

impl Sink for Recorder {
    async fn send(&self, message: Message) {
        let at = self.start.elapsed();
        self.sent.lock().unwrap().push((at, message));
    }
}

fn titles(m: &Message) -> Vec<&str> {
    m.embeds.iter().map(|e| e.title.as_str()).collect()
}

async fn advance(secs: u64) {
    tokio::time::sleep(Duration::from_secs(secs)).await;
}

#[tokio::test(start_paused = true)]
async fn first_is_sent_now_then_batched_for_60_seconds() {
    let rec = Recorder::new();
    let (n, _task) = Notifier::spawn(
        rec.clone(),
        "judge-1",
        "https://mofe.example/",
        BATCH_WINDOW,
    );
    n.internal_error(1, Some(10), Some("con"), "言語 `x` が無いか、使えない");
    advance(1).await;
    let sent = rec.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, Duration::ZERO, "最初の1件はすぐ送る");
    let m = &sent[0].1;
    assert_eq!(m.content, "🔴 **IE**: 提出 #1");
    assert_eq!(titles(m), ["IE: 提出 1"]);
    assert_eq!(
        m.embeds[0].url.as_deref(),
        Some("https://mofe.example/contests/con/submissions/1"),
        "site_url の末尾の / は付けない"
    );
    assert_eq!(
        m.embeds[0].description.as_deref(),
        Some("```\n言語 `x` が無いか、使えない\n```")
    );
    assert_eq!(m.embeds[0].footer.as_ref().unwrap().text, "worker: judge-1");

    // 60 秒のあいだに来たものは、60 秒たってから1通にまとめる。
    n.internal_error(2, Some(10), None, "a");
    advance(20).await;
    n.internal_error(3, Some(11), Some("con"), "b");
    advance(30).await;
    assert_eq!(rec.sent().len(), 1);
    advance(10).await;
    let sent = rec.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].0, BATCH_WINDOW);
    let m = &sent[1].1;
    assert_eq!(m.content, "🔴 **IE**: 2 件");
    assert_eq!(titles(m), ["IE: 提出 2", "IE: 提出 3"]);
    assert_eq!(m.embeds[0].url, None, "コンテストが無ければリンクは無い");
    assert_eq!(
        m.embeds[1].url.as_deref(),
        Some("https://mofe.example/contests/con/submissions/3")
    );

    // 次の 60 秒に何も来なければ、その次の1件はまたすぐ送る。
    advance(200).await;
    assert_eq!(rec.sent().len(), 2);
    let at = rec.start.elapsed();
    n.internal_error(4, None, None, "c");
    advance(1).await;
    let sent = rec.sent();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[2].0, at);
}

#[tokio::test(start_paused = true)]
async fn overflow_is_dropped_and_counted() {
    let rec = Recorder::new();
    let (n, _task) = Notifier::spawn(rec.clone(), "w", "", BATCH_WINDOW);
    // 送信タスクが動く前に 300 件。列（256 件）からあふれた 44 件は捨てる。
    for i in 1..=300 {
        n.internal_error(i, None, None, "x");
    }
    advance(61).await;
    let sent = rec.sent();
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(
        sent[0].1.content,
        "🔴 **IE**: 提出 #1\n（送りきれずに 44 件を捨てた）"
    );
    // 2通目は残りの 255 件。Embed は 10 件だけで、ほかは件数。
    let m = &sent[1].1;
    assert_eq!(m.embeds.len(), 10);
    assert_eq!(m.embeds[0].title, "IE: 提出 2");
    assert_eq!(m.embeds[9].title, "IE: 提出 11");
    assert_eq!(
        m.content,
        "🔴 **IE**: 255 件\n…ほか 245 件（詳しくは worker のログ）"
    );
    for (_, m) in &sent {
        assert_eq!(&m.clamped(), m, "Discord の上限に収まっている");
    }
}

#[tokio::test(start_paused = true)]
async fn flush_sends_pending_now() {
    let rec = Recorder::new();
    let (n, _task) = Notifier::spawn(rec.clone(), "w", "", BATCH_WINDOW);
    n.internal_error(1, None, None, "x");
    advance(1).await;
    n.internal_error(2, None, None, "y");
    advance(5).await;
    assert_eq!(rec.sent().len(), 1);
    n.flush(Duration::from_secs(10)).await;
    let sent = rec.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].0, Duration::from_secs(6), "60 秒を待たない");
    assert_eq!(titles(&sent[1].1), ["IE: 提出 2"]);
    // 何も無ければ flush しても送らない。
    n.flush(Duration::from_secs(10)).await;
    assert_eq!(rec.sent().len(), 2);
}

/// コードテスト（S10）の IE は、サイトの URL があってもリンクと問題 ID を付けない。提出と同じ通知にまとめる。
#[tokio::test(start_paused = true)]
async fn code_test_ie_has_no_link() {
    let rec = Recorder::new();
    let (n, _task) = Notifier::spawn(rec.clone(), "judge-1", "https://mofe.example", BATCH_WINDOW);
    n.code_test_internal_error(7, "言語 `x` が無いか、使えない");
    advance(1).await;
    n.internal_error(8, Some(10), Some("con"), "a");
    n.code_test_internal_error(9, "b");
    advance(61).await;
    let sent = rec.sent();
    assert_eq!(sent.len(), 2);
    let m = &sent[0].1;
    assert_eq!(m.content, "🔴 **IE**: コードテスト #7");
    assert_eq!(titles(m), ["IE: コードテスト 7"]);
    assert_eq!(m.embeds[0].url, None);
    assert!(m.embeds[0].fields.is_empty());
    let m = &sent[1].1;
    assert_eq!(m.content, "🔴 **IE**: 2 件");
    assert_eq!(titles(m), ["IE: 提出 8", "IE: コードテスト 9"]);
}

#[tokio::test]
async fn disabled_notifier_does_nothing() {
    let n = Notifier::disabled();
    assert!(!n.is_enabled());
    n.internal_error(1, None, None, "x");
    n.flush(Duration::from_secs(1)).await;
}

/// 本物の Discord と同じ形の webhook（wiremock）に、Notifier から Embed 付きで届くこと。
#[tokio::test]
async fn notifier_posts_to_discord() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/webhooks/1/t"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let (n, _task) = Notifier::spawn(
        Discord::new(format!("{}/api/webhooks/1/t", server.uri())),
        "w",
        "",
        BATCH_WINDOW,
    );
    n.internal_error(42, Some(1), None, "checker のコンパイルに失敗した");
    n.flush(Duration::from_secs(5)).await;
    for _ in 0..50 {
        if !server.received_requests().await.unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let reqs = server.received_requests().await.unwrap();
    let body = body_of(&reqs[0]);
    assert_eq!(body["content"], "🔴 **IE**: 提出 #42");
    assert_eq!(body["embeds"][0]["title"], "IE: 提出 42");
    assert_eq!(body["embeds"][0]["color"], 0xD93F3F);
    assert_eq!(
        body["embeds"][0]["fields"][0],
        json!({"name": "問題 ID", "value": "1", "inline": true})
    );
    assert_eq!(body["allowed_mentions"], json!({ "parse": [] }));
}
