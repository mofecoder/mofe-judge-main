//! 通知（詳細設計 ②-9、作業計画 S7c）。
//!
//! - 提出が IE になったときと判定待ちの詰まりを、Discord の webhook に送る（[`Notifier`]）。
//! - worker が落ちた・固まったことは、Healthchecks.io への ping が途切れることで検知する
//!   （[`Healthcheck`]）。
//!
//! 送れなくても判定には影響させない（ログだけ）。

pub mod discord;
pub mod healthcheck;
pub mod stall;

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::Instant;

pub use discord::{Discord, Embed, Field, Footer, Message};
pub use healthcheck::Healthcheck;
pub use stall::{QueueSnapshot, StallMonitor};

use crate::config::NotifyConfig;

/// 最初の1件を送った後、この間に来たものは1通にまとめる。
pub const BATCH_WINDOW: Duration = Duration::from_secs(60);
/// 送信を待つ通知の上限（あふれたら捨てて件数だけ数える）。
const QUEUE_CAPACITY: usize = 256;
/// IE の理由（コードブロックに入れる）の上限（文字）。10 件の Embed の合計が 6,000 文字に収まる長さ。
const MAX_REASON_CHARS: usize = 400;

/// Embed の色。
pub const COLOR_IE: u32 = 0xD9_3F_3F;
pub const COLOR_STALLED: u32 = 0xE0_9B_1A;
pub const COLOR_RECOVERED: u32 = 0x2F_9E_5B;

/// IE になったジョブの種類（S10）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    Submission,
    /// コードテスト（画面へのリンクは付けない）
    CodeTest,
}

impl JobKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Submission => "提出",
            Self::CodeTest => "コードテスト",
        }
    }
}

/// 知らせること。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// 提出かコードテストが IE になった。
    InternalError {
        kind: JobKind,
        id: i64,
        problem_id: Option<i64>,
        /// 提出の画面（site_url とコンテストが分かるときだけ）
        link: Option<String>,
        reason: String,
    },
    /// 判定待ちが詰まっている。`repeat` は送り直し。
    QueueStalled {
        waiting: i64,
        oldest_wait_secs: i64,
        repeat: bool,
    },
    /// 詰まりが解消した（`after_secs` は最初に知らせてからの時間）。
    QueueRecovered { after_secs: u64 },
}

impl Event {
    /// 詰まりの通知を IE より先に並べる。
    fn priority(&self) -> u8 {
        match self {
            Self::QueueStalled { .. } | Self::QueueRecovered { .. } => 0,
            Self::InternalError { .. } => 1,
        }
    }

    /// 1件を Embed 1つにする。
    pub fn embed(&self, worker_id: &str) -> Embed {
        let footer = |extra: &str| {
            Some(Footer {
                text: format!("{extra}worker: {worker_id}"),
            })
        };
        match self {
            Self::InternalError {
                kind,
                id,
                problem_id,
                link,
                reason,
            } => Embed {
                title: format!("IE: {} {id}", kind.label()),
                url: link.clone(),
                description: Some(code_block(reason, MAX_REASON_CHARS)),
                color: COLOR_IE,
                fields: problem_id
                    .map(|p| Field {
                        name: "問題 ID".into(),
                        value: p.to_string(),
                        inline: true,
                    })
                    .into_iter()
                    .collect(),
                footer: footer(""),
            },
            Self::QueueStalled {
                waiting,
                oldest_wait_secs,
                repeat,
            } => Embed {
                title: if *repeat {
                    "ジャッジがまだ詰まっています".into()
                } else {
                    "ジャッジが詰まっています".into()
                },
                description: Some(format!(
                    "いちばん古い提出が **{}**待っています",
                    duration_ja(*oldest_wait_secs)
                )),
                color: COLOR_STALLED,
                fields: vec![Field {
                    name: "ジャッジ待ち".into(),
                    value: format!("{waiting} 件"),
                    inline: true,
                }],
                footer: footer(""),
                ..Default::default()
            },
            Self::QueueRecovered { after_secs } => Embed {
                title: "ジャッジの詰まりが解消しました".into(),
                description: Some(format!(
                    "最初の通知から {}",
                    duration_ja(i64::try_from(*after_secs).unwrap_or(i64::MAX))
                )),
                color: COLOR_RECOVERED,
                footer: footer(""),
                ..Default::default()
            },
        }
    }
}

