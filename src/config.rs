//! worker の設定。`/etc/mofe-judge/worker.toml`（`--config` で変更可）を読み、
//! 環境変数 `MOFE_*` で上書きする。ファイルが無ければデフォルト値を使う。

use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

pub const DEFAULT_PATH: &str = "/etc/mofe-judge/worker.toml";

/// worker の設定全体。フィールドは worker.toml の表（`[gojudge]`、`[db]` など）に対応する。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub gojudge: GoJudgeConfig,
    pub db: DbConfig,
    pub gcs: GcsConfig,
    pub cache: CacheConfig,
    pub worker: WorkerConfig,
    pub output: OutputConfig,
    pub notify: NotifyConfig,
    /// ジャッジに使う CPU コア（cpuSetLimit に渡す番号）。slot 1 つにつき 1 コア。
    /// 空なら thread_siblings_list から物理コアごとに1つ選ぶ（コア 0 の物理コアは除く）。
    pub slots: Vec<u32>,
}

/// デバッグ提出の出力の保存。保存先のバケットは `[gcs] output_bucket`。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OutputConfig {
    /// ストリーム1つにつき保存する上限（超えたら先頭だけ）。
    pub max_bytes: u64,
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            max_bytes: crate::judge::capture::DEFAULT_MAX_BYTES,
        }
    }
}

/// 通知。どれも空なら、その通知はしない。
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NotifyConfig {
    /// IE とジャッジ待ちの詰まりを送る Discord の webhook（シークレット）。
    pub discord_webhook: String,
    /// heartbeat のたびに GET する Healthchecks.io の ping の URL（サーバ1台に1つ）。
    pub healthcheck_url: String,
    /// 提出の画面へのリンクを作る（例 `https://mofecoder.com`）。空ならリンクを付けない。
    pub site_url: String,
    /// いちばん古いジャッジ待ち（WJ）がこれより長く待っていたら詰まりとして知らせる（分）。
    pub queue_stall_minutes: u64,
}

impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            discord_webhook: String::new(),
            healthcheck_url: String::new(),
            site_url: String::new(),
            queue_stall_minutes: 5,
        }
    }
}

/// webhook と ping の URL は `***` に伏せる（どちらも URL を知っていれば送れるため）。
impl fmt::Debug for NotifyConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mask = |s: &str| if s.is_empty() { "" } else { "***" };
        f.debug_struct("NotifyConfig")
            .field("discord_webhook", &mask(&self.discord_webhook))
            .field("healthcheck_url", &mask(&self.healthcheck_url))
            .field("site_url", &self.site_url)
            .field("queue_stall_minutes", &self.queue_stall_minutes)
            .finish()
    }
}

/// worker のイメージに同梱する languages.toml の場所。
pub const DEFAULT_LANGUAGES: &str = "/usr/local/share/mofe-judge/languages.toml";

/// `[worker]`: イメージのタグ、languages.toml の場所、旧ジャッジと並べて動かすか。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorkerConfig {
    /// judge_workers.image_tag に書く値（worker と sandbox のイメージのタグ）。
    pub image_tag: String,
    pub languages: PathBuf,
    /// 旧ジャッジと並べて動かすか。true なら、旧ジャッジがジャッジする言語
    /// （languages.toml の active な言語の alias）の提出を取らない。
    pub legacy_judge: bool,
    /// メモリ予算（GiB）。`run` と `shadow` では必須（[`crate::memory::MemoryBudget`]）。
    pub memory_budget_gib: Option<u32>,
    /// sandbox の fileId 用の /dev/shm の大きさ（compose の sandbox の `shm_size` と同じ表記、例 `1g`）。
    /// `run` と `shadow` では必須。予算の安全上限の計算に使う。
    pub sandbox_shm_size: Option<String>,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            image_tag: "dev".into(),
            languages: DEFAULT_LANGUAGES.into(),
            legacy_judge: false,
            memory_budget_gib: None,
            sandbox_shm_size: None,
        }
    }
}

/// `[gojudge]`: go-judge の URL と auth token（sandbox の `ES_AUTH_TOKEN` と同じ値）。
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GoJudgeConfig {
    pub url: String,
    pub auth_token: Option<String>,
}

