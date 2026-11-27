//! worker の常駐ループ（`run` サブコマンド）。
//!
//! slot ごとに「コアを取る → accepting を確かめる → 確保 → パイプライン」を繰り返す。
//! 別のタスクで heartbeat（30 秒ごと）とキャッシュの evict（判定の合間）を行う。

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use tokio::sync::{RwLock, watch};

use crate::config::Config;
use crate::db::{AcquireOutcome, Db, DbError, WorkerInfo};
use crate::gojudge::{Client, CmdFile, Status};
use crate::judge::pipeline::{JobOutcome, Judge, Slot, judge_submission};
use crate::judge::program;
use crate::judge::runner::{Cancel, Runner};
use crate::lang::LanguagesFile;
use crate::lang::request::{self, DEFAULT_MEMORY_LIMIT, RunLimits};
use crate::slot::{CorePool, cpu_set, detect_slots};
use crate::storage::{Cache, Gcs, OutputStore};

pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);
/// 取れるジョブが無いときの待ち（今と同じ 1 秒）。
const IDLE_WAIT: Duration = Duration::from_secs(1);
/// accepting が false のときや DB のエラーのときの待ち。
const PAUSE_WAIT: Duration = Duration::from_secs(5);
/// evict を試す最短の間隔と、判定が続いていても必ず行う間隔。
const EVICT_MIN_INTERVAL: Duration = Duration::from_secs(60);
const EVICT_FORCE_INTERVAL: Duration = Duration::from_secs(600);
/// 起動時ベンチマークに使う言語とプログラム。
const BENCH_LANG: &str = "cpp23";
const BENCH_SOURCE: &str = include_str!("bench.cpp");

/// 確保の順番（①-3）。S10 で「コードテスト → 回収 → 通常」にする。
pub async fn next_job(db: &Db) -> Result<AcquireOutcome, DbError> {
    db.acquire().await
}

pub async fn run(config: Config) -> Result<()> {
    let languages = LanguagesFile::load_checked(&config.worker.languages)?;
    let testlib = languages
        .testlib
        .clone()
        .with_context(|| format!("{}: [testlib] が無い", config.worker.languages.display()))?;
    let slots = if config.slots.is_empty() {
        detect_slots(Path::new("/sys/devices/system/cpu"))
            .context("slot に使うコアを選べない（MOFE_SLOTS で指定できる）")?
    } else {
        config.slots.clone()
    };
    if slots.is_empty() {
        bail!("slot に使えるコアが無い（コア 0 の物理コアは使わない。MOFE_SLOTS で指定できる）");
    }
    let db_url = config
        .db
        .url
        .clone()
        .context("DB の URL（MOFE_DB_URL）が無い")?;
    let worker_id = config.db.resolve_worker_id();
    let db = Db::connect(&db_url, worker_id.clone(), slots.len() as u32 * 2 + 4).await?;
    let gcs = Gcs::new(&config.gcs).await?;
    let outputs = OutputStore::new(&config.gcs).await?;
    match &outputs {
        Some(o) => tracing::info!(
            bucket = o.bucket(),
            max_bytes = config.output.max_bytes,
            "デバッグ提出の出力を保存する"
        ),
        None => tracing::info!("出力のバケットが無いので、デバッグ提出の出力は保存しない"),
    }
    let cache = Cache::new(&config.cache.dir, &config.cache.sandbox_dir);
    let client = Client::new(&config.gojudge.url, config.gojudge.auth_token.clone());
    wait_for_gojudge(&client).await?;

    let toolchain = {
        let runner = Runner::new(client.clone(), Cancel::default());
        let v = program::toolchain_version(&runner, &testlib, Some(&cpu_set(&slots[..1]))).await;
        runner.cleanup().await;
        v?
    };
    let info = WorkerInfo {
        hostname: hostname(),
        image_tag: config.worker.image_tag.clone(),
        cpu_model: cpu_model(),
        slots: slots.len() as i32,
    };
    db.register_worker(&info).await?;
    tracing::info!(
        worker_id,
        ?slots,
        toolchain,
        image_tag = info.image_tag,
        "worker を起動した"
    );

    let judge = Arc::new(Judge {
        client,
        db,
        gcs,
        cache,
        languages,
        testlib,
        toolchain,
        source_bucket: config.gcs.source_bucket.clone(),
        testcase_bucket: config.gcs.testcase_bucket.clone(),
        outputs,
        output_max_bytes: config.output.max_bytes,
    });

    match bench(&judge, &slots).await {
        Ok(ms) => {
            tracing::info!(bench_ms = ms, "起動時ベンチマーク");
            judge.db.set_bench_ms(ms).await?;
        }
        Err(e) => tracing::warn!("起動時ベンチマークに失敗した（bench_ms は NULL のまま）: {e:#}"),
    }

    let (shutdown_tx, shutdown) = watch::channel(false);
    tokio::spawn(wait_for_signal(shutdown_tx));
    let accepting = Arc::new(AtomicBool::new(true));
    let heartbeat_task = tokio::spawn(heartbeat(
        judge.clone(),
        info,
        accepting.clone(),
        shutdown.clone(),
    ));
    let evictor = Arc::new(Evictor::new(config.cache.max_bytes));
    let evict_task = tokio::spawn(evict_periodically(
        judge.clone(),
        evictor.clone(),
        shutdown.clone(),
    ));

    let pool = CorePool::new(slots.iter().copied());
    let mut tasks = tokio::task::JoinSet::new();
    for _ in &slots {
        tasks.spawn(slot_loop(
            judge.clone(),
            pool.clone(),
            accepting.clone(),
            evictor.clone(),
            shutdown.clone(),
        ));
    }
    tasks.join_all().await;
    heartbeat_task.abort();
    evict_task.abort();
    tracing::info!("worker を止めた");
    Ok(())
}

