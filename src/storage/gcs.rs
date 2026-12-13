//! GCS の JSON API を reqwest で呼ぶ薄いクライアント（list、get と、出力の保存の upload）。
//! endpoint がデフォルト（本物の GCS）のときだけ gcp_auth でトークンを付ける。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bytes::Bytes;
use gcp_auth::TokenProvider;
use reqwest::{StatusCode, Url};
use serde::Deserialize;

use crate::config::{GCS_DEFAULT_ENDPOINT, GcsConfig};

/// 出力の保存で書き込むので read_write。
const SCOPE: &str = "https://www.googleapis.com/auth/devstorage.read_write";
/// 失敗したときの再試行の回数（初回を除く）。
const RETRIES: u32 = 3;
const BACKOFF_BASE: Duration = Duration::from_millis(200);

#[derive(Debug, thiserror::Error)]
pub enum GcsError {
    #[error("GCS: {0} が無い")]
    NotFound(String),
    #[error("GCS: HTTP {status}: {body}")]
    Http { status: StatusCode, body: String },
    #[error("GCS: {0}")]
    Request(#[from] reqwest::Error),
    #[error("GCS の認証: {0}")]
    Auth(#[from] gcp_auth::Error),
    #[error("GCS の応答: {0}")]
    Invalid(String),
}

impl GcsError {
    fn retryable(&self) -> bool {
        match self {
            Self::Http { status, .. } => {
                status.is_server_error() || *status == StatusCode::TOO_MANY_REQUESTS
            }
            Self::Request(_) | Self::Auth(_) => true,
            Self::NotFound(_) | Self::Invalid(_) => false,
        }
    }
}

/// list で返るオブジェクト1つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub name: String,
    pub generation: i64,
    pub size: u64,
}

/// GCS の JSON API のクライアント。
pub struct Gcs {
    http: reqwest::Client,
    endpoint: Url,
    auth: Option<Arc<dyn TokenProvider>>,
    downloads: AtomicU64,
}

impl Gcs {
    pub async fn new(config: &GcsConfig) -> Result<Self, GcsError> {
        let auth: Option<Arc<dyn TokenProvider>> =
            if config.endpoint.trim_end_matches('/') != GCS_DEFAULT_ENDPOINT {
                None
            } else if let Some(path) = &config.credentials {
                Some(Arc::new(gcp_auth::CustomServiceAccount::from_file(path)?))
            } else {
                Some(gcp_auth::provider().await?)
            };
        let endpoint = Url::parse(&config.endpoint)
            .map_err(|e| GcsError::Invalid(format!("endpoint {}: {e}", config.endpoint)))?;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(300))
            .build()?;
        Ok(Self {
            http,
            endpoint,
            auth,
            downloads: AtomicU64::new(0),
        })
    }

    /// [`Gcs::get`] が成功した回数（テスト用）。
    pub fn download_count(&self) -> u64 {
        self.downloads.load(Ordering::Relaxed)
    }

    fn url(&self, segments: &[&str]) -> Url {
        let mut url = self.endpoint.clone();
        url.path_segments_mut()
            .expect("http(s) の URL")
            .pop_if_empty()
            .extend(segments);
        url
    }

    async fn send(
        &self,
        req: reqwest::RequestBuilder,
        what: &str,
    ) -> Result<reqwest::Response, GcsError> {
        let req = match &self.auth {
            Some(auth) => req.bearer_auth(auth.token(&[SCOPE]).await?.as_str()),
            None => req,
        };
        let resp = req.send().await?;
        match resp.status() {
            s if s.is_success() => Ok(resp),
            StatusCode::NOT_FOUND => Err(GcsError::NotFound(what.into())),
            status => Err(GcsError::Http {
                status,
                body: resp.text().await.unwrap_or_default(),
            }),
        }
    }

    /// 指数バックオフで再試行する。404 などは再試行しない。
    async fn retry<T, F, Fut>(&self, mut f: F) -> Result<T, GcsError>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T, GcsError>>,
    {
        let mut attempt = 0;
        loop {
            match f().await {
                Err(e) if e.retryable() && attempt < RETRIES => {
                    let wait = BACKOFF_BASE * 2u32.pow(attempt);
                    tracing::warn!(error = %e, ?wait, "GCS を再試行する");
                    tokio::time::sleep(wait).await;
                    attempt += 1;
                }
                r => return r,
            }
        }
    }

    /// `prefix` で始まるオブジェクトをすべて（ページングをたどる）。
    pub async fn list(&self, bucket: &str, prefix: &str) -> Result<Vec<Object>, GcsError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Page {
            #[serde(default)]
            items: Vec<Item>,
            next_page_token: Option<String>,
        }
        #[derive(Deserialize)]
        struct Item {
            name: String,
            generation: String,
            size: String,
        }

        let mut out = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let mut url = self.url(&["storage", "v1", "b", bucket, "o"]);
            url.query_pairs_mut()
                .append_pair("prefix", prefix)
                .append_pair("fields", "items(name,generation,size),nextPageToken");
            if let Some(t) = &page_token {
                url.query_pairs_mut().append_pair("pageToken", t);
            }
            let what = format!("gs://{bucket}/{prefix}");
            let page: Page = self
                .retry(|| async {
                    Ok(self
                        .send(self.http.get(url.clone()), &what)
                        .await?
                        .json()
                        .await?)
                })
                .await?;
            for item in page.items {
                let parse = |v: &str, f: &str| {
                    GcsError::Invalid(format!("{} の {f} が数でない: {v}", item.name))
                };
                out.push(Object {
                    generation: item
                        .generation
                        .parse()
                        .map_err(|_| parse(&item.generation, "generation"))?,
                    size: item.size.parse().map_err(|_| parse(&item.size, "size"))?,
                    name: item.name,
                });
            }
            match page.next_page_token {
                Some(t) if !t.is_empty() => page_token = Some(t),
                _ => return Ok(out),
            }
        }
    }

    /// オブジェクトを作る（同じ名前があれば置き換える）。
    /// 空の本文でも Content-Length を付ける（hyper は空の本文に付けず、無いと GCS が 411 を返す）。
    pub async fn upload(&self, bucket: &str, name: &str, data: Bytes) -> Result<(), GcsError> {
        let mut url = self.url(&["upload", "storage", "v1", "b", bucket, "o"]);
        url.query_pairs_mut()
            .append_pair("uploadType", "media")
            .append_pair("name", name);
        let what = format!("gs://{bucket}/{name}");
        self.retry(|| async {
            self.send(
                self.http
                    .post(url.clone())
                    .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                    .header(reqwest::header::CONTENT_LENGTH, data.len())
                    .body(data.clone()),
                &what,
            )
            .await?;
            Ok(())
        })
        .await
    }

    /// オブジェクトの中身。`generation` を指定すればその世代を取る。
    pub async fn get(
        &self,
        bucket: &str,
        name: &str,
        generation: Option<i64>,
    ) -> Result<Bytes, GcsError> {
        let mut url = self.url(&["storage", "v1", "b", bucket, "o", name]);
        url.query_pairs_mut().append_pair("alt", "media");
        if let Some(g) = generation {
            url.query_pairs_mut()
                .append_pair("generation", &g.to_string());
        }
        let what = format!("gs://{bucket}/{name}");
        let bytes = self
            .retry(|| async {
                Ok(self
                    .send(self.http.get(url.clone()), &what)
                    .await?
                    .bytes()
                    .await?)
            })
            .await?;
        self.downloads.fetch_add(1, Ordering::Relaxed);
        Ok(bytes)
    }
}
