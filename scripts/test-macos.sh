#!/bin/bash
# Inspect the extracted bundle and exercise it with disposable homes and a local fake CLI.
set -euo pipefail
[[ "$(uname -s)" == Darwin && "$(uname -m)" == arm64 ]]
[[ $# == 1 && -f "$1" ]]
if command -v node >/dev/null; then
    node "$(dirname "$0")/../tests/fixtures/desktop-rpc.cjs"
fi
sandbox=$(mktemp -d "${TMPDIR:-/tmp}/codexdock-test.XXXXXXXX")
trap 'rm -rf -- "$sandbox"' EXIT
sandbox=$(cd "$sandbox" && pwd -P)
builder_home=$HOME
export HOME="$sandbox/测试 用户"
project="$sandbox/项目 #1 & test"
mkdir -p "$HOME" "$project"
ditto -x -k "$1" "$sandbox/应用 目录"
app="$sandbox/应用 目录/CodexDock.app"
ui="$app/Contents/MacOS/CodexDock"
runtime="$app/Contents/Helpers/codexdock"
python3 - "$1" <<'PY'
import sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as archive:
    for item in archive.infolist():
        if not item.filename.startswith("CodexDock.app/"):
            continue
        mode = item.external_attr >> 16
        required = 0o555 if item.is_dir() or item.filename.endswith(("/MacOS/CodexDock", "/Helpers/codexdock")) else 0o444
        if mode & required != required or mode & 0o022:
            raise SystemExit(f"Unexpected app permissions {mode:o} on {item.filename}")
PY
codesign --verify --strict --deep "$app"
cmp "$(dirname "$0")/../assets/update.pub" "$app/Contents/Resources/update.pub"
plutil -lint "$app/Contents/Info.plist"
for exe in "$ui" "$runtime"; do
    file "$exe"
    [[ -x "$exe" && "$(lipo -archs "$exe")" == arm64 ]]
    if LC_ALL=C grep -aFq "$builder_home/" "$exe"; then
        echo "Build home path found in binary" >&2
        exit 1
    fi
done

export CODEXDOCK_CLI="$sandbox/模拟 CLI"
export CODEXDOCK_DESKTOP="$sandbox/absent.app"
export SKYDIVE_SETTINGS_TOKEN=fixture SKYDIVE_SETTINGS_SOCKET=fixture ELECTRON_RUN_AS_NODE=1
export CODEX_ELECTRON_USER_DATA_PATH=fixture CODEX_HOME=fixture OPENAI_API_KEY=fixture
cat > "$CODEXDOCK_CLI" <<'FIXTURE'
#!/bin/sh
set -eu
test "$CODEX_HOME" = "$EXPECTED_HOME"
test "$PWD" = "$EXPECTED_DIR"
test -z "${SKYDIVE_SETTINGS_TOKEN-}${SKYDIVE_SETTINGS_SOCKET-}${CODEX_ELECTRON_USER_DATA_PATH-}"
test -z "${OPENAI_API_KEY-}${ELECTRON_RUN_AS_NODE-}"
printf '%s\n' "${1:-cli}"
FIXTURE
chmod 700 "$CODEXDOCK_CLI"
"$ui" --smoke-test | grep -F 'CodexDock UI OK (0)'
a=$("$runtime" create "测试 A" "$project")
b=$("$runtime" create "测试 B")
[[ -n "$a" && -n "$b" && "$a" != "$b" ]]
base="$HOME/Library/Application Support/CodexDock"
export EXPECTED_HOME="$base/instances/$a" EXPECTED_DIR="$project"
[[ "$("$runtime" cli "$a")" == cli ]]
[[ "$("$runtime" resume "$a")" == resume ]]
export EXPECTED_HOME="$base/instances/$b" EXPECTED_DIR="$base/workspaces/$b"
[[ "$("$runtime" cli "$b")" == cli ]]
python3 - "$runtime" "$b" "$sandbox" <<'PY'
import os, pathlib, subprocess, sys, time
exe, instance, directory = sys.argv[1:]
root = pathlib.Path(directory)
fake = root / "foreground-cli"
fake.write_text("""#!/usr/bin/env python3
import os, pathlib, subprocess, sys, time
root = pathlib.Path(__file__).parent
if len(sys.argv) > 1:
    (root / 'alive').touch()
    for _ in range(500):
        if (root / 'done').exists(): break
        time.sleep(0.02)
    (root / 'exited').touch()
    sys.exit()
subprocess.Popen([sys.executable, __file__, 'background'], close_fds=False,
                 stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
for _ in range(400):
    if (root / 'quit').exists(): break
    time.sleep(0.02)
sys.exit(7)
""")
fake.chmod(0o700)
def wait_for(name):
    for _ in range(200):
        if (root / name).exists(): return
        time.sleep(.02)
    raise AssertionError(name)
def check():
    return subprocess.run([exe, 'binding-status', instance], capture_output=True, text=True, timeout=5)
cli = subprocess.Popen([exe, 'cli', instance], env=dict(os.environ, CODEXDOCK_CLI=str(fake)))
try:
    wait_for('alive')
    occupied = check()
    assert occupied.returncode != 0 and '终端' in occupied.stderr and 'would block' not in occupied.stderr
    (root / 'quit').touch()
    assert cli.wait(5) == 7
    assert check().returncode == 0 and not (root / 'exited').exists()
finally:
    (root / 'quit').touch()
    (root / 'done').touch()
    cli.wait(5)
wait_for('exited')
PY
[[ -d "$base/instances/$a/desktop" && -d "$base/instances/$b/desktop" ]]
"$ui" --smoke-test | grep -F 'CodexDock UI OK (2)'
if "$runtime" desktop "$a" 2>"$sandbox/error"; then
    echo "Unexpected fallback from a missing explicit app" >&2
    exit 1
fi
grep -q CODEXDOCK_DESKTOP "$sandbox/error"
cp "$(dirname "$0")/../tests/fixtures/macos-cli.py" "$CODEXDOCK_CLI"
chmod 700 "$CODEXDOCK_CLI"
printf '{"id":"%s","name":"测试 B","options":{"proxy":"localhost:7711"}}' "$b" | "$runtime" configure >/dev/null
"$runtime" account "$b" | python3 -c 'import json,sys
r=json.load(sys.stdin)
assert r["limits"]["week"]==86.5 and r["limits"]["short"]==100
assert r["skydive"]["trial"] is None and "warning" not in r
assert r["limits"]["credits"]==1 and r["daily"][0]["tokens"]==1024'
# A quota job may coexist with a read-only session query.
python3 - "$runtime" "$b" <<'PY'
import fcntl, json, os, pathlib, subprocess, sys
exe, profile = sys.argv[1:]
with (pathlib.Path(os.environ["EXPECTED_HOME"]) / ".dock-job").open("a") as lock:
    fcntl.flock(lock, fcntl.LOCK_EX)
    assert subprocess.run([exe, "account", profile], capture_output=True).returncode != 0
    assert json.loads(subprocess.check_output([exe, "threads", profile], input=b"{}"))["threads"]
PY
echo '{}' | "$runtime" threads "$b" | python3 -c 'import json,sys
r=json.load(sys.stdin)
assert len(r["threads"])==1 and "secret" not in r["threads"][0]
assert r["threads"][0]["waiting"] and r["threads"][0]["status"]=="active"'
thread=10000000-0000-4000-8000-000000000001
printf '{"id":"%s"}' "$thread" | "$runtime" turns "$b" | python3 -c 'import json,sys
data=sys.stdin.read()
assert "private-field" not in data and [m["text"] for m in json.loads(data)["turns"][0]["messages"]]==["hello","hi"]'
export FIXTURE_CWD="$project"
python3 - "$runtime" "$b" "$thread" "$project" <<'PY'
import json, subprocess, sys
exe, instance, thread, project = sys.argv[1:]
def inspect(items):
    return subprocess.run([exe, "inspect", instance], input=json.dumps({"items":items}),
                          text=True, capture_output=True, timeout=10)
ok = {"id":thread,"cwd":project}
rows = json.loads(inspect([ok, {"id":"10000000-0000-4000-8000-000000000002"}]).stdout)
assert rows[0]["reason"] is None and rows[0]["cwd"] == project
assert rows[1]["reason"] and rows[1]["cwd"] is None
assert inspect([ok,ok]).returncode != 0
assert json.loads(inspect([dict(ok,cwd="/moved")]).stdout)[0]["reason"]
PY
EXPECTED_DIR="$project" "$runtime" resume "$b" "$thread" | grep -q resume-ok
"$runtime" resume-here "$b" "$thread" | grep -q resume-ok
if "$runtime" resume "$b" 10000000-0000-4000-8000-000000000002 2>/dev/null; then
    echo 'Mismatched thread was accepted' >&2
    exit 1
fi
echo '{"email":"demo@example.invalid"}' | "$runtime" wake "$b" | grep -q wake-ok
echo '{"email":"demo@example.invalid","model":"fixture-model","effort":"medium","prompt":"自定义测试"}' | "$runtime" test "$b" | grep -q test-ok
if echo '{"email":"different@example.invalid"}' | "$runtime" wake "$b" 2>/dev/null; then
    echo 'Mismatched identity was accepted' >&2
    exit 1
fi
python3 - "$runtime" "$b" <<'PY'
import json, os, subprocess, sys
exe, profile = sys.argv[1:]
for wait in ["", "1"]:
    with subprocess.Popen([exe, "authorize", profile], env=dict(os.environ, CODEXDOCK_JOB="1", FIXTURE_WAIT=wait),
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as job:
        job.stdin.write("{}\n")
        job.stdin.flush()
        assert json.loads(job.stdout.readline())["browser"] == "https://auth.openai.com/fixture"
        if wait:
            job.stdin.close()
            assert job.wait(timeout=10) != 0
        else:
            assert json.loads(job.stdout.readline())["email"] == "demo@example.invalid"
            assert job.wait(timeout=10) == 0
for identity in ["demo", "different"]:
    result = subprocess.run([exe, "redeem", profile], input=json.dumps({
        "email": identity + "@example.invalid", "key": "10000000-0000-4000-8000-000000000002"
    }), capture_output=True, text=True, timeout=10)
    assert (result.returncode == 0) == (identity == "demo")
PY
python3 - "$runtime" "$sandbox" <<'PY'
import json, pathlib, stat, subprocess, sys
exe, sandbox = sys.argv[1], pathlib.Path(sys.argv[2])
def call(command, *, ok=True, **fields):
    result = subprocess.run([exe, command], input=json.dumps(fields), capture_output=True,
                            text=True, timeout=15)
    assert (result.returncode == 0) == ok, command
    assert "fixture-access" not in result.stdout + result.stderr
    return json.loads(result.stdout) if ok else result.stderr

before = call("list")["instances"]
assert len(before) == 2
one, two = sandbox / "账号 A.json", sandbox / "账号 B.jsonl"
paths = [str(one), str(two)]
one.write_text('{"email":"first@example.invalid","group":"A"}', encoding="utf8")
two.write_text("{", encoding="utf8")
call("preview-import", paths=paths, ok=False)
call("import", paths=paths, ok=False)
assert "broken" not in call("contacts", text="second@example.invalid\nbroken", ok=False)
assert call("list")["instances"] == before
two.write_text('{"email":"second@example.invalid"}\n'
               '{"account_name":"third","access_token":"fixture-access","id_token":"fixture-id"}',
               encoding="utf8")
library_before = call("list")["library"]
assert call("preview-import", paths=paths) == {"total": 3, "privateFields": False}
assert call("list")["library"] == library_before
call("import", paths=paths)
call("import", path=str(two))
call("contacts", text="FIRST@example.invalid\r\n\nfourth@example.invalid")
snapshot=call("list")
rows = snapshot["library"]
assert snapshot["instances"] == before and len(rows) == 4
assert all(row["isAccount"] and not row["ownerId"] for row in rows)
for command in ("desktop", "threads", "cli"):
    attempt = subprocess.run([exe,command,rows[0]["id"]],input="{}",capture_output=True,text=True,timeout=10)
    assert attempt.returncode != 0
new = {item["name"]: item for item in rows}
assert new["first@example.invalid"]["options"]["group"] == "A"
assert all(item["hasLogin"] == (name == "third") for name, item in new.items())
out = sandbox / "迁移 文件.json"
minimal_out = sandbox / "不含分组.json"
call("export", path=str(minimal_out), ids=[new["first@example.invalid"]["id"]], includeDetails=False)
minimal = json.loads(minimal_out.read_text(encoding="utf8"))[0]
assert not {"group_name", "account_note", "tags", "account_password", "two_factor_secret"}.intersection(minimal)
pending_out = sandbox / "待授权迁移.json"
call("export", path=str(pending_out), ids=[new["fourth@example.invalid"]["id"]])
assert stat.S_IMODE(pending_out.stat().st_mode) == 0o600
pending_row = json.loads(pending_out.read_text(encoding="utf8"))[0]
assert pending_row["authorization_status"] == "pending"
assert pending_row["email"] == "fourth@example.invalid"
assert "access_token" not in pending_row
call("export", path=str(out), ids=[new["third"]["id"]])
assert stat.S_IMODE(out.stat().st_mode) == 0o600
assert json.loads(out.read_text(encoding="utf8"))[0]["access_token"] == "fixture-access"
ids = [row["id"] for row in new.values()]
call("batch", ids=ids, action="addTag", value="已迁移")
call("batch", ids=ids, action="setGroup", value="演示")
call("batch", ids=ids, action="setTaskProxy", value="localhost:9091")
call("batch", ids=ids, action="setProxy", value="http://invalid/path", ok=False)
call("batch", ids=ids+[ids[0]], action="archive", ok=False)
for row in call("list")["library"]:
    options = row["options"]
    assert options["tags"] == ["已迁移"] and options["group"] == "演示"
    assert options["taskProxy"] == "localhost:9091" and not options["proxy"] and not options["archived"]
copy = sandbox / "带标签.json"
call("export", path=str(copy), ids=[new["third"]["id"]])
tagged = json.loads(copy.read_text(encoding="utf8"))[0]
assert tagged["tags"] == ["已迁移"] and "taskProxy" not in tagged
call("batch", ids=ids, action="archive")
assert all(row["options"]["archived"] for row in call("list")["library"])
call("batch", ids=ids, action="restore")
assert not any(row["options"]["archived"] for row in call("list")["library"])
yaml = sandbox / "节点.yaml"
yaml.write_text('proxies:\n  - {name: example, type: http, server: localhost, port: 7890}\nallow-lan: true\n', encoding="utf8")
node = call("node-import", path=str(yaml))["nodes"][0]
config = call("node-config",value=node["value"],port=30303)
assert not config["allow-lan"] and config["mixed-port"] == 30303 and config["rules"][-1] == "MATCH,REJECT"
assert config["proxies"][0]["name"] == "dock-node"
call("batch", ids=ids, action="setProxy",value="node:"+ids[0])
assert call("list")["library"][0]["options"]["proxy"].startswith("node:")
PY
# Two isolated PKCE attempts. Neither reaches a remote login service.
python3 - "$runtime" "$a" "$b" <<'PY'
import json, os, subprocess, sys, urllib.parse as url
exe, a, b = sys.argv[1:]
def start(profile):
    child = subprocess.Popen([exe, "web-login", profile], env=dict(os.environ, CODEXDOCK_JOB="1"),
                             stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    child.stdin.write('{"callbackPort":1455}\n')
    child.stdin.flush()
    return child
with start(a) as first, start(b) as second:
    def link(child):
        target = url.urlparse(json.loads(child.stdout.readline())["browser"])
        assert target.hostname == "auth.openai.com"
        params = url.parse_qs(target.query)
        assert params["redirect_uri"] == ["http://127.0.0.1:1455/auth/callback"]
        assert params["code_challenge_method"] == ["S256"] and "code_verifier" not in params
        return params
    one, two = link(first), link(second)
    assert one["state"] != two["state"] and one["code_challenge"] != two["code_challenge"]
    second.stdin.write(one["redirect_uri"][0] + "?error=denied&state=" + one["state"][0] + "\n")
    second.stdin.flush()
    assert second.wait(timeout=8) != 0 and first.poll() is None
    assert one["state"][0] not in second.stderr.read()
    first.stdin.close()
    assert first.wait(timeout=8) != 0
PY
python3 - "$runtime" "$b" <<'PY'
import json, pathlib, os, subprocess, sys
exe, profile = sys.argv[1:]
home = pathlib.Path(os.environ["EXPECTED_HOME"])
auth = home / "auth.json"
for email, valid in [("other", False), ("demo", True), ("other", False), ("demo",True)]:
    old = auth.read_bytes() if auth.exists() else None
    with subprocess.Popen([exe, "web-login", profile], env=dict(os.environ, CODEXDOCK_JOB="1", FIXTURE_STAGED="1"),
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as job:
        job.stdin.write(json.dumps({"email":email+"@example.invalid"})+"\n")
        job.stdin.flush()
        assert job.wait(timeout=12) == 0 if valid else job.wait(timeout=12) != 0
        out = job.stdout.read()
        assert "fixture-access" not in out + job.stderr.read()
        if valid:
            assert "binding" in json.loads(out.splitlines()[-1])
        else:
            assert old == (auth.read_bytes() if auth.exists() else None)
        assert not list(home.glob(".login-*"))
thread = "10000000-0000-4000-8000-000000000001"
(home / "sessions").mkdir(exist_ok=True)
(home / "sessions" / ("rollout-"+thread+".jsonl")).touch()
env = dict(os.environ, FIXTURE_AUTO="1")
account = json.loads(subprocess.check_output([exe,"account",profile],env=env))
def watch():
    query = {"items":[{"id":thread,"cwd":os.environ["FIXTURE_CWD"]}]}
    return json.loads(subprocess.check_output([exe,"preview-turn",profile],env=env,
                      input=json.dumps(query).encode()))[0]
row = watch()
assert row["state"] == "quota" and not row["sent"]
def resume(**change):
    request = dict(row, binding=account["binding"],loginKey=account["loginKey"],email=account["email"],
                   prompt="继续测试",short=5,week=10)
    request.update(change)
    with subprocess.Popen([exe,"continue-turn",profile],env=dict(env,CODEXDOCK_JOB="1"),
                          stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True) as job:
        job.stdin.write(json.dumps(request)+"\n")
        job.stdin.flush()
        code = job.wait(timeout=15)
        out = job.stdout.read()
        assert all(text not in out for text in ["private-field","继续测试","fixture-access"])
        return code == 0 and json.loads(out)["completed"]
assert not resume(email="other@example.invalid") and not resume(week=90)
assert not resume(turn="other") and not resume(project="changed") and not watch()["sent"]
# Without a verified instance connection, a desktop turn is never sent.
assert not resume() and not watch()["sent"]
def state():
    return json.loads(subprocess.check_output([exe,"list"]))
def assign(data, valid):
    p = subprocess.run([exe,"bind",profile],input=json.dumps(data),text=True,capture_output=True,timeout=10)
    assert (p.returncode==0)==valid and "fixture-access" not in p.stdout+p.stderr
owner = next(a for a in state()["library"] if a["ownerId"]==profile)
assert owner["email"]=="demo@example.invalid"
login = auth.read_bytes()
import time
env.update(FIXTURE_BATCH="1")
for i in range(2,9):
    (home / "sessions" / ("rollout-"+thread[:-1]+str(i)+".jsonl")).touch()
(pathlib.Path(os.environ["FIXTURE_CWD"]) / "project-2").mkdir()
scan = {"since":int(time.time())-60}
def query(action, data):
    return json.loads(subprocess.check_output([exe,action,profile],env=env,timeout=8,
                                               input=json.dumps(data).encode()))
rows = query("preview-turn",scan)
assert [r["state"] for r in rows] == ["quota","quota","running","waiting","completed","previous"]
assert rows[0]["project"] != rows[1]["project"]
assert subprocess.run([exe,"preview-turn",profile],env=env,input=json.dumps(dict(scan,beforeQuit=True)),
                      text=True,capture_output=True).returncode != 0
def start(target, verb="continue-turn", **extra):
    request = dict(target,binding=account["binding"], loginKey=account["loginKey"], email=account["email"],
                   prompt="继续测试",short=5,week=10,progress=True,**extra)
    job = subprocess.Popen([exe,verb,profile],env=dict(env,CODEXDOCK_JOB="1"),
                           stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,bufsize=0)
    job.stdin.write((json.dumps(request)+"\n").encode())
    return job
trap = home / "unexpected-cli"
env["FIXTURE_REJECT_CLI"] = str(trap)
for verb in ["native-account","watch-turn","open-thread","quit-idle","native-ready","continue-turn","pause-turn"]:
    for pin in [{}, dict(pid=42,started=1)]:
        with start(rows[0],verb,**pin) as pending:
            assert pending.wait(timeout=8) != 0
            assert not trap.exists() and "继续测试" not in pending.stderr.read().decode()
with start(rows[1],pid=42,started=1) as pending:
    assert pending.wait(timeout=8) != 0
    assert not trap.exists() and "继续测试" not in pending.stderr.read().decode()
del env["FIXTURE_REJECT_CLI"]
assert not any(r["sent"] for r in query("preview-turn",scan))
assert auth.read_bytes() == login
print("PASS offline scan, no CLI on disconnected desktop, no turn or login changes")
# A claim left by the desktop must survive unbind and rebind.
(home / ".dock-recovery").mkdir(mode=0o700,exist_ok=True)
(home / ".dock-recovery" / row["turn"]).write_text("claimed\n")
assert watch()["sent"]
assign({"first":"stale","unbind":True},False)
assert auth.read_bytes()==login
assign({"first":owner["binding"],"unbind":True},True)
pool = next(a for a in state()["library"] if a["id"]==owner["id"])
assert not pool["ownerId"] and not auth.exists()
assert (pathlib.Path(pool["home"])/"auth.json").read_bytes()==login
with subprocess.Popen([exe, "web-login", profile], env=dict(os.environ, CODEXDOCK_JOB="1", FIXTURE_STAGED="1"),
                      stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as job:
    job.stdin.write(json.dumps({"email":owner["email"]})+"\n")
    job.stdin.flush()
    assert job.wait(timeout=12) != 0 and "该账号已在账号库" in job.stderr.read()
    assert not auth.exists() and not list(home.glob(".login-*"))
def check_switch(action, data, valid):
    p = subprocess.run([exe,action,profile], input=json.dumps(data), text=True, capture_output=True, timeout=10)
    assert (p.returncode == 0) == valid and "fixture-access" not in p.stdout+p.stderr
    return p
data = {"account":pool["id"],"second":pool["binding"]}
scope = json.loads(subprocess.check_output([exe, "desktop-clients", profile]))
assert scope == {"desktop":None, "skydive":[]}
check_switch("switch-plan",dict(data,second="stale"),False)
assert json.loads(check_switch("switch-plan",data,True).stdout) == scope
assert not auth.exists() and (pathlib.Path(pool["home"])/"auth.json").read_bytes()==login
assign(data,True)
assert "绑定已变更" in check_switch("desktop-bound",dict(data,second="stale"),False).stderr
assert "CODEXDOCK_DESKTOP" in check_switch("desktop-bound",data,False).stderr
assert auth.read_bytes()==login and watch()["sent"]
assert len(state()["instances"])==2
PY
echo 'Apple Silicon bundle checks passed'
