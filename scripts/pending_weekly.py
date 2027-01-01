"""Select only releases published by a scheduled Measure job on main."""

import json
import re
import subprocess

from archive_weekly import LATEST, require, validate
from weekly_links import read, version

REPO = "onerkoray/blastmap"


def github(path):
    return json.loads(subprocess.check_output(["gh", "api", "repos/" + REPO + path]))


def scheduled(release, runs):
    if (release["draft"] or release["prerelease"] or release["author"]["login"] != "github-actions[bot]"
            or not re.fullmatch(r"snapshot-\d{4}-\d{2}-\d{2}", release["tag_name"])):
        return False
    for run in runs:
        if (run["event"] != "schedule" or run["head_branch"] != "main"
                or run["head_repository"]["full_name"] != REPO
                or run["head_sha"] != release["target_commitish"]
                or run["status"] != "completed"
                or not run["run_started_at"] <= release["published_at"] <= run["updated_at"]):
            continue
        for job in github(f"/actions/runs/{int(run['id'])}/jobs")["jobs"]:
            for step in job["steps"]:
                if (step["name"] == "Publish GitHub snapshot" and step["conclusion"] == "success"
                        and step["started_at"] <= release["published_at"] <= step["completed_at"]):
                    return True
    return False


def pending():
    latest = read("https://zenodo.org" + LATEST)
    validate(latest)
    last = version(latest["metadata"]["version"])
    releases = github("/releases?per_page=100")
    require(len(releases) < 100 or any(r["tag_name"] == "snapshot-" + last for r in releases),
            "Weekly backlog exceeds the automatic recovery window.")
    candidates = [r for r in releases if r["tag_name"].startswith("snapshot-") and r["tag_name"][9:] > last]
    if not candidates:
        return []
    runs = github("/actions/workflows/measure.yml/runs?event=schedule&branch=main&per_page=100")["workflow_runs"]
    return sorted(version(r["tag_name"][9:]) for r in candidates if scheduled(r, runs))


if __name__ == "__main__":
    for day in pending():
        print("snapshot-" + day)
