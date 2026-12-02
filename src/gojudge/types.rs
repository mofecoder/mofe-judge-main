//! `/run` と `/version` の型。時間はナノ秒、メモリはバイト。

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// `POST /run` の本文。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub cmd: Vec<Cmd>,
    /// cmd 同士の fd をパイプでつなぐ（インタラクティブ）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pipe_mapping: Vec<PipeMap>,
}

/// `pipeMapping` の要素。`in` の cmd の fd に書いたものが、`out` の cmd の fd から読める。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PipeMap {
    pub r#in: PipeIndex,
    pub out: PipeIndex,
}

/// `pipeMapping` の片側（cmd の添字と fd）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipeIndex {
    /// cmd の添字
    pub index: usize,
    pub fd: u32,
}

impl PipeMap {
    /// `from` の stdout を `to` の stdin につなぐ。
    pub fn stdout_to_stdin(from: usize, to: usize) -> Self {
        Self {
            r#in: PipeIndex { index: from, fd: 1 },
            out: PipeIndex { index: to, fd: 0 },
        }
    }
}

/// `/run` で動かすコマンド1つ（args、env、files、制限、copyIn と copyOut）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cmd {
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<String>,
    /// stdin, stdout, stderr の順。パイプにつなぐ fd は None（null）。
    pub files: Vec<Option<CmdFile>>,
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
    /// copyOut するファイル1つの上限（バイト）。超えると status が File Error になり、
    /// `fileError` に `CopyOutSizeExceeded`（gojudge-facts.md の「インタラクティブ」）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_out_max: Option<u64>,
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
    /// Collector（stdout / stderr を集める）。`max` を超えると status は Output Limit Exceeded
    /// になる（プロセスは止めない）。`pipe` が true ならパイプで読み、`max` を超えたぶんは捨てる。
    /// false ならサンドボックスの中のファイルに全部書かれ、その量はメモリにも数えられる。
    Collector {
        name: String,
        max: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pipe: bool,
    },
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
            pipe: false,
        }
    }
    /// パイプで読む collector（`max` を超えたぶんは捨てる）。
    pub fn pipe_collector(name: impl Into<String>, max: u64) -> Self {
        Self::Collector {
            name: name.into(),
            max,
            pipe: true,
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
    #[serde(default, deserialize_with = "null_as_default")]
    pub files: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub file_ids: BTreeMap<String, String>,
    /// copyOut できなかったファイルや、上限を超えた collector（null のこともある）。
    #[serde(default, deserialize_with = "null_as_default")]
    pub file_error: Vec<FileError>,
}

/// `fileError` の要素。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FileError {
    pub name: String,
    /// `CollectSizeExceeded`、`CopyOutOpen` など
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub message: Option<String>,
}

fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

impl RunResult {
    /// 上限（`max`）を超えた collector の名前。
    pub fn exceeded_collectors(&self) -> impl Iterator<Item = &str> {
        self.file_error
            .iter()
            .filter(|e| e.kind == "CollectSizeExceeded")
            .map(|e| e.name.as_str())
    }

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
    DangerousSyscall,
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
            Self::DangerousSyscall => "Dangerous Syscall",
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
            "Dangerous Syscall" => Self::DangerousSyscall,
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
