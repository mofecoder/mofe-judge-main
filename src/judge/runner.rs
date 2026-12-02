//! go-judge の呼び出し（②-7 の再試行と、作った fileId の後片付け）と、判定のエラーの分類。

use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::db::DbError;
use crate::gojudge::{self, Client, FileHead, Request, RunResult, Status};
use crate::storage::{GcsError, StorageError};

/// 判定の失敗の分類（詳細設計 ②-7、②-8）。
#[derive(Debug, thiserror::Error)]
pub enum JudgeError {
    /// lease を失った（リジャッジ・削除・期限切れ）。何も書かずにやめる。
    #[error("lease を失った")]
    LostLease,
    /// 一時的な失敗。lease を手放して最初からやり直す（abandon）。
    #[error("やり直す: {0}")]
    Retry(String),
    /// やり直しても直らない。IE で解放する。
    #[error("判定できない: {0}")]
    Fatal(String),
}

impl From<DbError> for JudgeError {
    fn from(e: DbError) -> Self {
        match e {
            DbError::LostLease => Self::LostLease,
            DbError::Sqlx(e) => Self::Retry(format!("DB: {e}")),
            DbError::Data(m) => Self::Fatal(m),
            DbError::Timeout(_) => Self::Retry(format!("DB: {e}")),
        }
    }
}

impl From<GcsError> for JudgeError {
    fn from(e: GcsError) -> Self {
        match e {
            GcsError::NotFound(_) => Self::Fatal(e.to_string()),
            _ => Self::Retry(e.to_string()),
        }
    }
}

impl From<StorageError> for JudgeError {
    fn from(e: StorageError) -> Self {
        match e {
            StorageError::Gcs(e) => e.into(),
            StorageError::Io(_) => Self::Retry(e.to_string()),
            StorageError::MissingTestcase(_) | StorageError::BadName(_) => {
                Self::Fatal(e.to_string())
            }
        }
    }
}

/// 判定を途中でやめる理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelReason {
    /// lease の延長が0行だった。
    LostLease,
    /// worker を止める。やり直しに回す。
    Shutdown,
}

/// 判定の中断。`/run` を呼ぶ前に確かめる。lease を失ったときは実行中の `/run` を待つ
/// （途中で捨てると、go-judge に作られた fileId を知らないまま残してしまうため）。
/// worker を止めるとき（Shutdown）は、`pipeline::judge_submission` が判定の future ごと捨てる。
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<Mutex<Option<CancelReason>>>);

impl Cancel {
    pub fn cancel(&self, reason: CancelReason) {
        let mut g = self.0.lock().expect("cancel");
        if g.is_none() {
            *g = Some(reason);
        }
    }

    pub fn reason(&self) -> Option<CancelReason> {
        *self.0.lock().expect("cancel")
    }

    pub fn check(&self) -> Result<(), JudgeError> {
        match self.reason() {
            None => Ok(()),
            Some(CancelReason::LostLease) => Err(JudgeError::LostLease),
            Some(CancelReason::Shutdown) => Err(JudgeError::Retry("worker を止める".into())),
        }
    }
}

/// `/run` の再試行（初回を除く）。
const RUN_RETRIES: u32 = 2;
const RUN_RETRY_WAIT: Duration = Duration::from_secs(1);

/// 1件の判定で使う go-judge。作った fileId を覚え、[`Runner::cleanup`] で消す。
pub struct Runner {
    client: Client,
    cancel: Cancel,
    files: Mutex<Vec<String>>,
    retry_wait: Duration,
}

impl Runner {
    pub fn new(client: Client, cancel: Cancel) -> Self {
        Self {
            client,
            cancel,
            files: Mutex::new(Vec::new()),
            retry_wait: RUN_RETRY_WAIT,
        }
    }

