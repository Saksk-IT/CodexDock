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
              plan="plus", userId=key, skydive=dict(endsAt=int(time.time()) + 86400, trial=None),
              limits=dict(short=100 if key == "spare" else 0, week=100)))
elif command == "watch-turn":
    data = request()
    assert all(data[k] == v for k, v in old_process.items()) and not closed.exists()
    if data["beforeQuit"]:
        (root / "verified-idle").touch()
    items = data["items"]
    if (root / "single-mode").exists():
        assert data["since"] == old_process["started"] and not items
        items = [dict(id=key, cwd=str(root / key)) for key in ("one", "two")]
    assert len(items) == 2
    targets = [dict(item, project=item["cwd"], desktopContext="context-" + item["id"],
                    turn="turn-" + item["id"], state="quota", sent=False, desktop=True)
               for item in items]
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
    assert all(data[k] == v for k, v in old_process.items()) and not closed.exists()
    assert data["binding"] == data["loginKey"] == "original" and (root / "verified-idle").is_file()
    selected = ["one"] if (root / "single-mode").exists() else ["one", "two"]
    assert data["targets"] == [
        dict(id=key, cwd=str(root / key), project=str(root / key), turn="turn-" + key,
             desktop=True, desktopContext="context-" + key) for key in selected
    ]
    closed.touch()
    emit(dict(closed=True))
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
    (root / "native-ready").touch()
    emit(dict(ready=True))
elif command == "continue-turn":
    data = request()
    assert (root / "native-ready").is_file() and data["desktop"]
    single = (root / "single-mode").is_file()
    assert data["reveal"] == single and (not single or data["id"] == "one")
    assert data["desktopContext"] == "context-" + data["id"]
    assert data["pid"] == int(opened.read_text()) and data["started"] == 123456
    assert opened.exists() and swapped and data["binding"] == data["loginKey"] == "spare"
    assert data["id"] in ("one", "two") and data["prompt"] == "test"
    for phase in ("sent", "accepted", "running"):
        emit(dict(phase=phase))
    (root / ("sent-" + data["id"])).touch()
    wait_for(root / "complete")
    emit(dict(id=data["id"], completed=True))
else:
    raise RuntimeError("unexpected test command")