fn duration_ja(secs: i64) -> String {
    if secs < 60 {
        format!("{} 秒", secs.max(0))
    } else {
        format!("{} 分", secs / 60)
    }
}

/// コードブロックにする（`max` 文字で切る）。中の ``` はブロックを閉じないように ''' にする。
fn code_block(s: &str, max: usize) -> String {
    let body = crate::text::ellipsize(s.trim(), max).replace("```", "'''");
    format!("```\n{body}\n```")
}

/// まとめた通知を1通にする。content に要約、通知1件につき Embed 1つ
/// （Discord の上限を超えるぶんは「ほか N 件」）。
pub fn render_batch(events: &[Event], dropped: u64, worker_id: &str) -> Message {
    let mut sorted: Vec<&Event> = events.iter().collect();
    sorted.sort_by_key(|e| e.priority());
    let mut embeds = Vec::new();
    let mut total = 0;
    for e in sorted.iter().take(discord::MAX_EMBEDS) {
        let embed = e.embed(worker_id);
        total += embed.chars();
        if total > discord::MAX_EMBED_TOTAL {
            break;
        }
        embeds.push(embed);
    }

    let mut lines = Vec::new();
    let mut ie = Vec::new();
    for e in &sorted {
        match e {
            Event::QueueStalled { .. } => lines.push("⏳ **ジャッジが詰まっています**".to_string()),
            Event::QueueRecovered { .. } => {
                lines.push("✅ **ジャッジの詰まりが解消しました**".to_string())
            }
            Event::InternalError { kind, id, .. } => ie.push((*kind, *id)),
        }
    }
    match ie.as_slice() {
        [] => {}
        [(kind, id)] => lines.push(format!("🔴 **IE**: {} #{id}", kind.label())),
        ids => lines.push(format!("🔴 **IE**: {} 件", ids.len())),
    }
    if embeds.len() < events.len() {
        lines.push(format!(
            "…ほか {} 件（詳しくは worker のログ）",
            events.len() - embeds.len()
        ));
    }
    if dropped > 0 {
        lines.push(format!("（送りきれずに {dropped} 件を捨てた）"));
    }
    Message {
        content: lines.join("\n"),
        embeds,
    }
}

/// 通知の送り先。ふだんは [`Discord`]。テストでは記録するだけのものを使う。
pub trait Sink: Send + Sync + 'static {
    fn send(&self, message: Message) -> impl Future<Output = ()> + Send;
}

impl Sink for Discord {
    async fn send(&self, message: Message) {
        if let Err(e) = self.post(&message).await {
            tracing::warn!("Discord に通知を送信できません: {e}");
        }
    }
}

enum Msg {
    Event(Event),
    /// まとめている途中のものをすぐ送る（止めるとき）。
    Flush(oneshot::Sender<()>),
}

struct Inner {
    tx: mpsc::Sender<Msg>,
    dropped: Arc<AtomicU64>,
    site_url: String,
}

/// 通知を送る窓口。clone して共有する。webhook が無ければ何もしない。
#[derive(Clone, Default)]
pub struct Notifier {
    inner: Option<Arc<Inner>>,
}

impl Notifier {
    /// 何もしない Notifier。
    pub fn disabled() -> Self {
        Self::default()
    }

    /// `discord_webhook` があれば送信タスクを起こす（tokio のランタイムの中で呼ぶ）。
    pub fn from_config(config: &NotifyConfig, worker_id: &str) -> Self {
        if config.discord_webhook.is_empty() {
            return Self::disabled();
        }
        let (n, _task) = Self::spawn(
            Discord::new(config.discord_webhook.clone()),
            worker_id,
            &config.site_url,
            BATCH_WINDOW,
        );
        n
    }

    /// `sink` に送る送信タスクを起こす。
    pub fn spawn<S: Sink>(
        sink: S,
        worker_id: &str,
        site_url: &str,
        window: Duration,
    ) -> (Self, JoinHandle<()>) {
        let (tx, rx) = mpsc::channel(QUEUE_CAPACITY);
        let dropped = Arc::new(AtomicU64::new(0));
        let task = tokio::spawn(send_loop(
            rx,
            sink,
            worker_id.to_string(),
            dropped.clone(),
            window,
        ));
        let inner = Inner {
            tx,
            dropped,
            site_url: site_url.trim_end_matches('/').to_string(),
        };
        (
            Self {
                inner: Some(Arc::new(inner)),
            },
            task,
        )
    }

