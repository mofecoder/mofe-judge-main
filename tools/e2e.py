#!/usr/bin/env python3
"""e2e の本体（tools/e2e.sh から呼ぶ。標準ライブラリだけを使う）。

  seed    問題・テストケース・checker・提出を DB と fake-gcs に入れる
  wait    全提出のジャッジが終わるまで待つ（rejudge のケースは途中でリジャッジする）
  verify  期待値と比べて表を出す（GITHUB_STEP_SUMMARY があればそこにも書く）
  webhook Discord の webhook と Healthchecks.io の代わり（compose の webhook サービスで動く）
  shadow  verify の後に、読み取り専用のユーザーで shadow 比較を流し、自分自身との比較で
          「それ以外」が 0 件であることと、DB が変わっていないことを確かめる（SHADOW=1）
  stop    ジャッジ中（長いコンパイル、長い実行）の worker を `docker compose stop -t 25` で止め、
          止まるまでの秒数、提出がジャッジ待ちに戻ること、起動し直した後にジャッジし終え、go-judge に
          fileId が残らないことを確かめる（Spot の回収の再現。STOP=1）
  resilience  ジャッジ中に DB を再起動する、DB を 60 秒止める（docker compose pause）、その時点の接続の
          パケットを黙って捨て続ける（iptables。GCE が使われていない接続を落とすのに近い）。どれでも
          worker が止まったままにならず、ジャッジし終えて heartbeat が戻ることを確かめる（RESILIENCE=1）

DB は `docker compose exec mysql`（root）で、GCS は 127.0.0.1:$E2E_GCS_PORT、webhook は
127.0.0.1:$E2E_WEBHOOK_PORT で触る。
"""

import json
import os
import re
import subprocess
import sys
import time
import tomllib
import urllib.error
import urllib.parse
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
E2E = ROOT / "tests" / "e2e"
COMPOSE = ["docker", "compose", "-f", str(ROOT / "compose.e2e.yaml")]
GCS = f"http://127.0.0.1:{os.environ.get('E2E_GCS_PORT', '4453')}"
WEBHOOK = f"http://127.0.0.1:{os.environ.get('E2E_WEBHOOK_PORT', '4460')}"
SITE_URL = "https://mofe.example"  # compose.e2e.yaml の MOFE_NOTIFY_SITE_URL
SOURCE_BUCKET = "e2e-source"
TESTCASE_BUCKET = "e2e-testcase"
OUTPUT_BUCKET = (
    "e2e-output"  # デバッグ提出の出力（compose.e2e.yaml の MOFE_GCS_OUTPUT_BUCKET）
)
DEFAULT_CHECKER_PATH = "checker_sources/wcmp.cpp"
FINAL = {"AC", "WA", "TLE", "MLE", "OLE", "QLE", "RE", "CE", "IE"}
CODE_TEST_FINAL = {"OK", "CE", "TLE", "MLE", "OLE", "RE", "IE"}
STATE = E2E / ".state.json"  # rejudge したかどうか（wait → verify）
SHADOW_JSONL = E2E / ".shadow.jsonl"  # shadow の出力
# DB の接続先（compose.e2e.yaml の mysql の固定 IP。証明書の SAN もこの IP）。worker と同じく証明書を検証する。
DB_TLS = (
    "172.30.99.10:3306/mofe?ssl-mode=verify_identity&ssl-ca=/etc/mofe-judge/db-ca.pem"
)
# worker のユーザー（手順書の当日 10 と同じ role と権限。パスワードは e2e だけのもの。compose.e2e.yaml の MOFE_DB_URL）
WORKER_USER = "mofe_worker"
WORKER_PASSWORD = "worker-e2e"
WORKER_GRANTS = [
    ("SELECT, UPDATE", "submissions"),
    ("SELECT, INSERT, DELETE", "testcase_results"),
    ("SELECT, INSERT, UPDATE", "judge_workers"),
    ("SELECT", "problems"),
    ("SELECT", "testcases"),
    ("SELECT", "testcase_sets"),
    ("SELECT", "testcase_testcase_sets"),
    ("SELECT", "contests"),
    ("SELECT, UPDATE", "code_tests"),  # deploy.md の 9（手順書の当日 10 には無い）
]
# shadow 比較の読み取り専用のユーザー（手順書の当日 10 と同じ SQL。パスワードは e2e だけのもの）
SHADOW_USER = "mofe_shadow"
SHADOW_PASSWORD = "shadow-e2e"
SHADOW_TABLES = [
    "submissions",
    "testcase_results",
    "testcases",
    "testcase_sets",
    "testcase_testcase_sets",
    "problems",
]


def load():
    with open(E2E / "cases.toml", "rb") as f:
        data = tomllib.load(f)
    problems = {p["name"]: p for p in data["problem"]}
    for i, p in enumerate(data["problem"], 1):
        p["id"] = i
    for i, c in enumerate(data["case"], 1):
        c["id"] = i
        if c["problem"] not in problems:
            sys.exit(f"case {c['name']}: 問題 {c['problem']} が無い")
    return problems, data["case"]


def load_code_tests():
    """コードテストのケース。id は 1 から順に振る。"""
    with open(E2E / "cases.toml", "rb") as f:
        data = tomllib.load(f)
    code_tests = data.get("code_test", [])
    for i, c in enumerate(code_tests, 1):
        c["id"] = i
    return code_tests


