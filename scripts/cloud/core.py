"""Release format and provenance checks. Python 3.11+, Node 20+, no pip installs."""
import base64
import hashlib
import http.client
import io
import json
import os
import re
import subprocess
import time
import tomllib
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from pathlib import Path

REPO = "Saksk-IT/CodexDock"
OWNER_ID = "243641538"
REPO_ID = "1503649874"
PUBLIC = "RF8Zsi3Fdj95MVP13aKq8aUVz6X1WlI550oPBOoEklo="
TARGET = "CodexDock-windows-x86_64"
API = f"https://api.github.com/repos/{REPO}"
RELEASES = f"https://github.com/{REPO}/releases"
MIB = 1024 * 1024
SIGNATURE = Path(__file__).with_name("ed25519.mjs")
UPGRADE = "update::tests::github_release_upgrades_a_copy_and_keeps_the_original"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def version(value):
    require(re.fullmatch(r"(?:0|[1-9][0-9]{0,8})(?:\.(?:0|[1-9][0-9]{0,8})){2}", value),
            "Expected stable major.minor.patch")
    return tuple(map(int, value.split(".")))


def filename(v):
    version(v)
    return f"{TARGET}-{v}.exe"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def describe(v, exe):
    version(v)
    require(exe.startswith(b"MZ") and len(exe) <= 64 * MIB, "Invalid Windows executable")
    return dict(target=TARGET, version=v, size=len(exe), sha256=digest(exe))


def payload(m):
    # Must match Manifest::message() including the trailing LF. No JSON or prehash.
    return "{target}\n{version}\n{size}\n{sha256}\n".format(**m).encode("ascii")


def encoded(m):
    return json.dumps(m, indent=2, ensure_ascii=True).encode("ascii")


def verify(m, exe, v, key=PUBLIC):
    expected = describe(v, exe)
    require(type(m.get("size")) is int and m == {**expected, "signature": m.get("signature")},
            "Unexpected manifest fields or executable mismatch")
    sig = m["signature"]
    raw = base64.b64decode(sig, validate=True)
    require(len(raw) == 64 and base64.b64encode(raw).decode() == sig, "Invalid signature encoding")
    result = subprocess.run(["node", SIGNATURE, key, sig], input=payload(expected), check=False)
    require(result.returncode == 0, "Signature rejected")


def simulate(v, exe):
    m = describe(v, exe)
    r = json.loads(subprocess.check_output(["node", SIGNATURE, "simulate"], input=payload(m)))
    public = base64.b64encode(base64.urlsafe_b64decode(r["key"] + "=")).decode()
    require(public != PUBLIC, "Simulation must use a test key")
    m["signature"] = r["signature"]
    verify(m, exe, v, public)
    return m, public


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


def request(url, *, token=None, data=None, method="GET", limit=8 * MIB, missing=False):
    # Do not forward authorization to redirected asset hosts or log signed URLs.
    opener = urllib.request.build_opener(NoRedirect)
    for attempt in range(4):
        current = url
        try:
            for hop in range(6):
                require(current.startswith("https://"), "Non-HTTPS URL")
                headers = {"User-Agent": "CodexDock-release", "Cache-Control": "no-cache"}
                if token and hop == 0:
                    headers["Authorization"] = f"Bearer {token}"
                if data is not None:
                    headers["Content-Type"] = "application/json" if isinstance(data, dict) else "application/octet-stream"
                body = json.dumps(data).encode() if isinstance(data, dict) else data
                req = urllib.request.Request(current, data=body, headers=headers, method=method)
                try:
                    with opener.open(req, timeout=120) as response:
                        result = response.read(limit + 1)
                        require(len(result) <= limit, "Response exceeds limit")
                        return result
                except urllib.error.HTTPError as e:
                    if missing and hop == 0 and e.code == 404:
                        return None
                    if method == "GET" and e.code in (301, 302, 303, 307, 308):
                        current = urllib.parse.urljoin(current, e.headers["Location"])
                        continue
                    if e.code < 500 and e.code != 429:
                        raise RuntimeError(f"GitHub HTTP {e.code}") from None
                    raise
            raise ValueError("Too many redirects")
        except (OSError, http.client.HTTPException):
            if method != "GET" or attempt == 3:
                raise RuntimeError(f"Transport error during {method}") from None
            time.sleep(2 ** attempt)


