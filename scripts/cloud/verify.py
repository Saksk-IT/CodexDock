"""Read-only Windows validation. Run the CI test harness only in an unprivileged job."""
import json
import os
import subprocess
import tempfile
import time
from pathlib import Path

import signer
from core import (API, UPGRADE, artifact, describe, digest, encoded, filename, public_package,
                  request, require, simulate, verify)


def test_binary(program, name, **settings):
    # Do not pass GitHub tokens, workflow commands or cloud credentials to the child.
    keep = {"path", "pathext", "systemroot", "windir", "comspec", "temp", "tmp", "userprofile"}
    env = {k: v for k, v in os.environ.items() if k.lower() in keep}
    result = subprocess.run([program, "--ignored", "--exact", name], env={**env, **settings},
                            capture_output=True, timeout=360)
    require(result.returncode == 0 and b"test result: ok. 1 passed" in result.stdout,
            f"Installer validation failed: {name}")


def strict(program, root, v, exe, data, key=None):
    dest = root / v
    dest.mkdir(exist_ok=True)
    (dest / filename(v)).write_bytes(exe)
    (dest / "latest.json").write_bytes(data)
    test = "cloud_legacy_manifest"
    if key:
        (dest / "test.pub").write_text(key, "ascii")
        test = "cloud_candidate_rehearsal"
    test_binary(program, f"update::tests::{test}", DOCK_TEST_PACKAGE=str(dest), DOCK_TEST_VERSION=v)
    print(f"Rust verification OK: v{v}, {digest(exe)}", flush=True)


def historical(program, root):
    for v in ("0.4.23", "0.5.0"):
        _, exe, data = public_package(v)
        strict(program, root, v, exe, data)


def rehearse(program, root, sha, v, exe):
    from test_publish import DraftApi
    m, key = simulate(v, exe)
    files = {filename(v): exe, "latest.json": encoded(m)}
    dry = DraftApi()
    dry.run(sha, v, files)
    require(dry.uploads == list(files) and dry.patches == 1, "Dry run failed")
    strict(program, root, v, exe, files["latest.json"], key)
    print("Dry run complete. No tag, remote draft, release or production signature.")


def read_back(sha, v):
    for attempt in range(5):
        try:
            latest = json.loads(request(f"{API}/releases/latest"))
            require(latest["tag_name"] == "v" + v and not latest["draft"]
                    and not latest["prerelease"] and latest["immutable"], "Unexpected latest")
            require(signer.target_tag(v) == sha, "Tag mismatch")
            m, exe, data = public_package(v, latest=True)
            assets = {filename(v): exe, "latest.json": data}
            require(len(latest["assets"]) == len(assets)
                    and {a["name"] for a in latest["assets"]} == assets.keys(), "Assets differ")
            for item in latest["assets"]:
                content = assets[item["name"]]
                require(item["state"] == "uploaded" and item["size"] == len(content)
                        and item["digest"] == "sha256:" + digest(content), "Asset mismatch")
            require(data == encoded(m), "Manifest encoding mismatch")
            return exe, data
        except (RuntimeError, ValueError):
            if attempt == 4:
                raise
            time.sleep(5 * (attempt + 1))


def validate():
    mode, sha, v, previous, _ = signer.context()
    phase = os.environ["DOCK_PHASE"]
    candidate, harness = artifact(os.environ["DOCK_RUN"], sha, v, with_test=True)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        program = root / "upgrade-test.exe"
        program.write_bytes(harness)
        if mode in ("probe", "rehearse"):
            historical(program, root)
            if mode == "rehearse":
                rehearse(program, root, sha, v, candidate)
            return
        require(mode == "publish", "Unsupported operation")
        if phase == "candidate":
            m = {**describe(v, candidate), "signature": os.environ["DOCK_SIGNATURE"]}
            verify(m, candidate, v)
            strict(program, root, v, candidate, encoded(m))
            return
        require(phase in ("publish", "verify"), "Unknown verification phase")
        exe, data = read_back(sha, v)
        if phase == "publish":
            require(candidate == exe, "Published file differs from the signed CI run")
        # On later verify-only runs the CI binary may have been rebuilt after retention expired.
        strict(program, root, v, exe, data)
        _, prior, _ = public_package(previous)
        archive = root / "CodexDock/releases"
        archive.mkdir(parents=True)
        (archive / filename(previous)).write_bytes(prior)
        test_binary(program, UPGRADE, LOCALAPPDATA=tmp, CODEXDOCK_TEST_FROM_VERSION=previous)
        print(f"Anonymous download, upgrade, backup and repeat check OK: v{previous} -> v{v}")


if __name__ == "__main__":
    validate()
