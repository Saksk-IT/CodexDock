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
    if opened.exists():
        item.update(pid=int(opened.read_text()), started=123456)
    accounts = [dict(row(name, name), isAccount=True, ownerId="unit" if name == current else None)
                for name in ("original", "spare")]
    emit(dict(instances=[item], library=accounts, desktop=window, cli="test-only", models=[], efforts=[]))
elif command == "account":
    key = current if sys.argv[2] == "unit" else sys.argv[2]
    emit(dict(email=key + "@example.invalid", updated=int(time.time()), binding=key, loginKey=key,
              limits=dict(short=100 if key == "spare" else 0, week=100)))
elif command == "watch-turn":
    items = request()["items"]
    assert len(items) == 2
    emit([dict(item, project=item["cwd"], turn="turn-" + item["id"], state="quota", sent=False, desktop=True)
          for item in items])
elif command == "switch-plan":
    assert request()["second"] == "spare" and not swapped
    emit(dict(skydive=[]))
elif command == "bind":
    data = request()
    assert not swapped and data["first"] == "original" and data["second"] == data["account"] == "spare"
    (root / "swapped").touch()
    emit({})
elif command == "desktop-bound":
    assert request() == {"account": "spare", "second": "spare"} and swapped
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
