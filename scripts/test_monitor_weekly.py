"""Offline publication monitor checks."""

from datetime import date
import hashlib
import io
import json
import os
import tarfile
import unittest
from unittest.mock import patch

import monitor_weekly as monitor

DAY = "2027-01-04"
KEY = "10.5281/zenodo.12345678"


class Monitor(unittest.TestCase):
    def test_monday_is_stable_across_retry_and_year_boundary(self):
        self.assertEqual(monitor.monday(date(2027, 1, 1)), "2026-12-28")
        for d in (4, 5, 10):
            self.assertEqual(monitor.monday(date(2027, 1, d)), DAY)
        self.assertEqual(monitor.monday(date(2027, 1, 11)), "2027-01-11")

    @patch("monitor_weekly.obj")
    def test_never_fall_back_to_another_snapshot(self, fetch):
        rows = [{"metadata": {"version": "2026-12-28"}}]
        fetch.return_value = {"hits": {"hits": rows}}
        self.assertIsNone(monitor.record_for(DAY))
        rows.extend([{"metadata": {"version": DAY}}] * 2)
        with self.assertRaises(ValueError):
            monitor.record_for(DAY)

    @patch("monitor_weekly.obj")
    def test_orcid_requires_one_public_work_for_the_exact_doi(self, fetch):
        work = {"type": "data-set", "visibility": "public", "title": {"title": {"value": monitor.TITLE}},
                "publication-date": {k: {"value": v} for k, v in zip(("year", "month", "day"), DAY.split("-"))},
                "external-ids": {"external-id": [{"external-id-type": "doi", "external-id-relationship": "self",
                                                 "external-id-value": KEY.upper()}]}}
        rows = [work]
        fetch.return_value = {"group": [{"work-summary": rows}]}
        self.assertTrue(monitor.orcid(DAY, KEY))
        self.assertFalse(monitor.orcid(DAY, KEY + "1"))
        self.assertFalse(monitor.orcid("2027-01-05", KEY))
        rows.append(work)
        self.assertFalse(monitor.orcid(DAY, KEY))

    @patch("monitor_weekly.get")
    def test_release_checksum_and_live_bytes(self, get):
        tag = "snapshot-" + DAY
        name = tag + ".tar.gz"
        data = io.BytesIO()
        manifest = json.dumps({"started_at": DAY + "T03:17:00Z"}).encode()
        with tarfile.open(fileobj=data, mode="w:gz") as out:
            for path, value in [("manifest.json", manifest), ("observations.jsonl", b"{}")]:
                item = tarfile.TarInfo(tag + "/" + path)
                item.size = len(value)
                out.addfile(item, io.BytesIO(value))
        raw = data.getvalue()
        digest = hashlib.sha256(raw).hexdigest()
        checksum = f"{digest}  {name}\n".encode()
        get.side_effect = [raw, checksum, manifest, b"{}", manifest, b"changed", raw, b"bad"]
        files = monitor.github_files(DAY)
        self.assertTrue(monitor.deployed(DAY, files))
        self.assertFalse(monitor.deployed(DAY, files))
        with self.assertRaises(ValueError):
            monitor.github_files(DAY)

    @patch("monitor_weekly.get", return_value=b"wrong")
    def test_mismatched_zenodo_copy(self, get):
        record = {"id": 1, "files": [{"key": "a"}, {"key": "b"}]}
        self.assertFalse(monitor.copies(record, {"a": b"expected", "b": b"expected"}))

    @patch("monitor_weekly.get")
    def test_redirect_to_another_version(self, get):
        get.return_value = "https://zenodo.org/records/2"
        checks = monitor.links(DAY, {"doi": KEY, "id": 1})
        self.assertFalse(checks["DOI destination"]())

    @patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": ""})
    @patch("monitor_weekly.inspect", return_value={"Zenodo version": "Missing or inconsistent"})
    @patch("builtins.print")
    def test_missing_publication_only_advisory_during_progress(self, output, inspect):
        with patch("sys.argv", ["check", "--progress"]):
            self.assertEqual(monitor.main(), 0)
            self.assertIn("Pending", output.call_args.args[0])
        with patch("sys.argv", ["check"]):
            self.assertEqual(monitor.main(), 1)
            self.assertIn("Needs attention", output.call_args.args[0])

    def test_private_exception_details_are_not_reported(self):
        def error():
            raise SystemExit("response details")
        self.assertEqual(monitor.probe(error), ("Invalid response or mismatch", None))


if __name__ == "__main__":
    unittest.main()
