# Validation

This page puts blastmap's first published snapshots next to the two
references named in [METHODOLOGY.md §7](METHODOLOGY.md#7-validation-plan),
and describes the attribution review sheet. It reports the comparisons,
including where they disagree. None of them is a validation yet: the
populations, years and definitions differ, and the review sheet has not
been filled in.

Snapshots:

- [`snapshot-2026-12-09`](https://github.com/onerkoray/blastmap/releases/tag/snapshot-2026-12-09):
  top 10,000 of Tranco `GQ5JK`, with TLS, from GitHub Actions (United States);
- [`large-2026-12-10`](https://github.com/onerkoray/blastmap/releases/tag/large-2026-12-10):
  top 100,000 of Tranco `382KL`, measured the next day in ten parts of
  10,000 ranks (40 minutes) and merged, same settings. It already
  attributes vanity name servers (METHODOLOGY §3, rule 1); the 10K
  snapshot does not, which moves fewer than 1% of sites.

Every figure below can be reproduced with `blastmap report`,
`blastmap concentration --ranked N` and
[`validation/dns_market.py`](../validation/dns_market.py) on these
snapshots.

## 1. Kashaf, Sekar and Agarwal (IMC 2020)

Their measurement: Alexa top 100,000, January 2020, one vantage point on the
US East Coast, landing pages only. The definitions of *third party* and
*critical dependency* are the ones blastmap uses (METHODOLOGY §3).

| Metric | Kashaf et al. 2020 (top 100K) | blastmap, top 10K (12-09) | blastmap, top 100K (12-10) |
|---|---:|---:|---:|
| Use third-party DNS | 89% | 86.4% | 90.2% |
| Critically dependent on third-party DNS | 85% (the paper also gives 89% for DNS, CDN or CA combined) | 74.4% | 80.5% |
| Use a CDN | 33.2% | 45.2% | 45.9% |
| Critically dependent on a CDN (share of all sites) | 28% | 44.8% | 44.7% |
| Use a third-party CA | 77% | 81.3% | 83.5% |
| Critically dependent on a CA | 60% | 81.3% — *not comparable*, see below | 83.5% — *not comparable* |
| Critically served by the top-3 DNS providers | ≈ 40% | 53.1% | 54.9% |
| Critically served by the top-3 CDNs (share of all sites) | 18.6% | 39.6% | 39.9% |
| Critically dependent on the top-3 CAs (share of all sites) | 46.25% | 54.6% | 60.2% |

How to read the differences:

- **Population.** The 100K column answers the question the 10K column
  left open: going from the top 10,000 to the top 100,000 barely moves CDN
  use (45.2% → 45.9%) and raises DNS dependence. List depth is therefore
  not why blastmap finds more CDN use than Kashaf et al.; the remaining
  causes are detection method and six years.
- **CDN detection.** Kashaf et al. find a site's CDNs from the CNAMEs of
  the resources its landing page loads from its own domain, matched against
  a CNAME-to-CDN map. blastmap looks at one name (the web front) but also
  counts an address in a CDN's network as CDN use. In the 100K snapshot
  14.6% of sites are detected by CNAME and 31.3% by address alone, 29.4%
  of them Cloudflare (a proxied site has no CNAME to Cloudflare). A
  CNAME-only method would miss those sites, and blastmap misses CDNs used
  only for subresources, so the two methods bound the CDN figures from
  different sides. Neither column is a measurement of the other's quantity.
- **Six years.** Every top-3 share is higher in blastmap, at both list
  depths, and the 100K run has the same population size as the paper.
  The rise is consistent with growing concentration since 2020, but the
  list (Alexa then, Tranco now) and the CDN method still differ, so it is
  not a measured trend.
- **CA criticality.** Kashaf et al. treat a site as *not* critically
  dependent on its CA when it staples OCSP responses. blastmap does not
  measure stapling, so its CA "critical" counts every site with a single
  issuing CA. The two rows measure different things.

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
- **DNS** differs by a factor of three, for two reasons that can be
  separated (§2.1).
- **Hosting** is not comparable. blastmap attributes hosting only when no
  CDN hides the origin, and only for networks in the catalogue.

### 2.1 Where the DNS gap comes from

Two things differ: what is counted as the market, and which sites are in
the top 1,000. `validation/dns_market.py` recomputes the index under three
definitions on the 100K snapshot (the 10K snapshot gives the same picture
to within 3%):

| Sites | Entries | Cloudflare's share of sites | HHI, blastmap | HHI, usage | HHI, catalogued providers only |
|---|---:|---:|---:|---:|---:|
| top 1,000 | 1,000 | 12.7% | 909 | 1633 | 1700 |
| top 1,000, websites | 733 | 16.2% | 1089 | 1709 | 1786 |
| top 10,000 | 10,000 | 25.7% | 1338 | 2445 | 2515 |
| top 10,000, websites | 8,019 | 29.9% | 1497 | 2596 | 2670 |
| top 100,000 | 100,000 | 34.3% | 1571 | 3125 | 3161 |
| top 100,000, websites | 81,742 | 38.8% | 1844 | 3430 | 3466 |

*blastmap* is what `blastmap concentration` reports: fractional shares over
every attributed site, so each self-operated DNS and each unlisted zone is
a provider of its own. *Usage* counts each catalogued provider once per
site that uses it, the way a survey of "websites using X" does, and leaves
out self-operated DNS and unlisted zones. The last column keeps fractional
shares but over sites with a catalogued provider only. *Websites* keeps
list entries that have a web front whose certificate names the domain, as
a stand-in for a survey of websites rather than of list entries.

1. **Market definition.** Leaving out self-operated and unlisted DNS
   raises the top-1,000 index from 909 to about 1,700, against Pulse's
   2,864. W3Techs counts the providers it monitors; Pulse does
   not say how sites with their own name servers enter its index.
2. **Which sites are "the top 1,000"** accounts for the rest. W3Techs
   reported Cloudflare as the DNS provider of 44.2% of the top 1,000 sites,
   42.8% of the top 10,000 and 42.3% of the top 100,000 in August 2026
   ([w3techs.com/technologies/comparison/dn-cloudflare](https://w3techs.com/technologies/comparison/dn-cloudflare),
   read 10 December 2026): nearly flat with depth. In Tranco, Cloudflare's
   share is 12.7%, 25.7% and 34.3% at the same depths: steep. In the
   Tranco top 1,000 Amazon is the most common DNS provider (242 sites,
   against Cloudflare's 127), and 178 entries have no web front at all
   (infrastructure names such as `akamaiedge.net`); keeping only websites
   raises Cloudflare to just 16.2%. W3Techs does not publish its site list or how it
   ranks it, so this part of the gap can be located but not removed.

At 100,000 sites the two converge: Cloudflare 38.8% of websites against
W3Techs' 42.3%, and a usage index of 3,125–3,430 against Pulse's 2,864 for
the top 1,000. blastmap's own index stays lower by design: an operator
that runs its own name servers is not part of any provider's market share,
and it should not disappear from a measure of how concentrated the
dependence is.

Looking for this gap also found an attribution error, now fixed: name
servers named after the site's own domain were always counted as
self-operated, although some are run by a DNS service under the site's
name. `pinterest.com`, `nokia.com` and `hostinger.com` answer from
Cloudflare addresses. Such a site's SOA now decides it (METHODOLOGY §3);
in the 100K snapshot this moves 844 sites from self-operated to a
provider (Amazon 549, Cloudflare 240, NS1 43, Azure 10, UltraDNS 2). The
SOA comes from whichever server answered, so a site that spreads vanity
name servers over two services is attributed to one of them and may be
shown as critically dependent when it is redundant.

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
