//! 言語定義（languages.toml）。フィールドは docs/go-judge/decisions.md のとおり。

pub mod request;
pub mod template;

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// languages.toml の全体（言語の一覧と `[testlib]`）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguagesFile {
    #[serde(rename = "language", default)]
    pub languages: Vec<Language>,
    /// 判定用プログラム（checker、interactor）のコンパイル。worker の `run` では必須。
    pub testlib: Option<Testlib>,
}

/// `[testlib]`: 判定用プログラムを testlib でコンパイルする方法。
/// パスはサンドボックスのイメージに合わせる（worker のコードにツールチェーンのパスを書かないため）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Testlib {
    /// ソースのファイル名（例: `checker.cpp`）
    pub source: String,
    /// コンパイルの args
    pub compile: Vec<String>,
    /// 成果物のファイル名（例: `checker`）
    pub artifact: String,
    /// デフォルトの env に足す・上書きする `KEY=VALUE`
    #[serde(default)]
    pub env: Vec<String>,
    /// コンパイラのバージョンを出す args。出力をキャッシュのキーに混ぜる（バージョンが変われば作り直す）
    pub version: Vec<String>,
}

/// 言語1つ（languages.toml の `[[language]]`）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Language {
    /// submissions.lang に入る値（例: `cpp23`）
    pub key: String,
    /// 画面に出す名前
    pub name: String,
    /// エディタの mode
    pub mime: String,
    /// ソースのファイル名（例: `Main.cpp`）。active でない言語は省略できる
    #[serde(default)]
    pub source: String,
    /// コンパイルの args。無ければインタプリタ言語
    pub compile: Option<Vec<String>>,
    /// コンパイルの成果物（copyOutCached して実行時に copyIn する）
    #[serde(default)]
    pub artifacts: Vec<String>,
    /// 実行の args。各引数で `{mem_max_mib}` などのプレースホルダーを使える（[`template`]）
    pub run: Option<Vec<String>>,
    /// デフォルトの env（`PATH=/usr/bin:/bin`、`HOME=/w`）に足す・上書きする `KEY=VALUE`。
    /// コンパイルと実行の両方に使う
    #[serde(default)]
    pub env: Vec<String>,
    /// 実行だけに env の後から重ねる `KEY=VALUE`。値でプレースホルダーを使える（[`template`]）
    #[serde(default)]
    pub run_env: Vec<String>,
    /// コンパイルの前に作業ディレクトリへコピーするテンプレートのディレクトリ（サンドボックスの中のパス）
    pub template: Option<String>,
    /// 実行時のプロセス・スレッド数の上限（デフォルト 32）
    pub proc_limit: Option<u64>,
    /// コンパイルに使うコア数（デフォルト 1）
    pub compile_cores: Option<u32>,
    #[serde(default = "default_true")]
    pub active: bool,
    /// 過去の lang の値（例: `cpp23_gcc:12.2.0`）と、そのときの表示名
    #[serde(default)]
    pub aliases: Vec<Alias>,
    /// 使えるライブラリ（HTML）
    #[serde(default)]
    pub libraries: String,
}

/// 過去の `submissions.lang` の値。worker は今の言語でジャッジし、画面は当時の名前を出す。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Alias {
    /// submissions.lang に入っている値（例: `cpp23_gcc:12.2.0`）
    pub lang: String,
    /// そのときの表示名（例: `C++23 (g++ 12.2.0)`）
    pub name: String,
    /// 以下の 3 つは旧ジャッジの言語として /languages に出すためのもの。ジャッジには使わない。
    /// 旧ジャッジのコンパイルのコマンド（main の `src/lang_cmd.rs`）。無ければ出さない
    #[serde(default)]
    pub compile_command: Option<String>,
    /// 旧ジャッジの実行のコマンド
    #[serde(default)]
    pub run_command: Option<String>,
    /// 旧ジャッジで使えたライブラリ（HTML）
    #[serde(default)]
    pub libraries: String,
}

fn default_true() -> bool {
    true
}

pub const DEFAULT_PROC_LIMIT: u64 = 32;

impl Language {
    pub fn proc_limit(&self) -> u64 {
        self.proc_limit.unwrap_or(DEFAULT_PROC_LIMIT)
    }
    pub fn compile_cores(&self) -> u32 {
        self.compile_cores.unwrap_or(1)
    }
}

