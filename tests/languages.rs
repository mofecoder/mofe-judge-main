//! languages.toml の検証、languages.json、/run リクエストの組み立て。

use std::collections::BTreeMap;
use std::path::PathBuf;

use mofe_judge_worker::gojudge::CmdFile;
use mofe_judge_worker::lang::{LanguagesFile, request};
use serde_json::json;

fn root(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(p)
}

fn errors(name: &str) -> Vec<String> {
    LanguagesFile::load(&root(&format!("tests/fixtures/languages/{name}.toml")))
        .unwrap()
        .validate()
}

fn assert_one_error(name: &str, needle: &str) {
    let e = errors(name);
    assert_eq!(e.len(), 1, "{name}: {e:?}");
    assert!(e[0].contains(needle), "{name}: {e:?}");
}

#[test]
fn repo_languages_toml_is_valid() {
    let f = LanguagesFile::load_checked(&root("languages.toml")).unwrap();
    assert!(f.find("cpp23").is_some());
    assert_eq!(f.find("cpp23_gcc:12.2.0").unwrap().key, "cpp23");
    assert_eq!(f.find("python:3.12.4").unwrap().key, "python");
    assert_eq!(f.languages.iter().filter(|l| l.active).count(), 26);
    // languages.ts の重複（perl:5.36.0 が今と旧の両方にある）は今の Perl の alias にした
    assert_eq!(f.find("perl:5.36.0").unwrap().key, "perl");
    // alias は当時の表示名を持つ（画面で過去の提出の言語名を変えないため）
    let cpp = f.find("cpp23").unwrap();
    assert_eq!(cpp.aliases[0].name, "C++23 (g++ 12.2.0)");
    // 旧言語は旧 innerName を key にして、今の言語に読み替えない
    let old = f.find("java:17.0.7").unwrap();
    assert_eq!((old.key.as_str(), old.active), ("java:17.0.7", false));
}

#[test]
fn validation_rules() {
    assert_one_error("duplicate_key", "key `a` が重複");
    assert_one_error("duplicate_alias", "alias `old` が a の alias と重複");
    assert_one_error("alias_conflicts_key", "alias `a` が key `a` と衝突");
    assert_one_error("compile_without_artifacts", "artifacts が空");
    assert_one_error("artifacts_without_compile", "compile が無いのに artifacts");
    assert_one_error("active_without_run", "run がありません");
    assert_one_error("proc_limit_zero", "proc_limit");
    assert_one_error("compile_cores_zero", "compile_cores");
    assert_one_error("active_without_source", "source はファイル名");
    assert_one_error("alias_without_name", "alias の lang と name");
    assert_one_error("alias_with_comma", "alias `old,1` に `,` は使えません");
    assert!(errors("inactive_without_run_ok").is_empty());
}