def sql(query):
    """SQL を実行して、行（タブ区切りの列）のリストを返す。"""
    r = subprocess.run(
        # 文字コードを付けないとクライアントが latin1 になり、日本語が二重に符号化される。
        COMPOSE
        + [
            "exec",
            "-T",
            "mysql",
            "mysql",
            "--default-character-set=utf8mb4",
            "-uroot",
            "-proot",
            "-N",
            "-B",
            "mofe",
        ],
        input=query,
        check=False,
        capture_output=True,
        text=True,
    )
    if r.returncode != 0:
        sys.exit(f"SQL が失敗した: {r.stderr}\n{query}")
    return [line.split("\t") for line in r.stdout.splitlines() if line]


def q(s):
    return "'" + s.replace("\\", "\\\\").replace("'", "''") + "'"


def gcs(method, path, data=None, ctype="application/json"):
    req = urllib.request.Request(
        GCS + path, data=data, method=method, headers={"Content-Type": ctype}
    )
    with urllib.request.urlopen(req, timeout=30) as resp:
        return resp.read()


def upload(bucket, name, data):
    query = urllib.parse.urlencode({"uploadType": "media", "name": name})
    gcs(
        "POST",
        f"/upload/storage/v1/b/{bucket}/o?{query}",
        data,
        "application/octet-stream",
    )


def seed():
    problems, cases = load()
    for _ in range(60):
        try:
            gcs("GET", "/storage/v1/b")
            break
        except OSError:
            time.sleep(1)
    for b in (SOURCE_BUCKET, TESTCASE_BUCKET, OUTPUT_BUCKET):
        try:
            gcs("POST", "/storage/v1/b", json.dumps({"name": b}).encode())
        except urllib.error.HTTPError as e:
            if e.code != 409:
                raise

    sql(worker_grant_sql("mofe", WORKER_PASSWORD))
    stmts = ["SET FOREIGN_KEY_CHECKS = 0;"]
    tc_id = 0
    set_id = 0
    contests = {}
    for p in problems.values():
        if "contest" in p and p["contest"] not in contests:
            contests[p["contest"]] = len(contests) + 1
            stmts.append(
                "INSERT INTO contests (id, slug, name, start_at, end_at, created_at, updated_at) VALUES"
                f" ({contests[p['contest']]}, {q(p['contest'])}, 'e2e', NOW(6), NOW(6), NOW(6), NOW(6));"
            )
        checker_path = p.get("checker_path")
        if "checker" in p:
            upload(
                SOURCE_BUCKET,
                checker_path or DEFAULT_CHECKER_PATH,
                (E2E / "checkers" / p["checker"]).read_bytes(),
            )
        # インタラクティブ: interactor を source バケットの interactor_path に置く。
        interactor_path = p.get("interactor_path")
        if "interactor" in p:
            upload(
                SOURCE_BUCKET,
                interactor_path,
                (E2E / "interactors" / p["interactor"]).read_bytes(),
            )
        knockout = {True: "TRUE", False: "FALSE"}.get(p.get("tle_knockout"), "NULL")
        stmts.append(
            "INSERT INTO problems (id, uuid, contest_id, difficulty, statement, `constraints`, input_format,"
            " output_format, checker_path, execution_time_limit, tle_knockout, judge_type, interactor_path,"
            " created_at, updated_at) VALUES"
            f" ({p['id']}, {q(p['uuid'])}, {contests.get(p.get('contest'), 'NULL')}, 'e2e', '', '', '', '',"
            f" {q(checker_path) if checker_path else 'NULL'}, {p['time_limit']}, {knockout},"
            f" {q(p.get('judge_type', 'batch'))}, {q(interactor_path) if interactor_path else 'NULL'},"
            " NOW(6), NOW(6));"
        )
        ids = {}
        for name in p["testcases"]:
            tc_id += 1
            ids[name] = tc_id
            for kind, d in (("input", "in"), ("output", "out")):
                upload(
                    TESTCASE_BUCKET,
                    f"{p['uuid']}/{kind}/{name}",
                    (
                        E2E / "problems" / p.get("files", p["name"]) / d / name
                    ).read_bytes(),
                )
            stmts.append(
                f"INSERT INTO testcases (id, problem_id, name, created_at, updated_at)"
                f" VALUES ({tc_id}, {p['id']}, {q(name)}, NOW(6), NOW(6));"
            )
        for s in p["sets"]:
            set_id += 1
            stmts.append(
                "INSERT INTO testcase_sets (id, problem_id, name, points, aggregate_type, is_sample, created_at, updated_at)"
                f" VALUES ({set_id}, {p['id']}, {q(s['name'])}, {s['points']}, {s['aggregate']}, {int(s['sample'])}, NOW(6), NOW(6));"
            )
            for name in s["testcases"]:
                stmts.append(
                    "INSERT INTO testcase_testcase_sets (testcase_id, testcase_set_id, created_at, updated_at)"
                    f" VALUES ({ids[name]}, {set_id}, NOW(6), NOW(6));"
                )
    n = len(cases)
    for c in cases:
        path = f"e2e/{c['id']}/{c['source']}"
        upload(SOURCE_BUCKET, path, (E2E / "sources" / c["source"]).read_bytes())
        p = problems[c["problem"]]
        # 先に並べたケースほど古い（先に確保される）。
        age = n - c["id"] + 1
        capture = q(c["output_capture"]) if "output_capture" in c else "NULL"
        knockout = "TRUE" if c.get("tle_knockout") else "FALSE"
        stmts.append(
            "INSERT INTO submissions (id, user_id, problem_id, path, status, lang, output_capture, tle_knockout,"
            " created_at, updated_at)"
            f" VALUES ({c['id']}, 1, {p['id']}, {q(path)}, 'WJ', {q(c['lang'])}, {capture}, {knockout},"
            f" NOW(6) - INTERVAL {age} SECOND, NOW(6) - INTERVAL {age} SECOND);"
        )
    code_tests = load_code_tests()
    for c in code_tests:
        path = f"code_test_sources/e2e/{c['id']}"
        upload(SOURCE_BUCKET, path, (E2E / "sources" / c["source"]).read_bytes())
        stdin = q(c["stdin"]) if "stdin" in c else "NULL"
        age = len(code_tests) - c["id"] + 1
        stmts.append(
            "INSERT INTO code_tests (id, user_id, path, status, lang, standard_in, created_at, updated_at)"
            f" VALUES ({c['id']}, 1, {q(path)}, 'WJ', {q(c['lang'])}, {stdin},"
            f" NOW(6) - INTERVAL {age} SECOND, NOW(6) - INTERVAL {age} SECOND);"
        )
    sql("\n".join(stmts))
    STATE.write_text(json.dumps({"rejudged": []}))
    print(
        f"seed: 問題 {len(problems)} 件、提出 {n} 件、コードテスト {len(code_tests)} 件"
    )


