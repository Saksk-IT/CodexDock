"""Run via python -B -m unittest discover -s scripts/cloud."""
import io
import unittest
import zipfile
from pathlib import Path

import core


class FormatTests(unittest.TestCase):
    def test_wire_format_and_fail_closed(self):
        v, data = "0.5.1", b"MZ-release"
        m, key = core.simulate(v, data)
        self.assertEqual(core.payload(m),
                         f"CodexDock-windows-x86_64\n0.5.1\n10\n{core.digest(data)}\n".encode())
        self.assertEqual(Path("assets/update.pub").read_text().strip(), core.PUBLIC)
        with self.assertRaises(ValueError):
            core.verify(m, data, v)
        for change in ({"extra": "field"}, {"target": "other"}, {"size": 9}, {"signature": "xxxx"},
                       {"sha256": "a" * 64}, {"version": "0.5.2"}):
            with self.assertRaises(ValueError):
                core.verify({**m, **change}, data, v, key)
        for bad in ("v0.5.1", "01.2.3", "0.5.1-beta", "0.5.1+tag", "0.5.1/../../", "1.2.3\n"):
            with self.assertRaises(ValueError):
                core.version(bad)

    def test_only_exact_main_success(self):
        run = dict(head_sha="a"*40, path=".github/workflows/ci.yml", head_branch="main",
                   event="push", head_repository={"id": core.REPO_ID}, repository={"id": core.REPO_ID},
                   status="completed", conclusion="success")
        core.validate_run(run, run["head_sha"])
        for key, val in dict(head_branch="codex/7", head_sha="b"*40, head_repository={"id": 3},
                             path="other", conclusion="cancelled", event="pull_request").items():
            with self.assertRaises(ValueError):
                core.validate_run({**run, key: val}, run["head_sha"])

    def test_archive_is_bound_to_the_run_and_binary(self):
        sha, v, exe = "a"*40, "0.5.1", b"MZ-release"
        def fixture(content, extra=False):
            data = io.BytesIO()
            with zipfile.ZipFile(data, "w") as z:
                z.writestr("codexdock.exe", content)
                z.writestr("build.json", core.encoded({"sha": sha, **core.describe(v, exe)}))
                z.writestr("upgrade-test.exe", b"checks")
                if extra:
                    z.writestr("../unexpected", b"x")
            return data.getvalue()

        good = fixture(exe)
        check = "sha256:" + core.digest(good)
        self.assertEqual(core.unpack(good, check, sha, v, False), (exe, None))
        with self.assertRaises(ValueError):
            core.unpack(good, check, "c"*40, v, True)
        with self.assertRaises(ValueError):
            core.unpack(good, "wrong", sha, v, True)
        for data in (fixture(exe, True), fixture(b"MZ-tampered")):
            with self.assertRaises(ValueError):
                core.unpack(data, "sha256:" + core.digest(data), sha, v, False)
