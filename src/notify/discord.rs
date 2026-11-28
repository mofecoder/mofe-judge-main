//! Discord の webhook に `content` と Embed を POST する（詳細設計 ②-9）。
//!
//! content は 2,000 文字で切り、Embed は Discord の上限に収める。HTTP 429 なら `retry_after` だけ待ってやり直し、5xx と接続の失敗は
//! 2回までやり直す。メンション（@everyone など）は無効にする（理由の文に提出の言語名など、
//! ユーザーが決められる文字列が入りうるため）。

use std::time::Duration;

use serde::Serialize;

/// Discord の content の上限（文字）。
pub const MAX_CHARS: usize = 2000;
/// 1通の Embed の数の上限。
pub const MAX_EMBEDS: usize = 10;
/// 1通の Embed の文字数（title、description、field、footer の合計）の上限。
pub const MAX_EMBED_TOTAL: usize = 6000;
const MAX_TITLE: usize = 256;
const MAX_DESCRIPTION: usize = 4096;
const MAX_FIELD_NAME: usize = 256;
const MAX_FIELD_VALUE: usize = 1024;
const MAX_FOOTER: usize = 2048;

/// webhook に送る1通。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Message {
    pub content: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub embeds: Vec<Embed>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Embed {
    pub title: String,
    /// title のリンク
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// 左端の線の色（0xRRGGBB）
    pub color: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub footer: Option<Footer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Field {
    pub name: String,
    pub value: String,
    pub inline: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Footer {
    pub text: String,
}

impl Embed {
    /// Discord が数える文字数（title、description、field の name と value、footer）。
    pub fn chars(&self) -> usize {
        let n = |s: &str| s.chars().count();
        n(&self.title)
            + self.description.as_deref().map_or(0, n)
            + self
                .fields
                .iter()
                .map(|f| n(&f.name) + n(&f.value))
                .sum::<usize>()
            + self.footer.as_ref().map_or(0, |f| n(&f.text))
    }

    /// 項目ごとの上限で切る。
    fn clamp(&mut self) {
        self.title = truncate(&self.title, MAX_TITLE);
        if let Some(d) = &mut self.description {
            *d = truncate(d, MAX_DESCRIPTION);
        }
        self.fields.truncate(25);
        for f in &mut self.fields {
            f.name = truncate(&f.name, MAX_FIELD_NAME);
            f.value = truncate(&f.value, MAX_FIELD_VALUE);
        }
        if let Some(f) = &mut self.footer {
            f.text = truncate(&f.text, MAX_FOOTER);
        }
    }
}

impl Message {
    /// Discord の上限に収める（content は切り、Embed は数と合計の文字数を超えるぶんを落とす）。
    pub fn clamped(&self) -> Self {
        let mut embeds = Vec::new();
        let mut total = 0;
        for e in self.embeds.iter().take(MAX_EMBEDS) {
            let mut e = e.clone();
            e.clamp();
            total += e.chars();
            if total > MAX_EMBED_TOTAL {
                break;
            }
            embeds.push(e);
        }
        Self {
            content: truncate(&self.content, MAX_CHARS),
            embeds,
        }
    }
}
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

    /// `message` を送る（Discord の上限に収める）。
    pub async fn post(&self, message: &Message) -> Result<(), DiscordError> {
        let mut body = serde_json::to_value(message.clamped()).expect("Message は JSON にできる");
        body["allowed_mentions"] = serde_json::json!({ "parse": [] });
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

    fn embed(desc_len: usize) -> Embed {
        Embed {
            title: "t".into(),
            description: Some("d".repeat(desc_len)),
            ..Default::default()
        }
    }

    #[test]
    fn clamped_fits_discord_limits() {
        let m = Message {
            content: "c".repeat(3000),
            embeds: (0..12).map(|_| embed(5000)).collect(),
        };
        let c = m.clamped();
        assert_eq!(c.content.chars().count(), MAX_CHARS);
        // 1つ目は description が 4,096 文字に切られ、2つ目で合計 6,000 を超えるので1つだけ。
        assert_eq!(c.embeds.len(), 1);
        assert_eq!(c.embeds[0].chars(), 1 + MAX_DESCRIPTION);

        let m = Message {
            content: String::new(),
            embeds: (0..12).map(|_| embed(100)).collect(),
        };
        assert_eq!(m.clamped().embeds.len(), MAX_EMBEDS);
    }

    #[test]
    fn serializes_without_empty_parts() {
        let m = Message {
            content: "x".into(),
            embeds: vec![Embed {
                title: "t".into(),
                color: 0xff0000,
                ..Default::default()
            }],
        };
        assert_eq!(
            serde_json::to_value(&m).unwrap(),
            serde_json::json!({"content": "x", "embeds": [{"title": "t", "color": 16711680}]})
        );
        let empty = Message {
            content: "y".into(),
            embeds: vec![],
        };
        assert_eq!(
            serde_json::to_value(&empty).unwrap(),
            serde_json::json!({"content": "y"})
        );
    }
}
