//! デバッグ提出の出力の保存。
//!
//! worker は役割（writer など）を知らず、提出の列 `submissions.output_capture` の値だけに従う。
//! どのストリームを保存するかを [`Capture`] にし、判定方式が [`Captured`] を集め、
//! 書き先（`Reporter`）が保存してから testcase_results に書く。

use std::collections::BTreeMap;

use bytes::Bytes;
use serde::Serialize;

use crate::text::truncate_bytes;

/// 保存するストリーム。名前は GCS のオブジェクト名と `testcase_results.outputs` のキーに使う。
/// インタラクティブでは `user_stdout` と checker のストリームは無く、`interactor_stdout` は
/// interactor の tout（out.txt。interactor の本当の stdout は提出へのパイプなので取れない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stream {
    UserStdout,
    UserStderr,
    CheckerStdout,
    CheckerStderr,
    InteractorStdout,
    InteractorStderr,
}

impl Stream {
    pub const ALL: [Stream; 6] = [
        Self::UserStdout,
        Self::UserStderr,
        Self::CheckerStdout,
        Self::CheckerStderr,
        Self::InteractorStdout,
        Self::InteractorStderr,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::UserStdout => "user_stdout",
            Self::UserStderr => "user_stderr",
            Self::CheckerStdout => "checker_stdout",
            Self::CheckerStderr => "checker_stderr",
            Self::InteractorStdout => "interactor_stdout",
            Self::InteractorStderr => "interactor_stderr",
        }
    }
}

/// 保存の上限のデフォルト値（ストリーム1つにつき 1 MiB）。
pub const DEFAULT_MAX_BYTES: u64 = 1024 * 1024;

/// どのストリームを、何バイトまで保存するか。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capture {
    streams: Vec<Stream>,
    max_bytes: u64,
}

impl Default for Capture {
    fn default() -> Self {
        Self::none()
    }
}

impl Capture {
    /// 何も保存しない（通常の提出、出力バケットが無いとき）。
    pub fn none() -> Self {
        Self {
            streams: Vec::new(),
            max_bytes: 0,
        }
    }

    /// すべてのストリームを保存する（`output_capture = 'all'`）。
    pub fn all(max_bytes: u64) -> Self {
        Self {
            streams: Stream::ALL.to_vec(),
            max_bytes,
        }
    }

    /// `submissions.output_capture` の値から作る。NULL は保存しない。未知の値も保存せず warn を出す
    /// （Rails が新しい値を足したのに worker が古いとき）。
    pub fn from_column(value: Option<&str>, max_bytes: u64) -> Self {
        match value {
            None => Self::none(),
            Some("all") => Self::all(max_bytes),
            Some(other) => {
                tracing::warn!(
                    output_capture = other,
                    "知らない output_capture の値なので出力を保存しない"
                );
                Self::none()
            }
        }
    }

    pub fn wants(&self, stream: Stream) -> bool {
        self.streams.contains(&stream)
    }

    pub fn is_empty(&self) -> bool {
        self.streams.is_empty()
    }

    pub fn max_bytes(&self) -> u64 {
        self.max_bytes
    }
}

/// 取り出したストリーム1つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Captured {
    pub stream: Stream,
    /// 保存する中身（`max_bytes` まで）。取り出せなかったら None。
    pub data: Option<Bytes>,
    /// 元の大きさ（分かるときだけ）
    pub size: Option<u64>,
    /// 先頭だけを保存したか
    pub truncated: bool,
}

impl Captured {
    /// copyOut で受け取った文字列から作る。`exceeded` は collector の上限を超えたか
    /// （go-judge は `max` + 1 バイトまで返すので、元の大きさは分からない）。
    /// 文字の途中で切らないよう、`max_bytes` 以下の文字の境目で切る。
    pub fn from_text(stream: Stream, text: &str, exceeded: bool, max_bytes: u64) -> Self {
        let kept = truncate_bytes(text, usize::try_from(max_bytes).unwrap_or(usize::MAX));
        Self {
            stream,
            data: Some(Bytes::copy_from_slice(kept.as_bytes())),
            size: if exceeded {
                None
            } else {
                Some(text.len() as u64)
            },
            truncated: exceeded || kept.len() < text.len(),
        }
    }

