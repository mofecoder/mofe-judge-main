//! ホストのメモリ予算と、ジョブごとのメモリの予約（docs/go-judge/memory-limit-judge.md の「メモリ予算と並列制御」）。
//!
//! 予算（GiB）を 128 MiB の permit に分け、全 slot で1つの [`tokio::sync::Semaphore`] を共有する。
//! ジョブは始める前（コンパイルより前）にピークの分を一括で予約し、終わるまで持つ。実行中に追加で取らない。
//! 予算に入らないのは sandbox の fileId 用の /dev/shm（`SANDBOX_SHM_SIZE`）だけで、/w と /tmp の tmpfs は
//! 実行側のメモリ（go-judge の memoryLimit）に数えられる。
//!
//! 予算は worker のプロセスごとなので、同じホストで worker と shadow を同時に動かすと共有されない。

use std::sync::Arc;
use std::time::Instant;

use anyhow::Context;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::judge::runner::{Cancel, JudgeError};
use crate::lang::request::{
    CODE_TEST_LIMITS, COMPILE_MEMORY_LIMIT, MEMORY_LIMIT_MB_MAX, PROGRAM_MEMORY_LIMIT,
    memory_limit_from_mb,
};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// permit 1 つのバイト数。
pub const PERMIT_BYTES: u64 = 128 * MIB;
/// 1 GiB あたりの permit の数。
pub const PERMITS_PER_GIB: u32 = (GIB / PERMIT_BYTES) as u32;
/// どのジョブも最低これだけ予約する（コンパイルの 2 GiB。コンパイル・提出・checker は順に動くので合算しない）。
pub const MIN_JOB_PERMITS: u32 = (COMPILE_MEMORY_LIMIT / PERMIT_BYTES) as u32;
/// インタラクティブで提出と同時に動く interactor の分（1 GiB）。
pub const INTERACTOR_PERMITS: u32 = (PROGRAM_MEMORY_LIMIT / PERMIT_BYTES) as u32;
/// OS と worker のために予算の外に残す量。
pub const HOST_RESERVE: u64 = 2 * GIB;

/// ジョブ1件の予約量（permit）。提出の分は上限 ÷ 128 MiB の切り上げ（1024 MB の 1,024,000 KiB は 8）。
/// 通常（checker 付き）は max(16, n)、インタラクティブは max(16, n + 8)。
pub fn permits_for(memory_limit: u64, interactive: bool) -> u32 {
    let n = u32::try_from(memory_limit.div_ceil(PERMIT_BYTES)).unwrap_or(u32::MAX);
    let n = if interactive {
        n.saturating_add(INTERACTOR_PERMITS)
    } else {
        n
    };
    n.max(MIN_JOB_PERMITS)
}

/// コードテスト1件の予約量（16）。
pub fn code_test_permits() -> u32 {
    permits_for(CODE_TEST_LIMITS.memory_limit, false)
}

/// いちばん大きいジョブ（上限 3072 MB のインタラクティブ）の予約量。予算はこれ以上にする。
pub fn max_job_permits() -> u32 {
    let max = memory_limit_from_mb(MEMORY_LIMIT_MB_MAX).expect("上限の値は換算できる");
    permits_for(max, true).max(code_test_permits())
}

/// 予算の下限（GiB）。[`max_job_permits`] を GiB に切り上げる（4）。
pub fn min_budget_gib() -> u32 {
    max_job_permits().div_ceil(PERMITS_PER_GIB)
}

/// Docker の大きさの表記（`shm_size`）をバイトにする。単位なしはバイト、`b`、`k`・`kb`（KiB）、
/// `m`・`mb`（MiB）、`g`・`gb`（GiB）。大文字も読む。0、負数、小数、桁あふれ、知らない単位は拒否する。
pub fn parse_docker_size(s: &str) -> Result<u64, String> {
    let t = s.trim().to_ascii_lowercase();
    let split = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
    let (num, unit) = t.split_at(split);
    if num.is_empty() {
        return Err(format!("`{s}` は大きさではない（例: 1g、896m、2gb）"));
    }
    let mult = match unit {
        "" | "b" => 1,
        "k" | "kb" => 1024,
        "m" | "mb" => MIB,
        "g" | "gb" => GIB,
        _ => {
            return Err(format!(
                "`{s}` の単位が分からない（使えるのは b、k、kb、m、mb、g、gb）"
            ));
        }
    };
    let n: u64 = num.parse().map_err(|_| format!("`{s}` の数が大きすぎる"))?;
    if n == 0 {
        return Err(format!("`{s}` は 0"));
    }
    n.checked_mul(mult)
        .ok_or_else(|| format!("`{s}` が大きすぎる"))
}

