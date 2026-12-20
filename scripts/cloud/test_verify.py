import json
import os
import unittest
from unittest.mock import patch

import report
import signer
import verify
from core import digest, encoded, filename, simulate


class VerifyTests(unittest.TestCase):
    def test_rehearsal_never_signs(self):
        with patch.object(signer, "context", return_value=("rehearse", "a"*40, "0.5.0", "", "")), \
                patch.object(signer, "check_identity") as check, patch.object(signer, "kms_sign") as kms:
            signer.sign()
            check.assert_called_once_with()
            kms.assert_not_called()

    def test_existing_release_only_revalidates(self):
        sha = "a"*40
        with patch.object(signer, "context", return_value=("publish", sha, "0.5.1", "0.5.0", "")), \
                patch.object(signer, "check_source"), patch.object(signer, "select_run", return_value=1), \
                patch.object(signer, "target_tag", return_value=sha), patch.object(signer, "output") as out, \
                patch.object(signer, "api", return_value=dict(tag_name="v0.5.1", immutable=True, draft=False)):
            signer.plan()
            out.assert_called_once_with(state="verify", run=1, issue="")
            signer.target_tag.return_value = "b"*40
            with self.assertRaises(ValueError):
                signer.plan()

    def test_public_readback_rejects_stale_assets(self):
        v, exe = "0.5.1", b"MZ-test"
        m, _ = simulate(v, exe)
        data = encoded(m)
        assets = [dict(name=n, digest="sha256:" + digest(b), size=len(b), state="uploaded")
                  for n, b in [(filename(v), exe), ("latest.json", data)]]
        latest = dict(tag_name="v"+v, draft=False, prerelease=False, immutable=True, assets=assets)
        with patch.object(verify, "request", side_effect=lambda _: json.dumps(latest)), \
                patch.object(signer, "target_tag", return_value="a"*40), \
                patch.object(verify, "public_package", return_value=(m, exe, data)), \
                patch.object(verify.time, "sleep"):
            self.assertEqual(verify.read_back("a"*40, v), (exe, data))
            assets[0]["size"] = 0
            with self.assertRaises(ValueError):
                verify.read_back("a"*40, v)

    def test_receipt_update_preserves_user_body(self):
        note = report.receipt("User body", "blocked")
        expected = report.receipt("User body", "approved")
        self.assertEqual(report.receipt(note, "approved"), expected)
        self.assertEqual(report.receipt(expected, "approved"), expected)
        with self.assertRaises(ValueError):
            report.receipt(note + note, "ambiguous")

    def test_exe_cannot_inherit_tokens(self):
        with patch.dict(os.environ, GH_TOKEN="test", ACTIONS_ID_TOKEN_REQUEST_TOKEN="test"), \
                patch.object(verify.subprocess, "run") as run:
            run.return_value.returncode = 0
            run.return_value.stdout = b"test result: ok. 1 passed"
            verify.test_binary("check", "test")
            env = run.call_args.kwargs["env"]
            self.assertNotIn("GH_TOKEN", env)
            self.assertNotIn("ACTIONS_ID_TOKEN_REQUEST_TOKEN", env)
