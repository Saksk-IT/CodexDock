"""Exercise Swift's scheduler and progress pipe against synthetic accounts only."""
import json
import os
from pathlib import Path
import sys
import time

root = Path(__file__).parent
assert root.name == "test-home" and root.parent.name.startswith("layout-host.")
assert Path(os.environ["HOME"]) == root
command = sys.argv[1]
swapped = (root / "swapped").exists()
active = (root / "active").exists()
forced = (root / "forced").exists()
stop = root / "switch-id"
opened = root / "window-pid"
closed = root / "original-closed"
old_process = dict(pid=654321, started=98765)
def desktop():
    if opened.exists():
        return dict(pid=int(opened.read_text()), started=123456)
    return None if closed.exists() else old_process


current = "spare" if swapped else "original"
window = str(root.parent / "WindowTest.app")


def emit(data):
    print(json.dumps(data), flush=True)


def request():
    return json.loads(sys.stdin.readline())


def wait_for(file):
    for _ in range(200):
        if file.is_file():
            return
        time.sleep(.05)
    raise RuntimeError("test gate timed out")


def row(name, account):
    return dict(id=name, name=name, home=str(root / name), workdir=str(root), hasLogin=True,
                binding=account, options=dict(group="", note="", tags=[], proxy="", taskProxy="",
                                              favorite=False, flagged=False, archived=False))


if command == "list":
    item = dict(row("unit", current), accountId=current)
    if desktop():
        item.update(desktop())
    accounts = [dict(row(name, name), isAccount=True, ownerId="unit" if name == current else None)
                for name in ("original", "spare")]
    emit(dict(instances=[item], library=accounts, desktop=window, cli="test-only", models=[], efforts=[]))
elif command in ("native-account", "account"):
    if command == "account":
        assert sys.argv[2] == "spare", "only the inactive spare has no desktop connection"
    else:
        assert sys.argv[2] == "unit" and request() == desktop()
    key = current if sys.argv[2] == "unit" else sys.argv[2]
    emit(dict(email=key + "@example.invalid", updated=int(time.time()), binding=key, loginKey=key,
              plan="plus", userId=key, bridgeCompatible=not (root / "old-bridge").exists(), skydive=dict(endsAt=int(time.time()) + 86400, trial=None),
              activeQuitCompatible=not (root / "old-bridge").exists(),
              limits=dict(short=100 if key == "spare" or forced else 0, week=100)))
elif command == "watch-turn":
    data = request()
    assert all(data[k] == v for k, v in desktop().items())
    assert not swapped or data.get("handoff")
    if data["beforeQuit"]:
        (root / "verified-idle").touch()
    items = data["items"]
    if data.get("handoff"):
        assert "since" not in data
        assert [i["id"] for i in items] == (["one"] if (root / "single-mode").exists() else ["one", "two"])
    elif (root / "single-mode").exists():
        assert data["since"] == old_process["started"] and not items
        items = [dict(id=key, cwd=str(root / key)) for key in ("one", "two")]
    targets = [dict(item, project=item["cwd"], desktopContext="context-" + item["id"], policyContext="verified",
                    turn="turn-" + item["id"], state="quota", quotaSystemError=True, sent=False, desktop=True, ended=int(time.time())-5)
               for item in items]
    if active:
        if swapped:
            assert data["switchID"] == stop.read_text()
            assert time.time() - (root / "native-ready").stat().st_mtime > 2.8
            targets[0].update(state="interrupted", switchInterrupted=True)
            if (root / "native-resumed").exists():
                targets[0].update(state="running", switchInterrupted=False)
        else:
            targets[0].update(state="running", quotaSystemError=False)
            if data["beforeQuit"]:
                assert data["activeQuit"]
                if (root / "finished-before-quit").exists():
                    targets[0].update(state="completed")
    if (root / "progressed").exists():
        targets[0].update(turn="manual-turn", state="running")
    if (root / "claimed").exists():
        targets[0].update(sent=True)
    if (root / "other-running").exists():
        targets.append(dict(id="other", cwd=str(root / "other"), project="another-project",
                            turn="busy", state="running", sent=False, desktop=True))
    emit(targets)
elif command == "switch-plan":
    assert request()["second"] == "spare" and not swapped
    emit(dict(desktop=desktop(), skydive=[]))
elif command == "desktop-clients":
    emit(dict(desktop=desktop(), skydive=[]))
elif command == "quit-idle":
    data = request()
    assert not (root / "old-bridge").exists()
    assert all(data[k] == v for k, v in old_process.items()) and not closed.exists()
    assert data["binding"] == data["loginKey"] == "original" and (root / "verified-idle").is_file()
    selected = ["one"] if (root / "single-mode").exists() else ["one", "two"]
    expected = [
        dict(id=key, cwd=str(root / key), project=str(root / key), turn="turn-" + key,
             desktop=True, desktopContext="context-" + key, policyContext="verified") for key in selected
    ]
    if active:
        assert data["activeQuit"] and data.get("testSwitch", False) == forced
        assert data["short"] == 5 and data["week"] == 10
        expected[0].update(running=True)
        stop.write_text(data["switchID"])
    assert data["targets"] == expected
    closed.touch()
    emit(dict(closed=True, recorded=active))
elif command == "bind":
    data = request()
    assert closed.exists() and not swapped and data["first"] == "original" and data["second"] == data["account"] == "spare"
    (root / "swapped").touch()
    emit({})
elif command == "desktop-bound":
    assert request() == {"account": "spare", "second": "spare", "automatic": True} and swapped
    assert os.environ["CODEXDOCK_NATIVE"] == "1"
    (root / "start-desktop").touch()
    wait_for(opened)
    emit({})
elif command == "native-ready":
    assert request() == dict(pid=int(opened.read_text()), started=123456)
    if (root / "offline").exists():
        sys.exit("Error: [desktop_not_ready] 原桌面会话服务未就绪")
    (root / "native-ready").touch()
    emit(dict(ready=True))
elif command == "continue-turn":
    data = request()
    assert (root / "native-ready").is_file() and data["desktop"]
    single = (root / "single-mode").is_file()
    assert data["reveal"] == single and (not single or data["id"] == "one")
    assert data["desktopContext"] == "context-" + data["id"] and data["policyContext"] == "verified"
    assert data["pid"] == int(opened.read_text()) and data["started"] == 123456
    assert opened.exists() and swapped and data["binding"] == data["loginKey"] == "spare"
    assert data["id"] in ("one", "two") and data["prompt"] == "test"
    if active and data["id"] == "one":
        assert data["running"] and data["switchID"] == stop.read_text()
        assert not (root / "native-resumed").exists()
    else:
        assert "switchID" not in data and "running" not in data
    if (root / "policy-change").exists():
        sys.exit("Error: [policy_changed] 原会话的模型或权限已变化，未发送。")
    if (root / "preflight").exists():
        sys.exit("Error: [dispatch_deferred] 发送前额度查询超时")
    (root / ("sent-" + data["id"])).touch(exist_ok=False)
    emit(dict(phase="sent"))
    if (root / "lose-receipt").exists():
        sys.exit("Error: [dispatch_unconfirmed] 连接中断")
    for phase in ("accepted", "running"):
        emit(dict(phase=phase))
    wait_for(root / "complete")
    emit(dict(id=data["id"], completed=True))
else:
    raise RuntimeError("unexpected test command")
