//! ジャッジ待ちの詰まりの検出。DB を読まない純粋なロジック。
//!
//! いちばん古いジャッジ待ち（WJ）が閾値を超えて待っていたら知らせる。続くあいだは
//! [`RENOTIFY_INTERVAL`] ごとに送り直し、解消したら1回だけ知らせる。状態は worker のメモリに持つ。

use std::time::Duration;

use tokio::time::Instant;

use super::Event;

/// 詰まりが続くときに送り直す間隔。
pub const RENOTIFY_INTERVAL: Duration = Duration::from_secs(30 * 60);

/// ジャッジ待ちの様子（DB の時刻で測る）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueSnapshot {
    /// ジャッジ待ち（`status = 'WJ' AND judge_token IS NULL AND deleted_at IS NULL`）の件数。
    pub waiting: i64,
    /// そのうちいちばん古い updated_at からの秒数（無ければ None）。
    pub oldest_wait_secs: Option<i64>,
}

#[derive(Debug, Clone, Copy)]
struct Stalled {
    /// 最初に知らせた時刻
    since: Instant,
    /// 最後に知らせた時刻
    last: Instant,
}

/// ジャッジ待ちの詰まりの状態。
#[derive(Debug, Default)]
pub struct StallMonitor {
    stalled: Option<Stalled>,
}

impl StallMonitor {
    /// 詰まっているかを見て、送る通知があれば返す。
    pub fn check(&mut self, q: &QueueSnapshot, threshold: Duration, now: Instant) -> Option<Event> {
        let is_stalled = q
            .oldest_wait_secs
            .is_some_and(|s| u64::try_from(s).unwrap_or(0) > threshold.as_secs());
        match (is_stalled, self.stalled.as_mut()) {
            (true, None) => {
                self.stalled = Some(Stalled {
                    since: now,
                    last: now,
                });
                Some(stalled_event(q, false))
            }
            (true, Some(s)) if now.duration_since(s.last) >= RENOTIFY_INTERVAL => {
                s.last = now;
                Some(stalled_event(q, true))
            }
            (true, Some(_)) => None,
            (false, Some(s)) => {
                let after = now.duration_since(s.since);
                self.stalled = None;
                Some(Event::QueueRecovered {
                    after_secs: after.as_secs(),
                })
            }
            (false, None) => None,
        }
    }

    /// 確かめる役でなくなったときに呼ぶ（解消は送らない。次の役が改めて確かめる）。
    pub fn reset(&mut self) {
        self.stalled = None;
    }
}

fn stalled_event(q: &QueueSnapshot, repeat: bool) -> Event {
    Event::QueueStalled {
        waiting: q.waiting,
        oldest_wait_secs: q.oldest_wait_secs.unwrap_or(0),
        repeat,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Duration = Duration::from_secs(5 * 60);

    fn q(waiting: i64, oldest: Option<i64>) -> QueueSnapshot {
        QueueSnapshot {
            waiting,
            oldest_wait_secs: oldest,
        }
    }

    #[test]
    fn empty_or_short_wait_is_not_stalled() {
        let mut m = StallMonitor::default();
        let now = Instant::now();
        assert_eq!(m.check(&q(0, None), T, now), None);
        assert_eq!(
            m.check(&q(3, Some(300)), T, now),
            None,
            "ちょうど 5 分は超えていない"
        );
    }

    #[test]
    fn notifies_once_then_every_30_minutes_then_recovers() {
        let mut m = StallMonitor::default();
        let t0 = Instant::now();
        assert_eq!(
            m.check(&q(4, Some(301)), T, t0),
            Some(Event::QueueStalled {
                waiting: 4,
                oldest_wait_secs: 301,
                repeat: false
            })
        );
        // 30 分たつまでは送らない。
        let t1 = t0 + Duration::from_secs(29 * 60 + 59);
        assert_eq!(m.check(&q(9, Some(2100)), T, t1), None);
        let t2 = t0 + RENOTIFY_INTERVAL;
        assert_eq!(
            m.check(&q(9, Some(2101)), T, t2),
            Some(Event::QueueStalled {
                waiting: 9,
                oldest_wait_secs: 2101,
                repeat: true
            })
        );
        // 送り直した時刻から数える。
        assert_eq!(
            m.check(&q(9, Some(2200)), T, t2 + Duration::from_secs(60)),
            None
        );
        // 解消は1回だけ。
        let t3 = t0 + Duration::from_secs(40 * 60);
        assert_eq!(
            m.check(&q(1, Some(10)), T, t3),
            Some(Event::QueueRecovered {
                after_secs: 40 * 60
            })
        );
        assert_eq!(m.check(&q(0, None), T, t3), None);
        // また詰まれば、最初から。
        assert!(matches!(
            m.check(&q(1, Some(400)), T, t3),
            Some(Event::QueueStalled { repeat: false, .. })
        ));
    }

    #[test]
    fn reset_forgets_without_recovery() {
        let mut m = StallMonitor::default();
        let t0 = Instant::now();
        assert!(m.check(&q(1, Some(600)), T, t0).is_some());
        m.reset();
        assert_eq!(m.check(&q(0, None), T, t0), None);
    }

    #[test]
    fn negative_wait_is_not_stalled() {
        // DB の時刻が戻ったなど。
        let mut m = StallMonitor::default();
        assert_eq!(m.check(&q(1, Some(-5)), T, Instant::now()), None);
    }
}