async fn wait_for_gojudge(client: &Client) -> Result<()> {
    let mut last = None;
    for _ in 0..60 {
        match client.version().await {
            Ok(v) => {
                tracing::info!(version = v.build_version, "go-judge に接続した");
                return Ok(());
            }
            Err(e) => last = Some(e),
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    bail!(
        "go-judge に接続できない: {}",
        last.map(|e| e.to_string()).unwrap_or_default()
    )
}

async fn wait_for_signal(tx: watch::Sender<bool>) {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).expect("SIGTERM");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("止める合図を受けた。判定中の提出はやり直しに回す");
    let _ = tx.send(true);
}

/// `shutdown` が来るか `d` が経つまで待つ。shutdown なら true。
async fn sleep_or_shutdown(d: Duration, shutdown: &mut watch::Receiver<bool>) -> bool {
    if *shutdown.borrow() {
        return true;
    }
    tokio::select! {
        _ = tokio::time::sleep(d) => *shutdown.borrow(),
        _ = shutdown.changed() => true,
    }
}

async fn slot_loop(
    judge: Arc<Judge>,
    pool: Arc<CorePool>,
    accepting: Arc<AtomicBool>,
    evictor: Arc<Evictor>,
    mut shutdown: watch::Receiver<bool>,
) {
    loop {
        if *shutdown.borrow() {
            return;
        }
        let core = tokio::select! {
            c = pool.acquire() => c,
            _ = shutdown.changed() => continue,
        };
        if !accepting.load(Ordering::Relaxed) {
            drop(core);
            if sleep_or_shutdown(PAUSE_WAIT, &mut shutdown).await {
                return;
            }
            continue;
        }
        let gate = evictor.gate.read().await;
        let wait = match next_job(&judge.db).await {
            Ok(AcquireOutcome::Acquired(job)) => {
                let id = job.lease.id;
                let started = Instant::now();
                let slot = Slot {
                    core: core.core(),
                    pool: &pool,
                };
                let outcome = judge_submission(&judge, slot, job, shutdown.clone()).await;
                let elapsed_ms = started.elapsed().as_millis();
                match &outcome {
                    JobOutcome::Released => {
                        tracing::info!(id, core = core.core(), elapsed_ms, "判定した")
                    }
                    o => tracing::warn!(
                        id,
                        core = core.core(),
                        elapsed_ms,
                        ?o,
                        "判定を終えられなかった"
                    ),
                }
                None
            }
            Ok(AcquireOutcome::GaveUp { .. }) => None,
            Ok(AcquireOutcome::Empty) => Some(IDLE_WAIT),
            Err(e) => {
                tracing::warn!("ジョブを確保できない: {e}");
                Some(PAUSE_WAIT)
            }
        };
        drop(gate);
        drop(core);
        evictor.try_evict(&judge.cache).await;
        if let Some(d) = wait
            && sleep_or_shutdown(d, &mut shutdown).await
        {
            return;
        }
    }
}

async fn heartbeat(
    judge: Arc<Judge>,
    info: WorkerInfo,
    accepting: Arc<AtomicBool>,
    mut shutdown: watch::Receiver<bool>,
) {
    loop {
        if sleep_or_shutdown(HEARTBEAT_INTERVAL, &mut shutdown).await {
            return;
        }
        match judge.db.heartbeat().await {
            Ok(a) => {
                if a != accepting.swap(a, Ordering::Relaxed) {
                    tracing::info!(accepting = a, "accepting が変わった");
                }
            }
            Err(DbError::Data(m)) => {
                tracing::warn!("{m}。登録し直す");
                if let Err(e) = judge.db.register_worker(&info).await {
                    tracing::warn!("judge_workers に登録できない: {e}");
                }
            }
            Err(e) => tracing::warn!("heartbeat を書けない: {e}"),
        }
    }
}

/// キャッシュの evict は判定の合間に行う（S6 の申し送り: 使用中のファイルを消さないため）。
/// 判定は `gate` を読み取りで持ち、evict は書き込みで持つ。
struct Evictor {
    gate: RwLock<()>,
    max_bytes: u64,
    last: Mutex<Instant>,
}

impl Evictor {
    fn new(max_bytes: u64) -> Self {
        Self {
            gate: RwLock::new(()),
            max_bytes,
            last: Mutex::new(Instant::now()),
        }
    }

    /// 判定の後に呼ぶ。他の slot が判定中なら何もしない。
    async fn try_evict(&self, cache: &Cache) {
        if self.last.lock().expect("last").elapsed() < EVICT_MIN_INTERVAL {
            return;
        }
        if let Ok(_w) = self.gate.try_write() {
            self.evict(cache).await;
        }
    }

    /// 判定が続いて合間が無いときも、ときどき（他の判定が終わるのを待って）行う。
    async fn force_evict(&self, cache: &Cache) {
        if self.last.lock().expect("last").elapsed() < EVICT_FORCE_INTERVAL {
            return;
        }
        let _w = self.gate.write().await;
        self.evict(cache).await;
    }

    async fn evict(&self, cache: &Cache) {
        *self.last.lock().expect("last") = Instant::now();
        let dir = cache.dir().to_path_buf();
        let max = self.max_bytes;
        let r = tokio::task::spawn_blocking(move || Cache::new(dir, "").evict(max)).await;
        match r {
            Ok(Ok(0)) => {}
            Ok(Ok(n)) => tracing::info!(bytes = n, "キャッシュを消した"),
            Ok(Err(e)) => tracing::warn!("キャッシュを消せない: {e}"),
            Err(e) => tracing::warn!("evict のタスク: {e}"),
        }
    }
}

async fn evict_periodically(
    judge: Arc<Judge>,
    evictor: Arc<Evictor>,
    mut shutdown: watch::Receiver<bool>,
) {
    loop {
        if sleep_or_shutdown(EVICT_MIN_INTERVAL, &mut shutdown).await {
            return;
        }
        evictor.force_evict(&judge.cache).await;
    }
}

/// 起動時ベンチマーク: cpp23 の固定プログラムを各 slot で動かし、最大の時間（ms）を返す。
pub async fn bench(judge: &Judge, slots: &[u32]) -> Result<i32> {
    let lang = judge
        .languages
        .find(BENCH_LANG)
        .with_context(|| format!("言語 {BENCH_LANG} が無い"))?;
    let runner = Runner::new(judge.client.clone(), Cancel::default());
    let result = async {
        let req = request::compile(lang, BENCH_SOURCE, Some(&cpu_set(&slots[..1])), 1)
            .context("ベンチマークの言語にコンパイルが無い")?;
        let compiled = runner
            .run(&req)
            .await?
            .into_iter()
            .next()
            .context("結果が空")?;
        if compiled.status != Status::Accepted {
            bail!(
                "コンパイルに失敗した: {} {:?}",
                compiled.status,
                compiled.files.get("stderr")
            );
        }
        let copy_in = request::run_copy_in(lang, BENCH_SOURCE, &compiled.file_ids);
        let limits = RunLimits {
            time_limit_ms: 10_000,
            memory_limit: DEFAULT_MEMORY_LIMIT,
        };
        let mut times: BTreeMap<u32, i32> = BTreeMap::new();
        for &core in slots {
            let req = request::run(
                lang,
                CmdFile::content(""),
                copy_in.clone(),
                limits,
                Some(&cpu_set(&[core])),
            );
            let r = runner
                .run(&req)
                .await?
                .into_iter()
                .next()
                .context("結果が空")?;
            if r.status != Status::Accepted {
                bail!("コア {core} で失敗した: {}", r.status);
            }
            times.insert(core, (r.judge_time() / 1_000_000) as i32);
        }
        tracing::info!(?times, "コアごとのベンチマーク（ms）");
        Ok(times.values().copied().max().unwrap_or(0))
    }
    .await;
    runner.cleanup().await;
    result
}

fn hostname() -> String {
    std::env::var("HOSTNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

fn cpu_model() -> Option<String> {
    let text = std::fs::read_to_string("/proc/cpuinfo").ok()?;
    text.lines()
        .find(|l| l.starts_with("model name"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().to_string())
}