    /// 取り出せなかった（go-judge から読めなかったなど）。
    pub fn failed(stream: Stream) -> Self {
        Self {
            stream,
            data: None,
            size: None,
            truncated: false,
        }
    }
}

/// `testcase_results.outputs` の JSON。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutputsMeta {
    /// GCS のオブジェクト名の先頭（`<submission_id>/<judge_token>/<testcase_id>/`）
    pub prefix: String,
    pub streams: BTreeMap<&'static str, StreamMeta>,
}

/// `testcase_results.outputs` のストリーム1つ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StreamMeta {
    pub size: Option<u64>,
    /// 保存したバイト数（保存できなかったら null）
    pub saved: Option<u64>,
    pub truncated: bool,
    /// `capture`（取り出せなかった）か `upload`（保存できなかった）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<&'static str>,
}

/// 保存の失敗の種類。
pub const ERROR_CAPTURE: &str = "capture";
pub const ERROR_UPLOAD: &str = "upload";

/// オブジェクト名の先頭。ジャッジトークンを入れるので、リジャッジや lease 切れの古い試行と混ざらない。
pub fn object_prefix(submission_id: i64, judge_token: &str, testcase_id: i64) -> String {
    format!("{submission_id}/{judge_token}/{testcase_id}/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_column() {
        assert!(Capture::from_column(None, 10).is_empty());
        let all = Capture::from_column(Some("all"), 10);
        for s in Stream::ALL {
            assert!(all.wants(s), "{s:?}");
        }
        assert_eq!(all.max_bytes(), 10);
        assert!(Capture::from_column(Some("user"), 10).is_empty());
        assert!(Capture::from_column(Some(""), 10).is_empty());
    }

    #[test]
    fn stream_names() {
        let names: Vec<_> = Stream::ALL.iter().map(|s| s.as_str()).collect();
        assert_eq!(
            names,
            [
                "user_stdout",
                "user_stderr",
                "checker_stdout",
                "checker_stderr",
                "interactor_stdout",
                "interactor_stderr"
            ]
        );
    }

    #[test]
    fn text_within_limit() {
        let c = Captured::from_text(Stream::UserStderr, "err\n", false, 10);
        assert_eq!(c.data.as_deref(), Some(&b"err\n"[..]));
        assert_eq!(c.size, Some(4));
        assert!(!c.truncated);
    }

    #[test]
    fn text_exceeded_collector() {
        // go-judge は max + 1 バイト返す。保存は max で切り、元の大きさは分からない。
        let c = Captured::from_text(Stream::UserStderr, "xxxxx", true, 4);
        assert_eq!(c.data.as_deref(), Some(&b"xxxx"[..]));
        assert_eq!(c.size, None);
        assert!(c.truncated);
    }

    #[test]
    fn text_cut_at_char_boundary() {
        // 「あ」は 3 バイト。4 バイトで切ると「あ」だけ。
        let c = Captured::from_text(Stream::CheckerStderr, "ああ", false, 4);
        assert_eq!(c.data.as_deref(), Some("あ".as_bytes()));
        assert_eq!(c.size, Some(6));
        assert!(c.truncated);
    }

    #[test]
    fn meta_json() {
        let meta = OutputsMeta {
            prefix: object_prefix(12, "01JTOKEN", 34),
            streams: BTreeMap::from([
                (
                    "user_stdout",
                    StreamMeta {
                        size: Some(3),
                        saved: Some(3),
                        truncated: false,
                        error: None,
                    },
                ),
                (
                    "checker_stderr",
                    StreamMeta {
                        size: None,
                        saved: None,
                        truncated: false,
                        error: Some(ERROR_UPLOAD),
                    },
                ),
            ]),
        };
        assert_eq!(
            serde_json::to_string(&meta).unwrap(),
            r#"{"prefix":"12/01JTOKEN/34/","streams":{"checker_stderr":{"size":null,"saved":null,"truncated":false,"error":"upload"},"user_stdout":{"size":3,"saved":3,"truncated":false}}}"#
        );
    }
}
