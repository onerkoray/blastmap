"""Recover one weekly data release without changing the GitHub release."""

import argparse
import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import tarfile
import time

from zenodo_deposit import CREATOR, Zenodo, find, remove_file

TITLE = "blastmap: weekly snapshots of the web's DNS, CDN, hosting and certificate dependencies"
SERIES = "25034197"
REPO = "https://github.com/onerkoray/blastmap"
DEPOSITS = "/api/deposit/depositions"
LATEST = "/api/records/25034198/versions/latest"


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def check_payload(tag):
    """Reject unexpected files, local paths and common credential formats before publication."""
    require(re.fullmatch(r"snapshot-[0-9]{4}-[0-9]{2}-[0-9]{2}", tag), "Invalid weekly release tag.")
    names = {tag + "/manifest.json", tag + "/observations.jsonl"}
    sensitive = re.compile(rb"(?i)(?:[a-z]:[\\/]+users[\\/]|/(?:home|root|users|tmp)/|"
                           rb"gh[pousr]_[a-z0-9]{25,}|github_pat_|bearer\s+[\w.-]{16,}|"
                           rb"-----BEGIN [A-Z ]*PRIVATE KEY|https?://[^/\s]+:[^/\s]+@)")
    with tarfile.open(tag + ".tar.gz", "r|gz") as archive:
        for entry in archive:
            if entry.isdir() and entry.name == tag:
                continue
            require(entry.isfile() and entry.name in names and 0 < entry.size <= 128 * 1024**2,
                    "Unexpected weekly archive entry.")
            names.remove(entry.name)
            data = archive.extractfile(entry).read()
            require(not sensitive.search(data), "Review weekly data before publication.")
            if entry.name.endswith("/manifest.json"):
                manifest = json.loads(data)
                require(manifest["started_at"][:10] == tag[9:] and manifest["sites"] > 0,
                        "Snapshot manifest does not match the release.")
    require(not names, "Incomplete weekly archive.")


def release_files(tag, release):
    require(re.fullmatch(r"snapshot-[0-9]{4}-[0-9]{2}-[0-9]{2}", tag), "Invalid weekly release tag.")
    datetime.date.fromisoformat(tag[9:])
    require(release["tag_name"] == tag and not release["draft"] and not release["prerelease"],
            "Expected a published weekly release.")
    archive = tag + ".tar.gz"
    sidecar = archive + ".sha256"
    assets = {a["name"]: a["digest"] for a in release["assets"]}
    require(len(assets) == len(release["assets"]) == 2 and set(assets) == {archive, sidecar},
            "Unexpected GitHub release assets.")
    expected = {}
    for name in (archive, sidecar):
        content = Path(name).read_bytes()
        sha = hashlib.sha256(content).hexdigest()
        require(assets.get(name) == "sha256:" + sha, "GitHub release digest mismatch.")
        # Zenodo reports its transfer checksum in MD5.
        expected[name] = hashlib.md5(content, usedforsecurity=False).hexdigest()
    require(Path(sidecar).read_text(encoding="ascii").split() == [assets[archive][7:], archive],
            "Checksum file does not identify this release.")
    return expected


def checksums(record):
    files = record["files"]
    result = {f.get("filename") or f.get("key"): f["checksum"].removeprefix("md5:") for f in files}
    require(len(result) == len(files), "Duplicate files on Zenodo.")
    return result


def validate(record):
    require(str(record.get("conceptrecid")) == SERIES and record["metadata"]["title"] == TITLE,
            "Unexpected Zenodo series.")


def recover(z, tag, expected, publish):
    version = tag[9:]
    latest = z.call("GET", LATEST)
    validate(latest)
    previous = latest["metadata"]["version"]
    if previous == version:
        require(checksums(latest) == expected, "Published version has different files.")
        print("Published version already verified.")
        return
    require(previous < version, "Refusing to publish an older version over a newer one.")
    # Only resume a draft for this series. The newversion operation returns
    # the pending draft if a previous run already created it.
    existing = find(z, TITLE)
    if existing and existing.get("submitted") is False:
        url = f"{z.base}{DEPOSITS}/{existing['id']}"
    else:
        new = z.call("POST", f"{DEPOSITS}/{latest['id']}/actions/newversion")
        url = new["links"]["latest_draft"]
    require(re.fullmatch(re.escape(z.base + DEPOSITS) + r"/[0-9]+", url), "Invalid draft link.")
    draft = z.call("GET", url)
    validate(draft)
    bucket = draft["links"].get("bucket", "")
    require(draft.get("submitted") is False and bucket.startswith(z.base + "/api/files/"),
            "No writable draft bucket.")
    require(draft["metadata"].get("version") in (previous, version, None, ""),
            "Another weekly release is pending. Finish it first.")
    inherited = checksums(latest)
    current = checksums(draft)
    require(all(expected.get(k) == v or inherited.get(k) == v for k, v in current.items()),
            "Unrecognized draft files. No files changed.")
    for name in expected:
        if name not in current:
            with Path(name).open("rb") as stream:
                z.call("PUT", f"{bucket}/{name}", data=stream)
    # Remove inherited copies only after the replacement is present.
    refreshed = z.call("GET", url)
    validate(refreshed)
    require(refreshed.get("submitted") is False and refreshed["links"]["bucket"] == bucket
            and checksums(refreshed) == {**current, **expected}, "Draft changed during upload.")
    for f in refreshed["files"]:
        if f["filename"] not in expected:
            remove_file(z, refreshed, f["id"])
    release_url = f"{REPO}/releases/tag/{tag}"
    meta = {
        "title": TITLE, "upload_type": "dataset", "version": version,
        "creators": [CREATOR], "license": "cc-by-4.0", "access_right": "open",
        "publication_date": version,
        "keywords": ["internet measurement", "DNS", "CDN", "resilience", "third-party dependencies"],
        "description": (f"<p>Weekly Blastmap snapshot for {version}. The archive contains the observations "
                        f"and measurement manifest. A separate SHA-256 file verifies the archive.</p>"
                        f'<p><a href="{release_url}">Release notes</a> and '
                        f'<a href="{REPO}/blob/main/docs/DATA.md">data format</a>.</p>'),
        "related_identifiers": [{"identifier": REPO, "relation": "isSupplementTo", "scheme": "url"}],
    }
    z.call("PUT", url, body={"metadata": meta})
    saved = z.call("GET", url)
    validate(saved)
    require(saved["metadata"]["version"] == version and checksums(saved) == expected
            and saved.get("submitted") is False, "Final draft verification failed.")
    if not publish:
        print("Draft verified against both GitHub assets.")
        return
    z.call("POST", url + "/actions/publish")
    for delay in (0, 5, 15, 30, 60):
        time.sleep(delay)
        published = z.call("GET", LATEST)
        validate(published)
        if (published["metadata"]["version"] == version and checksums(published) == expected
                and str(published["id"]) == str(saved["id"])):
            print(f"Verified https://doi.org/10.5281/zenodo.{saved['id']}")
            return
    raise SystemExit("Could not verify the published files.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--inspect", action="store_true")
    mode.add_argument("--publish", action="store_true")
    args = parser.parse_args()
    check_payload(args.tag)
    if args.inspect:
        raise SystemExit(0)
    files = release_files(args.tag, json.loads(Path("release.json").read_text(encoding="utf-8")))
    if not args.check:
        token = os.environ.get("ZENODO_TOKEN")
        require(token, "Zenodo credentials are required for archive recovery.")
        recover(Zenodo("https://zenodo.org", token), args.tag, files, args.publish)
