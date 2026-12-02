//! 文字列を上限で切る処理。どれも文字の途中では切らない。

/// `max_bytes` バイト以内に、文字の境目で切る。
pub fn truncate_bytes(s: &str, max_bytes: usize) -> &str {
    &s[..s.floor_char_boundary(max_bytes.min(s.len()))]
}

/// utf8mb3 の列に書けるようにする: BMP の外の文字を U+FFFD にし、`max_bytes` バイト以内に切る。
pub fn to_utf8mb3(s: &str, max_bytes: usize) -> String {
    let mut out = String::with_capacity(s.len().min(max_bytes));
    for c in s.chars() {
        let c = if (c as u32) > 0xFFFF { '\u{FFFD}' } else { c };
        if out.len() + c.len_utf8() > max_bytes {
            break;
        }
        out.push(c);
    }
    out
}

/// 先頭 `max` 文字。
pub fn first_chars(s: &str, max: usize) -> &str {
    match s.char_indices().nth(max) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// `max` 文字を超えたら、`max - 1` 文字と「…」にする。
pub fn ellipsize(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_bytes_at_char_boundary() {
        assert_eq!(truncate_bytes("abc", 10), "abc");
        // 「あ」は 3 バイト。
        assert_eq!(truncate_bytes("ああ", 4), "あ");
        assert_eq!(truncate_bytes("ああ", 6), "ああ");
        assert_eq!(truncate_bytes("a😀", 4), "a");
    }

    #[test]
    fn utf8mb3() {
        assert_eq!(to_utf8mb3("abc", 10), "abc");
        assert_eq!(to_utf8mb3("a😀b", 10), "a\u{FFFD}b");
        assert_eq!(to_utf8mb3("ああ", 5), "あ");
        assert_eq!(to_utf8mb3("ああ", 6), "ああ");
    }

    #[test]
    fn first_chars_counts_chars_not_bytes() {
        assert_eq!(first_chars("あいう", 2), "あい");
        assert_eq!(first_chars("ab", 5), "ab");
        assert_eq!(first_chars("", 0), "");
    }

    #[test]
    fn ellipsize_by_chars() {
        assert_eq!(ellipsize("abc", 3), "abc");
        assert_eq!(ellipsize("abcd", 3), "ab…");
        assert_eq!(ellipsize("ああああ", 4), "ああああ");
        assert_eq!(ellipsize("あああああ", 4), "あああ…");
        assert_eq!(ellipsize(&"x".repeat(2500), 2000).chars().count(), 2000);
    }
}