    /// テスト用: 再試行の待ち時間を変える。
    pub fn with_retry_wait(mut self, wait: Duration) -> Self {
        self.retry_wait = wait;
        self
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    /// `/run`。接続エラー、5xx、Internal Error は 1 秒おいて最大2回やり直す。
    /// それでも Internal Error なら結果をそのまま返す（status.rs が Retry にする）。
    /// fileId が無い（HTTP 404、go-judge の再起動）はすぐ Retry。
    pub async fn run(&self, req: &Request) -> Result<Vec<RunResult>, JudgeError> {
        let mut attempt = 0;
        loop {
            self.cancel.check()?;
            let result = self.client.run(req).await;
            if let Ok(results) = &result {
                self.track(results);
            }
            let retryable = match &result {
                Ok(results) => results.iter().any(|r| r.status == Status::InternalError),
                Err(gojudge::Error::Transport(_)) => true,
                Err(gojudge::Error::Http { status, .. }) => status.is_server_error(),
                Err(_) => false,
            };
            if retryable && attempt < RUN_RETRIES {
                attempt += 1;
                tracing::warn!(
                    attempt,
                    "go-judge の /run をやり直す: {}",
                    describe(&result)
                );
                tokio::time::sleep(self.retry_wait).await;
                continue;
            }
            return match result {
                Ok(results) => Ok(results),
                Err(gojudge::Error::FileNotFound(m)) => {
                    Err(JudgeError::Retry(format!("go-judge: fileId が無い: {m}")))
                }
                Err(e) => Err(JudgeError::Retry(e.to_string())),
            };
        }
    }

    fn track(&self, results: &[RunResult]) {
        let mut files = self.files.lock().expect("files");
        for r in results {
            files.extend(r.file_ids.values().cloned());
        }
    }

    /// fileId をすぐ消す（ユーザーの出力など）。失敗はログだけ。
    pub async fn delete(&self, id: &str) {
        self.files.lock().expect("files").retain(|f| f != id);
        if let Err(e) = self.client.delete_file(id).await {
            tracing::warn!("fileId {id} を消せない: {e}");
        }
    }

    /// 実行の出力（copyOutCached の `name`）の先頭 `max_bytes` バイトを読む。collector の上限（64 MiB）を
    /// 超えたときのファイルは `max` + 1 バイトで元の大きさではないので、size を None にする。
    /// 失敗はメッセージを返す（呼び出し側が Retry にするか、保存しないだけにするかを決める）。
    pub async fn read_output_head(
        &self,
        run: &RunResult,
        name: &str,
        max_bytes: u64,
    ) -> Result<FileHead, String> {
        let id = run
            .file_ids
            .get(name)
            .ok_or_else(|| format!("実行の {name} の fileId が無い"))?;
        let mut head = self
            .client
            .get_file_head(id, max_bytes)
            .await
            .map_err(|e| format!("実行の {name} を読めない: {e}"))?;
        if run.exceeded_collectors().any(|c| c == name) {
            head.size = None;
            head.truncated = true;
        }
        Ok(head)
    }

    /// まだ消していない fileId の数（テスト用）。
    pub fn tracked(&self) -> usize {
        self.files.lock().expect("files").len()
    }

    /// 作った fileId をすべて消す。成功・失敗・中断のどれでも呼ぶ。
    pub async fn cleanup(&self) {
        let ids = std::mem::take(&mut *self.files.lock().expect("files"));
        for id in ids {
            match self.client.delete_file(&id).await {
                Ok(()) | Err(gojudge::Error::FileNotFound(_)) => {}
                Err(e) => tracing::warn!("fileId {id} を消せない: {e}"),
            }
        }
    }
}

fn describe(r: &Result<Vec<RunResult>, gojudge::Error>) -> String {
    match r {
        Ok(rs) => rs
            .iter()
            .map(|r| format!("{} {}", r.status, r.error.as_deref().unwrap_or("")))
            .collect::<Vec<_>>()
            .join(", "),
        Err(e) => e.to_string(),
    }
}
