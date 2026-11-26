//! worker の設定。`/etc/mofe-judge/worker.toml`（`--config` で変更可）を読み、
//! 環境変数 `MOFE_*` で上書きする。ファイルが無ければ既定値を使う。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

pub const DEFAULT_PATH: &str = "/etc/mofe-judge/worker.toml";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub gojudge: GoJudgeConfig,
    pub db: DbConfig,
    pub gcs: GcsConfig,
    pub cache: CacheConfig,
    /// 判定に使う CPU コア（cpuSetLimit に渡す番号）。slot 1 つにつき 1 コア。
    pub slots: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GoJudgeConfig {
    pub url: String,
    pub auth_token: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DbConfig {
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GcsConfig {
    pub bucket: Option<String>,
    pub endpoint: Option<String>,
    pub credentials: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CacheConfig {
    pub dir: PathBuf,
    pub max_bytes: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            gojudge: GoJudgeConfig::default(),
            db: DbConfig::default(),
            gcs: GcsConfig::default(),
            cache: CacheConfig::default(),
            slots: vec![1],
        }
    }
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
            max_bytes: 20 * 1024 * 1024 * 1024,
        }
    }
}

impl Config {
    /// `path` を読み（無ければ既定値）、実際の環境変数で上書きする。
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
                "MOFE_GCS_BUCKET" => self.gcs.bucket = Some(value),
                "MOFE_GCS_ENDPOINT" => self.gcs.endpoint = Some(value),
                "MOFE_GCS_CREDENTIALS" => self.gcs.credentials = Some(value.into()),
                "MOFE_CACHE_DIR" => self.cache.dir = value.into(),
                "MOFE_CACHE_MAX_BYTES" => {
                    self.cache.max_bytes = value.parse().context("MOFE_CACHE_MAX_BYTES は整数")?
                }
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
[gcs]
bucket = "b"
endpoint = "http://fake-gcs:4443"
credentials = "/etc/mofe-judge/gcs.json"
[cache]
dir = "/c"
max_bytes = 100
"#,
        )
        .unwrap();
        assert_eq!(c.slots, vec![2, 3]);
        assert_eq!(c.gojudge.auth_token.as_deref(), Some("secret"));
        assert_eq!(c.db.url.as_deref(), Some("mysql://u:p@db/mofe"));
        assert_eq!(c.gcs.credentials, Some("/etc/mofe-judge/gcs.json".into()));
        assert_eq!(c.cache.max_bytes, 100);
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
            ("MOFE_UNKNOWN", "ignored"),
            ("PATH", "/bin"),
        ]))
        .unwrap();
        assert_eq!(c.gojudge.url, "http://y");
        assert_eq!(c.gojudge.auth_token.as_deref(), Some("t"));
        assert_eq!(c.db.url.as_deref(), Some("mysql://db"));
        assert_eq!(c.cache.max_bytes, 42);
        assert_eq!(c.slots, vec![1, 2, 3]);
    }

    #[test]
    fn bad_env_value_is_error() {
        let mut c = Config::default();
        assert!(c.apply_env(env(&[("MOFE_SLOTS", "a")])).is_err());
    }
}
