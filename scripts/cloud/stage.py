"""Run after CI's Windows checks. This process has no signing or publishing rights."""
import json
import os
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path

from core import PUBLIC, describe, encoded, filename, require, simulate


def stage():
    sha = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    require(sha == os.environ.get("GITHUB_SHA", sha), "CI commit mismatch")
    v = tomllib.loads(Path("Cargo.toml").read_text("utf8"))["package"]["version"]
    require(Path("assets/update.pub").read_text("ascii").strip() == PUBLIC, "Public key changed")
    # Cargo reports the path of the already-built harness, including GNU/Windows custom paths.
    rows = subprocess.check_output(["cargo", "test", "--locked", "--no-run", "--message-format=json"])
    programs = [r["executable"] for r in map(json.loads, rows.splitlines())
                if r.get("executable") and r["target"]["name"] == "codexdock" and r["profile"]["test"]]
    require(len(programs) == 1, "Expected one CodexDock test program")
    dest = Path("target/cloud-package")
    dest.mkdir(parents=True, exist_ok=True)
    shutil.copyfile("target/release/codexdock.exe", dest / "codexdock.exe")
    shutil.copyfile(programs[0], dest / "upgrade-test.exe")
    binary = (dest / "codexdock.exe").read_bytes()
    metadata = {"sha": sha, **describe(v, binary)}
    (dest / "build.json").write_bytes(encoded(metadata))
    print("Unsigned build", metadata, flush=True)
    # Sign the actual candidate using a throwaway key and run the real installer on a copy.
    manifest, public = simulate(v, binary)
    with tempfile.TemporaryDirectory() as tmp:
        p = Path(tmp)
        (p / filename(v)).write_bytes(binary)
        (p / "latest.json").write_bytes(encoded(manifest))
        (p / "test.pub").write_text(public, encoding="ascii")
        test = "update::tests::cloud_candidate_rehearsal"
        result = subprocess.check_output([dest / "upgrade-test.exe", "--ignored", "--exact", test],
                                         env={**os.environ, "DOCK_TEST_PACKAGE": tmp})
        require(b"test result: ok. 1 passed" in result, "Missing installer rehearsal")
    print("Throwaway signature and upgrade rehearsal passed")


if __name__ == "__main__":
    stage()
