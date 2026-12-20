"""Only invoked from the pinned, main-only reusable workflow. Never run build code here."""
import base64
import json
import os
import re
import subprocess
import tempfile
from pathlib import Path

from core import (OWNER_ID, REPO, REPO_ID, api, artifact, check_source, describe, output,
                  payload, public_package, request, require, select_run, verify, version)

WORKFLOW = f"{REPO}/.github/workflows/release.yml@refs/heads/main"


def dispatch(env, inputs):
    require(env["GITHUB_EVENT_NAME"] == "workflow_dispatch" and env["GITHUB_REF"] == "refs/heads/main"
            and env["GITHUB_REPOSITORY"] == REPO and env["GITHUB_REPOSITORY_ID"] == REPO_ID
            and env["GITHUB_REPOSITORY_OWNER_ID"] == env["GITHUB_ACTOR_ID"] == OWNER_ID
            and env["GITHUB_ACTOR"] == env["GITHUB_TRIGGERING_ACTOR"]
            and env["GITHUB_WORKFLOW_REF"] == WORKFLOW
            and env["GITHUB_REF_PROTECTED"] == "true", "Unauthorized release context")
    mode, sha, v = inputs["mode"], env["GITHUB_SHA"], inputs["version"]
    require(mode in ("rehearse", "probe", "publish"), "Invalid operation")
    require(re.fullmatch("[a-f0-9]{40}", sha) and sha == inputs["commit"], "Dispatch commit changed")
    version(v)
    issue = inputs.get("issue", "")
    require(not issue or re.fullmatch("[1-9][0-9]{0,8}", issue), "Invalid issue number")
    previous = inputs.get("previous", "")
    if mode == "publish":
        require(version(v) > version(previous), "Version must increase")
    return mode, sha, v, previous, issue


def context():
    # Use the original event file, not caller-supplied reusable workflow parameters.
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_bytes())
    return dispatch(os.environ, event["inputs"])


def check_issue(issue, sha):
    if not issue:
        return
    task = api(f"issues/{issue}")
    require("pull_request" not in task, "Expected an Issue")
    prs = api(f"commits/{sha}/pulls")
    require(any(p["merged_at"] and p["base"]["ref"] == "main"
                and p["merge_commit_sha"] == sha and p["head"]["repo"]
                and p["head"]["repo"]["full_name"] == REPO
                and re.fullmatch(f"codex/{issue}(-[a-z0-9-]+)?", p["head"]["ref"])
                for p in prs), "Issue does not match the merged task at this commit")


def target_tag(v):
    ref = api(f"git/ref/tags/v{v}", missing=True)
    return ref["object"]["sha"] if ref else None


def preflight(sha, v, previous):
    check_source(sha, v)
    latest = api("releases/latest")
    require(latest["tag_name"] == "v" + previous and not latest["draft"]
            and not latest["prerelease"], "The previous stable version changed")
    require(target_tag(v) in (None, sha), "Conflicting tag")
    require(select_run(sha), "Missing CI")


def plan():
    mode, sha, v, previous, issue = context()
    check_source(sha, v)
    check_issue(issue, sha)
    state = mode
    if mode == "publish":
        published = api(f"releases/tags/v{v}", missing=True)
        if published and not published["draft"]:
            require(target_tag(v) == sha and api("releases/latest")["tag_name"] == "v" + v
                    and published["immutable"], "Existing release conflicts with this request")
            state = "verify"
        else:
            preflight(sha, v, previous)
    run = select_run(sha)
    print(f"{state} v{v}, {sha}, Windows CI run {run}")
    output(state=state, run=run, issue=issue)


def identity_token(audience):
    oidc_url = os.environ["ACTIONS_ID_TOKEN_REQUEST_URL"]
    require(re.fullmatch(r"https://[a-zA-Z0-9.-]+\.actions\.githubusercontent\.com/.*", oidc_url),
            "Unexpected identity endpoint")
    sep = "&" if "?" in oidc_url else "?"
    return json.loads(request(oidc_url + sep + "audience=" + audience,
                              token=os.environ["ACTIONS_ID_TOKEN_REQUEST_TOKEN"]))["value"]


