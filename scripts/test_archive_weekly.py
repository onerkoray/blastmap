"""Offline tests for weekly release recovery."""

import hashlib
from pathlib import Path
import unittest
from unittest.mock import Mock, patch

import archive_weekly as weekly


TAG = "snapshot-2026-12-28"
NAME = TAG + ".tar.gz"
FILES = {NAME: "aa", NAME + ".sha256": "bb"}


def record(version, files, submitted=False):
    return {
        "id": 100 if submitted else 101,
        "conceptrecid": weekly.SERIES,
        "metadata": {"version": version, "title": weekly.TITLE},
        "submitted": submitted,
        "files": [{"filename": k, "checksum": "md5:" + v, "id": i} for i, (k, v) in enumerate(files.items())],
        "links": {"bucket": "https://example.org/api/files/draft"},
    }


@patch("builtins.print")
class Recovery(unittest.TestCase):
    def setUp(self):
        self.z = Mock(base="https://example.org")
        self.last = record("2026-12-09", {"previous": "cc"}, True)
        self.draft = record("2026-12-28", FILES)

    def run_recovery(self, publish=True):
        weekly.recover(self.z, TAG, FILES, publish)

    def test_mismatched_draft_untouched(self, _print):
        for other in [record("2026-12-14", {}), record("2026-12-28", {"extra": "dd"}),
                      record("2026-12-28", {NAME: "bad"})]:
            self.z.call.side_effect = [self.last, [other], other]
            with self.assertRaises(SystemExit):
                self.run_recovery()
            self.assertTrue(all(c.args[0] == "GET" for c in self.z.call.call_args_list))

    def test_published_release_is_idempotent(self, _print):
        self.z.call.return_value = record("2026-12-28", FILES, True)
        self.run_recovery()
        self.z.call.assert_called_once_with("GET", weekly.LATEST)

    def test_resume_draft_without_publishing(self, _print):
        self.z.call.side_effect = [self.last, [self.draft], self.draft, self.draft, {}, self.draft]
        self.run_recovery(False)
        self.assertEqual([c.args[0] for c in self.z.call.call_args_list],
                         ["GET", "GET", "GET", "GET", "PUT", "GET"])

    @patch.object(Path, "open")
    def test_new_version_replaces_only_inherited_files(self, _open, _print):
        new = {"links": {"latest_draft": self.z.base + weekly.DEPOSITS + "/101"}}
        published = dict(self.draft, submitted=True)
        self.z.call.side_effect = [self.last, [self.last], new, record("2026-12-09", {"previous": "cc"}),
                                   {}, {}, record("2026-12-09", {"previous": "cc", **FILES}),
                                   None, {}, self.draft, {}, published]
        self.run_recovery()
        calls = self.z.call.call_args_list
        self.assertEqual(calls[7].args, ("DELETE", weekly.DEPOSITS + "/101/files/0"))
        self.assertEqual(calls[10].args, ("POST", new["links"]["latest_draft"] + "/actions/publish"))

    def test_checksums(self, _print):
        data = b"release"
        sha = hashlib.sha256(data).hexdigest()
        sidecar = f"{sha}  {NAME}\n"
        release = {"tag_name": TAG, "draft": False, "prerelease": False, "assets": [
            {"name": NAME, "digest": "sha256:" + sha},
            {"name": NAME + ".sha256", "digest": "sha256:" + hashlib.sha256(sidecar.encode()).hexdigest()},
        ]}
        with patch.object(Path, "read_bytes", side_effect=[data, sidecar.encode(), b"bad"]), \
                patch.object(Path, "read_text", return_value=sidecar):
            self.assertEqual(set(weekly.release_files(TAG, release)), set(FILES))
            with self.assertRaises(SystemExit):
                weekly.release_files(TAG, release)


if __name__ == "__main__":
    unittest.main()
