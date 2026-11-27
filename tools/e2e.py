#!/usr/bin/env python3
"""e2e の本体（tools/e2e.sh から呼ぶ。標準ライブラリだけを使う）。

  seed    問題・テストケース・checker・提出を DB と fake-gcs に入れる
  wait    全提出の判定が終わるまで待つ（rejudge のケースは途中でリジャッジする）
  verify  期待値と比べて表を出す（GITHUB_STEP_SUMMARY があればそこにも書く）

DB は `docker compose exec mariadb` で、GCS は 127.0.0.1:$E2E_GCS_PORT で触る。
"""

import json
import os
import subprocess
import sys
import time
import tomllib
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
E2E = ROOT / "tests" / "e2e"
COMPOSE = ["docker", "compose", "-f", str(ROOT / "compose.e2e.yaml")]
GCS = f"http://127.0.0.1:{os.environ.get('E2E_GCS_PORT', '4453')}"
SOURCE_BUCKET = "e2e-source"
TESTCASE_BUCKET = "e2e-testcase"
OUTPUT_BUCKET = "e2e-output"  # デバッグ提出の出力（S7b。compose.e2e.yaml の MOFE_GCS_OUTPUT_BUCKET）
DEFAULT_CHECKER_PATH = "checker_sources/wcmp.cpp"
FINAL = {"AC", "WA", "TLE", "MLE", "OLE", "QLE", "RE", "CE", "IE"}
STATE = E2E / ".state.json"  # rejudge したかどうか（wait → verify）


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
        COMPOSE + ["exec", "-T", "mariadb", "mysql", "-uroot", "-proot", "-N", "-B", "mofe"],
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

    stmts = ["SET FOREIGN_KEY_CHECKS = 0;"]
    tc_id = 0
    set_id = 0
    for p in problems.values():
        checker_path = p.get("checker_path")
        upload(SOURCE_BUCKET, checker_path or DEFAULT_CHECKER_PATH, (E2E / "checkers" / p["checker"]).read_bytes())
        stmts.append(
            "INSERT INTO problems (id, uuid, difficulty, statement, `constraints`, input_format, output_format,"
            " checker_path, execution_time_limit, created_at, updated_at) VALUES"
            f" ({p['id']}, {q(p['uuid'])}, 'e2e', '', '', '', '', {q(checker_path) if checker_path else 'NULL'},"
            f" {p['time_limit']}, NOW(6), NOW(6));"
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


def verify():
    _, cases = load()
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
    gojudge = f"http://127.0.0.1:{os.environ.get('E2E_GOJUDGE_PORT', '5051')}"
    with urllib.request.urlopen(gojudge + "/file", timeout=10) as resp:
        left = json.loads(resp.read() or b"{}")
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


if __name__ == "__main__":
    cmd = sys.argv[1] if len(sys.argv) > 1 else ""
    if cmd == "seed":
        seed()
    elif cmd == "wait":
        wait(float(os.environ.get("E2E_TIMEOUT", "600")))
    elif cmd == "verify":
        verify()
    else:
        sys.exit("usage: e2e.py seed|wait|verify")