/// /proc/meminfo の MemTotal（バイト）。
pub fn parse_mem_total(meminfo: &str) -> Result<u64, String> {
    let line = meminfo
        .lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))
        .ok_or("/proc/meminfo に MemTotal が無い")?;
    let kb = line
        .trim()
        .strip_suffix("kB")
        .map(str::trim)
        .and_then(|n| n.parse::<u64>().ok())
        .ok_or_else(|| format!("/proc/meminfo の MemTotal が読めない: `{}`", line.trim()))?;
    kb.checked_mul(1024)
        .ok_or_else(|| "/proc/meminfo の MemTotal が大きすぎる".into())
}

/// 起動時に確かめたメモリ予算。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryBudget {
    /// 予算（GiB）
    pub budget_gib: u32,
    /// permit の総数（予算 GiB × 8）
    pub permits: u32,
    /// sandbox の fileId 用の /dev/shm（バイト）
    pub shm_bytes: u64,
    /// ホストの MemTotal（バイト）
    pub mem_total: u64,
    /// 安全上限 floor((MemTotal − shm − 2 GiB) / GiB)
    pub safe_max_gib: u64,
    pub slots: usize,
}

impl MemoryBudget {
    /// 予算を確かめる。欠落、下限未満、安全上限超過、permit の数の範囲外を拒否する。
    pub fn check(
        budget_gib: Option<u32>,
        shm_size: Option<&str>,
        mem_total: u64,
        slots: usize,
    ) -> Result<Self, String> {
        let budget_gib = budget_gib.ok_or(
            "メモリ予算が無い（MOFE_WORKER_MEMORY_BUDGET_GIB か worker.toml の [worker] memory_budget_gib）",
        )?;
        let shm_size = shm_size.filter(|s| !s.trim().is_empty()).ok_or(
            "sandbox の shm の大きさが無い（MOFE_WORKER_SANDBOX_SHM_SIZE か worker.toml の [worker] sandbox_shm_size。sandbox の shm_size と同じ値）",
        )?;
        let shm_bytes =
            parse_docker_size(shm_size).map_err(|e| format!("sandbox の shm の大きさ: {e}"))?;
        let min = min_budget_gib();
        if budget_gib < min {
            return Err(format!(
                "メモリ予算 {budget_gib} GiB は下限 {min} GiB（上限 {MEMORY_LIMIT_MB_MAX} MB のインタラクティブの問題 {} permit）より小さい",
                max_job_permits()
            ));
        }
        let safe_max_gib = mem_total
            .saturating_sub(shm_bytes)
            .saturating_sub(HOST_RESERVE)
            / GIB;
        if u64::from(budget_gib) > safe_max_gib {
            return Err(format!(
                "メモリ予算 {budget_gib} GiB が安全上限 {safe_max_gib} GiB を超える（floor((MemTotal {} MiB − shm {} MiB − 2 GiB) / GiB)）",
                mem_total / MIB,
                shm_bytes / MIB
            ));
        }
        let permits = budget_gib
            .checked_mul(PERMITS_PER_GIB)
            .filter(|&p| usize::try_from(p).is_ok_and(|p| p <= Semaphore::MAX_PERMITS))
            .ok_or_else(|| format!("メモリ予算 {budget_gib} GiB が大きすぎる"))?;
        Ok(Self {
            budget_gib,
            permits,
            shm_bytes,
            mem_total,
            safe_max_gib,
            slots,
        })
    }

    /// 設定と /proc/meminfo から確かめる（`run` と `shadow` の起動時）。
    pub fn from_config(config: &crate::config::WorkerConfig, slots: usize) -> anyhow::Result<Self> {
        let meminfo =
            std::fs::read_to_string("/proc/meminfo").context("/proc/meminfo を読めない")?;
        let mem_total = parse_mem_total(&meminfo).map_err(anyhow::Error::msg)?;
        let budget = Self::check(
            config.memory_budget_gib,
            config.sandbox_shm_size.as_deref(),
            mem_total,
            slots,
        )
        .map_err(anyhow::Error::msg)?;
        budget.log();
        Ok(budget)
    }

    /// 既定の問題（1024 MB、16 permit）を同時にいくつジャッジできるか: min(slots, 総 permit ÷ 16)。
    pub fn default_parallelism(&self) -> usize {
        let by_memory = usize::try_from(self.permits / MIN_JOB_PERMITS).unwrap_or(usize::MAX);
        self.slots.min(by_memory)
    }

    fn log(&self) {
        let parallel = self.default_parallelism();
        tracing::info!(
            mem_total_mib = self.mem_total / MIB,
            shm_mib = self.shm_bytes / MIB,
            budget_gib = self.budget_gib,
            safe_max_gib = self.safe_max_gib,
            permits = self.permits,
            slots = self.slots,
            default_parallelism = parallel,
            "メモリ予算"
        );
        if parallel < self.slots {
            tracing::warn!(
                slots = self.slots,
                default_parallelism = parallel,
                "メモリ予算が足りず、既定の問題でも全 slot を使えない"
            );
        }
    }
}

