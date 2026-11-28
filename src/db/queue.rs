//! 通知のための読み取り（S7c）: 判定待ちの詰まり、詰まりを確かめる worker、提出の画面のリンク。

use super::{Db, Result};
use crate::notify::QueueSnapshot;

impl Db {
    /// 判定待ち（WJ。リジャッジの WR は数えない）の件数と、いちばん古いものの待ち時間（DB の時刻）。
    /// 旧ジャッジの言語（`excluded_langs`。S8b）は数えない（旧ジャッジの詰まりは監視しない）。
    pub async fn queue_snapshot(&self) -> Result<QueueSnapshot> {
        super::timed(async {
            let r = sqlx::query!(
                r#"SELECT COUNT(*) AS "waiting!: i64",
                          TIMESTAMPDIFF(SECOND, MIN(updated_at), NOW(6)) AS "oldest: i64"
                   FROM submissions
                   WHERE status = 'WJ' AND judge_token IS NULL AND deleted_at IS NULL
                     AND (? = '' OR FIND_IN_SET(lang, ?) = 0)"#,
                self.excluded_langs,
                self.excluded_langs,
            )
            .fetch_one(&self.pool)
            .await?;
            Ok(QueueSnapshot {
                waiting: r.waiting,
                oldest_wait_secs: r.oldest,
            })
        })
        .await
    }

    /// 詰まりを確かめる役か: heartbeat_at が 90 秒以内の worker のうち、id がいちばん小さいのが自分。
    /// 複数台で同じ通知を送らないため。
    pub async fn is_queue_watcher(&self) -> Result<bool> {
        super::timed(async {
            let first = sqlx::query_scalar!(
                "SELECT id FROM judge_workers
                 WHERE heartbeat_at > NOW(6) - INTERVAL 90 SECOND
                 ORDER BY id
                 LIMIT 1"
            )
            .fetch_optional(&self.pool)
            .await?;
            Ok(first.as_deref() == Some(self.worker_id.as_str()))
        })
        .await
    }

    /// 問題が属するコンテストの slug（コンテストに属していなければ None）。
    pub async fn contest_slug_of_problem(&self, problem_id: i64) -> Result<Option<String>> {
        super::timed(async {
            Ok(sqlx::query_scalar!(
            "SELECT c.slug FROM problems p JOIN contests c ON c.id = p.contest_id WHERE p.id = ?",
            problem_id
        )
        .fetch_optional(&self.pool)
        .await?)
        })
        .await
    }
}