def api(path, method="GET", data=None, *, missing=False):
    result = request(f"{API}/{path}", token=os.environ["GH_TOKEN"], method=method,
                     data=data, missing=missing)
    return json.loads(result) if result else None


def source(path, sha):
    return base64.b64decode(api(f"contents/{path}?ref={sha}")["content"])


def check_source(sha, v):
    version(v)
    require(re.fullmatch("[a-f0-9]{40}", sha), "Invalid commit")
    require(api("git/ref/heads/main")["object"]["sha"] == sha, "main advanced")
    package = tomllib.loads(source("Cargo.toml", sha).decode())["package"]
    require(package["name"] == "codexdock" and package["version"] == v, "Version mismatch")
    require(source("assets/update.pub", sha).decode().strip() == PUBLIC, "Trust anchor changed")
    notes = source(f"docs/releases/{v}.md", sha).decode()
    require(notes.strip(), "Missing release notes")
    return notes


def validate_run(run, sha):
    require(run["head_sha"] == sha and run["head_branch"] == "main"
            and run["path"] == ".github/workflows/ci.yml"
            and run["event"] in ("push", "workflow_dispatch")
            and str(run["head_repository"]["id"]) == REPO_ID
            and str(run["repository"]["id"]) == REPO_ID
            and run["status"] == "completed" and run["conclusion"] == "success",
            "A successful main Windows CI run at this exact commit is required")


def select_run(sha):
    runs = api(f"actions/workflows/ci.yml/runs?head_sha={sha}&branch=main&per_page=100")["workflow_runs"]
    valid = [r for r in runs if r["event"] in ("push", "workflow_dispatch")]
    require(valid, "Run Windows CI on main first")
    run = max(valid, key=lambda r: r["run_number"])
    validate_run(run, sha)
    return run["id"]


def unpack(data, expected_digest, sha, v, with_test):
    require("sha256:" + digest(data) == expected_digest, "CI archive digest mismatch")
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        sizes = {"codexdock.exe": 64 * MIB, "upgrade-test.exe": 128 * MIB, "build.json": 4096}
        require(sorted(archive.namelist()) == sorted(sizes), "Unexpected archive contents")
        for name, limit in sizes.items():
            require(0 < archive.getinfo(name).file_size <= limit, "Invalid file size")
        exe = archive.read("codexdock.exe")
        metadata = json.loads(archive.read("build.json"))
        require(metadata == {"sha": sha, **describe(v, exe)}, "Wrong build provenance")
        require(not re.search(rb"[a-z]:[\\/]Users[\\/]", exe.replace(b"\0", b""), re.I),
                "Personal path embedded in executable")
        return exe, archive.read("upgrade-test.exe") if with_test else None


def artifact(run_id, sha, v, with_test=False):
    require(str(run_id).isdigit(), "Invalid run")
    run = api(f"actions/runs/{run_id}")
    validate_run(run, sha)
    name = f"windows-x64-{sha}-{run['run_attempt']}"
    results = api(f"actions/runs/{run_id}/artifacts?name={name}")["artifacts"]
    require(len(results) == 1, "Missing or ambiguous CI build. Rerun Windows CI on main")
    item = results[0]
    require(not item["expired"] and item["name"] == name and item["size_in_bytes"] <= 192 * MIB,
            "CI artifact expired or invalid")
    data = request(f"{API}/actions/artifacts/{int(item['id'])}/zip",
                   token=os.environ["GH_TOKEN"], limit=192 * MIB)
    return unpack(data, item["digest"], sha, v, with_test)


def public_package(v, latest=False):
    base = f"{RELEASES}/download/v{v}"
    pointer = f"{RELEASES}/latest/download" if latest else base
    data = request(pointer + "/latest.json", limit=16384)
    exe = request(f"{base}/{filename(v)}", limit=64 * MIB)
    manifest = json.loads(data)
    verify(manifest, exe, v)
    return manifest, exe, data


def output(**values):
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
        for name, value in values.items():
            require("\n" not in str(value) and "\r" not in str(value), "Unsafe output")
            print(f"{name}={value}", file=out)