/// auth_token は `***` に伏せる。
impl fmt::Debug for GoJudgeConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GoJudgeConfig")
            .field("url", &self.url)
            .field("auth_token", &self.auth_token.as_ref().map(|_| "***"))
            .finish()
    }
}

/// `[db]`: DB の URL と worker_id。
#[derive(Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DbConfig {
    pub url: Option<String>,
    /// `submissions.judge_worker` と `judge_workers.id` に書く値（64文字まで）。
    /// 無ければ [`DbConfig::resolve_worker_id`] が `<hostname>-<ULID>` を作る。
    pub worker_id: Option<String>,
}

/// url のパスワードは `***` に伏せる。
impl fmt::Debug for DbConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DbConfig")
            .field("url", &self.url.as_deref().map(mask_password))
            .field("worker_id", &self.worker_id)
            .finish()
    }
}

/// `scheme://user:password@host/…` のパスワードを `***` にする。
fn mask_password(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(authority_end);
    match authority.rsplit_once('@') {
        Some((userinfo, host)) => {
            let user = userinfo.split_once(':').map_or(userinfo, |(u, _)| u);
            let masked = if userinfo.contains(':') {
                format!("{user}:***")
            } else {
                user.to_string()
            };
            format!("{scheme}://{masked}@{host}{tail}")
        }
        None => url.to_string(),
    }
}

impl DbConfig {
    /// 設定された worker_id、無ければ `<hostname>-<ULID>`（起動時に1回だけ呼ぶ）。
    pub fn resolve_worker_id(&self) -> String {
        if let Some(id) = &self.worker_id {
            return id.clone();
        }
        let host = std::env::var("HOSTNAME")
            .ok()
            .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
            .map(|h| h.trim().to_string())
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| "worker".into());
        // ULID 26 文字と区切り 1 文字を除いた 37 文字まで。
        let host: String = host.chars().take(37).collect();
        format!("{host}-{}", ulid::Ulid::generate())
    }
}

pub const GCS_DEFAULT_ENDPOINT: &str = "https://storage.googleapis.com";

/// `[gcs]`: バケット、endpoint、サービスアカウントキー。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GcsConfig {
    /// 提出のソースと `checker_sources/…`。
    pub source_bucket: String,
    /// `<uuid>/input|output/<name>`。
    pub testcase_bucket: String,
    /// デバッグ提出の出力（`<submission_id>/<judge_token>/<testcase_id>/<stream>`）。
    /// 空なら出力を保存しない。
    pub output_bucket: String,
    /// デフォルト以外（fake-gcs-server など）なら認証しない。
    pub endpoint: String,
    /// サービスアカウントキー。無ければ gcp_auth のデフォルトの探し方に任せる。
    pub credentials: Option<PathBuf>,
}

impl Default for GcsConfig {
    fn default() -> Self {
        Self {
            source_bucket: "cafecoder-submit-source".into(),
            testcase_bucket: "cafecoder-testcase".into(),
            output_bucket: String::new(),
            endpoint: GCS_DEFAULT_ENDPOINT.into(),
            credentials: None,
        }
    }
}

/// `[cache]`: テストケースと判定用プログラムのキャッシュの場所と上限。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CacheConfig {
    /// worker から見たキャッシュの場所。
    pub dir: PathBuf,
    /// go-judge から見た同じ場所（`-src-prefix` で許した場所）。
    pub sandbox_dir: PathBuf,
    pub max_bytes: u64,
}

impl Default for GoJudgeConfig {
    fn default() -> Self {
        Self {
            url: "http://localhost:5050".into(),
            auth_token: None,
        }
    }
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            dir: "/var/lib/mofe-judge/cache".into(),
            sandbox_dir: "/cache".into(),
            max_bytes: 20 * 1024 * 1024 * 1024,
        }
    }
}

impl Config {
    /// `path` を読み（無ければデフォルト値）、実際の環境変数で上書きする。
    pub fn load(path: &Path) -> Result<Self> {
        Self::load_with_env(path, std::env::vars())
    }

