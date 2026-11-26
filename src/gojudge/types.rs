//! `/run` と `/version` の型（詳細設計 ②-3）。時間はナノ秒、メモリはバイト。

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// `POST /run` の本文。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub cmd: Vec<Cmd>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cmd {
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<String>,
    /// stdin, stdout, stderr の順。
    pub files: Vec<CmdFile>,
    pub cpu_limit: u64,
    pub clock_limit: u64,
    pub memory_limit: u64,
    pub stack_limit: u64,
    pub proc_limit: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_set_limit: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub copy_in: BTreeMap<String, CmdFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copy_out: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copy_out_cached: Vec<String>,
}

/// `files` と `copyIn` の要素。go-judge は持っているキーで種類を見分ける。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CmdFile {
    /// MemoryFile
    Content { content: String },
    /// LocalFile（go-judge のファイルシステム上のパス）
    Src { src: String },
    /// PreparedFile（file store の id）
    FileId {
        #[serde(rename = "fileId")]
        file_id: String,
    },
    /// Collector（stdout / stderr を集める）
    Collector { name: String, max: u64 },
}

impl CmdFile {
    pub fn content(s: impl Into<String>) -> Self {
        Self::Content { content: s.into() }
    }
    pub fn src(s: impl Into<String>) -> Self {
        Self::Src { src: s.into() }
    }
    pub fn file_id(s: impl Into<String>) -> Self {
        Self::FileId { file_id: s.into() }
    }
    pub fn collector(name: impl Into<String>, max: u64) -> Self {
        Self::Collector {
            name: name.into(),
            max,
        }
    }
}

/// `/run` が返す配列の要素。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunResult {
    pub status: Status,
    #[serde(default)]
    pub exit_status: i64,
    #[serde(default)]
    pub error: Option<String>,
    /// CPU 時間（ns）
    #[serde(default)]
    pub time: u64,
    /// wall 時間（ns）
    #[serde(default)]
    pub run_time: u64,
    /// バイト
    #[serde(default)]
    pub memory: u64,
    #[serde(default)]
    pub proc_peak: Option<u64>,
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    #[serde(default)]
    pub file_ids: BTreeMap<String, String>,
}

impl RunResult {
    /// 判定と表示に使う時間（D4: max(time, runTime)）。
    pub fn judge_time(&self) -> u64 {
        self.time.max(self.run_time)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Status {
    Accepted,
    MemoryLimitExceeded,
    TimeLimitExceeded,
    OutputLimitExceeded,
    FileError,
    NonzeroExitStatus,
    Signalled,
    InternalError,
    Unknown(String),
}

impl Status {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Accepted => "Accepted",
            Self::MemoryLimitExceeded => "Memory Limit Exceeded",
            Self::TimeLimitExceeded => "Time Limit Exceeded",
            Self::OutputLimitExceeded => "Output Limit Exceeded",
            Self::FileError => "File Error",
            Self::NonzeroExitStatus => "Nonzero Exit Status",
            Self::Signalled => "Signalled",
            Self::InternalError => "Internal Error",
            Self::Unknown(s) => s,
        }
    }
}

impl From<&str> for Status {
    fn from(s: &str) -> Self {
        match s {
            "Accepted" => Self::Accepted,
            "Memory Limit Exceeded" => Self::MemoryLimitExceeded,
            "Time Limit Exceeded" => Self::TimeLimitExceeded,
            "Output Limit Exceeded" => Self::OutputLimitExceeded,
            "File Error" => Self::FileError,
            "Nonzero Exit Status" => Self::NonzeroExitStatus,
            "Signalled" => Self::Signalled,
            "Internal Error" => Self::InternalError,
            other => Self::Unknown(other.to_string()),
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Status {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ok(Status::from(s.as_str()))
    }
}

impl Serialize for Status {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

/// `GET /version`
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub build_version: String,
    #[serde(default)]
    pub go_version: Option<String>,
    #[serde(default)]
    pub os: Option<String>,
    #[serde(default)]
    pub platform: Option<String>,
    /// 機能フラグ（copyOutOptional、procPeak など）
    #[serde(flatten)]
    pub features: BTreeMap<String, serde_json::Value>,
}
