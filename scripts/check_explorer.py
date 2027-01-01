"""Decide whether the scheduled repair should rebuild the current explorer."""

from datetime import datetime, timezone
import json
import sys
from urllib.error import HTTPError

from monitor_weekly import copies, deployed, github_files, links, monday, record_for
from weekly_links import INDEX


def plan(day, tag, index):
    if tag != "snapshot-" + day or max(index) != day:
        return "pending"
    record = record_for(day)
    if not record or record["doi"] != index[day]:
        raise ValueError("Unconfirmed version")
    checks = links(day, record)
    if not checks["DataCite registration"]() or not checks["DOI destination"]():
        raise ValueError("Unconfirmed DOI")
    files = github_files(day)
    if not copies(record, files):
        raise ValueError("Archive mismatch")
    try:
        if checks["Explorer citation"]() and deployed(day, files):
            return "current"
    except HTTPError as error:
        error.close()
        if error.code != 404:
            raise
    return "refresh"


if __name__ == "__main__":
    try:
        print(plan(monday(datetime.now(timezone.utc).date()), sys.argv[1], json.loads(INDEX.read_text())))
    except (Exception, SystemExit):
        raise SystemExit("Explorer repair blocked. Review the weekly publication check.") from None
