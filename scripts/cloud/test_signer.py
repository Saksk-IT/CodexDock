import json
import os
import unittest
from pathlib import Path
from unittest.mock import patch

import signer
from core import OWNER_ID, REPO, REPO_ID, simulate


class SignerTests(unittest.TestCase):
    def test_authorization(self):
        sha = "f"*40
        env = dict(GITHUB_EVENT_NAME="workflow_dispatch", GITHUB_REF="refs/heads/main",
                   GITHUB_REPOSITORY=REPO, GITHUB_REPOSITORY_ID=REPO_ID, GITHUB_ACTOR_ID=OWNER_ID,
                   GITHUB_REPOSITORY_OWNER_ID=OWNER_ID, GITHUB_ACTOR="maintainer",
                   GITHUB_TRIGGERING_ACTOR="maintainer", GITHUB_SHA=sha,
                   GITHUB_WORKFLOW_REF=signer.WORKFLOW, GITHUB_REF_PROTECTED="true")
        inputs = dict(mode="publish", version="0.5.1", previous="0.5.0", commit=sha, issue="7")
        self.assertEqual(signer.dispatch(env, inputs), ("publish", sha, "0.5.1", "0.5.0", "7"))
        for field in env:
            with self.subTest(field=field), self.assertRaises(ValueError):
                signer.dispatch({**env, field: "other"}, inputs)
        for field, value in dict(mode="force", version="0.5.0", previous="0.6.0",
                                 commit="e"*40, issue="../9").items():
            with self.assertRaises(ValueError):
                signer.dispatch(env, {**inputs, field: value})

    def test_mode_disabled(self):
        with patch.object(signer, "context", return_value=("publish", "a"*40, "0.5.1", "0.5.0", "")), \
                patch.dict(os.environ, DOCK_KMS_MODE="off"), patch.object(signer, "kms_sign") as kms:
            with self.assertRaises(ValueError):
                signer.sign()
            kms.assert_not_called()

    def test_web_identity_no_persistent_credentials(self):
        arn = "arn:aws:kms:us-east-1:123456789012:key/" + "a"*36
        env = dict(DOCK_KEY=arn, DOCK_ROLE="arn:aws:iam::123456789012:role/CodexDockRelease",
                   ACTIONS_ID_TOKEN_REQUEST_TOKEN="test-only",
                   ACTIONS_ID_TOKEN_REQUEST_URL="https://example.actions.githubusercontent.com/?id=1",
                   GITHUB_RUN_ID="7", GH_TOKEN="test", AWS_ACCESS_KEY_ID="ignored")
        m, _ = simulate("0.5.0", b"MZ-test")
        token = None

        def fake(args, **kwargs):
            nonlocal token
            self.assertIn("ED25519_SHA_512", args)
            self.assertIn("RAW", args)
            self.assertNotIn("GH_TOKEN", kwargs["env"])
            self.assertNotIn("AWS_ACCESS_KEY_ID", kwargs["env"])
            token = Path(kwargs["env"]["AWS_WEB_IDENTITY_TOKEN_FILE"])
            self.assertEqual(token.read_text(), "mock")
            self.assertEqual((Path(kwargs["cwd"]) / "message").read_bytes(), signer.payload(m))
            class Response:
                returncode = 0
                stdout = json.dumps(dict(KeyId=arn, SigningAlgorithm="ED25519_SHA_512",
                                         Signature=m["signature"]))
            return Response()

        with patch.dict(os.environ, env), patch.object(signer, "request", return_value=b'{"value":"mock"}'), \
                patch.object(signer.subprocess, "run", side_effect=fake):
            self.assertEqual(signer.kms_sign(signer.payload(m)), m["signature"])
        self.assertFalse(token.exists())