/// 全 slot で共有するメモリの予約。
#[derive(Debug, Clone)]
pub struct MemoryGate {
    sem: Arc<Semaphore>,
    total: u32,
}

impl MemoryGate {
    pub fn new(total: u32) -> Self {
        Self {
            sem: Arc::new(Semaphore::new(total as usize)),
            total,
        }
    }

    pub fn total(&self) -> u32 {
        self.total
    }

    /// 今空いている permit の数。
    pub fn available(&self) -> usize {
        self.sem.available_permits()
    }

    /// `n` permit を一括で予約する。空くまで待つ。待っている間に lease を失うか worker を止めたらやめる
    /// （LostLease は [`JudgeError::LostLease`]、Shutdown は Retry）。返したガードを捨てると返る。
    /// `id` はログに出すジョブの ID（提出かコードテスト）。
    pub async fn reserve(
        &self,
        n: u32,
        id: i64,
        cancel: &Cancel,
    ) -> Result<OwnedSemaphorePermit, JudgeError> {
        if n > self.total {
            return Err(JudgeError::Fatal(format!(
                "メモリの予約 {n} permit が予算の {} permit を超える",
                self.total
            )));
        }
        cancel.check()?;
        let started = Instant::now();
        let permit = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                return Err(cancel
                    .check()
                    .err()
                    .unwrap_or_else(|| JudgeError::Retry("予約を取り消した".into())));
            }
            p = self.sem.clone().acquire_many_owned(n) => {
                p.map_err(|_| JudgeError::Retry("メモリの予約が閉じられた".into()))?
            }
        };
        // 取った直後に取り消されていたら、すぐ返す。
        cancel.check()?;
        tracing::info!(
            id,
            memory_wait_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            permits = n,
            available = self.available(),
            total = self.total,
            "メモリを予約した"
        );
        Ok(permit)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::judge::runner::CancelReason;
    use crate::lang::request::DEFAULT_MEMORY_LIMIT;

    #[test]
    fn permits_per_job() {
        assert_eq!(PERMITS_PER_GIB, 8);
        assert_eq!(MIN_JOB_PERMITS, 16);
        assert_eq!(INTERACTOR_PERMITS, 8);
        let mb = |m| memory_limit_from_mb(m).unwrap();
        // 通常（checker 付き）: max(16, n)
        assert_eq!(permits_for(mb(512), false), 16);
        assert_eq!(permits_for(DEFAULT_MEMORY_LIMIT, false), 16);
        assert_eq!(permits_for(mb(2048), false), 16);
        assert_eq!(permits_for(mb(2176), false), 17);
        assert_eq!(permits_for(mb(3072), false), 24, "通常の最大");
        // インタラクティブ: max(16, n + 8)
        assert_eq!(permits_for(mb(512), true), 16);
        assert_eq!(permits_for(DEFAULT_MEMORY_LIMIT, true), 16);
        assert_eq!(permits_for(mb(1152), true), 17);
        assert_eq!(permits_for(mb(3072), true), 32, "対話の最大");
        // コードテスト
        assert_eq!(code_test_permits(), 16);
        assert_eq!(max_job_permits(), 32);
        assert_eq!(min_budget_gib(), 4);
        // 1024 MB（1,024,000 KiB）は 128 MiB の 7.8 個ぶんなので 8
        assert_eq!(DEFAULT_MEMORY_LIMIT.div_ceil(PERMIT_BYTES), 8);
    }

    #[test]
    fn docker_sizes() {
        assert_eq!(parse_docker_size("1g"), Ok(GIB));
        assert_eq!(parse_docker_size("896m"), Ok(896 * MIB));
        assert_eq!(parse_docker_size("1gb"), Ok(GIB));
        assert_eq!(parse_docker_size("2gb"), Ok(2 * GIB));
        assert_eq!(parse_docker_size("2G"), Ok(2 * GIB));
        assert_eq!(parse_docker_size(" 512MB "), Ok(512 * MIB));
        assert_eq!(parse_docker_size("2"), Ok(2), "単位なしはバイト");
        assert_eq!(parse_docker_size("64k"), Ok(64 * 1024));
        for bad in [
            "",
            "0",
            "0g",
            "-1g",
            "1.5g",
            "1GiB",
            "g",
            "1t",
            "1 g",
            "99999999999999999999",
            "17179869184g",
        ] {
            assert!(parse_docker_size(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn mem_total() {
        let m = "MemTotal:        8130968 kB\nMemFree:  1 kB\n";
        assert_eq!(parse_mem_total(m), Ok(8_130_968 * 1024));
        assert!(parse_mem_total("MemFree: 1 kB\n").is_err());
        assert!(parse_mem_total("MemTotal: x kB\n").is_err());
    }

    /// 常駐（8 GB、slot 1、shm 1g、予算 4）とコンテスト（32 GB、slot 7、shm 2g、予算 24）。
    #[test]
    fn standard_budgets_pass() {
        // GCE の e2-standard-2（8 GB）の MemTotal は 8 GiB より少し小さい
        let b = MemoryBudget::check(Some(4), Some("1g"), 8_130_968 * 1024, 1).unwrap();
        assert_eq!((b.permits, b.safe_max_gib), (32, 4));
        assert_eq!(b.default_parallelism(), 1);
        let b = MemoryBudget::check(Some(24), Some("2g"), 32_871_000 * 1024, 7).unwrap();
        assert_eq!((b.permits, b.safe_max_gib), (192, 27));
        assert_eq!(b.default_parallelism(), 7);
        // 予算が少ないと全 slot は使えない（起動はする）
        let b = MemoryBudget::check(Some(4), Some("2g"), 32 * GIB, 7).unwrap();
        assert_eq!(b.default_parallelism(), 2);
    }

    #[test]
    fn bad_budgets_are_rejected() {
        let check = |b, s, total| MemoryBudget::check(b, s, total, 1).unwrap_err();
        assert!(check(None, Some("1g"), 8 * GIB).contains("メモリ予算が無い"));
        assert!(check(Some(4), None, 8 * GIB).contains("shm の大きさが無い"));
        assert!(check(Some(4), Some(""), 8 * GIB).contains("shm の大きさが無い"));
        assert!(check(Some(4), Some("1.5g"), 8 * GIB).contains("shm の大きさ"));
        assert!(check(Some(3), Some("1g"), 8 * GIB).contains("下限 4 GiB"));
        assert!(MemoryBudget::check(Some(5), Some("1g"), 8 * GIB, 1).is_ok());
        assert!(check(Some(6), Some("1g"), 8 * GIB).contains("安全上限 5 GiB"));
        // MemTotal が shm と 2 GiB より小さい
        assert!(check(Some(4), Some("1g"), 2 * GIB).contains("安全上限 0 GiB"));
        // 乗算あふれ
        assert!(check(Some(u32::MAX), Some("1g"), u64::MAX).contains("大きすぎる"));
    }

    #[tokio::test]
    async fn reserve_and_release() {
        let gate = MemoryGate::new(32);
        let cancel = Cancel::default();
        let a = gate.reserve(24, 1, &cancel).await.unwrap();
        assert_eq!(gate.available(), 8);
        drop(a);
        assert_eq!(gate.available(), 32);
        assert!(matches!(
            gate.reserve(33, 1, &cancel).await,
            Err(JudgeError::Fatal(_))
        ));
    }

    /// 待っている間に lease を失ったら抜け、待っていた分は取らない。持っている分は返る。
    #[tokio::test]
    async fn lost_lease_while_waiting_returns_permits() {
        let gate = MemoryGate::new(32);
        let held = gate.reserve(24, 1, &Cancel::default()).await.unwrap();
        let cancel = Cancel::default();
        let waiter = tokio::spawn({
            let (gate, cancel) = (gate.clone(), cancel.clone());
            async move { gate.reserve(16, 1, &cancel).await.map(drop) }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!waiter.is_finished(), "空くまで待つ");
        cancel.cancel(CancelReason::LostLease);
        assert!(matches!(waiter.await.unwrap(), Err(JudgeError::LostLease)));
        assert_eq!(gate.available(), 8);
        drop(held);
        assert_eq!(gate.available(), 32);
    }

    /// 待っている間に止める合図が来たら Retry（やり直しに回す）。
    #[tokio::test]
    async fn shutdown_while_waiting_is_retry() {
        let gate = MemoryGate::new(32);
        let _held = gate.reserve(32, 1, &Cancel::default()).await.unwrap();
        let cancel = Cancel::default();
        let waiter = tokio::spawn({
            let (gate, cancel) = (gate.clone(), cancel.clone());
            async move { gate.reserve(16, 1, &cancel).await.map(drop) }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        cancel.cancel(CancelReason::Shutdown);
        // 後の理由で上書きしない
        cancel.cancel(CancelReason::LostLease);
        assert!(matches!(waiter.await.unwrap(), Err(JudgeError::Retry(_))));
        assert_eq!(cancel.reason(), Some(CancelReason::Shutdown));
    }

    /// 予約の前に取り消されていたら待たない（空いていても取らない）。
    #[tokio::test]
    async fn cancelled_before_reserve() {
        let gate = MemoryGate::new(32);
        let cancel = Cancel::default();
        cancel.cancel(CancelReason::LostLease);
        assert!(matches!(
            gate.reserve(16, 1, &cancel).await,
            Err(JudgeError::LostLease)
        ));
        assert_eq!(gate.available(), 32);
    }
}
