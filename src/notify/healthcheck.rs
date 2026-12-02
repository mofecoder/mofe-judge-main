//! Healthchecks.io への ping。
//!
//! heartbeat のたびに、DB への heartbeat の書き込みと go-judge の `/version` が両方成功した
//! ときだけ ping を送る。失敗しても何もしない（ping が途切れることが通知になる）。

use std::time::Duration;

use crate::gojudge::Client;

const TIMEOUT: Duration = Duration::from_secs(10);

/// Healthchecks.io に ping を送るクライアント。
#[derive(Clone)]
pub struct Healthcheck {
    http: reqwest::Client,
    url: String,
}

/// URL を知っていれば ping を送れるので出さない。
impl std::fmt::Debug for Healthcheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Healthcheck { url: *** }")
    }
}

impl Healthcheck {
    /// `url` が空なら None（ping しない）。
    pub fn new(url: &str) -> Option<Self> {
        if url.is_empty() {
            return None;
        }
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .build()
            .expect("reqwest の Client");
        Some(Self {
            http,
            url: url.to_string(),
        })
    }

    pub async fn ping(&self) -> Result<(), reqwest::Error> {
        self.http
            .get(&self.url)
            .send()
            .await?
            .error_for_status()
            .map(|_| ())
    }

    /// `db_ok`（heartbeat を書けた）で、go-judge の `/version` も成功したら ping を送る。
    /// 送ったら true。
    pub async fn report(&self, db_ok: bool, gojudge: &Client) -> bool {
        if !db_ok {
            return false;
        }
        if let Err(e) = gojudge.version().await {
            tracing::warn!("go-judge に繋がらないので Healthchecks.io に ping を送らない: {e}");
            return false;
        }
        match self.ping().await {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("Healthchecks.io に ping を送れない: {e}");
                false
            }
        }
    }
}