/// 旧ジャッジ（judge の main の src/lang_cmd.rs）の `LANG_CMD`（lang、compile、run）。
/// `Command::new` が足すリダイレクトは除く。旧ジャッジはこの lang の提出だけを取るので、
/// `legacy_judge` の worker が飛ばす言語（`legacy_langs`）と一致していないと、どちらも取らない
/// 提出か、両方が取りうる提出ができる。コマンドは /languages の【旧】の項目に出す。
const LEGACY_LANG_CMD: [(&str, &str, &str); 19] = [
    (
        "c17_gcc:12.2.0",
        "gcc-12 ./Main.c -O2 -lm -std=gnu17 -o Main.out -DONLINE_JUDGE -Wall -Wextra",
        "./Main.out",
    ),
    (
        "cpp20_gcc:12.2.0",
        "g++-12 ./Main.cpp -O2 -lm -std=gnu++20 -I/opt/ac-library -I/opt/testlib -o Main.out -DONLINE_JUDGE -Wall -Wextra",
        "./Main.out",
    ),
    (
        "cpp23_gcc:12.2.0",
        "g++-12 ./Main.cpp -O2 -lm -std=gnu++2b -I/opt/ac-library -I/opt/testlib -o Main.out -DONLINE_JUDGE -Wall -Wextra",
        "./Main.out",
    ),
    ("java:17.0.11", "javac ./Main.java", "java Main"),
    (
        "python:3.12.4",
        "python3.12 -m py_compile ./Main.py",
        "python3.12 ./Main.py",
    ),
    ("go:1.22.5", "go build -o Main.out ./Main.go", "./Main.out"),
    (
        "cs_dotnet:8.0",
        "dotnet publish -o . -c Release -v q --nologo 1>&2",
        "./Main",
    ),
    (
        "nim:2.0.8",
        "nim cpp -d:release --opt:speed --multimethods:on -o:Main.out Main.nim",
        "./Main.out",
    ),
    (
        "rust:1.79.0",
        "mv Main.rs src/main.rs && cargo build --release --quiet --offline",
        "./target/release/Rust",
    ),
    ("ruby:3.3.2", "ruby -w -c ./Main.rb", "ruby ./Main.rb"),
    (
        "kotlin:2.0.0",
        "kotlinc ./Main.kt -include-runtime -d Main.jar",
        "kotlin Main.jar",
    ),
    (
        "fortran:12.2.0",
        "gfortran -O2 Main.f90 -o Main.out",
        "./Main.out",
    ),
    (
        "crystal:1.12.2",
        "crystal build --release --no-debug --no-color -o Main.out ./Main.cr",
        "./Main.out",
    ),
    ("text_cat:9.1", ":", "cat Main.txt"),
    ("perl:5.36.0", "perl -W -c ./Main.pl", "perl -X ./Main.pl"),
    ("raku:2022.12", "perl6 -c ./Main.p6", "perl6 ./Main.p6"),
    ("bash:5.2.15", "bash -n ./Main.sh", "bash ./Main.sh"),
    (
        "pypy310:7.3.16",
        "pypy3 -m py_compile ./Main.py",
        "pypy3 ./Main.py",
    ),
    ("dc:1.4.1", ":", "dc Main.dc"),
];

#[test]
fn legacy_langs_match_legacy_judge() {
    let f = LanguagesFile::load_checked(&root("languages.toml")).unwrap();
    let mut got = f.legacy_langs();
    let len = got.len();
    got.sort_unstable();
    got.dedup();
    assert_eq!(got.len(), len, "alias が重複している");
    let mut want: Vec<_> = LEGACY_LANG_CMD.iter().map(|(l, _, _)| *l).collect();
    want.sort_unstable();
    assert_eq!(got, want);
    // 旧言語（active でない）は旧ジャッジでもジャッジできないので、新しい worker が取って IE にする
    assert!(!got.contains(&"cpp17_gcc10"));

    // alias のコマンドは旧ジャッジのもの（compile が `:` なら出さない）
    for (lang, compile, run) in LEGACY_LANG_CMD {
        let a = f
            .languages
            .iter()
            .flat_map(|l| &l.aliases)
            .find(|a| a.lang == lang)
            .unwrap();
        let want_compile = (compile != ":").then_some(compile);
        assert_eq!(a.compile_command.as_deref(), want_compile, "{lang}");
        assert_eq!(a.run_command.as_deref(), Some(run), "{lang}");
    }
}

#[test]
fn unknown_field_is_rejected() {
    let e = LanguagesFile::load(&root("tests/fixtures/languages/unknown_field.toml")).unwrap_err();
    assert!(format!("{e:#}").contains("cores"), "{e:#}");
}

