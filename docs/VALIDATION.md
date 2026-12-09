# Validation

This page puts blastmap's first published snapshot next to the two
references named in [METHODOLOGY.md §7](METHODOLOGY.md#7-validation-plan),
and describes the attribution review sheet. It reports the comparisons,
including where they disagree. None of them is a validation yet: the
populations, years and definitions differ, and the review sheet has not
been filled in.

Snapshot: [`snapshot-2026-12-09`](https://github.com/onerkoray/blastmap/releases/tag/snapshot-2026-12-09),
top 10,000 of Tranco `GQ5JK`, with TLS, from GitHub Actions (United States).
Every figure below can be reproduced with `blastmap report` and
`blastmap concentration --ranked N` on that snapshot.

## 1. Kashaf, Sekar and Agarwal (IMC 2020)

Their measurement: Alexa top 100,000, January 2020, one vantage point on the
US East Coast, landing pages only. The definitions of *third party* and
*critical dependency* are the ones blastmap uses (METHODOLOGY §3).

| Metric | Kashaf et al. 2020 (top 100K) | blastmap 2026-12-09 (top 10K) |
|---|---:|---:|
| Use third-party DNS | 89% | 86.4% |
| Critically dependent on third-party DNS | 85% (the paper also gives 89% for DNS, CDN or CA combined) | 74.4% |
| Use a CDN | 33.2% | 45.2% |
| Critically dependent on a CDN (share of all sites) | 28% | 44.8% |
| Use a third-party CA | 77% | 81.3% |
| Critically dependent on a CA | 60% | 81.3% — *not comparable*, see below |
| Critically served by the top-3 DNS providers | ≈ 40% | 53.1% |
| Critically served by the top-3 CDNs (share of all sites) | 18.6% | 39.6% |
| Critically dependent on the top-3 CAs (share of all sites) | 46.25% | 54.6% |

How to read the differences:

- **Population.** A top-10K list holds larger sites than a top-100K list,
  and larger sites use CDNs more. The CDN rows are expected to be higher
  here for that reason alone. The next step is a top-100K run, which takes
  about ten times longer at the same query rate.
- **Six years.** Every top-3 share is higher here (DNS, CDN, CA). This
  comparison cannot separate change over time from the population
  difference; a top-100K run can.
- **CA criticality.** Kashaf et al. treat a site as *not* critically
  dependent on its CA when it staples OCSP responses. blastmap does not
  measure stapling, so its CA "critical" counts every site with a single
  issuing CA. The two rows measure different things.
- **CDN detection.** blastmap detects CDNs by CNAME pattern or by the AS of
  the address, through two resolvers. Address-based detection finds
  Cloudflare-proxied sites that have no CNAME; how far the two studies'
  detection methods differ has still to be worked out from the paper.

## 2. Internet Society Pulse — market concentration

Pulse reports a Herfindahl–Hirschman index (HHI) per market for the top
1,000 websites and for all websites, from W3Techs survey data
([pulse.internetsociety.org/concentration](https://pulse.internetsociety.org/concentration),
read 9 December 2026; the page does not date its figures).

| Market | Pulse, top 1,000 | blastmap, top 1,000 of the snapshot | blastmap, third parties only |
|---|---:|---:|---:|
| CDN | 3357 | 2851 | 2851 |
| Certificates / CA | 2404 | 1624 | 1624 |
| DNS | 2864 | 888 | 1189 |
| Hosting | 1336 | 1115 | 3024 |

"Third parties only" leaves out self-operated DNS (`self:…`) and hosting
networks the catalogue does not know (`as:…`). blastmap's shares are
fractional per site (METHODOLOGY §5). Pulse's are W3Techs market shares
among sites using the technology.

- **CDN** is the closest match. Both put the market in the "high" band
  (2,500–5,000) at the top 1,000.
- **CA** is lower in blastmap. One possible cause is grouping: blastmap
  groups certificates by the issuer organisation named in them, and W3Techs
  may group brands under their owner differently. This needs checking
  against the catalogue.
- **DNS** differs by a factor of two to three. In blastmap every
  self-operated DNS is its own provider, which pulls the index down, and the
  remaining gap is too large to explain without seeing W3Techs' DNS market
  definition. It is the first item to investigate.
- **Hosting** is not comparable. blastmap attributes hosting only when no
  CDN hides the origin, and only for networks in the catalogue.

## 3. Attribution review sheet

[`validation/attribution-sample-2026-12-09-seed1.csv`](../validation/attribution-sample-2026-12-09-seed1.csv)
holds 200 attributions from the snapshot, 50 per service. It was drawn
reproducibly with

```sh
blastmap sample snapshots/snapshot-2026-12-09 --seed 1 --out attribution-sample-2026-12-09-seed1.csv
```

Each row has the site, the provider it was attributed to, the party and
dependence class, the evidence and the raw records. A reviewer fills in
`verdict`:

- **correct**: the records belong to that provider (for example, its
  documentation or PeeringDB lists the NS pattern or AS), and the party is
  right;
- **wrong**: another operator, or a self-operated service counted as a third
  party (or the reverse);
- **unclear**: the evidence does not settle it.

Precision is reported per service as correct / (correct + wrong), with the
count of unclear rows beside it. Until it is, the figures in this project
are measurements with unknown attribution error, and should be cited that
way.
