"""Read-only verification of the weekly release across public services."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timedelta, timezone
import hashlib
import io
import json
import os
from pathlib import Path
import tarfile
import time
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from weekly_links import CREATOR, TITLE, ZEN, check_record, datacite, version

SITE = "https://blastmap.korayoner.dev/"
RAW = "https://raw.githubusercontent.com/onerkoray/blastmap/main/"
RELEASES = "https://github.com/onerkoray/blastmap/releases/download/"
RESEARCH = "https://research.korayoner.dev/"
ORCID = "https://pub.orcid.org/v3.0/" + CREATOR["orcid"] + "/works"
LIMIT = 32 * 1024 * 1024


def monday(today):
    return (today - timedelta(days=today.weekday())).isoformat()


def get(url, accept="*/*", resolve=False):
    for delay in (0, 6, 18):
        if delay:
            time.sleep(delay)
        try:
            with urlopen(Request(url, headers={"Accept": accept}), timeout=35) as response:
                if resolve:
                    return response.geturl().rstrip("/")
                data = response.read(LIMIT + 1)
                if len(data) > LIMIT:
                    raise ValueError("Oversized response")
                return data
        except HTTPError as error:
            error.close()
            if error.code not in (408, 429, 500, 502, 503, 504) or delay == 18:
                raise
        except OSError:
            if delay == 18:
                raise


def obj(url):
    return json.loads(get(url, "application/json"))


def record_for(day):
    # Check the series itself, independently of the index maintained by the publisher.
    hits = obj(ZEN + "25034198/versions?size=20")["hits"]["hits"]
    matches = [r for r in hits if r["metadata"]["version"] == day]
    if not matches:
        return None
    if len(matches) != 1:
        raise ValueError("Ambiguous release")
    check_record(matches[0])
    return matches[0]


def github_files(day):
    tag = "snapshot-" + day
    name = tag + ".tar.gz"
    base = RELEASES + tag + "/"
    files = {n: get(base + n) for n in (name, name + ".sha256")}
    if files[name + ".sha256"].decode("ascii").split() != [hashlib.sha256(files[name]).hexdigest(), name]:
        raise ValueError("Checksum mismatch")
    return files


def copies(record, files):
    base = ZEN.replace("/api/", "/") + str(record["id"]) + "/files/"
    return (len(record["files"]) == 2 and {f["key"] for f in record["files"]} == set(files)
            and all(get(base + name + "?download=1") == data for name, data in files.items()))


def deployed(day, files):
    tag = "snapshot-" + day
    expected = {tag + "/manifest.json", tag + "/observations.jsonl"}
    with tarfile.open(fileobj=io.BytesIO(files[tag + ".tar.gz"]), mode="r|gz") as archive:
        for item in archive:
            if item.isdir() and item.name == tag:
                continue
            if not item.isfile() or item.name not in expected or not 0 < item.size <= LIMIT:
                return False
            expected.remove(item.name)
            name = item.name.split("/")[1]
            data = get(SITE + "data/" + name)
            if archive.extractfile(item).read() != data:
                return False
            if name == "manifest.json" and json.loads(data)["started_at"][:10] != day:
                return False
    return not expected


def orcid(day, key):
    works = [s for group in obj(ORCID)["group"] for s in group["work-summary"]
             if any(e["external-id-type"] == "doi" and e["external-id-relationship"] == "self"
                    and e["external-id-value"].lower().removeprefix("https://doi.org/") == key
                    for e in s["external-ids"]["external-id"])]
    if len(works) != 1:
        return False
    work = works[0]
    published = "-".join(work["publication-date"][k]["value"].zfill(2) for k in ("year", "month", "day"))
    return (published == day and work["type"] == "data-set" and work["visibility"].lower() == "public"
            and work["title"]["title"]["value"] == TITLE)


def links(day, record):
    key = record["doi"]
    doi = "https://doi.org/" + key
    link = f'href="{doi}"'

    def registration():
        datacite(day, key, obj("https://api.datacite.org/dois/" + key)["data"]["attributes"])
        return True

    def homepage():
        page = get(SITE).decode()
        return (page.count(link) == 1
                and any(f'datetime="{day}"' in line and link in line for line in page.splitlines()))

    def directory():
        card = get("https://oss.korayoner.dev/").decode().split('<section id="blastmap"')[1].split("</section>")[0]
        return card.count(link) == 1 and day in card.split(link)[1].split("</a>")[0]

    def research():
        html = get(RESEARCH).decode()
        bib = get(RESEARCH + "koray-oner.bib").decode()
        anchor = f'id="zenodo-{record["id"]}"'
        return (html.count(anchor) == 1 and link in html.split(anchor)[1].split("</li>")[0]
                and bib.count("doi = {" + key + "}") == 1)

    def readme():
        text = get(RAW + "README.md").decode()
        label = datetime.fromisoformat(day).strftime("%d %b %Y")
        return text.count("](" + doi + ")") == 1 and f"| {label} | [{key}]({doi}) |" in text

    return {
        "DataCite registration": registration,
        "DOI destination": lambda: get(doi, resolve=True) == "https://zenodo.org/records/" + str(record["id"]),
        "Public ORCID work": lambda: orcid(day, key),
        "Release index": lambda: obj(RAW + "docs/weekly.json").get(day) == key,
        "README": readme,
        "Explorer citation": homepage,
        "Project directory": directory,
        "Research and BibTeX": research,
    }


def probe(test):
    # Never print response bodies, exception details, signed redirects or personal metadata.
    try:
        value = test()
        return ("Pass" if value else "Missing or inconsistent"), value
    except HTTPError as error:
        return f"HTTP {error.code}", None
    except OSError:
        return "Service unavailable", None
    except (Exception, SystemExit):
        return "Invalid response or mismatch", None


def inspect(day):
    results = {}
    with ThreadPoolExecutor(max_workers=4) as pool:
        release = pool.submit(probe, lambda: github_files(day))
        results["Zenodo version"], record = probe(lambda: record_for(day))
        results["GitHub assets and SHA-256"], files = release.result()
        checks = links(day, record) if record else {}
        if files:
            checks["Live manifest and observations"] = lambda: deployed(day, files)
            if record:
                checks["Zenodo file contents"] = lambda: copies(record, files)
        for name, (status, _) in zip(checks, pool.map(probe, checks.values())):
            results[name] = status
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--day", default="")
    parser.add_argument("--progress", action="store_true", help="Report before the citation deadline")
    args = parser.parse_args()
    today = datetime.now(timezone.utc).date()
    day = version(args.day) if args.day else monday(today)
    results = inspect(day)
    passed = all(status == "Pass" for status in results.values())
    state = "Verified" if passed else ("Pending" if args.progress else "Needs attention")
    lines = [f"## Weekly snapshot {day} · {state}", "", "| Check | Result |", "|---|---|"]
    lines.extend(f"| {name} | {status} |" for name, status in results.items())
    if not passed:
        lines.extend(["", "Dependent checks wait for the GitHub files and the exact Zenodo version."])
    report = "\n".join(lines) + "\n"
    print(report)
    if os.getenv("GITHUB_STEP_SUMMARY"):
        Path(os.environ["GITHUB_STEP_SUMMARY"]).write_text(report, encoding="utf-8")
    return 0 if passed or args.progress else 1


if __name__ == "__main__":
    raise SystemExit(main())
