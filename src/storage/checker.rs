//! checker の実行ファイルのキャッシュのキー。

use std::fmt::Write;

use sha2::{Digest, Sha256};

/// `sha256(source ‖ toolchain)` の16進。`toolchain` はコンパイラのバージョン（`[testlib] version` の出力）。
/// 境界があいまいにならないよう、source の長さを先に混ぜる。
pub fn checker_key(source: &[u8], toolchain: &str) -> String {
    let mut h = Sha256::new();
    h.update((source.len() as u64).to_le_bytes());
    h.update(source);
    h.update(toolchain.as_bytes());
    h.finalize()
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_depends_on_both() {
        let k = checker_key(b"int main(){}", "gcc 15.3.0");
        assert_eq!(k.len(), 64);
        assert_eq!(k, checker_key(b"int main(){}", "gcc 15.3.0"));
        assert_ne!(k, checker_key(b"int main(){}", "gcc 15.2.0"));
        assert_ne!(k, checker_key(b"int main(){ }", "gcc 15.3.0"));
        assert_ne!(checker_key(b"ab", "c"), checker_key(b"a", "bc"));
    }
}