def rejudge(sid):
    """Rails のリジャッジ（api/contests_controller.rb）と同じ更新。"""
    sql(
        "BEGIN;"
        " UPDATE submissions SET status = 'WR', point = NULL, execution_time = NULL, execution_memory = NULL,"
        " compile_error = NULL, judge_token = NULL, lease_until = NULL, judge_attempts = 0, updated_at = NOW(6)"
        f" WHERE id = {sid};"
        f" DELETE FROM testcase_results WHERE submission_id = {sid};"
        " COMMIT;"
    )


def rows():
    return {
        int(r[0]): r
        for r in sql(
            "SELECT s.id, s.status, IFNULL(s.point, 'NULL'), s.judge_token IS NULL, IFNULL(s.judge_worker, ''),"
            " (SELECT COUNT(*) FROM testcase_results t WHERE t.submission_id = s.id),"
            " IFNULL(s.execution_time, 'NULL'), IFNULL(s.execution_memory, 'NULL')"
            " FROM submissions s ORDER BY s.id"
        )
    }


def ran_testcases(sid):
    """提出の testcase_results のテストケースの名前（名前順）。"""
    return [
        r[0]
        for r in sql(
            "SELECT t.name FROM testcase_results r JOIN testcases t ON t.id = r.testcase_id"
            f" WHERE r.submission_id = {sid} ORDER BY t.name"
        )
    ]


def code_test_rows():
    """コードテストの行。出力は HEX で受け取る（mysql -B は改行などをエスケープするため）。"""
    cols = [
        "id",
        "status",
        "token_null",
        "judge_worker",
        "exit_code",
        "stdout_hex",
        "stdout_chars",
        "stdout_size",
        "stderr_hex",
        "stderr_size",
        "compile_error",
        "time",
        "memory",
    ]
    rs = sql(
        "SELECT id, status, judge_token IS NULL, IFNULL(judge_worker, ''), IFNULL(exit_code, 'NULL'),"
        " IFNULL(HEX(standard_out), 'NULL'), IFNULL(CHAR_LENGTH(standard_out), 'NULL'),"
        " IFNULL(stdout_size, 'NULL'), IFNULL(HEX(standard_error), 'NULL'), IFNULL(stderr_size, 'NULL'),"
        " IFNULL(HEX(compile_error), 'NULL'), IFNULL(execution_time, 'NULL'), IFNULL(execution_memory, 'NULL')"
        " FROM code_tests ORDER BY id"
    )
    return {int(r[0]): dict(zip(cols, r)) for r in rs}


def unhex(h):
    return None if h == "NULL" else bytes.fromhex(h).decode("utf-8")


def wait(timeout):
    _, cases = load()
    code_tests = load_code_tests()
    state = json.loads(STATE.read_text())
    pending_rejudge = {c["id"] for c in cases if c.get("rejudge")} - set(
        state["rejudged"]
    )
    deadline = time.time() + timeout
    while time.time() < deadline:
        rs = rows()
        for sid in sorted(pending_rejudge):
            r = rs[sid]
            # ジャッジ中（トークンあり）で、testcase_results ができ始めたらリジャッジする。
            if r[3] == "0" and int(r[5]) >= 1:
                rejudge(sid)
                pending_rejudge.discard(sid)
                state["rejudged"].append(sid)
                STATE.write_text(json.dumps(state))
                print(
                    f"wait: 提出 {sid} をジャッジ中にリジャッジした（testcase_results {r[5]} 件の時点）"
                )
        done = [r for r in rs.values() if r[1] in FINAL and r[3] == "1"]
        ct_done = [
            r
            for r in code_test_rows().values()
            if r["status"] in CODE_TEST_FINAL and r["token_null"] == "1"
        ]
        if (
            len(done) == len(cases)
            and len(ct_done) == len(code_tests)
            and not pending_rejudge
        ):
            print(
                f"wait: 全 {len(cases)} 件のジャッジと {len(code_tests)} 件のコードテストが終わった"
            )
            return
        time.sleep(0.2)
    rs = rows()
    cts = code_test_rows()
    sys.exit(
        "wait: タイムアウト。"
        + ", ".join(f"{sid}:{r[1]}" for sid, r in rs.items())
        + "。コードテスト "
        + ", ".join(f"{i}:{r['status']}" for i, r in cts.items())
    )


