//! go-judge の HTTP クライアント。

use reqwest::StatusCode;

use super::types::{Request, RunResult, Version};

/// go-judge の呼び出しの失敗。
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// fileId が無い（go-judge の再起動などで消えた）。HTTP 404 で本文は JSON 文字列。
    #[error("go-judge: file not found: {0}")]
    FileNotFound(String),
    #[error("go-judge: HTTP {status}: {body}")]
    Http { status: StatusCode, body: String },
    #[error("go-judge: transport: {0}")]
    Transport(#[source] reqwest::Error),
    #[error("go-judge: decode: {0}")]
    Decode(#[source] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

/// [`Client::get_file_head`] の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHead {
    /// 先頭 `max_bytes` バイトまで
    pub data: bytes::Bytes,
    /// Content-Length
    pub size: Option<u64>,
    /// `max_bytes` より長かったか
    pub truncated: bool,
}

/// go-judge の REST API のクライアント。auth token があれば `Authorization: Bearer` を付ける。
#[derive(Debug, Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    auth_token: Option<String>,
}

impl Client {
    pub fn new(base_url: impl Into<String>, auth_token: Option<String>) -> Self {
        Self::with_http(reqwest::Client::new(), base_url, auth_token)
    }

    pub fn with_http(
        http: reqwest::Client,
        base_url: impl Into<String>,
        auth_token: Option<String>,
    ) -> Self {
        Self {
            http,
            base: base_url.into().trim_end_matches('/').to_string(),
            auth_token,
        }
    }

    fn req(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let b = self.http.request(method, format!("{}{}", self.base, path));
        match &self.auth_token {
            Some(t) => b.bearer_auth(t),
            None => b,
        }
    }

    async fn send(&self, b: reqwest::RequestBuilder) -> Result<Vec<u8>> {
        let resp = b.send().await.map_err(Error::Transport)?;
        let status = resp.status();
        let body = resp.bytes().await.map_err(Error::Transport)?;
        if status.is_success() {
            return Ok(body.to_vec());
        }
        let text = String::from_utf8_lossy(&body).into_owned();
        if status == StatusCode::NOT_FOUND
            && let Ok(msg) = serde_json::from_str::<String>(&text)
        {
            return Err(Error::FileNotFound(msg));
        }
        Err(Error::Http { status, body: text })
    }

    /// `POST /run`
    pub async fn run(&self, request: &Request) -> Result<Vec<RunResult>> {
        let body = self
            .send(self.req(reqwest::Method::POST, "/run").json(request))
            .await?;
        serde_json::from_slice(&body).map_err(Error::Decode)
    }

    /// `GET /file/{id}`
    pub async fn get_file(&self, id: &str) -> Result<Vec<u8>> {
        self.send(self.req(reqwest::Method::GET, &format!("/file/{id}")))
            .await
    }

    /// `GET /file/{id}` の先頭 `max_bytes` バイトだけを読む（残りは読まずに接続を閉じる）。
    /// size は Content-Length（無ければ None）。
    pub async fn get_file_head(&self, id: &str, max_bytes: u64) -> Result<FileHead> {
        let mut resp = self
            .req(reqwest::Method::GET, &format!("/file/{id}"))
            .send()
            .await
            .map_err(Error::Transport)?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.bytes().await.map_err(Error::Transport)?;
            let text = String::from_utf8_lossy(&body).into_owned();
            if status == StatusCode::NOT_FOUND
                && let Ok(msg) = serde_json::from_str::<String>(&text)
            {
                return Err(Error::FileNotFound(msg));
            }
            return Err(Error::Http { status, body: text });
        }
        let size = resp.content_length();
        let max = usize::try_from(max_bytes).unwrap_or(usize::MAX);
        let mut data = Vec::new();
        while data.len() < max {
            match resp.chunk().await.map_err(Error::Transport)? {
                Some(chunk) => data.extend_from_slice(&chunk),
                None => break,
            }
        }
        let truncated = data.len() > max || size.is_some_and(|s| s > max_bytes);
        data.truncate(max);
        Ok(FileHead {
            data: data.into(),
            size,
            truncated,
        })
    }

    /// `GET /file`: 残っている fileId と名前。
    pub async fn list_files(&self) -> Result<std::collections::BTreeMap<String, String>> {
        let body = self.send(self.req(reqwest::Method::GET, "/file")).await?;
        if body.is_empty() {
            return Ok(Default::default());
        }
        serde_json::from_slice(&body).map_err(Error::Decode)
    }

    /// `DELETE /file/{id}`
    pub async fn delete_file(&self, id: &str) -> Result<()> {
        self.send(self.req(reqwest::Method::DELETE, &format!("/file/{id}")))
            .await?;
        Ok(())
    }

    /// `GET /version`
    pub async fn version(&self) -> Result<Version> {
        let body = self
            .send(self.req(reqwest::Method::GET, "/version"))
            .await?;
        serde_json::from_slice(&body).map_err(Error::Decode)
    }
}
