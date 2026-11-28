#!/usr/bin/env python3
"""e2e の本体（tools/e2e.sh から呼ぶ。標準ライブラリだけを使う）。

  seed    問題・テストケース・checker・提出を DB と fake-gcs に入れる
  wait    全提出の判定が終わるまで待つ（rejudge のケースは途中でリジャッジする）
  verify  期待値と比べて表を出す（GITHUB_STEP_SUMMARY があればそこにも書く）
  webhook Discord の webhook と Healthchecks.io の代わり（compose の webhook サービスで動く。S7c）
  shadow  verify の後に、読み取り専用のユーザーで shadow 比較を流し、自分自身との比較で
          「それ以外」が 0 件であることと、DB が変わっていないことを確かめる（S9b。SHADOW=1）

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
OUTPUT_BUCKET = "e2e-output"  # デバッグ提出の出力（S7b。compose.e2e.yaml の MOFE_GCS_OUTPUT_BUCKET）
DEFAULT_CHECKER_PATH = "checker_sources/wcmp.cpp"
FINAL = {"AC", "WA", "TLE", "MLE", "OLE", "QLE", "RE", "CE", "IE"}
STATE = E2E / ".state.json"  # rejudge したかどうか（wait → verify）
SHADOW_JSONL = E2E / ".shadow.jsonl"  # shadow の出力（S9b）
# DB の接続先（compose.e2e.yaml の mysql の固定 IP。証明書の SAN もこの IP）。worker と同じく証明書を検証する。
DB_TLS = "172.30.99.10:3306/mofe?ssl-mode=verify_identity&ssl-ca=/etc/mofe-judge/db-ca.pem"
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
]
# shadow 比較の読み取り専用のユーザー（手順書の当日 10 と同じ SQL。パスワードは e2e だけのもの）
SHADOW_USER = "mofe_shadow"
SHADOW_PASSWORD = "shadow-e2e"
SHADOW_TABLES = ["submissions", "testcase_results", "testcases", "testcase_sets", "testcase_testcase_sets", "problems"]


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


def sql(query):
    """SQL を実行して、行（タブ区切りの列）のリストを返す。"""
    r = subprocess.run(
        COMPOSE + ["exec", "-T", "mysql", "mysql", "-uroot", "-proot", "-N", "-B", "mofe"],
        input=query, capture_output=True, text=True,
    )
    if r.returncode != 0:
        sys.exit(f"SQL が失敗した: {r.stderr}\n{query}")
    return [line.split("\t") for line in r.stdout.splitlines() if line]


def q(s):
    return "'" + s.replace("\\", "\\\\").replace("'", "''") + "'"


def gcs(method, path, data=None, ctype="application/json"):
    req = urllib.request.Request(GCS + path, data=data, method=method, headers={"Content-Type": ctype})
    with urllib.request.urlopen(req, timeout=30) as resp:
        return resp.read()


def upload(bucket, name, data):
    query = urllib.parse.urlencode({"uploadType": "media", "name": name})
    gcs("POST", f"/upload/storage/v1/b/{bucket}/o?{query}", data, "application/octet-stream")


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
        upload(SOURCE_BUCKET, checker_path or DEFAULT_CHECKER_PATH, (E2E / "checkers" / p["checker"]).read_bytes())
        stmts.append(
            "INSERT INTO problems (id, uuid, contest_id, difficulty, statement, `constraints`, input_format,"
            " output_format, checker_path, execution_time_limit, created_at, updated_at) VALUES"
            f" ({p['id']}, {q(p['uuid'])}, {contests.get(p.get('contest'), 'NULL')}, 'e2e', '', '', '', '',"
            f" {q(checker_path) if checker_path else 'NULL'}, {p['time_limit']}, NOW(6), NOW(6));"
        )
        ids = {}
        for name in p["testcases"]:
            tc_id += 1
            ids[name] = tc_id
            for kind, d in (("input", "in"), ("output", "out")):
                upload(TESTCASE_BUCKET, f"{p['uuid']}/{kind}/{name}", (E2E / "problems" / p["name"] / d / name).read_bytes())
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
        stmts.append(
            "INSERT INTO submissions (id, user_id, problem_id, path, status, lang, output_capture, created_at, updated_at)"
            f" VALUES ({c['id']}, 1, {p['id']}, {q(path)}, 'WJ', {q(c['lang'])}, {capture},"
            f" NOW(6) - INTERVAL {age} SECOND, NOW(6) - INTERVAL {age} SECOND);"
        )
    sql("\n".join(stmts))
    STATE.write_text(json.dumps({"rejudged": []}))
    print(f"seed: 問題 {len(problems)} 件、提出 {n} 件")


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


def wait(timeout):
    _, cases = load()
    state = json.loads(STATE.read_text())
    pending_rejudge = {c["id"] for c in cases if c.get("rejudge")} - set(state["rejudged"])
    deadline = time.time() + timeout
    while time.time() < deadline:
        rs = rows()
        for sid in sorted(pending_rejudge):
            r = rs[sid]
            # 判定中（トークンあり）で、testcase_results ができ始めたらリジャッジする。
            if r[3] == "0" and int(r[5]) >= 1:
                rejudge(sid)
                pending_rejudge.discard(sid)
                state["rejudged"].append(sid)
                STATE.write_text(json.dumps(state))
                print(f"wait: 提出 {sid} を判定中にリジャッジした（testcase_results {r[5]} 件の時点）")
        done = [r for r in rs.values() if r[1] in FINAL and r[3] == "1"]
        if len(done) == len(cases) and not pending_rejudge:
            print(f"wait: 全 {len(cases)} 件の判定が終わった")
            return
        time.sleep(0.2)
    rs = rows()
    sys.exit("wait: 時間切れ。" + ", ".join(f"{sid}:{r[1]}" for sid, r in rs.items()))


def check_outputs(c):
    """testcase_results.outputs と、fake-gcs に保存された中身を確かめる（S7b）。問題点のリストを返す。"""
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
                problems.append(f"{name} {stream}: GCS の中身 {len(body)} バイト（saved {m['saved']}）")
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


def check_notifications(problems, cases):
    """IE の通知（S7c）: notify = true の提出がちょうど1回ずつ出てきて、ほかの提出は出てこない。
    (問題点のリスト, 表に出す行) を返す。通知は判定の後に送られるので、少し待つ。"""
    want = {c["id"]: c for c in cases if c.get("notify")}
    deadline = time.time() + 20
    while True:
        got = notifications()
        # 提出 ID は Embed の title（「IE: 提出 18」）から読む。
        seen = [
            int(m)
            for msg in got["discord"]
            for e in msg.get("embeds", [])
            for m in re.findall(r"提出 (\d+)", e.get("title", ""))
        ]
        if set(want) <= set(seen) or time.time() > deadline:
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
    for msg in got["discord"]:
        if "詰まり" in message_text(msg) or "詰まって" in message_text(msg):
            problems_found.append("判定待ちの詰まりの通知が届いた")
        if msg.get("allowed_mentions") != {"parse": []}:
            problems_found.append(f"allowed_mentions: {msg.get('allowed_mentions')}")
    lines = [f"Discord の通知: {len(got['discord'])} 通、Healthchecks.io の ping: {got['pings']} 回"]
    for msg in got["discord"]:
        lines.append("")
        lines.extend("> " + line for line in message_text(msg).splitlines())
        lines.extend(f"> （リンク {e['url']}）" for e in msg.get("embeds", []) if e.get("url"))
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
        "| ケース | 言語 | 期待 | 結果 | point | 件数 | 時間 ms | メモリ KB | 判定 |",
        "|---|---|---|---|---|---|---|---|---|",
    ]
    ok_all = True
    for c in cases:
        r = rs[c["id"]]
        status, point, results = r[1], r[2], int(r[5])
        ok = status == c["status"] and point == str(c["point"]) and results == c["results"] and r[4] != ""
        notes = []
        output_problems = check_outputs(c)
        if output_problems:
            ok = False
            notes.extend(output_problems)
        elif "output_capture" in c:
            notes.append(f"出力 {len(c['outputs']['streams'])} ストリーム × {results} 件")
        if c.get("rejudge"):
            if c["id"] in state["rejudged"]:
                notes.append("判定中にリジャッジ")
            else:
                ok = False
                notes.append("リジャッジできなかった")
        ok_all &= ok
        lines.append(
            f"| {c['name']} | {c['lang']} | {c['status']} {c['point']} ({c['results']}) | {status} | {point} | {results}"
            f" | {r[6]} | {r[7]} | {'OK' if ok else 'NG'}{'（' + '、'.join(notes) + '）' if notes else ''} |"
        )
    bench = sql("SELECT id, image_tag, IFNULL(cpu_model, ''), slots, IFNULL(bench_ms, 'NULL') FROM judge_workers")
    lines.append("")
    for w in bench:
        lines.append(f"judge_workers: id={w[0]} image_tag={w[1]} cpu_model={w[2]!r} slots={w[3]} **bench_ms={w[4]}**")
    notify_problems, notify_lines = check_notifications(problems, cases)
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
            f.write(f"### e2e（{os.environ.get('SANDBOX', '')} {os.environ.get('SANDBOX_IMAGE', '')}）\n\n{text}\n\n")
    if not ok_all:
        sys.exit("verify: 期待値と違うケースがある")
    print("verify: すべて期待値と一致")


def worker_grant_sql(db, password):
    """worker のユーザーを作る SQL（手順書の当日 10 と同じ。接続元は '%'）。"""
    lines = ["CREATE ROLE 'mofe_worker_role';"]
    lines += [f"GRANT {privs} ON `{db}`.`{t}` TO 'mofe_worker_role';" for privs, t in WORKER_GRANTS]
    lines += [
        f"CREATE USER '{WORKER_USER}'@'%' IDENTIFIED BY '{password}' REQUIRE SSL;",
        f"GRANT 'mofe_worker_role' TO '{WORKER_USER}'@'%';",
        f"SET DEFAULT ROLE ALL TO '{WORKER_USER}'@'%';",
    ]
    return "\n".join(lines)


def shadow_grant_sql(db, password):
    """読み取り専用のユーザーを作る SQL（手順書の当日 10 と同じ。接続元は '%'）。"""
    lines = [f"CREATE USER '{SHADOW_USER}'@'%' IDENTIFIED BY '{password}' REQUIRE SSL;"]
    lines += [f"GRANT SELECT ON `{db}`.`{t}` TO '{SHADOW_USER}'@'%';" for t in SHADOW_TABLES]
    return "\n".join(lines)


def db_snapshot():
    """DB に書いていないことを確かめるための控え。"""
    return {
        "rows": rows(),
        "workers": sql("SELECT * FROM judge_workers ORDER BY id"),
        "checksum": sql("CHECKSUM TABLE submissions, testcase_results, judge_workers"),
    }


def shadow():
    _, cases = load()
    n = len(cases)
    sql(shadow_grant_sql("mofe", SHADOW_PASSWORD))
    # worker の heartbeat が judge_workers を書き換えないように止める。
    subprocess.run(COMPOSE + ["--profile", "worker", "stop", "worker"], check=True)
    before = db_snapshot()
    ie = sorted(sid for sid, r in before["rows"].items() if r[1] == "IE")

    run = COMPOSE + ["--profile", "worker", "run", "--rm", "-T", "--no-deps"]
    url = f"mysql://{SHADOW_USER}:{SHADOW_PASSWORD}@{DB_TLS}"
    with open(SHADOW_JSONL, "wb") as out:
        subprocess.run(
            run + ["-e", f"MOFE_DB_URL={url}", "worker", "shadow", "--from", "1", "--to", str(n)],
            stdout=out, check=True,
        )
    lines = [json.loads(line) for line in SHADOW_JSONL.read_text().splitlines() if line.strip()]
    report = subprocess.run(
        run + ["worker", "shadow-report", "-"],
        input=SHADOW_JSONL.read_bytes(), capture_output=True,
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
    errors = [(line["id"], line["error"]) for line in lines if line["error"] is not None]
    if len(judged) != n - len(ie):
        problems.append(f"判定した数 {len(judged)}（IE 以外は {n - len(ie)}）")
    if skipped != ie:
        problems.append(f"比べない提出 {skipped}（IE の提出は {ie}）")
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
    print(f"shadow: 判定 {len(judged)} 件、比べない {len(skipped)} 件（IE）、「それ以外」0 件、DB は変わっていない")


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
            print("webhook:", message_text(json.loads(body)).replace("\n", " | "), flush=True)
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
    else:
        sys.exit("usage: e2e.py seed|wait|verify|webhook|shadow")