def check_outputs(c):
    """testcase_results.outputs と、fake-gcs に保存された中身を確かめる。問題点のリストを返す。"""
    got = sql(
        "SELECT t.name, IFNULL(r.outputs, 'NULL') FROM testcase_results r"
        f" JOIN testcases t ON t.id = r.testcase_id WHERE r.submission_id = {c['id']} ORDER BY t.id"
    )
    want = c.get("outputs")
    if "output_capture" not in c:
        return [f"{name}: outputs が NULL でない" for name, o in got if o != "NULL"]
    problems = []
    seen = {}
    for name, o in got:
        if o == "NULL":
            problems.append(f"{name}: outputs が NULL")
            continue
        meta = json.loads(o)
        streams = meta["streams"]
        if sorted(streams) != sorted(want["streams"]):
            problems.append(f"{name}: ストリーム {sorted(streams)}")
        for stream, m in streams.items():
            if m.get("error"):
                problems.append(f"{name} {stream}: error {m['error']}")
                continue
            if m["truncated"] != (stream in want.get("truncated", [])):
                problems.append(f"{name} {stream}: truncated {m['truncated']}")
            if stream in want.get("saved", {}) and m["saved"] != want["saved"][stream]:
                problems.append(f"{name} {stream}: saved {m['saved']}")
            obj = urllib.parse.quote(meta["prefix"] + stream, safe="")
            body = gcs("GET", f"/storage/v1/b/{OUTPUT_BUCKET}/o/{obj}?alt=media")
            if len(body) != m["saved"]:
                problems.append(
                    f"{name} {stream}: GCS の中身 {len(body)} バイト（saved {m['saved']}）"
                )
            seen[(name, stream)] = body.decode("utf-8", "replace")
    for name, expect in want.get("contains", {}).items():
        for stream, text in expect.items():
            if text not in seen.get((name, stream), ""):
                problems.append(f"{name} {stream}: {text!r} を含まない")
    return problems


def notifications():
    with urllib.request.urlopen(WEBHOOK + "/received", timeout=10) as resp:
        return json.loads(resp.read())


def message_text(msg):
    """content と Embed の title、description、field、footer をつないだ文。"""
    parts = [msg.get("content", "")]
    for e in msg.get("embeds", []):
        parts.append(e.get("title", ""))
        parts.append(e.get("description", ""))
        parts.extend(f"{f['name']}: {f['value']}" for f in e.get("fields", []))
        parts.append(e.get("footer", {}).get("text", ""))
    return "\n".join(p for p in parts if p)


def check_notifications(problems, cases, code_tests):
    """IE の通知: notify = true の提出とコードテストがちょうど1回ずつ出てきて、ほかは出てこない。
    (問題点のリスト, 表に出す行) を返す。通知はジャッジの後に送られるので、少し待つ。"""
    want = {c["id"]: c for c in cases if c.get("notify")}
    want_ct = {c["id"]: c for c in code_tests if c.get("notify")}

    def ids(got, kind):
        # ID は Embed の title（「IE: 提出 18」「IE: コードテスト 9」）から読む。
        return [
            int(m)
            for msg in got["discord"]
            for e in msg.get("embeds", [])
            for m in re.findall(kind + r" (\d+)", e.get("title", ""))
        ]

    # 最初の1通の後は 60 秒（BATCH_WINDOW）まとめてから送るので、それより長く待つ。
    deadline = time.time() + 75
    while True:
        got = notifications()
        seen = ids(got, "提出")
        seen_ct = ids(got, "コードテスト")
        if (
            set(want) <= set(seen) and set(want_ct) <= set(seen_ct)
        ) or time.time() > deadline:
            break
        time.sleep(0.5)
    problems_found = []
    for sid, c in want.items():
        n = seen.count(sid)
        if n != 1:
            problems_found.append(f"{c['name']}: 通知 {n} 回")
        contest = problems[c["problem"]].get("contest")
        link = f"{SITE_URL}/contests/{contest}/submissions/{sid}"
        urls = [e.get("url") for msg in got["discord"] for e in msg.get("embeds", [])]
        if contest and link not in urls:
            problems_found.append(f"{c['name']}: リンク {link} が無い")
    for sid in sorted(set(seen) - set(want)):
        problems_found.append(f"提出 {sid} の通知が届いた")
    for i, c in want_ct.items():
        n = seen_ct.count(i)
        if n != 1:
            problems_found.append(f"{c['name']}: 通知 {n} 回")
    for i in sorted(set(seen_ct) - set(want_ct)):
        problems_found.append(f"コードテスト {i} の通知が届いた")
    for msg in got["discord"]:
        for e in msg.get("embeds", []):
            if "コードテスト" in e.get("title", "") and e.get("url"):
                problems_found.append(f"{e['title']}: リンクがある（{e['url']}）")
    for msg in got["discord"]:
        if "詰まり" in message_text(msg) or "詰まって" in message_text(msg):
            problems_found.append("ジャッジ待ちの詰まりの通知が届いた")
        if msg.get("allowed_mentions") != {"parse": []}:
            problems_found.append(f"allowed_mentions: {msg.get('allowed_mentions')}")
    lines = [
        f"Discord の通知: {len(got['discord'])} 通、Healthchecks.io の ping: {got['pings']} 回"
    ]
    for msg in got["discord"]:
        lines.append("")
        lines.extend("> " + line for line in message_text(msg).splitlines())
        lines.extend(
            f"> （リンク {e['url']}）" for e in msg.get("embeds", []) if e.get("url")
        )
    return problems_found, lines