    pub fn load_with_env(
        path: &Path,
        env: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Self> {
        let mut config = match std::fs::read_to_string(path) {
            Ok(text) => {
                Self::parse(&text).with_context(|| format!("{} を読めません", path.display()))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(e).with_context(|| format!("{} を開けません", path.display())),
        };
        config.apply_env(env)?;
        Ok(config)
    }

    pub fn parse(text: &str) -> Result<Self> {
        Ok(toml::from_str(text)?)
    }

    /// `MOFE_GOJUDGE_URL` などで上書きする。知らない `MOFE_*` は無視する。
    pub fn apply_env(&mut self, env: impl IntoIterator<Item = (String, String)>) -> Result<()> {
        for (key, value) in env {
            match key.as_str() {
                "MOFE_GOJUDGE_URL" => self.gojudge.url = value,
                "MOFE_GOJUDGE_AUTH_TOKEN" => self.gojudge.auth_token = Some(value),
                "MOFE_DB_URL" => self.db.url = Some(value),
                "MOFE_DB_WORKER_ID" => self.db.worker_id = Some(value),
                "MOFE_GCS_SOURCE_BUCKET" => self.gcs.source_bucket = value,
                "MOFE_GCS_TESTCASE_BUCKET" => self.gcs.testcase_bucket = value,
                "MOFE_GCS_OUTPUT_BUCKET" => self.gcs.output_bucket = value,
                "MOFE_OUTPUT_MAX_BYTES" => {
                    self.output.max_bytes = value.parse().context("MOFE_OUTPUT_MAX_BYTES は整数")?
                }
                "MOFE_GCS_ENDPOINT" => self.gcs.endpoint = value,
                "MOFE_GCS_CREDENTIALS" => self.gcs.credentials = Some(value.into()),
                "MOFE_CACHE_DIR" => self.cache.dir = value.into(),
                "MOFE_CACHE_SANDBOX_DIR" => self.cache.sandbox_dir = value.into(),
                "MOFE_CACHE_MAX_BYTES" => {
                    self.cache.max_bytes = value.parse().context("MOFE_CACHE_MAX_BYTES は整数")?
                }
                "MOFE_NOTIFY_DISCORD_WEBHOOK" => self.notify.discord_webhook = value,
                "MOFE_NOTIFY_HEALTHCHECK_URL" => self.notify.healthcheck_url = value,
                "MOFE_NOTIFY_SITE_URL" => self.notify.site_url = value,
                "MOFE_NOTIFY_QUEUE_STALL_MINUTES" => {
                    self.notify.queue_stall_minutes = value
                        .parse()
                        .context("MOFE_NOTIFY_QUEUE_STALL_MINUTES は整数")?
                }
                "MOFE_WORKER_IMAGE_TAG" => self.worker.image_tag = value,
                "MOFE_WORKER_LANGUAGES" => self.worker.languages = value.into(),
                "MOFE_WORKER_LEGACY_JUDGE" => {
                    self.worker.legacy_judge = value
                        .trim()
                        .parse()
                        .context("MOFE_WORKER_LEGACY_JUDGE は true か false")?
                }
                "MOFE_WORKER_MEMORY_BUDGET_GIB" => {
                    self.worker.memory_budget_gib = Some(
                        value
                            .trim()
                            .parse()
                            .context("MOFE_WORKER_MEMORY_BUDGET_GIB は整数（GiB）")?,
                    )
                }
                "MOFE_WORKER_SANDBOX_SHM_SIZE" => self.worker.sandbox_shm_size = Some(value),
                "MOFE_SLOTS" if value.trim().is_empty() => self.slots = vec![],
                "MOFE_SLOTS" => {
                    self.slots = value
                        .split(',')
                        .map(|s| s.trim().parse())
                        .collect::<Result<_, _>>()
                        .context("MOFE_SLOTS はコア番号のカンマ区切り")?
                }
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn debug_hides_secrets() {
        let mut c = Config::default();
        c.gojudge.auth_token = Some("tok-secret".into());
        c.db.url = Some("mysql://judge:p@ss:w0rd@db.example:3306/mofe?ssl-mode=required".into());
        c.notify.discord_webhook = "https://discord.com/api/webhooks/1/hook-secret".into();
        c.notify.healthcheck_url = "https://hc-ping.com/ping-secret".into();
        let s = format!("{c:?}");
        assert!(!s.contains("hook-secret"), "{s}");
        assert!(!s.contains("ping-secret"), "{s}");
        assert!(s.contains(r#"discord_webhook: "***""#), "{s}");
        assert!(!s.contains("tok-secret"), "{s}");
        assert!(!s.contains("w0rd"), "{s}");
        assert!(
            s.contains("mysql://judge:***@db.example:3306/mofe?ssl-mode=required"),
            "{s}"
        );
        assert!(s.contains(r#"auth_token: Some("***")"#), "{s}");
        assert!(s.contains("legacy_judge: false"), "{s}");
        assert_eq!(mask_password("mysql://root@h/db"), "mysql://root@h/db");
        assert_eq!(mask_password("not a url"), "not a url");
    }

    #[test]
    fn missing_file_gives_defaults() {
        let c = Config::load_with_env(Path::new("/no/such/worker.toml"), vec![]).unwrap();
        assert_eq!(c, Config::default());
        assert_eq!(c.gojudge.url, "http://localhost:5050");
    }

    #[test]
    fn parse_full_file() {
        let c = Config::parse(
            r#"
slots = [2, 3]
[gojudge]
url = "http://gojudge:5050"
auth_token = "secret"
[db]
url = "mysql://u:p@db/mofe"
worker_id = "w1"
[gcs]
source_bucket = "s"
testcase_bucket = "t"
output_bucket = "o"
endpoint = "http://fake-gcs:4443"
credentials = "/etc/mofe-judge/gcs.json"
[cache]
dir = "/c"
sandbox_dir = "/sc"
max_bytes = 100
[worker]
image_tag = "2611"
languages = "/l.toml"
legacy_judge = true
memory_budget_gib = 24
sandbox_shm_size = "2g"
[output]
max_bytes = 2048
[notify]
discord_webhook = "https://discord.example/hook"
healthcheck_url = "https://hc.example/ping"
site_url = "https://mofe.example"
queue_stall_minutes = 10
"#,
        )
        .unwrap();
        assert_eq!(c.slots, vec![2, 3]);
        assert_eq!(c.gojudge.auth_token.as_deref(), Some("secret"));
        assert_eq!(c.db.url.as_deref(), Some("mysql://u:p@db/mofe"));
        assert_eq!(c.db.worker_id.as_deref(), Some("w1"));
        assert_eq!(c.gcs.source_bucket, "s");
        assert_eq!(c.gcs.testcase_bucket, "t");
        assert_eq!(c.gcs.output_bucket, "o");
        assert_eq!(c.output.max_bytes, 2048);
        assert_eq!(c.notify.discord_webhook, "https://discord.example/hook");
        assert_eq!(c.notify.healthcheck_url, "https://hc.example/ping");
        assert_eq!(c.notify.site_url, "https://mofe.example");
        assert_eq!(c.notify.queue_stall_minutes, 10);
        assert_eq!(c.gcs.endpoint, "http://fake-gcs:4443");
        assert_eq!(c.gcs.credentials, Some("/etc/mofe-judge/gcs.json".into()));
        assert_eq!(c.cache.sandbox_dir, PathBuf::from("/sc"));
        assert_eq!(c.cache.max_bytes, 100);
        assert_eq!(c.worker.image_tag, "2611");
        assert_eq!(c.worker.languages, PathBuf::from("/l.toml"));
        assert!(c.worker.legacy_judge);
        assert_eq!(c.worker.memory_budget_gib, Some(24));
        assert_eq!(c.worker.sandbox_shm_size.as_deref(), Some("2g"));
    }

    #[test]
    fn partial_file_keeps_defaults() {
        let c = Config::parse("[gojudge]\nurl = \"http://x\"\n").unwrap();
        assert_eq!(c.gojudge.url, "http://x");
        assert_eq!(c.cache, CacheConfig::default());
    }

    #[test]
    fn unknown_field_is_error() {
        assert!(Config::parse("[gojudge]\nurll = \"x\"\n").is_err());
    }

    #[test]
    fn env_overrides_file() {
        let mut c = Config::parse("[gojudge]\nurl = \"http://x\"\n").unwrap();
        c.apply_env(env(&[
            ("MOFE_GOJUDGE_URL", "http://y"),
            ("MOFE_GOJUDGE_AUTH_TOKEN", "t"),
            ("MOFE_DB_URL", "mysql://db"),
            ("MOFE_CACHE_MAX_BYTES", "42"),
            ("MOFE_SLOTS", "1, 2,3"),
            ("MOFE_GCS_SOURCE_BUCKET", "src"),
            ("MOFE_GCS_TESTCASE_BUCKET", "tc"),
            ("MOFE_WORKER_IMAGE_TAG", "sha-1"),
            ("MOFE_WORKER_LANGUAGES", "/x.toml"),
            ("MOFE_WORKER_LEGACY_JUDGE", "true"),
            ("MOFE_WORKER_MEMORY_BUDGET_GIB", "4"),
            ("MOFE_WORKER_SANDBOX_SHM_SIZE", "1g"),
            ("MOFE_GCS_OUTPUT_BUCKET", "out"),
            ("MOFE_OUTPUT_MAX_BYTES", "4096"),
            ("MOFE_NOTIFY_DISCORD_WEBHOOK", "https://d/h"),
            ("MOFE_NOTIFY_HEALTHCHECK_URL", "https://h/p"),
            ("MOFE_NOTIFY_SITE_URL", "https://s"),
            ("MOFE_NOTIFY_QUEUE_STALL_MINUTES", "7"),
            ("MOFE_UNKNOWN", "ignored"),
            ("PATH", "/bin"),
        ]))
        .unwrap();
        assert_eq!(c.gojudge.url, "http://y");
        assert_eq!(c.gojudge.auth_token.as_deref(), Some("t"));
        assert_eq!(c.db.url.as_deref(), Some("mysql://db"));
        assert_eq!(c.cache.max_bytes, 42);
        assert_eq!(c.slots, vec![1, 2, 3]);
        assert_eq!(c.gcs.source_bucket, "src");
        assert_eq!(c.gcs.testcase_bucket, "tc");
        assert_eq!(c.worker.image_tag, "sha-1");
        assert_eq!(c.worker.languages, PathBuf::from("/x.toml"));
        assert!(c.worker.legacy_judge);
        assert_eq!(c.worker.memory_budget_gib, Some(4));
        assert_eq!(c.worker.sandbox_shm_size.as_deref(), Some("1g"));
        assert_eq!(c.gcs.output_bucket, "out");
        assert_eq!(c.output.max_bytes, 4096);
        assert_eq!(c.notify.discord_webhook, "https://d/h");
        assert_eq!(c.notify.healthcheck_url, "https://h/p");
        assert_eq!(c.notify.site_url, "https://s");
        assert_eq!(c.notify.queue_stall_minutes, 7);
        c.apply_env(env(&[("MOFE_SLOTS", "")])).unwrap();
        assert!(c.slots.is_empty());
    }

    #[test]
    fn gcs_defaults() {
        let g = GcsConfig::default();
        assert_eq!(g.source_bucket, "cafecoder-submit-source");
        assert_eq!(g.testcase_bucket, "cafecoder-testcase");
        assert_eq!(g.output_bucket, "", "デフォルトは保存しない");
        assert_eq!(OutputConfig::default().max_bytes, 1024 * 1024);
        let n = NotifyConfig::default();
        assert_eq!(
            (n.discord_webhook.as_str(), n.healthcheck_url.as_str()),
            ("", ""),
            "デフォルトは通知しない"
        );
        assert_eq!(n.queue_stall_minutes, 5);
        assert_eq!(g.endpoint, GCS_DEFAULT_ENDPOINT);
        assert!(
            !WorkerConfig::default().legacy_judge,
            "デフォルトは旧ジャッジと並べない"
        );
    }

    #[test]
    fn worker_id_default_fits_column() {
        let a = DbConfig::default().resolve_worker_id();
        let b = DbConfig::default().resolve_worker_id();
        assert_ne!(a, b);
        assert!(a.len() <= 64, "{a}");
        let fixed = DbConfig {
            worker_id: Some("x".into()),
            ..Default::default()
        };
        assert_eq!(fixed.resolve_worker_id(), "x");
    }

    #[test]
    fn bad_env_value_is_error() {
        let mut c = Config::default();
        assert!(c.apply_env(env(&[("MOFE_SLOTS", "a")])).is_err());
        assert!(
            c.apply_env(env(&[("MOFE_WORKER_LEGACY_JUDGE", "1")]))
                .is_err()
        );
        c.apply_env(env(&[("MOFE_WORKER_LEGACY_JUDGE", "false")]))
            .unwrap();
        assert!(!c.worker.legacy_judge);
        assert!(
            c.apply_env(env(&[("MOFE_WORKER_MEMORY_BUDGET_GIB", "4g")]))
                .is_err()
        );
        assert_eq!(WorkerConfig::default().memory_budget_gib, None);
    }
}
