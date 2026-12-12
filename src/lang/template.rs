//! 実行コマンド（`run` の各引数と `run_env` の値）のプレースホルダー。
//!
//! 使えるのは次の 2 つだけで、[`super::request::run`] が実行のメモリ上限（バイト）から1回だけ展開する。
//!
//! - `{mem_max_mib}`: メモリ上限 ÷ 1 MiB の十進（既定の 1,024,000 KiB では `1000`）
//! - `{mem_max_bytes_hex}`: メモリ上限のバイト数の小文字 16 進、`0x` なし（既定では `3e800000`）
//!
//! 文字としての `{` は `{{` と書く（シェルの `${var}` は `${{var}`）。`}` 単体はそのまま。
//! `{{` を展開した結果をもう一度展開することはない。

const MIB: u64 = 1024 * 1024;

/// メモリ用のトークンの名前の頭。compile、env、`[testlib]` などでは使えない。
const MEMORY_TOKEN_PREFIX: &str = "{mem_";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    MemMaxMib,
    MemMaxBytesHex,
}

impl Token {
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "mem_max_mib" => Some(Self::MemMaxMib),
            "mem_max_bytes_hex" => Some(Self::MemMaxBytesHex),
            _ => None,
        }
    }

    fn value(self, memory_limit: u64) -> String {
        match self {
            Self::MemMaxMib => (memory_limit / MIB).to_string(),
            Self::MemMaxBytesHex => format!("{memory_limit:x}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part<'a> {
    Text(&'a str),
    Token(Token),
}

fn parse(s: &str) -> Result<Vec<Part<'_>>, String> {
    let mut parts = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find('{') {
        if i > 0 {
            parts.push(Part::Text(&rest[..i]));
        }
        let after = &rest[i + 1..];
        if let Some(r) = after.strip_prefix('{') {
            parts.push(Part::Text("{"));
            rest = r;
            continue;
        }
        let Some(end) = after.find('}') else {
            return Err(format!(
                "`{s}`: `{{` が閉じていない（文字の `{{` は `{{{{` と書く）"
            ));
        };
        let name = &after[..end];
        if name.is_empty() {
            return Err(format!("`{s}`: 空のトークン `{{}}`"));
        }
        let token = Token::from_name(name).ok_or_else(|| {
            format!(
                "`{s}`: 知らないトークン `{{{name}}}`（使えるのは {{mem_max_mib}} と {{mem_max_bytes_hex}}。文字の `{{` は `{{{{` と書く）"
            )
        })?;
        parts.push(Part::Token(token));
        rest = &after[end + 1..];
    }
    if !rest.is_empty() {
        parts.push(Part::Text(rest));
    }
    Ok(parts)
}

/// 構文を確かめる（languages.toml の読み込みと `languages check`）。
pub fn validate(s: &str) -> Result<(), String> {
    parse(s).map(|_| ())
}

/// トークンを展開する。`memory_limit` はバイト。検証済みの文字列に使う
/// （検証を通らない文字列は、そのまま返す）。
pub fn expand(s: &str, memory_limit: u64) -> String {
    let Ok(parts) = parse(s) else {
        return s.to_string();
    };
    let mut out = String::with_capacity(s.len());
    for p in parts {
        match p {
            Part::Text(t) => out.push_str(t),
            Part::Token(t) => out.push_str(&t.value(memory_limit)),
        }
    }
    out
}

/// メモリ用のトークン（`{mem_…`）を含むか。展開しない場所（compile、env、`[testlib]` など）で拒否するため。
pub fn contains_memory_token(s: &str) -> bool {
    s.contains(MEMORY_TOKEN_PREFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT: u64 = 1_024_000 * 1024;

    #[test]
    fn expands_memory_tokens() {
        assert_eq!(expand("-Xmx{mem_max_mib}m", DEFAULT), "-Xmx1000m");
        assert_eq!(expand("-Xmx{mem_max_mib}m", 512 * MIB), "-Xmx512m");
        assert_eq!(expand("-Xmx{mem_max_mib}m", 3072 * MIB), "-Xmx3072m");
        assert_eq!(expand("X={mem_max_bytes_hex}", DEFAULT), "X=3e800000");
        assert_eq!(expand("X={mem_max_bytes_hex}", 512 * MIB), "X=20000000");
        assert_eq!(expand("X={mem_max_bytes_hex}", 3072 * MIB), "X=c0000000");
        assert_eq!(
            expand("{mem_max_mib}{mem_max_mib}", 512 * MIB),
            "512512",
            "続けて書ける"
        );
        assert_eq!(expand("./Main", DEFAULT), "./Main");
    }

    #[test]
    fn escape_is_not_expanded_again() {
        assert_eq!(expand("${{var}", DEFAULT), "${var}");
        assert_eq!(expand("{{mem_max_mib}", DEFAULT), "{mem_max_mib}");
        assert_eq!(expand("{{{mem_max_mib}", DEFAULT), "{1000");
        assert_eq!(expand("a}b", DEFAULT), "a}b", "`}}` 単体はそのまま");
        assert!(validate("${{var}").is_ok());
        assert!(validate("}").is_ok());
    }

    #[test]
    fn rejects_bad_syntax() {
        for (s, needle) in [
            ("${var}", "知らないトークン `{var}`"),
            ("{mem_max_mb}", "知らないトークン"),
            ("{MEM_MAX_MIB}", "知らないトークン"),
            ("-Xmx{mem_max_mib", "閉じていない"),
            ("{", "閉じていない"),
            ("a{}b", "空のトークン"),
        ] {
            let e = validate(s).unwrap_err();
            assert!(e.contains(needle), "{s}: {e}");
        }
        // 検証を通らないものは展開しない（そのまま）
        assert_eq!(expand("${var}", DEFAULT), "${var}");
    }

    #[test]
    fn detects_memory_tokens() {
        assert!(contains_memory_token("-Xmx{mem_max_mib}m"));
        assert!(contains_memory_token("{mem_typo}"));
        assert!(!contains_memory_token("${HOME}"));
        assert!(!contains_memory_token("mem_max_mib"));
    }
}