def check_identity():
    # Test the real GitHub-issued claims with a NON-STS audience. Never log or persist the JWT.
    # AWS independently verifies the signature, issuer, audience and role conditions at sign time.
    audience = "codexdock-rehearsal"
    token = identity_token(audience)
    claims = json.loads(base64.urlsafe_b64decode(token.split(".")[1] + "==="))
    revision = os.environ["DOCK_SIGNER_SHA"]
    require(re.fullmatch("[0-9a-f]{40}", revision), "Invalid signer SHA")
    ref = f"{REPO}/.github/workflows/sign.yml@{revision}"
    require(os.environ["DOCK_SIGNER_REF"] == ref, "Unpinned signer")
    expected = dict(iss="https://token.actions.githubusercontent.com", aud=audience,
                    sub=f"repo:Saksk-IT@{OWNER_ID}/CodexDock@{REPO_ID}:environment:codexdock-signing",
                    repository_id=REPO_ID, repository_owner_id=OWNER_ID, actor_id=OWNER_ID,
                    ref="refs/heads/main", environment="codexdock-signing", job_workflow_ref=ref,
                    job_workflow_sha=revision, workflow_ref=WORKFLOW)
    for name, value in expected.items():
        require(claims.get(name) == value, f"Unexpected GitHub OIDC claim: {name}")
    print("GitHub identity, subject, caller, pinned workflow and environment matched. No AWS access.")


def kms_sign(message):
    role, key = os.environ["DOCK_ROLE"], os.environ["DOCK_KEY"]
    match = re.fullmatch(r"arn:aws:kms:([a-z0-9-]+):([0-9]{12}):key/[a-f0-9-]{36}", key)
    require(match and role == f"arn:aws:iam::{match[2]}:role/CodexDockRelease",
            "Missing or invalid KMS configuration")
    token = identity_token("sts.amazonaws.com")
    with tempfile.TemporaryDirectory() as tmp:
        jwt = Path(tmp, "identity")
        jwt.write_text(token, encoding="ascii")
        jwt.chmod(0o600)
        Path(tmp, "message").write_bytes(message)
        # STS uses a single-use hosted runner. No AWS access keys in repository secrets.
        env = dict(PATH=os.environ["PATH"], HOME=tmp, AWS_REGION=match[1], AWS_PAGER="",
                   AWS_EC2_METADATA_DISABLED="true", AWS_ROLE_ARN=role,
                   AWS_ROLE_SESSION_NAME="CodexDock-" + os.environ["GITHUB_RUN_ID"],
                   AWS_WEB_IDENTITY_TOKEN_FILE=str(jwt))
        result = subprocess.run(
            ["aws", "kms", "sign", "--key-id", key, "--message", "fileb://message",
             "--message-type", "RAW", "--signing-algorithm", "ED25519_SHA_512", "--output", "json"],
            cwd=tmp, env=env, capture_output=True, timeout=90)
        require(result.returncode == 0, "AWS KMS signing failed. Check the role, key and CloudTrail")
        response = json.loads(result.stdout)
        require(response["KeyId"] == key and response["SigningAlgorithm"] == "ED25519_SHA_512",
                "Unexpected signing response")
        return response["Signature"]


def sign():
    mode, sha, v, previous, issue = context()
    if mode == "rehearse":
        check_identity()
        return
    require(os.environ["DOCK_KMS_MODE"] in ("probe", "enabled"), "KMS migration is not active")
    check_source(sha, v)
    check_issue(issue, sha)
    run = select_run(sha)
    if mode == "probe":
        # Re-sign an already public manifest only. Never sign an arbitrary challenge or future build.
        old, exe, _ = public_package(v, latest=True)
        require(api("releases/latest")["tag_name"] == "v" + v, "Probe needs the current public version")
        m = describe(v, exe)
        m["signature"] = kms_sign(payload(m))
        verify(m, exe, v)
        require(m == old, "Incompatible Ed25519 signatures")
        print("KMS returned the identical signature for the current stable release")
        return
    require(mode == "publish" and os.environ["DOCK_KMS_MODE"] == "enabled", "Production disabled")
    preflight(sha, v, previous)
    public_package(previous, latest=True)
    exe, _ = artifact(run, sha, v)
    m = describe(v, exe)
    # Limit exposure to races with another merge or release.
    preflight(sha, v, previous)
    require(run == select_run(sha), "CI build changed")
    m["signature"] = kms_sign(payload(m))
    verify(m, exe, v)
    output(signature=m["signature"], digest=m["sha256"], run=run)


if __name__ == "__main__":
    sign()