#[test]
fn export_json() {
    let f = LanguagesFile::load_checked(&root("languages.toml")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&f.export_json()).unwrap();
    assert_eq!(
        v[0],
        json!({
            "key": "cpp23",
            "name": "C++23 (g++ 16.2.0)",
            "mime": "text/x-c++src",
            "active": true,
            "libraries": "<a href=\"https://github.com/atcoder/ac-library/releases/tag/v1.6\" target=\"_blank\">AtCoder Library v1.6</a>",
            "aliases": [{
                "lang": "cpp23_gcc:12.2.0",
                "name": "C++23 (g++ 12.2.0)",
                "compile_command": "g++-12 ./Main.cpp -O2 -lm -std=gnu++2b -I/opt/ac-library -I/opt/testlib -o Main.out -DONLINE_JUDGE -Wall -Wextra",
                "run_command": "./Main.out",
                "libraries": "<a href=\"https://github.com/atcoder/ac-library/releases/tag/v1.5.1\" target=\"_blank\">AtCoder Library v1.5.1</a>",
            }],
            "compile_command": "/opt/gcc/bin/g++ Main.cpp -O2 -lm -std=gnu++23 -I/opt/ac-library -I/opt/testlib -DONLINE_JUDGE -Wall -Wextra -o Main",
            "run_command": "./Main",
        })
    );
    let by_key = |k: &str| {
        v.as_array()
            .unwrap()
            .iter()
            .find(|l| l["key"] == k)
            .unwrap()
            .clone()
    };
    // インタプリタ言語は compile_command が null
    let python = by_key("python");
    assert_eq!(python["compile_command"], serde_json::Value::Null);
    assert_eq!(python["run_command"], "/opt/python/bin/python3 Main.py");
    // `/bin/sh -c` の形はスクリプトの部分だけ
    assert_eq!(
        by_key("java")["compile_command"],
        "javac -J-XX:+UseSerialGC Main.java && jar cfe Main.jar Main *.class"
    );
    // 旧言語はコマンドを持たない
    let old = by_key("java:17.0.7");
    assert_eq!(old["compile_command"], serde_json::Value::Null);
    assert_eq!(old["run_command"], serde_json::Value::Null);
    assert_eq!(old["aliases"], json!([]));
    // 旧ジャッジの Text は compile が `:` なので、alias の compile_command も null
    let text_alias = &by_key("text")["aliases"][0];
    assert_eq!(text_alias["compile_command"], serde_json::Value::Null);
    assert_eq!(text_alias["run_command"], "cat Main.txt");
    assert_eq!(text_alias["libraries"], "");
    let keys: Vec<_> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["key"].as_str().unwrap())
        .collect();
    assert_eq!(
        keys[..26],
        [
            "cpp23",
            "cpp20",
            "cpp23_clang",
            "c17",
            "c17_clang",
            "fortran",
            "python",
            "pypy3",
            "java",
            "kotlin",
            "go",
            "csharp",
            "rust",
            "swift",
            "zig",
            "ruby",
            "php",
            "javascript",
            "typescript",
            "nim",
            "crystal",
            "perl",
            "raku",
            "bash",
            "text",
            "dc"
        ]
    );
    assert!(
        v.as_array().unwrap()[26..]
            .iter()
            .all(|l| l["active"] == false)
    );
}

#[test]
fn cpp23_compile_request() {
    let f = LanguagesFile::load_checked(&root("languages.toml")).unwrap();
    let req = request::compile(f.find("cpp23").unwrap(), "int main(){}", Some("3"), 1).unwrap();
    assert_eq!(
        serde_json::to_value(&req).unwrap(),
        json!({"cmd": [{
            "args": ["/opt/gcc/bin/g++", "Main.cpp", "-O2", "-lm", "-std=gnu++23", "-I/opt/ac-library", "-I/opt/testlib",
                     "-DONLINE_JUDGE", "-Wall", "-Wextra", "-o", "Main"],
            "env": ["PATH=/opt/gcc/bin:/usr/bin:/bin", "HOME=/w"],
            "files": [{"content": ""}, {"name": "stdout", "max": 65536, "pipe": true}, {"name": "stderr", "max": 65536, "pipe": true}],
            "cpuLimit": 30000000000u64, "clockLimit": 30000000000u64,
            "memoryLimit": 2147483648u64, "stackLimit": 2147483648u64, "procLimit": 128,
            "cpuSetLimit": "3",
            "copyIn": {"Main.cpp": {"content": "int main(){}"}},
            "copyOut": ["stdout", "stderr"],
            "copyOutCached": ["Main"],
        }]})
    );
}

/// compile_cores が 2 の言語は、使うコアの数だけ cpuLimit を延ばす（clockLimit は 30 s のまま）。
#[test]
fn rust_compile_request_with_two_cores() {
    let f = LanguagesFile::load_checked(&root("languages.toml")).unwrap();
    let lang = f.find("rust").unwrap();
    assert_eq!(lang.compile_cores(), 2);
    let v = serde_json::to_value(request::compile(lang, "fn main(){}", Some("3,5"), 2).unwrap())
        .unwrap();
    assert_eq!(v["cmd"][0]["cpuSetLimit"], "3,5");
    assert_eq!(v["cmd"][0]["cpuLimit"], 60_000_000_000u64);
    assert_eq!(v["cmd"][0]["clockLimit"], 30_000_000_000u64);
    // 借りられずに1コアになったときは 30 s
    let v =
        serde_json::to_value(request::compile(lang, "fn main(){}", Some("3"), 1).unwrap()).unwrap();
    assert_eq!(v["cmd"][0]["cpuLimit"], 30_000_000_000u64);
}

