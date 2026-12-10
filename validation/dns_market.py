#!/usr/bin/env python3
"""DNS market shares of a blastmap snapshot under W3Techs-like definitions.

Used in docs/VALIDATION.md to compare with Internet Society Pulse, whose
figures come from W3Techs. Prints, for each rank cut-off, Cloudflare's share
of sites and three Herfindahl-Hirschman indices:

* blastmap: fractional shares over all attributed sites, self-operated DNS
  and unlisted zones included (what `blastmap concentration` reports);
* usage: each catalogued provider counted once per site that uses it,
  shares over all such uses (sites using several count for each);
* fractional, catalogued only: as blastmap, but only over sites with at
  least one catalogued provider, the others left out.

"Websites" keeps entries with a web front whose certificate names the
domain, as a stand-in for a survey of websites rather than of list entries.

Usage: python3 -I validation/dns_market.py SNAPSHOT_DIR [CUT ...]
"""
import collections
import json
import sys
from pathlib import Path


def hhi(shares):
    return sum(s * s for s in shares) * 10000


def catalogued(p):
    return not p.startswith(("self:", "zone:", "as:"))


def is_website(o):
    r = o["raw"]
    return bool(r.get("addrs")) and bool(r.get("issuer_org")) and o["subject"]["domain"] in (r.get("san_domains") or [])


def row(sites):
    n = len(sites)
    uses = [[u["provider"] for u in o["uses"].get("dns", [])] for o in sites]
    attributed = [u for u in uses if u]
    frac = collections.Counter()
    for u in attributed:
        for p in set(u):
            frac[p] += 1 / len(set(u))
    blastmap = hhi(c / len(attributed) for c in frac.values()) if attributed else 0
    usage = collections.Counter(p for u in uses for p in set(u) if catalogued(p))
    total = sum(usage.values())
    usage_hhi = hhi(c / total for c in usage.values()) if total else 0
    cat = collections.Counter()
    m = 0
    for u in uses:
        ps = {p for p in u if catalogued(p)}
        if ps:
            m += 1
            for p in ps:
                cat[p] += 1 / len(ps)
    cat_hhi = hhi(c / m for c in cat.values()) if m else 0
    cf = sum("cloudflare" in u for u in uses)
    return n, cf / n if n else 0, blastmap, usage_hhi, cat_hhi


def main():
    snap = Path(sys.argv[1])
    cuts = [int(c) for c in sys.argv[2:]] or [1000, 10000, 100000]
    sites = [o for o in map(json.loads, open(snap / "observations.jsonl")) if o["subject"]["kind"] == "site"]
    top = max(o["rank"] for o in sites)
    print("| Sites | Entries | Cloudflare share | HHI blastmap | HHI usage | HHI fractional, catalogued only |")
    print("|---|---:|---:|---:|---:|---:|")
    for cut in cuts:
        if cut > top:
            continue
        for label, keep in (("top {:,}", lambda o: True), ("top {:,}, websites", is_website)):
            n, cf, a, b, c = row([o for o in sites if o["rank"] <= cut and keep(o)])
            print(f"| {label.format(cut)} | {n:,} | {cf:.1%} | {a:.0f} | {b:.0f} | {c:.0f} |")


if __name__ == "__main__":
    main()
