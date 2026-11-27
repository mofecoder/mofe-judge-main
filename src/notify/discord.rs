//! Discord の webhook に `content` を POST する（詳細設計 ②-9）。
//!
//! 2,000 文字で切る。HTTP 429 なら `retry_after` だけ待ってやり直し、5xx と接続の失敗は
//! 2回までやり直す。メンション（@everyone など）は無効にする（理由の文に提出の言語名など、
//! ユーザーが決められる文字列が入りうるため）。

use std::time::Duration;

use serde_json::json;

/// Discord の content の上限（文字）。
pub const MAX_CHARS: usize = 2000;
/// 5xx と接続の失敗をやり直す回数。
const SERVER_RETRIES: u32 = 2;
/// 429 で待つ回数の上限（待ち続けて送信タスクが止まらないように）。
const RATE_LIMIT_RETRIES: u32 = 5;
/// 429 で待つ時間の上限。
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);
const SERVER_RETRY_WAIT: Duration = Duration::from_secs(1);
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, thiserror::Error)]
pub enum DiscordError {
    #[error("Discord が HTTP {status} を返した: {body}")]
    Status { status: u16, body: String },
    #[error("Discord に送れない: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Discord の送信回数の制限が続いた")]
    RateLimited,
}

#[derive(Clone)]
pub struct Discord {
    http: reqwest::Client,
    url: String,
}

/// URL は秘密情報なので出さない。
impl std::fmt::Debug for Discord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Discord { url: *** }")
    }
}

impl Discord {
    pub fn new(url: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .build()
            .expect("reqwest の Client");
        Self {
            http,
            url: url.into(),
        }
    }

    /// `content` を送る（[`MAX_CHARS`] 文字で切る）。
    pub async fn post(&self, content: &str) -> Result<(), DiscordError> {
        let body = json!({
            "content": truncate(content, MAX_CHARS),
            "allowed_mentions": { "parse": [] },
        });
        let mut server_errors = 0;
        let mut rate_limited = 0;
        loop {
            let err = match self.http.post(&self.url).json(&body).send().await {
                Ok(r) if r.status().is_success() => return Ok(()),
                Ok(r) if r.status() == reqwest::StatusCode::TOO_MANY_REQUESTS => {
                    rate_limited += 1;
                    if rate_limited > RATE_LIMIT_RETRIES {
                        return Err(DiscordError::RateLimited);
                    }
                    let wait = retry_after(r).await.min(MAX_RETRY_AFTER);
                    tracing::info!(?wait, "Discord の送信回数の制限。待ってから送り直す");
                    tokio::time::sleep(wait).await;
                    continue;
                }
                Ok(r) => {
                    let status = r.status();
                    let e = DiscordError::Status {
                        status: status.as_u16(),
                        body: r.text().await.unwrap_or_default(),
                    };
                    if !status.is_server_error() {
                        return Err(e);
                    }
                    e
                }
                Err(e) => DiscordError::Http(e),
            };
            server_errors += 1;
            if server_errors > SERVER_RETRIES {
                return Err(err);
            }
            tracing::info!("Discord に送れない（やり直す）: {err}");
            tokio::time::sleep(SERVER_RETRY_WAIT).await;
        }
    }
}

/// 429 の待ち時間。本文の `retry_after`（秒、小数）、無ければ `Retry-After` ヘッダ、無ければ 1 秒。
async fn retry_after(r: reqwest::Response) -> Duration {
    let header = r
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<f64>().ok());
    let body = r
        .json::<serde_json::Value>()
        .await
        .ok()
        .and_then(|v| v.get("retry_after").and_then(|x| x.as_f64()));
    body.or(header)
        .filter(|s| s.is_finite() && *s >= 0.0)
        .map(Duration::from_secs_f64)
        .unwrap_or(Duration::from_secs(1))
}

/// `max` 文字を超えたら、`max - 1` 文字と「…」にする。
pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_by_chars() {
        assert_eq!(truncate("abc", 3), "abc");
        assert_eq!(truncate("abcd", 3), "ab…");
        // 文字で数える（「あ」は 3 バイト）。
        assert_eq!(truncate("ああああ", 4), "ああああ");
        assert_eq!(truncate("あああああ", 4), "あああ…");
        assert_eq!(truncate(&"x".repeat(2500), MAX_CHARS).chars().count(), 2000);
    }
}
