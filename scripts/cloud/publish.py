"""Assemble an immutable GitHub Release. No AWS access or execution of candidate code."""
import os
import time
from urllib.parse import quote

import signer
from core import (REPO, api, artifact, check_source, describe, digest, encoded, filename,
                  request, require, select_run, verify)


def draft(tag):
    # A draft may be missing from /releases/tags. Never guess after a truncated response.
    items = api("releases?per_page=100")
    found = [r for r in items if r["tag_name"] == tag]
    require(len(found) <= 1, "Multiple releases for the same tag")
    return found[0] if found else None


def inspect(release, meta, assets):
    require(all(release[k] == val for k, val in meta.items() if k != "body")
            and release["body"].replace("\r\n", "\n").strip() == meta["body"].strip(),
            "Release draft does not match the approved source")
    names = set()
    for item in release["assets"]:
        name = item["name"]
        require(name in assets and name not in names, "Unexpected or duplicate asset")
        data = assets[name]
        require(item["state"] == "uploaded" and item["size"] == len(data)
                and item["digest"] == "sha256:" + digest(data),
                "Draft asset conflict. Inspect the draft before resuming")
        names.add(name)
    return names


def upload(release_id, name, data):
    url = f"https://uploads.github.com/repos/{REPO}/releases/{release_id}/assets?name={quote(name)}"
    request(url, token=os.environ["GH_TOKEN"], method="POST", data=data)


def assemble(sha, v, notes, assets, gate):
    tag = f"v{v}"
    meta = dict(tag_name=tag, target_commitish=sha, name=f"CodexDock {tag}",
                draft=True, prerelease=False, body=notes)
    release = draft(tag)
    if not release:
        try:
            release = api("releases", "POST", meta)
        except RuntimeError:
            release = draft(tag)
            if not release:
                raise
    path = f"releases/{int(release['id'])}"
    for name, data in assets.items():
        for attempt in range(4):
            if name in inspect(api(path), meta, assets):
                break
            require(attempt < 3, "Upload not confirmed")
            try:
                upload(release["id"], name, data)
            except RuntimeError:
                # The server may already have accepted the entire asset. Read back first.
                time.sleep(2 ** attempt)
    gate()
    require(inspect(api(path), meta, assets) == set(assets), "Missing assets")
    # Publishing the complete draft also creates the tag at target_commitish.
    try:
        api(path, "PATCH", {"draft": False, "prerelease": False, "make_latest": "true"})
    except RuntimeError:
        if api(path)["draft"]:
            raise
    result = api(path)
    require(not result["draft"] and not result["prerelease"] and result["immutable"]
            and result["tag_name"] == tag, "Check visibility and immutability before retrying")


def publish():
    mode, sha, v, previous, issue = signer.context()
    require(mode == "publish", "Not a publication")
    run = os.environ["DOCK_RUN"]
    require(run == os.environ["DOCK_SIGNED_RUN"], "Signing used a different run")
    signer.check_issue(issue, sha)
    notes = check_source(sha, v)
    exe, _ = artifact(run, sha, v)
    m = {**describe(v, exe), "signature": os.environ["DOCK_SIGNATURE"]}
    require(m["sha256"] == os.environ["DOCK_DIGEST"], "Different executable")
    verify(m, exe, v)

    def gate():
        signer.preflight(sha, v, previous)
        require(str(select_run(sha)) == run, "CI changed during publication")

    gate()
    assemble(sha, v, notes, {filename(v): exe, "latest.json": encoded(m)}, gate)
    require(signer.target_tag(v) == sha, "Published tag mismatch")
    print(f"Published immutable v{v}, commit {sha}, Windows CI {run}, SHA-256 {m['sha256']}")


if __name__ == "__main__":
    publish()
