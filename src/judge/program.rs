//! 判定用プログラム（checker、S12 の interactor）のコンパイルとキャッシュ（詳細設計 ②-2、②-8）。
//!
//! `copyOutCached` で成果物を go-judge に残し、`GET /file` で受け取って
//! `cache/checker/<sha256>` に書き、fileId を消す。キーは
//! `checker_key(ソース, 起動時に取ったコンパイラの版)` なので、版が変われば作り直す。

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use super::runner::{JudgeError, Runner};
use super::status::{CompileOutcome, compile_outcome};
use crate::lang::{Testlib, request};
use crate::storage::{Cache, checker_key};

/// 起動時に1回だけ呼ぶ。`[testlib] version` の出力の1行目。
pub async fn toolchain_version(
    runner: &Runner,
    testlib: &Testlib,
    cpu_set: Option<&str>,
) -> Result<String, JudgeError> {
    let results = runner
        .run(&request::program_version(testlib, cpu_set))
        .await?;
    let r = results
        .first()
        .ok_or_else(|| JudgeError::Retry("go-judge の結果が空".into()))?;
    let line = r
        .files
        .get("stdout")
        .and_then(|s| s.lines().next())
        .map(str::trim)
        .unwrap_or_default();
    if r.status != crate::gojudge::Status::Accepted || line.is_empty() {
        return Err(JudgeError::Fatal(format!(
            "コンパイラの版が取れない: {} {}",
            r.status,
            r.files
                .get("stderr")
                .map(String::as_str)
                .unwrap_or_default()
        )));
    }
    Ok(line.to_string())
}

/// コンパイル済みの判定用プログラムの、go-judge から見えるパスを返す。
/// 無ければコンパイルしてキャッシュに置く（同じキーは同時に1つしかコンパイルしない）。
pub async fn ensure_program(
    runner: &Runner,
    cache: &Cache,
    testlib: &Testlib,
    toolchain: &str,
    source: &[u8],
    cpu_set: Option<&str>,
) -> Result<PathBuf, JudgeError> {
    let key = checker_key(source, toolchain);
    let path = cache.checker_path(&key);
    let io = |e: std::io::Error| JudgeError::Retry(format!("キャッシュ: {e}"));
    let _guard = cache.lock_problem(&format!("checker/{key}")).await;
    if Cache::touch(&path).map_err(io)? {
        return Ok(cache.to_sandbox(&path));
    }

    let source = String::from_utf8_lossy(source);
    let results = runner
        .run(&request::program_compile(testlib, &source, cpu_set))
        .await?;
    let r = results
        .first()
        .ok_or_else(|| JudgeError::Retry("go-judge の結果が空".into()))?;
    let id = match compile_outcome(r, std::slice::from_ref(&testlib.artifact)) {
        CompileOutcome::Ok(ids) => ids[&testlib.artifact].clone(),
        CompileOutcome::CE(m) => {
            return Err(JudgeError::Fatal(format!(
                "判定用プログラムのコンパイルに失敗した:\n{m}"
            )));
        }
        CompileOutcome::Retry(m) => return Err(JudgeError::Retry(m)),
    };
    let data = runner.client().get_file(&id).await;
    runner.delete(&id).await;
    let data =
        data.map_err(|e| JudgeError::Retry(format!("判定用プログラムを受け取れない: {e}")))?;
    Cache::write_atomic(&path, &data).map_err(io)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).map_err(io)?;
    tracing::info!(key, bytes = data.len(), "判定用プログラムをコンパイルした");
    Ok(cache.to_sandbox(&path))
}