def gojudge_files():
    """go-judge に残っている fileId。"""
    gojudge = f"http://127.0.0.1:{os.environ.get('E2E_GOJUDGE_PORT', '5051')}"
    with urllib.request.urlopen(gojudge + "/file", timeout=10) as resp:
        return json.loads(resp.read() or b"{}")


def verify():
    problems, cases = load()
    state = json.loads(STATE.read_text()) if STATE.exists() else {"rejudged": []}
    rs = rows()
    lines = [
        "| ケース | 言語 | 期待 | 結果 | point | 件数 | 時間 ms | メモリ KB | 確認 |",
        "|---|---|---|---|---|---|---|---|---|",
    ]
    ok_all = True
    for c in cases:
        r = rs[c["id"]]
        status, point, results = r[1], r[2], int(r[5])
        ok = (
            status == c["status"]
            and point == str(c["point"])
            and results == c["results"]
            and r[4] != ""
        )
        notes = []
        output_problems = check_outputs(c)
        if output_problems:
            ok = False
            notes.extend(output_problems)
        elif "output_capture" in c:
            notes.append(
                f"出力 {len(c['outputs']['streams'])} ストリーム × {results} 件"
            )
        if "ran" in c:
            ran = ran_testcases(c["id"])
            if ran == c["ran"]:
                notes.append(f"TLE ノックアウト: {'、'.join(ran)} を実行")
            else:
                ok = False
                notes.append(f"実行したケース {ran}（期待 {c['ran']}）")
        if c.get("rejudge"):
            if c["id"] in state["rejudged"]:
                notes.append("ジャッジ中にリジャッジ")
            else:
                ok = False
                notes.append("リジャッジできなかった")
        ok_all &= ok
        lines.append(
            f"| {c['name']} | {c['lang']} | {c['status']} {c['point']} ({c['results']}) | {status} | {point} | {results}"
            f" | {r[6]} | {r[7]} | {'OK' if ok else 'NG'}{'（' + '、'.join(notes) + '）' if notes else ''} |"
        )
    bench = sql(
        "SELECT id, image_tag, IFNULL(cpu_model, ''), slots, IFNULL(bench_ms, 'NULL') FROM judge_workers"
    )
    lines.append("")
    for w in bench:
        lines.append(
            f"judge_workers: id={w[0]} image_tag={w[1]} cpu_model={w[2]!r} slots={w[3]} **bench_ms={w[4]}**"
        )
    code_tests = load_code_tests()
    ct_ok, ct_lines = verify_code_tests(code_tests)
    ok_all &= ct_ok
    lines.append("")
    lines.extend(ct_lines)
    notify_problems, notify_lines = check_notifications(problems, cases, code_tests)
    lines.append("")
    lines.extend(notify_lines)
    if notify_problems:
        ok_all = False
        lines.append("")
        lines.append("通知が期待と違う: " + "、".join(notify_problems))
    lines.append("")
    left = gojudge_files()
    lines.append(f"go-judge に残った fileId: {len(left)} 件")
    if left:
        ok_all = False
    text = "\n".join(lines)
    print(text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as f:
            f.write(
                f"### e2e（{os.environ.get('SANDBOX', '')} {os.environ.get('SANDBOX_IMAGE', '')}）\n\n{text}\n\n"
            )
    if not ok_all:
        sys.exit("verify: 期待値と違うケースがある")
    print("verify: すべて期待値と一致")


def verify_code_tests(code_tests):
    """コードテストの最終結果を期待値と比べる。(すべて一致したか, 表の行) を返す。"""
    rs = code_test_rows()
    lines = [
        "| コードテスト | 言語 | 期待 | 結果 | exit_code | stdout（文字 / size） | stderr（size） | 時間 ms | メモリ KB | 確認 |",
        "|---|---|---|---|---|---|---|---|---|---|",
    ]
    ok_all = True
    for c in code_tests:
        r = rs[c["id"]]
        notes = []
        if r["status"] != c["status"]:
            notes.append(f"status {r['status']}")
        if r["token_null"] != "1" or r["judge_worker"] == "":
            notes.append("judge_token か judge_worker")
        for key, col in (
            ("exit_code", "exit_code"),
            ("stdout_size", "stdout_size"),
            ("stderr_size", "stderr_size"),
        ):
            if key in c and r[col] != str(c[key]):
                notes.append(f"{key} {r[col]}（期待 {c[key]}）")
        for key, col in (("stdout", "stdout_hex"), ("stderr", "stderr_hex")):
            if key in c and unhex(r[col]) != c[key]:
                notes.append(f"{key} {unhex(r[col])!r}")
        if "stdout_chars" in c and r["stdout_chars"] != str(c["stdout_chars"]):
            notes.append(f"stdout の文字数 {r['stdout_chars']}")
        if "compile_error" in c and c["compile_error"] not in (
            unhex(r["compile_error"]) or ""
        ):
            notes.append("compile_error")
        if "min_time" in c and (r["time"] == "NULL" or int(r["time"]) < c["min_time"]):
            notes.append(f"時間 {r['time']}")
        ok = not notes
        ok_all &= ok
        lines.append(
            f"| {c['name']} | {c['lang']} | {c['status']} | {r['status']} | {r['exit_code']}"
            f" | {r['stdout_chars']} / {r['stdout_size']} | {r['stderr_size']} | {r['time']} | {r['memory']}"
            f" | {'OK' if ok else 'NG'}{'（' + '、'.join(notes) + '）' if notes else ''} |"
        )
    return ok_all, lines


def worker_grant_sql(db, password):
    """worker のユーザーを作る SQL（手順書の当日 10 と同じ。接続元は '%'）。"""
    lines = ["CREATE ROLE 'mofe_worker_role';"]
    lines += [
        f"GRANT {privs} ON `{db}`.`{t}` TO 'mofe_worker_role';"
        for privs, t in WORKER_GRANTS
    ]
    lines += [
        f"CREATE USER '{WORKER_USER}'@'%' IDENTIFIED BY '{password}' REQUIRE SSL;",
        f"GRANT 'mofe_worker_role' TO '{WORKER_USER}'@'%';",
        f"SET DEFAULT ROLE ALL TO '{WORKER_USER}'@'%';",
    ]
    return "\n".join(lines)


def shadow_grant_sql(db, password):
    """読み取り専用のユーザーを作る SQL（手順書の当日 10 と同じ。接続元は '%'）。"""
    lines = [f"CREATE USER '{SHADOW_USER}'@'%' IDENTIFIED BY '{password}' REQUIRE SSL;"]
    lines += [
        f"GRANT SELECT ON `{db}`.`{t}` TO '{SHADOW_USER}'@'%';" for t in SHADOW_TABLES
    ]
    return "\n".join(lines)


def db_snapshot():
    """DB に書いていないことを確かめるための控え。"""
    return {
        "rows": rows(),
        "workers": sql("SELECT * FROM judge_workers ORDER BY id"),
        "checksum": sql(
            "CHECKSUM TABLE submissions, testcase_results, judge_workers, code_tests"
        ),
    }


def shadow():
    _, cases = load()
    n = len(cases)
    sql(shadow_grant_sql("mofe", SHADOW_PASSWORD))
    # worker の heartbeat が judge_workers を書き換えないように止める。
    subprocess.run(COMPOSE + ["--profile", "worker", "stop", "worker"], check=True)
    before = db_snapshot()
    ie = sorted(sid for sid, r in before["rows"].items() if r[1] == "IE")
    # TLE ノックアウトを選んだ提出も比べない（shadow は全部のケースを実行するため）。
    knockout = sorted(c["id"] for c in cases if c.get("tle_knockout"))
    uncompared = sorted(ie + knockout)

    run = COMPOSE + ["--profile", "worker", "run", "--rm", "-T", "--no-deps"]
    url = f"mysql://{SHADOW_USER}:{SHADOW_PASSWORD}@{DB_TLS}"
    with open(SHADOW_JSONL, "wb") as out:
        subprocess.run(
            run
            + [
                "-e",
                f"MOFE_DB_URL={url}",
                "worker",
                "shadow",
                "--from",
                "1",
                "--to",
                str(n),
            ],
            stdout=out,
            check=True,
        )
    lines = [
        json.loads(line)
        for line in SHADOW_JSONL.read_text().splitlines()
        if line.strip()
    ]
    report = subprocess.run(
        run + ["worker", "shadow-report", "-"],
        input=SHADOW_JSONL.read_bytes(),
        check=False,
        capture_output=True,
    )
    text = report.stdout.decode()
    print(text)
    sys.stderr.write(report.stderr.decode())

    problems = []
    if report.returncode != 0:
        problems.append(f"shadow-report の終了コード {report.returncode}")
    if sorted(line["id"] for line in lines) != list(range(1, n + 1)):
        problems.append(f"JSONL の id: {sorted(line['id'] for line in lines)}")
    judged = [line for line in lines if line["skip"] is None and line["error"] is None]
    skipped = sorted(line["id"] for line in lines if line["skip"] is not None)
    errors = [
        (line["id"], line["error"]) for line in lines if line["error"] is not None
    ]
    if len(judged) != n - len(uncompared):
        problems.append(
            f"ジャッジした数 {len(judged)}（IE と TLE ノックアウト以外は {n - len(uncompared)}）"
        )
    if skipped != uncompared:
        problems.append(
            f"比べない提出 {skipped}（IE の提出は {ie}、TLE ノックアウトは {knockout}）"
        )
    if errors:
        problems.append(f"エラー {errors}")
    left = gojudge_files()
    if left:
        problems.append(f"go-judge に残った fileId {len(left)} 件")
    after = db_snapshot()
    for k in before:
        if before[k] != after[k]:
            problems.append(f"DB が変わった（{k}）")

    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as f:
            f.write(f"### shadow（e2e の提出を自分自身と比べる）\n\n{text}\n")
    if problems:
        sys.exit("shadow: " + "、".join(problems))
    print(
        f"shadow: ジャッジ {len(judged)} 件、比べない {len(skipped)} 件（IE、TLE ノックアウト）、「それ以外」0 件、DB は変わっていない"
    )


# ---- stop と resilience: seed の提出の後ろに提出を足して使う ----

STOP_TIMEOUT = 25  # 本番の shutdown script と同じ（deploy/gce/shutdown.sh）


def summary(title, text):
    print(text)
    path = os.environ.get("GITHUB_STEP_SUMMARY")
    if path:
        with open(path, "a") as f:
            f.write(f"### {title}\n\n{text}\n\n")


def next_submission_id():
    return int(sql("SELECT IFNULL(MAX(id), 0) + 1 FROM submissions")[0][0])


def add_submission(problem, lang, source):
    """提出を 1 件足して id を返す（seed と同じ形。いちばん新しいので最後に確保される）。"""
    sid = next_submission_id()
    path = f"e2e/{sid}/{source}"
    upload(SOURCE_BUCKET, path, (E2E / "sources" / source).read_bytes())
    sql(
        "INSERT INTO submissions (id, user_id, problem_id, path, status, lang, created_at, updated_at)"
        f" VALUES ({sid}, 1, {problem['id']}, {q(path)}, 'WJ', {q(lang)}, NOW(6), NOW(6));"
    )
    return sid


def submission(sid):
    """(status, judge_token が NULL か, judge_attempts)"""
    r = sql(
        f"SELECT status, judge_token IS NULL, judge_attempts FROM submissions WHERE id = {sid}"
    )[0]
    return r[0], r[1] == "1", int(r[2])


def wait_for(pred, timeout, what):
    deadline = time.time() + timeout
    while time.time() < deadline:
        if pred():
            return
        time.sleep(0.2)
    sys.exit(f"{what}: {timeout} 秒待っても来ない")


def worker_up():
    """worker が止まっていれば起動し、起動時ベンチマークが終わる（ジャッジを始める）まで待つ。"""
    running = subprocess.run(
        COMPOSE + ["--profile", "worker", "ps", "--status", "running", "-q", "worker"],
        check=False,
        capture_output=True,
        text=True,
    ).stdout.strip()
    if running:
        return
    before = sql("SELECT NOW(6)")[0][0]
    subprocess.run(
        COMPOSE + ["--profile", "worker", "up", "-d", "worker"],
        check=True,
        capture_output=True,
    )
    wait_for(
        lambda: (
            sql(
                "SELECT COUNT(*) FROM judge_workers WHERE bench_ms IS NOT NULL"
                f" AND started_at >= {q(before)}"
            )[0][0]
            != "0"
        ),
        180,
        "worker の起動",
    )


def worker_exit_code():
    cid = subprocess.run(
        COMPOSE + ["--profile", "worker", "ps", "-a", "-q", "worker"],
        check=False,
        capture_output=True,
        text=True,
    ).stdout.strip()
    r = subprocess.run(
        ["docker", "inspect", "-f", "{{.State.ExitCode}}", cid],
        check=False,
        capture_output=True,
        text=True,
    )
    return r.stdout.strip()


def heartbeat_ago():
    r = sql(
        "SELECT TIMESTAMPDIFF(SECOND, heartbeat_at, NOW(6)) FROM judge_workers WHERE id = 'e2e-worker'"
    )
    return int(r[0][0])


def stop():
    problems, _ = load()
    aplusb = problems["aplusb"]
    # 長い実行のために TL を延ばす（verify と shadow の後なので、ほかのケースには関わらない）。
    sql(f"UPDATE problems SET execution_time_limit = 10000 WHERE id = {aplusb['id']};")
    trials = [
        ("長いコンパイル（約 16 秒、Mac）", "slow_compile.cpp", "CP"),
        ("長い実行（TL 10 秒の無限ループ）", "tle_busy.cpp", "WIP"),
    ]
    lines = [
        "| ジャッジ中の段階 | 止めるまでの秒数 | 終了コード | 止めた後 | judge_attempts | 止めた直後の fileId | 起動し直した後 | その後の fileId | 確認 |",
        "|---|---|---|---|---|---|---|---|---|",
    ]
    ok_all = True
    for name, source, stage in trials:
        worker_up()
        sid = add_submission(aplusb, "cpp23", source)
        wait_for(
            lambda sid=sid, stage=stage: (
                submission(sid)[0] == stage and not submission(sid)[1]
            ),
            120,
            f"{name}: {stage}",
        )
        time.sleep(3)
        started = time.time()
        subprocess.run(
            COMPOSE
            + ["--profile", "worker", "stop", "-t", str(STOP_TIMEOUT), "worker"],
            check=True,
            capture_output=True,
        )
        took = time.time() - started
        code = worker_exit_code()
        status, token_null, attempts = submission(sid)
        left = len(gojudge_files())
        worker_up()
        wait_for(
            lambda sid=sid: submission(sid)[0] in FINAL and submission(sid)[1],
            300,
            f"{name}: ジャッジし終える",
        )
        final = submission(sid)[0]
        # 実行中の /run を捨てると、go-judge は提出の stdout（collector の copyOutCached）の fileId を作る
        # （gojudge-facts.md の「`/run` の途中で HTTP を切ったとき」）。止めた直後は残ってよく、起動し直した worker が消す。
        left_after = len(gojudge_files())
        ok = (
            took < STOP_TIMEOUT - 1
            and code == "0"
            and status == "WJ"
            and token_null
            and left_after == 0
        )
        ok_all &= ok
        lines.append(
            f"| {name} | {took:.1f} | {code} | {status}（judge_token {'NULL' if token_null else 'あり'}） | {attempts}"
            f" | {left} | {final} | {left_after} | {'OK' if ok else 'NG'} |"
        )
    summary("stop（ジャッジ中の worker を止める。Spot の回収の再現）", "\n".join(lines))
    if not ok_all:
        sys.exit("stop: 期待と違う")
    print("stop: どちらもジャッジ待ちに戻り、起動し直した後にジャッジし終えた")


def resilience():
    problems, _ = load()
    aplusb = problems["aplusb"]
    sql(f"UPDATE problems SET execution_time_limit = 1000 WHERE id = {aplusb['id']};")
    lines = [
        "| DB に起きたこと | 提出 | 戻ってからジャッジし終えるまでの秒数 | 結果 | heartbeat の ago | 確認 |",
        "|---|---|---|---|---|---|",
    ]
    ok_all = True
    worker_up()

    def trial(name, disturb):
        nonlocal ok_all
        sids = [add_submission(aplusb, "cpp23", "slow_compile.cpp")]
        sids += [add_submission(aplusb, "cpp23", "ac.cpp") for _ in range(4)]
        wait_for(lambda: not submission(sids[0])[1], 120, f"{name}: ジャッジが始まる")
        time.sleep(2)
        disturb()
        back = time.time()
        deadline = back + 300
        while time.time() < deadline:
            rs = [submission(sid) for sid in sids]
            if all(st in FINAL and tn for st, tn, _ in rs):
                break
            time.sleep(1)
        took = time.time() - back
        rs = [submission(sid) for sid in sids]
        done = all(st in FINAL and tn for st, tn, _ in rs)
        # heartbeat は 30 秒ごと。戻った後に 1 回は書かれる。
        time.sleep(35)
        ago = heartbeat_ago()
        ok = done and ago < 45
        ok_all &= ok
        results = "、".join(
            f"{st}" + (f"（{a} 回目）" if a > 1 else "") for st, _, a in rs
        )
        lines.append(
            f"| {name} | {len(sids)} 件 | {took:.0f} | {results} | {ago} | {'OK' if ok else 'NG'} |"
        )

    def restart():
        subprocess.run(COMPOSE + ["restart", "mysql"], check=True, capture_output=True)
        subprocess.run(
            COMPOSE + ["up", "-d", "--wait", "mysql"], check=True, capture_output=True
        )

    def pause():
        subprocess.run(COMPOSE + ["pause", "mysql"], check=True, capture_output=True)
        time.sleep(60)
        subprocess.run(COMPOSE + ["unpause", "mysql"], check=True, capture_output=True)

    def drop_existing():
        """その時点の 3306 の接続のパケットだけを、両方向とも黙って捨て続ける（新しい接続は通る）。
        GCE が使われていない TCP 接続を黙って落としたときに近い。mysql のネットワーク名前空間で iptables を使う。"""
        cid = subprocess.run(
            COMPOSE + ["ps", "-q", "mysql"], check=False, capture_output=True, text=True
        ).stdout.strip()
        script = (
            "apk add -q iptables iproute2 >/dev/null"
            " && ss -Htn state established '( sport = :3306 )' | awk '{print $4}' | while read peer; do"
            "   port=${peer##*:}; ip=${peer%:*}; ip=${ip#[}; ip=${ip%]}; ip=${ip#::ffff:};"
            "   iptables -A INPUT -p tcp -s $ip --sport $port -j DROP;"
            "   iptables -A OUTPUT -p tcp -d $ip --dport $port -j DROP; echo $ip:$port;"
            " done"
        )
        r = subprocess.run(
            [
                "docker",
                "run",
                "--rm",
                "--net",
                f"container:{cid}",
                "--cap-add",
                "NET_ADMIN",
                "alpine:3",
                "sh",
                "-c",
                script,
            ],
            check=True,
            capture_output=True,
            text=True,
        )
        print(
            f"resilience: 捨てる接続 {len(r.stdout.split())} 本: {' '.join(r.stdout.split())}"
        )

    trial("ジャッジ中に再起動（docker compose restart）", restart)
    trial("ジャッジ中に 60 秒止める（docker compose pause）", pause)
    trial("ジャッジ中に、その時点の接続を黙って捨てる（iptables）", drop_existing)
    logs = subprocess.run(
        COMPOSE + ["--profile", "worker", "logs", "--no-color", "worker"],
        check=False,
        capture_output=True,
        text=True,
    ).stdout
    timeouts = logs.count("で終わらない")
    lines.append("")
    lines.append(f"worker のログの「DB の操作が … で終わらない」: {timeouts} 回")
    summary("resilience（DB の再起動と、応答しない DB）", "\n".join(lines))
    if not ok_all:
        sys.exit("resilience: 期待と違う")
    print("resilience: どちらもジャッジし終え、heartbeat が戻った")


def webhook(port):
    """Discord の webhook（POST /hook）と Healthchecks.io（GET /ping/…）の代わり。
    受け取ったものは GET /received で返す。"""
    received = {"discord": [], "pings": 0}

    class Handler(BaseHTTPRequestHandler):
        def do_POST(self):
            body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            if self.path != "/hook":
                self.send_response(404)
                self.end_headers()
                return
            received["discord"].append(json.loads(body))
            print(
                "webhook:",
                message_text(json.loads(body)).replace("\n", " | "),
                flush=True,
            )
            self.send_response(204)
            self.end_headers()

        def do_GET(self):
            if self.path.startswith("/ping/"):
                received["pings"] += 1
                data = b"OK"
            elif self.path == "/received":
                data = json.dumps(received).encode()
            else:
                self.send_response(404)
                self.end_headers()
                return
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def log_message(self, *args):
            pass

    print(f"webhook: {port} 番で待つ", flush=True)
    ThreadingHTTPServer(("0.0.0.0", port), Handler).serve_forever()


if __name__ == "__main__":
    cmd = sys.argv[1] if len(sys.argv) > 1 else ""
    if cmd == "seed":
        seed()
    elif cmd == "wait":
        wait(float(os.environ.get("E2E_TIMEOUT", "600")))
    elif cmd == "verify":
        verify()
    elif cmd == "webhook":
        webhook(int(os.environ.get("WEBHOOK_PORT", "8080")))
    elif cmd == "shadow":
        shadow()
    elif cmd == "stop":
        stop()
    elif cmd == "resilience":
        resilience()
    else:
        sys.exit("usage: e2e.py seed|wait|verify|webhook|shadow|stop|resilience")