/// 環境変数の名前として使えるか（英数字と `_`、先頭は数字以外）。
fn is_env_key(k: &str) -> bool {
    let mut chars = k.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// 画面に出すコマンド（/languages のページ）。args を空白でつなぐ。
/// プレースホルダーは展開しない（`-Xmx{mem_max_mib}m` のまま出す）。
/// `["/bin/sh", "-c", script, ...]` の形ならスクリプトの部分だけを出す。
pub fn display_command(args: &[String]) -> Option<String> {
    match args {
        [] => None,
        [sh, c, script, ..] if sh == "/bin/sh" && c == "-c" => Some(script.clone()),
        _ => Some(args.join(" ")),
    }
}

/// languages.json（backend の config/languages.json）の要素。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LanguageInfo<'a> {
    pub key: &'a str,
    pub name: &'a str,
    pub mime: &'a str,
    pub active: bool,
    pub libraries: &'a str,
    pub aliases: &'a [Alias],
    pub compile_command: Option<String>,
    pub run_command: Option<String>,
}

impl LanguagesFile {
    pub fn parse(text: &str) -> Result<Self> {
        Ok(toml::from_str(text)?)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("{} を開けません", path.display()))?;
        Self::parse(&text).with_context(|| format!("{} を読めません", path.display()))
    }

    /// 読み込んで検証する。検証エラーがあればまとめて返す。
    pub fn load_checked(path: &Path) -> Result<Self> {
        let file = Self::load(path)?;
        let errors = file.validate();
        if !errors.is_empty() {
            anyhow::bail!("{}: {}", path.display(), errors.join("; "));
        }
        Ok(file)
    }

    /// key か alias から引く。
    pub fn find(&self, key_or_alias: &str) -> Option<&Language> {
        self.languages
            .iter()
            .find(|l| l.key == key_or_alias || l.aliases.iter().any(|a| a.lang == key_or_alias))
    }

    /// 旧ジャッジがジャッジする言語（active な言語の alias の lang）。旧ジャッジの `LANG_CMD` の
    /// キーと同じ集合（tests/languages.rs で確かめる）。並行運用で `legacy_judge` が
    /// true の worker は、この lang の提出を取らない。
    pub fn legacy_langs(&self) -> Vec<&str> {
        self.languages
            .iter()
            .filter(|l| l.active)
            .flat_map(|l| l.aliases.iter().map(|a| a.lang.as_str()))
            .collect()
    }

    pub fn validate(&self) -> Vec<String> {
        let mut errors = Vec::new();
        let mut names: HashMap<&str, &str> = HashMap::new();
        for l in &self.languages {
            if let Some(prev) = names.insert(&l.key, &l.key) {
                errors.push(format!("key `{}` が重複しています（{prev}）", l.key));
            }
        }
        for l in &self.languages {
            for Alias { lang: a, name, .. } in &l.aliases {
                if a.is_empty() || name.is_empty() {
                    errors.push(format!("{}: alias の lang と name は空にできません", l.key));
                }
                // 旧ジャッジの言語の一覧を FIND_IN_SET に渡すため
                if a.contains(',') {
                    errors.push(format!("{}: alias `{a}` に `,` は使えません", l.key));
                }
                match names.insert(a, &l.key) {
                    Some(owner) if self.languages.iter().any(|x| x.key == *a) => errors.push(
                        format!("{}: alias `{a}` が key `{owner}` と衝突しています", l.key),
                    ),
                    Some(owner) => errors.push(format!(
                        "{}: alias `{a}` が {owner} の alias と重複しています",
                        l.key
                    )),
                    None => {}
                }
            }
            let has_compile = l.compile.as_ref().is_some_and(|c| !c.is_empty());
            if l.compile.as_ref().is_some_and(Vec::is_empty) {
                errors.push(format!("{}: compile が空です", l.key));
            }
            if has_compile && l.artifacts.is_empty() {
                errors.push(format!("{}: compile があるのに artifacts が空です", l.key));
            }
            if !has_compile && !l.artifacts.is_empty() {
                errors.push(format!(
                    "{}: compile が無いのに artifacts があります",
                    l.key
                ));
            }
            if l.active && l.run.as_ref().is_none_or(Vec::is_empty) {
                errors.push(format!("{}: active なのに run がありません", l.key));
            }
            if l.proc_limit == Some(0) {
                errors.push(format!("{}: proc_limit は 1 以上", l.key));
            }
            if l.compile_cores == Some(0) {
                errors.push(format!("{}: compile_cores は 1 以上", l.key));
            }
            if l.key.is_empty() {
                errors.push("key が空です".into());
            }
            if (l.active && l.source.is_empty()) || l.source.contains('/') {
                errors.push(format!("{}: source はファイル名（`/` を含まない）", l.key));
            }
            for e in &l.env {
                if !e.contains('=') {
                    errors.push(format!("{}: env `{e}` は KEY=VALUE の形", l.key));
                }
            }
            for a in l.run.iter().flatten() {
                if let Err(e) = template::validate(a) {
                    errors.push(format!("{}: run: {e}", l.key));
                }
            }
            for e in &l.run_env {
                match e.split_once('=') {
                    Some((k, v)) if is_env_key(k) => {
                        if let Err(e) = template::validate(v) {
                            errors.push(format!("{}: run_env: {e}", l.key));
                        }
                    }
                    _ => errors.push(format!(
                        "{}: run_env `{e}` は KEY=VALUE の形（KEY は英数字と `_`、先頭は数字以外）",
                        l.key
                    )),
                }
            }
            let fixed = [
                ("compile", l.compile.iter().flatten().collect::<Vec<_>>()),
                ("env", l.env.iter().collect()),
                ("template", l.template.iter().collect()),
            ];
            for (field, values) in fixed {
                if values.iter().any(|v| template::contains_memory_token(v)) {
                    errors.push(format!(
                        "{}: {field} ではメモリ用のトークン（`{{mem_…}}`）を使えない（run と run_env だけ）",
                        l.key
                    ));
                }
            }
        }
        if let Some(t) = &self.testlib {
            if t.compile.is_empty() {
                errors.push("testlib: compile が空です".into());
            }
            if t.version.is_empty() {
                errors.push("testlib: version が空です".into());
            }
            for (field, name) in [("source", &t.source), ("artifact", &t.artifact)] {
                if name.is_empty() || name.contains('/') {
                    errors.push(format!("testlib: {field} はファイル名（`/` を含まない）"));
                }
            }
            for e in &t.env {
                if !e.contains('=') {
                    errors.push(format!("testlib: env `{e}` は KEY=VALUE の形"));
                }
            }
            for (field, values) in [
                ("compile", &t.compile),
                ("env", &t.env),
                ("version", &t.version),
            ] {
                if values.iter().any(|v| template::contains_memory_token(v)) {
                    errors.push(format!(
                        "testlib: {field} ではメモリ用のトークン（`{{mem_…}}`）を使えない"
                    ));
                }
            }
        }
        errors
    }

    pub fn infos(&self) -> Vec<LanguageInfo<'_>> {
        self.languages
            .iter()
            .map(|l| LanguageInfo {
                key: &l.key,
                name: &l.name,
                mime: &l.mime,
                active: l.active,
                libraries: &l.libraries,
                aliases: &l.aliases,
                compile_command: l.compile.as_deref().and_then(display_command),
                run_command: l.run.as_deref().and_then(display_command),
            })
            .collect()
    }

    pub fn export_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(&self.infos()).expect("serialize");
        s.push('\n');
        s
    }
}

#[cfg(test)]
mod tests {
    use super::display_command;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn display_command_joins_args() {
        assert_eq!(
            display_command(&s(&["./Main", "a b"])).as_deref(),
            Some("./Main a b")
        );
        assert_eq!(display_command(&[]), None);
    }

    #[test]
    fn display_command_shows_only_the_sh_script() {
        assert_eq!(
            display_command(&s(&["/bin/sh", "-c", "a && b", "x"])).as_deref(),
            Some("a && b")
        );
        // `-c` が無ければそのまま
        assert_eq!(
            display_command(&s(&["/bin/sh", "x.sh"])).as_deref(),
            Some("/bin/sh x.sh")
        );
    }
}
