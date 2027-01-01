"""Verify weekly datasets before updating the public index and citation links."""

import argparse
from datetime import date
import hashlib
import json
from pathlib import Path
import re
import time
import urllib.request

from archive_weekly import CREATOR, SERIES, TITLE, require, validate

INDEX = Path("docs/weekly.json")
ZEN = "https://zenodo.org/api/records/"
GITHUB = "https://api.github.com/repos/onerkoray/blastmap/releases/tags/"
CONCEPT = "10.5281/zenodo." + SERIES
FIRST = "2026-12-14"  # The earlier pilot has a separate citation in docs/DATA.md.


def read(url, binary=False):
    for delay in (0, 8, 25):
        time.sleep(delay)
        try:
            with urllib.request.urlopen(url, timeout=45) as response:
                data = response.read(32 * 1024 * 1024 + 1)
                require(len(data) <= 32 * 1024 * 1024, "Response too large.")
                return data if binary else json.loads(data)
        except (OSError, ValueError) as exc:
            if delay == 25:
                raise SystemExit("Public record unavailable. Retry without republishing.") from exc


def version(value):
    require(date.fromisoformat(value).isoformat() == value, "Invalid snapshot date.")
    return value


def check_record(record):
    validate(record)
    meta = record["metadata"]
    day = version(meta["version"])
    key = record["doi"]
    require(record["conceptdoi"] == CONCEPT and re.fullmatch(r"10\.5281/zenodo\.[0-9]+", key)
            and key == "10.5281/zenodo." + str(record["id"]) and key != CONCEPT
            and record["state"] == "done" and record["submitted"] is True
            and meta["publication_date"] == day and meta["resource_type"]["type"] == "dataset"
            and meta["license"]["id"] == "cc-by-4.0" and meta["access_right"] == "open"
            and [a.get("orcid") for a in meta["creators"]] == [CREATOR["orcid"]],
            "Unexpected weekly record metadata.")
    return day, key


def datacite(day, key, attrs):
    authors = attrs["creators"]
    ids = [i["nameIdentifier"].removeprefix("https://orcid.org/") for a in authors
           for i in a["nameIdentifiers"] if i["nameIdentifierScheme"] == "ORCID"]
    parents = [r["relatedIdentifier"] for r in attrs["relatedIdentifiers"]
               if r["relationType"] == "IsVersionOf" and r["relatedIdentifierType"] == "DOI"]
    require(attrs["doi"] == key and attrs["state"] == "findable" and attrs["version"] == day
            and attrs["publisher"] == "Zenodo" and attrs["types"]["resourceTypeGeneral"] == "Dataset"
            and attrs["titles"][0]["title"] == TITLE and parents == [CONCEPT]
            and len(authors) == 1 and ids == [CREATOR["orcid"]]
            and any(r.get("rightsIdentifier") == "cc-by-4.0" for r in attrs["rightsList"])
            and any(d["dateType"] == "Issued" and d["date"] == day for d in attrs["dates"]),
            "DataCite does not confirm this snapshot yet.")


def verify(record):
    day, key = check_record(record)
    tag = "snapshot-" + day
    release = read(GITHUB + tag)
    name = tag + ".tar.gz"
    files = {name, name + ".sha256"}
    assets = {a["name"]: a["digest"] for a in release["assets"]}
    require(release["tag_name"] == tag and not release["draft"] and not release["prerelease"]
            and len(release["assets"]) == len(record["files"]) == 2
            and assets.keys() == files == {f["key"] for f in record["files"]},
            "Unexpected release files.")
    for asset in sorted(files):
        data = read(f"https://zenodo.org/records/{record['id']}/files/{asset}?download=1", True)
        require(assets[asset] == "sha256:" + hashlib.sha256(data).hexdigest(), "File digest mismatch.")
        if asset != name:
            require(data.decode("ascii").split() == [assets[name][7:], name], "Wrong checksum file.")
    datacite(day, key, read("https://api.datacite.org/dois/" + key)["data"]["attributes"])
    print(f"Verified {day} https://doi.org/{key}")


def discover(known, full=False):
    result = dict(known)
    seen = set()
    # Walk back to the last verified snapshot. Full checks also verify the index history.
    for page in range(1, 501):
        hits = read(ZEN + f"25034198/versions?size=20&page={page}")["hits"]
        require(hits["hits"], "Incomplete version history.")
        for record in hits["hits"]:
            validate(record)
            day = version(record["metadata"]["version"])
            require(day not in seen, "Duplicate weekly version.")
            seen.add(day)
            if day < FIRST:
                continue
            day, key = check_record(record)
            if day in known:
                require(key == known[day], "Version DOI changed.")
            else:
                require(day > max(known) and key not in result.values(), "Conflicting weekly DOI.")
                result[day] = key
            if full or day not in known:
                verify(record)
        if not full and max(known) in seen:
            break
        if len(seen) == hits["total"]:
            break
    else:
        raise SystemExit("Version history too long.")
    require(max(known) in seen and (not full or set(known) <= seen), "Missing weekly history.")
    require(len(result) == len(set(result.values())), "Repeated DOI.")
    return dict(sorted(result.items(), reverse=True))


def render(index):
    rows, links = [], []
    for day, key in sorted(index.items(), reverse=True):
        require(re.fullmatch(r"10\.5281/zenodo\.[0-9]+", key) and key != CONCEPT, "Invalid DOI.")
        label = date.fromisoformat(version(day)).strftime("%d %b %Y")
        url = "https://doi.org/" + key
        rows.append(f"| {label} | [{key}]({url}) |")
        links.append(f'      <a href="{url}" rel="noreferrer"><time datetime="{day}">{label}</time> <code>{key}</code></a>')
    return {"README.md": rows, "web/index.html": links[:3]}


def restore_previous(path, content, known, latest):
    # Repair only an exact one-release rollback of a generated block.
    previous = render({k: v for k, v in known.items() if k != latest})[path]
    if path == "README.md":
        start, end = "| Snapshot | Dataset DOI |\n| --- | --- |\n", "\n\n"
    else:
        start = '      <h2 id="archives">Weekly snapshots on Zenodo</h2>\n'
        end = f'\n      <a href="https://doi.org/{CONCEPT}" rel="noreferrer">All weekly snapshots'
    old = start + "\n".join(previous) + end
    require(previous and content.count(start) == 1 and content.count(old) == 1
            and known[latest] not in content, "Review the weekly links in " + path)
    return old, start, end


def update(known, result, check):
    before, after = render(known), render(result)
    changes = {}
    restore = False
    for path, rows in before.items():
        content = Path(path).read_text(encoding="utf-8")
        old = "\n".join(rows)
        start = end = ""
        if content.count(old) != 1:
            require(not check, "Review the weekly links in " + path)
            old, start, end = restore_previous(path, content, known, max(known))
            restore = True
        updated = content.replace(old, start + "\n".join(after[path]) + end)
        if updated != content:
            changes[Path(path)] = updated
    if not changes and result == known:
        print("Weekly links are current.")
        return
    require(not check, "Verified weekly links are waiting for synchronization.")
    if restore:
        day = max(known)
        record = read(ZEN + known[day].split(".")[-1])
        require(check_record(record) == (day, known[day]), "Cannot restore an unverified citation.")
        verify(record)
    if result != known:
        changes[INDEX] = json.dumps(result, indent=2) + "\n"
    for path, text in changes.items():
        path.write_text(text, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="Verify all indexed files and DOIs without writing")
    args = parser.parse_args()
    known = json.loads(INDEX.read_text(encoding="utf-8"))
    update(known, discover(known, args.check), args.check)
