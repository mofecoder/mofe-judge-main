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

pub use discord::Discord;
pub use healthcheck::Healthcheck;
pub use stall::{QueueSnapshot, StallMonitor};

use crate::config::NotifyConfig;

/// 最初の1件を送った後、この間に来たものは1通にまとめる。
pub const BATCH_WINDOW: Duration = Duration::from_secs(60);
/// 送信を待つ通知の上限（あふれたら捨てて件数だけ数える）。
const QUEUE_CAPACITY: usize = 256;
/// 1通に詳しく書く通知の数（残りは「ほか N 件」）。
const MAX_LISTED: usize = 10;
/// 理由の文の上限（文字）。
const MAX_REASON_CHARS: usize = 300;

/// 知らせること。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// 提出が IE になった。
    InternalError {
        submission_id: i64,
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

    fn render(&self) -> String {
        match self {
            Self::InternalError {
                submission_id,
                problem_id,
                link,
                reason,
            } => {
                let problem = problem_id.map_or(String::new(), |p| format!("（問題 {p}）"));
                let mut s = format!(
                    "🔴 **IE** 提出 {submission_id}{problem}: {}",
                    one_line(reason, MAX_REASON_CHARS)
                );
                if let Some(link) = link {
                    // <> で囲むと Discord が埋め込みを作らない。
                    s.push_str(&format!("\n<{link}>"));
                }
                s
            }
            Self::QueueStalled {
                waiting,
                oldest_wait_secs,
                repeat,
            } => {
                let head = if *repeat {
                    "⏳ **判定待ちが詰まったまま**"
                } else {
                    "⏳ **判定待ちが詰まっている**"
                };
                format!(
                    "{head}: いちばん古い提出が {}待っている（判定待ち {waiting} 件。リジャッジは数えない）",
                    minutes(*oldest_wait_secs)
                )
            }
            Self::QueueRecovered { after_secs } => format!(
                "✅ **判定待ちの詰まりが解消した**（知らせてから {}）",
                minutes(i64::try_from(*after_secs).unwrap_or(i64::MAX))
            ),
        }
    }
}

fn minutes(secs: i64) -> String {
    if secs < 60 {
        format!("{} 秒", secs.max(0))
    } else {
        format!("{} 分", secs / 60)
    }
}

/// 1行にし（改行は ` / `）、`max` 文字で切る。バッククォートは `'` にする（書式を崩さないため）。
fn one_line(s: &str, max: usize) -> String {
    let s = s
        .trim()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" / ")
        .replace('`', "'");
    discord::truncate(&s, max)
}

/// まとめた通知を1通の文にする（[`discord::MAX_CHARS`] 文字に収める）。
pub fn render_batch(events: &[Event], dropped: u64, worker_id: &str) -> String {
    let mut sorted: Vec<&Event> = events.iter().collect();
    sorted.sort_by_key(|e| e.priority());
    let footer = format!("worker: `{}`", one_line(worker_id, 80));
    // 「ほか N 件」と捨てた件数と footer のぶんを空けておく。
    let budget = discord::MAX_CHARS - footer.chars().count() - 80;
    let mut out = String::new();
    let mut shown = 0;
    for e in sorted.iter().take(MAX_LISTED) {
        let block = e.render();
        if out.chars().count() + block.chars().count() + 1 > budget {
            break;
        }
        out.push_str(&block);
        out.push('\n');
        shown += 1;
    }
    if shown < events.len() {
        out.push_str(&format!("…ほか {} 件\n", events.len() - shown));
    }
    if dropped > 0 {
        out.push_str(&format!("（送りきれずに {dropped} 件を捨てた）\n"));
    }
    out.push_str(&footer);
    out
}

/// 通知の送り先。ふだんは [`Discord`]。テストでは記録するだけのものを使う。
pub trait Sink: Send + Sync + 'static {
    fn send(&self, content: String) -> impl Future<Output = ()> + Send;
}

impl Sink for Discord {
    async fn send(&self, content: String) {
        if let Err(e) = self.post(&content).await {
            tracing::warn!("Discord に通知を送れない: {e}");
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
            submission_id,
            problem_id,
            link,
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
            submission_id: id,
            problem_id: Some(7),
            link: Some(format!("https://mofe.example/contests/c/submissions/{id}")),
            reason: "checker のコンパイルに失敗した".into(),
        }
    }

    #[test]
    fn render_single_ie() {
        let s = render_batch(&[ie(12)], 0, "judge-1");
        assert_eq!(
            s,
            "🔴 **IE** 提出 12（問題 7）: checker のコンパイルに失敗した\n\
             <https://mofe.example/contests/c/submissions/12>\n\
             worker: `judge-1`"
        );
    }

    #[test]
    fn render_reason_is_one_line_without_backticks() {
        let e = Event::InternalError {
            submission_id: 1,
            problem_id: None,
            link: None,
            reason: "言語 `x` が無い\n\n  2行目  \n".into(),
        };
        assert_eq!(
            render_batch(&[e], 0, "w"),
            "🔴 **IE** 提出 1: 言語 'x' が無い / 2行目\nworker: `w`"
        );
    }

    #[test]
    fn render_long_reason_is_cut() {
        let e = Event::InternalError {
            submission_id: 1,
            problem_id: None,
            link: None,
            reason: "x".repeat(5000),
        };
        let s = render_batch(&[e], 0, "w");
        assert!(s.contains(&format!("{}…", "x".repeat(MAX_REASON_CHARS - 1))));
        assert!(s.chars().count() < 400);
    }

    #[test]
    fn render_batch_lists_ten_and_counts_rest() {
        let events: Vec<_> = (1..=25).map(ie).collect();
        let s = render_batch(&events, 3, "w");
        assert!(s.chars().count() <= discord::MAX_CHARS, "{}", s.len());
        assert!(s.contains("提出 1（"));
        assert!(s.contains("提出 10（"));
        assert!(!s.contains("提出 11（"));
        assert!(s.contains("…ほか 15 件"), "{s}");
        assert!(s.contains("（送りきれずに 3 件を捨てた）"));
        assert!(s.ends_with("worker: `w`"));
    }

    #[test]
    fn render_batch_fits_with_long_lines() {
        let events: Vec<_> = (1..=10)
            .map(|i| Event::InternalError {
                submission_id: i,
                problem_id: Some(1),
                link: Some(format!("https://example.com/{}", "a".repeat(300))),
                reason: "r".repeat(1000),
            })
            .collect();
        let s = render_batch(&events, 0, "w");
        assert!(s.chars().count() <= discord::MAX_CHARS);
        assert!(s.contains("…ほか"), "{s}");
    }

    #[test]
    fn render_stall_first() {
        let events = vec![
            ie(1),
            Event::QueueStalled {
                waiting: 12,
                oldest_wait_secs: 400,
                repeat: false,
            },
        ];
        let s = render_batch(&events, 0, "w");
        assert!(
            s.starts_with(
                "⏳ **判定待ちが詰まっている**: いちばん古い提出が 6 分待っている（判定待ち 12 件。"
            ),
            "{s}"
        );
        let r = render_batch(&[Event::QueueRecovered { after_secs: 45 }], 0, "w");
        assert!(r.starts_with("✅ **判定待ちの詰まりが解消した**（知らせてから 45 秒）"));
    }
}
