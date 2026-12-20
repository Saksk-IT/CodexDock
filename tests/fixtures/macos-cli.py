#!/usr/bin/env python3
"""Disposable, offline app-server for the packaged Mac helper."""
import json
import os
import sys

if os.getenv("FIXTURE_STAGED"):
    assert os.path.dirname(os.environ["CODEX_HOME"]) == os.environ["EXPECTED_HOME"]
    assert os.path.basename(os.environ["CODEX_HOME"]).startswith(".login-")
else:
    assert os.environ["CODEX_HOME"] == os.environ["EXPECTED_HOME"]
assert os.environ["HTTPS_PROXY"] == "http://127.0.0.1:7711"
assert not os.environ.get("OPENAI_API_KEY")
if sys.argv[1] == "resume":
    assert sys.argv[2] == "10000000-0000-4000-8000-000000000001"
    assert os.getcwd() == os.environ["EXPECTED_DIR"]
    print("resume-ok")
    sys.exit(0)
if sys.argv[1] == "exec":
    if sys.argv[2] == "resume":
        assert sys.argv[3] == "--json" and sys.argv[-1] == "-"
        assert sys.argv[-2] == "10000000-0000-4000-8000-000000000001"
        assert os.getcwd() == os.environ["FIXTURE_CWD"]
        assert sys.stdin.read().strip() == "继续测试"
        print(json.dumps({"type":"thread.started", "thread_id":sys.argv[-2]}))
        print(json.dumps({"type":"item.completed", "text":"private-field"}))
        print(json.dumps({"type":"turn.completed"}))
        sys.exit(0)
    assert "--ephemeral" in sys.argv and "read-only" in sys.argv
    text = sys.stdin.read().strip()
    if "--model" in sys.argv:
        assert sys.argv[sys.argv.index("--model") + 1] == "fixture-model"
        assert text == "自定义测试" and text not in sys.argv
        print("test-ok")
    else:
        assert text == "ciallo"
        print("wake-ok")
    sys.exit(0)
assert sys.argv[1] == "app-server"
for line in sys.stdin:
    request = json.loads(line)
    if request["method"] == "initialized":
        continue
    replies = {
        "initialize": {},
        "account/login/start": {"loginId": "10000000-0000-4000-8000-000000000001",
                                "authUrl": "https://auth.openai.com/fixture"},
        "account/read": {"account": {"type": "chatgpt", "planType": "plus",
                                      "email": "demo@example.invalid"}},
        "account/rateLimits/read": {
            "rateLimitsByLimitId": {"codex": {"secondary": {"windowDurationMins": 300, "usedPercent": 0},
                                              "primary": {"windowDurationMins": 10080, "usedPercent": 13.5}}},
            "rateLimitResetCredits": {"availableCount": 1}},
        "account/rateLimitResetCredit/consume": {"outcome": "reset"},
        "account/usage/read": {"dailyUsageBuckets": [{"startDate": "2026-01-01", "tokens": 1024}]},
        "thread/read": {"thread": {"id": "10000000-0000-4000-8000-000000000001",
                                    "status": {"type": "idle"}, "cwd": os.getenv("FIXTURE_CWD")}},
        "thread/turns/list": {"data": [{"id": "first", "status": "completed", "items": [
            {"type": "userMessage", "content": [{"type": "text", "text": "hello"}]},
            {"type": "commandExecution", "command": "private-field"},
            {"type": "agentMessage", "text": "hi"}]}]},
        "thread/list": {"data": [{"id": "10000000-0000-4000-8000-000000000001", "name": "测试会话",
                                  "status": {"type": "active", "activeFlags": ["approval"]}, "secret": "private-field"},
                                 {"id": "not-a-uuid"}]}
    }
    if os.getenv("FIXTURE_AUTO"):
        row = replies["thread/read"]["thread"]
        row.update(modelProvider="openai",source="cli",ephemeral=False,
                   path=os.path.join(os.environ["CODEX_HOME"],"sessions","rollout-"+row["id"]+".jsonl"))
        replies["thread/turns/list"]["data"] = [{"id":"first","status":"failed",
                                               "error":{"codexErrorInfo":"usageLimitExceeded"}}]
    print(json.dumps({"method": "ignore-this-notification"}))
    print(json.dumps({"id": request["id"], "result": replies[request["method"]]}), flush=True)
    if request["method"] == "account/login/start" and not os.getenv("FIXTURE_WAIT"):
        if os.getenv("FIXTURE_STAGED"):
            import base64
            claims = base64.urlsafe_b64encode(json.dumps({"email":"demo@example.invalid"}).encode()).decode().rstrip("=")
            with open(os.path.join(os.environ["CODEX_HOME"],"auth.json"),"w") as f:
                json.dump({"tokens":{"id_token":"fixture."+claims+".test","access_token":"fixture-access","account_id":"fixture-workspace"}},f)
        for suffix in ["2", "1"]:
            print(json.dumps({"method": "account/login/completed", "params": {
                "loginId": "10000000-0000-4000-8000-00000000000" + suffix, "success": suffix == "1"}}), flush=True)