#[test]
fn cpp23_run_request() {
    let f = LanguagesFile::load_checked(&root("languages.toml")).unwrap();
    let lang = f.find("cpp23").unwrap();
    let ids = BTreeMap::from([("Main".to_string(), "FID".to_string())]);
    let req = request::run(
        lang,
        CmdFile::src("/cache/tc/u/01.txt.1.in"),
        request::run_copy_in(lang, "ignored", &ids),
        request::RunLimits {
            time_limit_ms: 2000,
            memory_limit: request::DEFAULT_MEMORY_LIMIT,
        },
        Some("3"),
    );
    assert_eq!(
        serde_json::to_value(&req).unwrap(),
        json!({"cmd": [{
            "args": ["./Main"],
            "env": ["PATH=/opt/gcc/bin:/usr/bin:/bin", "HOME=/w"],
            "files": [{"src": "/cache/tc/u/01.txt.1.in"}, {"name": "stdout", "max": 67108864}, {"name": "stderr", "max": 4096, "pipe": true}],
            "cpuLimit": 2200000000u64, "clockLimit": 3000000000u64,
            "memoryLimit": 1048576000u64, "stackLimit": 1048576000u64, "procLimit": 32,
            "cpuSetLimit": "3",
            "copyIn": {"Main": {"fileId": "FID"}},
            "copyOut": ["stderr"],
            "copyOutCached": ["stdout"],
        }]})
    );
}

/// コードテスト: stdin は content、TL 5 秒、stdout と stderr はどちらも copyOutCached。
#[test]
fn cpp23_code_test_request() {
    let f = LanguagesFile::load_checked(&root("languages.toml")).unwrap();
    let lang = f.find("cpp23").unwrap();
    let ids = BTreeMap::from([("Main".to_string(), "FID".to_string())]);
    let req = request::code_test_run(
        lang,
        "1 2\n",
        request::run_copy_in(lang, "ignored", &ids),
        Some("3"),
    );
    assert_eq!(
        serde_json::to_value(&req).unwrap(),
        json!({"cmd": [{
            "args": ["./Main"],
            "env": ["PATH=/opt/gcc/bin:/usr/bin:/bin", "HOME=/w"],
            "files": [{"content": "1 2\n"}, {"name": "stdout", "max": 67108864}, {"name": "stderr", "max": 67108864, "pipe": true}],
            "cpuLimit": 5200000000u64, "clockLimit": 6000000000u64,
            "memoryLimit": 1048576000u64, "stackLimit": 1048576000u64, "procLimit": 32,
            "cpuSetLimit": "3",
            "copyIn": {"Main": {"fileId": "FID"}},
            "copyOutCached": ["stdout", "stderr"],
        }]})
    );
}

