"""An in-memory GitHub API for failure injection. Never creates a remote release."""
import unittest
from unittest.mock import patch

import publish
from core import digest, encoded, filename, simulate


class DraftApi:
    def __init__(self):
        self.release = None
        self.uploads = []
        self.patches = 0

    def api(self, path, method="GET", data=None):
        if path == "releases?per_page=100":
            return [self.release] if self.release else []
        if path == "releases" and method == "POST":
            assert not self.release
            self.release = {**data, "id": 1, "assets": []}
            raise RuntimeError("response lost")
        assert path == "releases/1"
        if method == "PATCH":
            self.patches += 1
            self.release.update(data, immutable=True)
            raise RuntimeError("response lost")
        return self.release

    def upload(self, release_id, name, data):
        assert release_id == 1
        self.uploads.append(name)
        self.release["assets"].append(dict(name=name, state="uploaded", size=len(data),
                                           digest="sha256:" + digest(data)))
        raise RuntimeError("response lost")

    def run(self, sha, v, assets, gate=lambda: None):
        with patch.object(publish, "api", self.api), patch.object(publish, "upload", self.upload), \
                patch.object(publish.time, "sleep"):
            publish.assemble(sha, v, "test", assets, gate)


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        self.repo = DraftApi()
        self.sha = "b"*40
        self.v = "0.5.1"
        exe = b"MZ-release"
        m, _ = simulate(self.v, exe)
        self.assets = {filename(self.v): exe, "latest.json": encoded(m)}

    def test_lost_responses_never_duplicate(self):
        self.repo.run(self.sha, self.v, self.assets)
        self.assertEqual(self.repo.uploads, list(self.assets))
        with self.assertRaises(ValueError):
            self.repo.run(self.sha, self.v, self.assets)
        self.assertEqual(self.repo.patches, 1)

    def test_drift_stops_publication_and_partial_resume(self):
        def drift():
            raise ValueError("main advanced")
        with self.assertRaisesRegex(ValueError, "advanced"):
            self.repo.run(self.sha, self.v, self.assets, drift)
        self.assertTrue(self.repo.release["draft"])
        self.repo.release["assets"].pop()
        with self.assertRaises(ValueError):
            self.repo.run("a"*40, self.v, self.assets)
        self.repo.run(self.sha, self.v, self.assets)
        self.assertEqual(self.repo.uploads, [*self.assets, "latest.json"])

    def test_corrupt_asset_preserves_draft(self):
        with patch.object(self.repo, "upload", side_effect=ValueError("stop")):
            with self.assertRaisesRegex(ValueError, "stop"):
                self.repo.run(self.sha, self.v, self.assets)
        self.repo.release["assets"].append(dict(name="latest.json", state="uploaded",
                                                size=len(self.assets["latest.json"]), digest="wrong"))
        with self.assertRaisesRegex(ValueError, "conflict"):
            self.repo.run(self.sha, self.v, self.assets)
        self.assertEqual(self.repo.patches, 0)
