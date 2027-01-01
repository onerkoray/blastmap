"""Offline coverage for publication eligibility, privacy and version synchronization."""

import io
import json
import os
from pathlib import Path
import tarfile
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import archive_weekly as archive
import pending_weekly as queue
import weekly_links as links

DAY = "2099-01-05"
KEY = "10.5281/zenodo.12345678"
TAG = "snapshot-" + DAY


def record(day=DAY, key=KEY):
    return dict(id=int(key.split(".")[-1]), doi=key, conceptdoi=links.CONCEPT,
                conceptrecid=archive.SERIES, state="done", submitted=True,
                metadata=dict(title=archive.TITLE, version=day, publication_date=day,
                              creators=[archive.CREATOR], license={"id": "cc-by-4.0"},
                              access_right="open", resource_type={"type": "dataset"}))


class Publication(unittest.TestCase):
    def setUp(self):
        root = Path(__file__).resolve().parents[1]
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(directory.name)
        for name in ("README.md", "web/index.html", "docs/weekly.json"):
            Path(name).parent.mkdir(exist_ok=True)
            Path(name).write_bytes((root / name).read_bytes())
        self.known = json.loads(links.INDEX.read_text())

    @patch("pending_weekly.github")
    def test_scheduled_job_only(self, api):
        release = dict(draft=False, prerelease=False, author={"login": "github-actions[bot]"},
                       tag_name=TAG, target_commitish="abc", published_at="2099-01-05T04:00:00Z")
        run = dict(id=1, event="schedule", head_branch="main", head_repository={"full_name": queue.REPO},
                   head_sha="abc", status="completed", run_started_at="2099-01-05T03:00:00Z",
                   updated_at="2099-01-05T04:01:00Z")
        step = dict(name="Publish GitHub snapshot", conclusion="success",
                    started_at=run["run_started_at"], completed_at=run["updated_at"])
        api.return_value = {"jobs": [{"steps": [step]}]}
        self.assertTrue(queue.scheduled(release, [run]))
        for change in [dict(event="workflow_dispatch"), dict(head_branch="dev"), dict(head_sha="def")]:
            self.assertFalse(queue.scheduled(release, [dict(run, **change)]))
        self.assertFalse(queue.scheduled(dict(release, draft=True), [run]))
        step["conclusion"] = "failure"
        self.assertFalse(queue.scheduled(release, [run]))

    @patch("pending_weekly.scheduled", return_value=True)
    @patch("pending_weekly.github")
    @patch("pending_weekly.read")
    def test_recover_oldest_first(self, read, github, _match):
        read.return_value = record()
        github.side_effect = [[{"tag_name": "snapshot-" + d} for d in
                              ("2099-01-19", DAY, "2099-01-12")], {"workflow_runs": []}]
        self.assertEqual(queue.pending(), ["2099-01-12", "2099-01-19"])

    def test_inspect_before_upload(self):
        for content, extra in [(b"{}", False), (b"/home/example/secret", False), (b"{}", True)]:
            with tarfile.open(TAG + ".tar.gz", "w:gz") as out:
                files = {"manifest.json": json.dumps(dict(started_at=DAY, sites=1)).encode(),
                         "observations.jsonl": content}
                if extra:
                    files["other.txt"] = b"extra"
                for name, data in files.items():
                    member = tarfile.TarInfo(TAG + "/" + name)
                    member.size = len(data)
                    out.addfile(member, io.BytesIO(data))
            if extra or content != b"{}":
                with self.assertRaises(SystemExit):
                    archive.check_payload(TAG)
            else:
                archive.check_payload(TAG)

    def test_datacite_identity(self):
        attrs = dict(doi=KEY, state="findable", version=DAY, titles=[{"title": archive.TITLE}],
                     types={"resourceTypeGeneral": "Dataset"}, publisher="Zenodo",
                     relatedIdentifiers=[dict(relationType="IsVersionOf", relatedIdentifierType="DOI",
                                              relatedIdentifier=links.CONCEPT)],
                     rightsList=[dict(rightsIdentifier="cc-by-4.0")], dates=[dict(dateType="Issued", date=DAY)],
                     creators=[dict(nameIdentifiers=[dict(nameIdentifierScheme="ORCID",
                                                          nameIdentifier=archive.CREATOR["orcid"])])])
        links.datacite(DAY, KEY, attrs)
        for change in [dict(state="registered"), dict(creators=[]), dict(relatedIdentifiers=[]),
                       dict(doi=links.CONCEPT), dict(rightsList=[]), dict(version="1")]:
            with self.assertRaises(SystemExit):
                links.datacite(DAY, KEY, dict(attrs, **change))

    @patch("weekly_links.verify")
    @patch("weekly_links.read")
    def test_index_idempotence_and_history(self, read, verify):
        current = max(self.known)
        rows = [record(), record(current, self.known[current])]
        read.return_value = {"hits": {"hits": rows, "total": len(rows)}}
        new = links.discover(self.known)
        verify.assert_called_once_with(rows[0])
        with self.assertRaises(SystemExit):
            links.update(self.known, new, True)
        links.update(self.known, new, False)
        links.update(new, links.discover(new), False)
        self.assertEqual(json.loads(links.INDEX.read_text()), new)
        self.assertEqual(Path("README.md").read_text(encoding="utf8").count("](https://doi.org/" + KEY + ")"), 1)
        html = Path("web/index.html").read_text(encoding="utf8")
        self.assertIn(KEY, html)
        self.assertNotIn(self.known[min(self.known)], html)
        rows[0] = record(DAY, self.known[current])
        with self.assertRaises(SystemExit):
            links.discover(new)

    @patch("weekly_links.read")
    def test_digest_mismatch(self, read):
        name = TAG + ".tar.gz"
        item = record()
        item["files"] = [dict(key=name), dict(key=name+".sha256")]
        read.side_effect = [dict(tag_name=TAG, draft=False, prerelease=False,
                                 assets=[dict(name=f["key"], digest="wrong") for f in item["files"]]), b"bad"]
        with self.assertRaisesRegex(SystemExit, "digest"):
            links.verify(item)

    @patch("weekly_links.verify")
    @patch("weekly_links.read")
    def test_restore_exact_previous_citations_only_after_reverification(self, read, verify):
        new = {DAY: KEY, **self.known}
        original = {p: Path(p).read_bytes() for p in links.render(new)}
        links.update(self.known, new, False)
        expected = {p: Path(p).read_bytes() for p in original}
        for p, content in original.items():
            Path(p).write_bytes(content)
        index = links.INDEX.read_bytes()
        read.return_value = record()
        with self.assertRaises(SystemExit):
            links.update(new, new, True)
        read.assert_not_called()
        read.return_value = record(DAY, KEY + "1")
        with self.assertRaises(SystemExit):
            links.update(new, new, False)
        read.return_value = record()
        verify.side_effect = SystemExit("unconfirmed")
        with self.assertRaises(SystemExit):
            links.update(new, new, False)
        self.assertEqual(original, {p: Path(p).read_bytes() for p in original})
        verify.side_effect = None
        links.update(new, new, False)
        links.update(new, new, False)
        self.assertEqual(verify.call_count, 2)
        self.assertEqual(expected, {p: Path(p).read_bytes() for p in original})
        self.assertEqual(index, links.INDEX.read_bytes())

    def test_manual_edits_preserved(self):
        original = links.INDEX.read_bytes()
        Path("web/index.html").write_text("edited")
        with self.assertRaises(SystemExit):
            links.update(self.known, {**self.known, DAY: KEY}, False)
        self.assertEqual(links.INDEX.read_bytes(), original)


if __name__ == "__main__":
    unittest.main()