/// インタラクティブ: cmd 0 が提出、cmd 1 が interactor。stdin と stdout はパイプでつなぐ。
#[test]
fn cpp23_interactive_request() {
    let f = LanguagesFile::load_checked(&root("languages.toml")).unwrap();
    let lang = f.find("cpp23").unwrap();
    let ids = BTreeMap::from([("Main".to_string(), "FID".to_string())]);
    let interactor_copy_in = BTreeMap::from([
        ("interactor".to_string(), CmdFile::src("/cache/checker/abc")),
        ("in.txt".to_string(), CmdFile::src("/cache/tc/u/01.in")),
        ("ans.txt".to_string(), CmdFile::src("/cache/tc/u/01.out")),
    ]);
    let req = request::interactive_run(
        lang,
        request::run_copy_in(lang, "ignored", &ids),
        request::RunLimits {
            time_limit_ms: 2000,
            memory_limit: request::DEFAULT_MEMORY_LIMIT,
        },
        Some("3"),
        interactor_copy_in,
        Some("3"),
    );
    assert_eq!(
        serde_json::to_value(&req).unwrap(),
        json!({"cmd": [{
            "args": ["./Main"],
            "env": ["PATH=/opt/gcc/bin:/usr/bin:/bin", "HOME=/w"],
            "files": [null, null, {"name": "stderr", "max": 4096, "pipe": true}],
            "cpuLimit": 2200000000u64, "clockLimit": 3000000000u64,
            "memoryLimit": 1048576000u64, "stackLimit": 1048576000u64, "procLimit": 32,
            "cpuSetLimit": "3",
            "copyIn": {"Main": {"fileId": "FID"}},
            "copyOut": ["stderr"],
        }, {
            "args": ["./interactor", "in.txt", "out.txt", "ans.txt"],
            "env": ["PATH=/usr/bin:/bin", "HOME=/w"],
            "files": [null, null, {"name": "stderr", "max": 65536}],
            "cpuLimit": 10000000000u64, "clockLimit": 20000000000u64,
            "memoryLimit": 1073741824u64, "stackLimit": 1073741824u64, "procLimit": 1,
            "cpuSetLimit": "3",
            "copyIn": {
                "interactor": {"src": "/cache/checker/abc"},
                "in.txt": {"src": "/cache/tc/u/01.in"},
                "ans.txt": {"src": "/cache/tc/u/01.out"},
            },
            "copyOut": ["stderr", "out.txt?"],
            "copyOutMax": 65536,
        }],
        "pipeMapping": [
            {"in": {"index": 0, "fd": 1}, "out": {"index": 1, "fd": 0}},
            {"in": {"index": 1, "fd": 1}, "out": {"index": 0, "fd": 0}},
        ]})
    );
    // user_stderr を保存するときは提出の stderr だけを上げる（interactor は 64 KiB のまま）。
    let v = serde_json::to_value(request::with_stderr_max(req, 1 << 20)).unwrap();
    assert_eq!(v["cmd"][0]["files"][2]["max"], 1 << 20);
    assert_eq!(v["cmd"][1]["files"][2]["max"], 65536);
}

#[test]
fn python_has_no_compile_and_copies_source() {
    let f = LanguagesFile::load_checked(&root("languages.toml")).unwrap();
    let lang = f.find("python").unwrap();
    assert!(request::compile(lang, "print(1)", None, 1).is_none());
    let req = request::run(
        lang,
        CmdFile::content(""),
        request::run_copy_in(lang, "print(1)", &BTreeMap::new()),
        request::RunLimits {
            time_limit_ms: 1000,
            memory_limit: 256 << 20,
        },
        None,
    );
    let v = serde_json::to_value(&req).unwrap();
    assert_eq!(
        v["cmd"][0]["copyIn"],
        json!({"Main.py": {"content": "print(1)"}})
    );
    assert_eq!(v["cmd"][0]["env"], json!(["PATH=/usr/bin:/bin", "HOME=/w"]));
    assert_eq!(v["cmd"][0]["stackLimit"], v["cmd"][0]["memoryLimit"]);
    assert!(v["cmd"][0].get("cpuSetLimit").is_none());
}

#[test]
fn template_is_copied_before_compile() {
    let f = LanguagesFile::load_checked(&root("languages.toml")).unwrap();
    let lang = f.find("csharp").unwrap();
    let req = request::compile(lang, "class A {}", None, 1).unwrap();
    let v = serde_json::to_value(&req).unwrap();
    let args: Vec<&str> = v["cmd"][0]["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    let compile = lang.compile.as_ref().unwrap();
    assert_eq!(
        args[..4],
        [
            "/bin/sh",
            "-c",
            r#"cp -a "$0"/. . && exec "$@""#,
            "/opt/csharp/template"
        ]
    );
    assert_eq!(
        args[4..],
        compile.iter().map(String::as_str).collect::<Vec<_>>()[..]
    );
    // ソースは copyIn、テンプレートは copyIn しない
    assert_eq!(
        v["cmd"][0]["copyIn"],
        json!({"Main.cs": {"content": "class A {}"}})
    );
    // template が無い言語は包まない
    let cpp = f.find("cpp23").unwrap();
    assert_eq!(request::compile_args(cpp), cpp.compile.clone());
}

#[test]
fn cmd_file_roundtrip() {
    for f in [
        CmdFile::content("x"),
        CmdFile::src("/a"),
        CmdFile::file_id("I"),
        CmdFile::collector("stdout", 1),
    ] {
        let s = serde_json::to_string(&f).unwrap();
        assert_eq!(serde_json::from_str::<CmdFile>(&s).unwrap(), f);
    }
}