    pub fn is_enabled(&self) -> bool {
        self.inner.is_some()
    }

    /// 送信を待つ列に入れる（待たない）。あふれたら捨てて件数を数える。
    pub fn send(&self, event: Event) {
        let Some(inner) = &self.inner else { return };
        if inner.tx.try_send(Msg::Event(event)).is_err() {
            inner.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// 提出が IE になった。`contest_slug` があれば提出の画面へのリンクを付ける。
    pub fn internal_error(
        &self,
        submission_id: i64,
        problem_id: Option<i64>,
        contest_slug: Option<&str>,
        reason: &str,
    ) {
        let Some(inner) = &self.inner else { return };
        let link = match contest_slug {
            Some(slug) if !inner.site_url.is_empty() => Some(format!(
                "{}/contests/{slug}/submissions/{submission_id}",
                inner.site_url
            )),
            _ => None,
        };
        self.send(Event::InternalError {
            kind: JobKind::Submission,
            id: submission_id,
            problem_id,
            link,
            reason: reason.to_string(),
        });
    }

    /// コードテストが IE になった（S10。問題もリンクも無い）。
    pub fn code_test_internal_error(&self, code_test_id: i64, reason: &str) {
        self.send(Event::InternalError {
            kind: JobKind::CodeTest,
            id: code_test_id,
            problem_id: None,
            link: None,
            reason: reason.to_string(),
        });
    }

    /// まとめている途中の通知をすぐ送り、送り終わるか `timeout` まで待つ（止めるとき）。
    pub async fn flush(&self, timeout: Duration) {
        let Some(inner) = &self.inner else { return };
        let (tx, rx) = oneshot::channel();
        if inner.tx.send(Msg::Flush(tx)).await.is_ok()
            && tokio::time::timeout(timeout, rx).await.is_err()
        {
            tracing::warn!("通知を送りきれないまま止める");
        }
    }
}

/// 最初の1件はすぐ送り、その後 `window` のあいだに来たものを1通にまとめる。
/// まとめたものが無ければ、次の1件はまたすぐ送る。
async fn send_loop<S: Sink>(
    mut rx: mpsc::Receiver<Msg>,
    sink: S,
    worker_id: String,
    dropped: Arc<AtomicU64>,
    window: Duration,
) {
    let take_dropped = || dropped.swap(0, Ordering::Relaxed);
    while let Some(msg) = rx.recv().await {
        let first = match msg {
            Msg::Event(e) => e,
            Msg::Flush(done) => {
                let d = take_dropped();
                if d > 0 {
                    sink.send(render_batch(&[], d, &worker_id)).await;
                }
                let _ = done.send(());
                continue;
            }
        };
        sink.send(render_batch(&[first], take_dropped(), &worker_id))
            .await;
        // まとめる。
        loop {
            let deadline = Instant::now() + window;
            let mut batch = Vec::new();
            let mut flushed = None;
            let mut closed = false;
            loop {
                match tokio::time::timeout_at(deadline, rx.recv()).await {
                    Ok(Some(Msg::Event(e))) => batch.push(e),
                    Ok(Some(Msg::Flush(done))) => {
                        flushed = Some(done);
                        break;
                    }
                    Ok(None) => {
                        closed = true;
                        break;
                    }
                    Err(_) => break,
                }
            }
            let d = take_dropped();
            let empty = batch.is_empty() && d == 0;
            if !empty {
                sink.send(render_batch(&batch, d, &worker_id)).await;
            }
            if let Some(done) = flushed {
                let _ = done.send(());
            }
            if closed {
                return;
            }
            if empty {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ie(id: i64) -> Event {
        Event::InternalError {
            kind: JobKind::Submission,
            id,
            problem_id: Some(7),
            link: Some(format!("https://mofe.example/contests/c/submissions/{id}")),
            reason: "checker のコンパイルに失敗した".into(),
        }
    }

    #[test]
    fn render_single_ie() {
        let m = render_batch(&[ie(12)], 0, "judge-1");
        assert_eq!(m.content, "🔴 **IE**: 提出 #12");
        assert_eq!(
            m.embeds,
            vec![Embed {
                title: "IE: 提出 12".into(),
                url: Some("https://mofe.example/contests/c/submissions/12".into()),
                description: Some("```\nchecker のコンパイルに失敗した\n```".into()),
                color: COLOR_IE,
                fields: vec![Field {
                    name: "問題 ID".into(),
                    value: "7".into(),
                    inline: true
                }],
                footer: Some(Footer {
                    text: "worker: judge-1".into()
                }),
            }]
        );
    }

    #[test]
    fn render_single_code_test_ie() {
        let e = Event::InternalError {
            kind: JobKind::CodeTest,
            id: 34,
            problem_id: None,
            link: None,
            reason: "言語 `x` が無いか、使えない".into(),
        };
        let m = render_batch(&[e], 0, "judge-1");
        assert_eq!(m.content, "🔴 **IE**: コードテスト #34");
        assert_eq!(m.embeds[0].title, "IE: コードテスト 34");
        assert_eq!(m.embeds[0].url, None);
        assert!(m.embeds[0].fields.is_empty());
    }

    #[test]
    fn reason_keeps_lines_and_cannot_close_code_block() {
        let e = Event::InternalError {
            kind: JobKind::Submission,
            id: 1,
            problem_id: None,
            link: None,
            reason: "checker.cpp:6: error\n```\n  6 | x;\n".into(),
        };
        let embed = e.embed("w");
        assert_eq!(
            embed.description.as_deref(),
            Some("```\nchecker.cpp:6: error\n'''\n  6 | x;\n```")
        );
        assert!(embed.fields.is_empty());
        assert_eq!(embed.url, None);
    }

    #[test]
    fn long_reason_is_cut() {
        let e = Event::InternalError {
            kind: JobKind::Submission,
            id: 1,
            problem_id: None,
            link: None,
            reason: "x".repeat(5000),
        };
        let d = e.embed("w").description.unwrap();
        assert!(d.contains(&format!("{}…", "x".repeat(MAX_REASON_CHARS - 1))));
        assert_eq!(d.chars().count(), MAX_REASON_CHARS + 8);
    }

    #[test]
    fn batch_has_ten_embeds_and_counts_rest() {
        let events: Vec<_> = (1..=25)
            .map(|i| Event::InternalError {
                kind: JobKind::Submission,
                id: i,
                problem_id: Some(1),
                link: Some(format!("https://example.com/{}", "a".repeat(300))),
                reason: "r".repeat(1000),
            })
            .collect();
        let m = render_batch(&events, 3, "w");
        assert_eq!(m.embeds.len(), 10);
        assert!(m.embeds.iter().map(Embed::chars).sum::<usize>() <= discord::MAX_EMBED_TOTAL);
        assert_eq!(m.embeds[0].title, "IE: 提出 1");
        assert_eq!(m.embeds[9].title, "IE: 提出 10");
        assert_eq!(
            m.content,
            "🔴 **IE**: 25 件\n…ほか 15 件（詳しくは worker のログ）\n（送りきれずに 3 件を捨てた）"
        );
        assert_eq!(m.clamped(), m, "そのまま Discord の上限に収まっている");
    }

    #[test]
    fn stall_comes_first() {
        let events = vec![
            ie(1),
            Event::QueueStalled {
                waiting: 12,
                oldest_wait_secs: 400,
                repeat: false,
            },
        ];
        let m = render_batch(&events, 0, "w");
        assert_eq!(
            m.content,
            "⏳ **ジャッジが詰まっています**\n🔴 **IE**: 提出 #1"
        );
        let e = &m.embeds[0];
        assert_eq!(e.title, "ジャッジが詰まっています");
        assert_eq!(
            e.description.as_deref(),
            Some("いちばん古い提出が **6 分**待っています")
        );
        assert_eq!(e.fields[0].value, "12 件");
        assert_eq!(e.color, COLOR_STALLED);
        assert_eq!(e.footer.as_ref().unwrap().text, "worker: w");
        assert_eq!(m.embeds[1].title, "IE: 提出 1");

        let r = render_batch(&[Event::QueueRecovered { after_secs: 45 }], 0, "w");
        assert_eq!(r.content, "✅ **ジャッジの詰まりが解消しました**");
        assert_eq!(
            r.embeds[0].description.as_deref(),
            Some("最初の通知から 45 秒")
        );
        assert_eq!(r.embeds[0].color, COLOR_RECOVERED);
    }

    #[test]
    fn dropped_only() {
        let m = render_batch(&[], 4, "w");
        assert_eq!(m.content, "（送りきれずに 4 件を捨てた）");
        assert!(m.embeds.is_empty());
    }
}
