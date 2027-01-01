# blastmap

<!-- project-logo -->
<img src="brand/logo.svg" alt="blastmap logo" width="72">

[![blastmap on crates.io](https://img.shields.io/crates/v/blastmap)](https://crates.io/crates/blastmap)

**An open, versioned map of which DNS, CDN, hosting and certificate providers
the web depends on, and of which sites fail when one of those providers goes
down.**

When a single provider has an outage, the same question comes up every time:
*what else goes down with it?* Market-share figures cannot answer it. They
show who is large, not who depends on whom. A site whose DNS is split across
two providers survives the failure of either. A site with its own name
servers can still fail when the CDN in front of it fails. And a CDN fails
when the DNS behind *its* zone fails.

blastmap measures these dependencies site by site, keeps the raw evidence,
and answers the question directly:

```console
$ blastmap radius snapshots/dev-1000 amazon
amazon down: 279 of 1000 sites fail (27.9%); 4 only through another provider, 8 on the provider's own infrastructure
  cascade: zone:ringpublishing.net dns fails (dns of ringpublishing.net via amazon)
  …
     #947 onet.pl                                  dns via zone:ringpublishing.net
  …

$ blastmap explain snapshots/dev-1000 linkedin.com
linkedin.com
  dns      Redundant
           ns1 (Third) ← dns1.p09.nsone.net, …
           microsoft (Private) ← ns1-42.azure-dns.com, …
  cdn      Critical
           cloudflare (Third) ← www.linkedin.com.cdn.cloudflare.net, AS13335
  single points of failure:
    cloudflare: cdn via cloudflare
```

> **Status: v0.1, pre-release.** The model, collector and analyses work and
> are tested. A snapshot of the top 10,000 is published every Monday as a
> [release](https://github.com/onerkoray/blastmap/releases); the first is
> [`snapshot-2026-12-09`](https://github.com/onerkoray/blastmap/releases/tag/snapshot-2026-12-09).
> All figures come from one vantage point (GitHub Actions, United States)
> and have not yet been validated: the first comparison with Kashaf et
> al. (2020) and Internet Society Pulse, and a 200-row attribution review
> sheet, are in [docs/VALIDATION.md](docs/VALIDATION.md).

## In the browser

[`web/`](web/) is an explorer over a published snapshot: pick a provider
and see every site its outage takes down, and which other providers fail
with it; look up a site and see its providers and its single points of
failure. It runs `blastmap-core` compiled to WebAssembly, so the page and
the CLI give the same answers. It is served at
[blastmap.korayoner.dev](https://blastmap.korayoner.dev), on the newest
published snapshot.

## What it answers

| Question | Command |
|---|---|
| If provider *P* (or only its DNS, or only its CDN) fails, which sites go down, including the sites that fail only because *another* provider depends on *P*? | `blastmap radius` |
| Which providers can each take a given site down on their own? | `blastmap explain` |
| How concentrated is each market, and how many sites depend on a single third party? | `blastmap concentration` |
| How do these answers change from week to week? | `blastmap diff` between two snapshots |
| What is the standard summary of a snapshot? | `blastmap report` (Markdown, as in each release) |

From the first published snapshot (top 10,000 of Tranco list `GQ5JK`, with
TLS, measured 9 December 2026):

- **8,440 of the 10,000 sites (84.4%)** depend critically on a single
  third-party provider for at least one service they need to stay
  reachable (DNS, CDN or hosting).
- **74.4%** have all of their name servers with one third-party provider;
  12.0% spread DNS across more than one. Cloudflare, Amazon and Akamai
  alone are the sole DNS provider of 53.1% of the sites.
- A complete outage would take down **32.3%** of the sites at Cloudflare,
  **27.9%** at Amazon and **11.2%** at Akamai, if every cached DNS answer
  had expired. That is an upper bound: see
  [the methodology](docs/METHODOLOGY.md#what-the-blast-radius-means).
- **37 other providers fail with Cloudflare**, because their own zones'
  DNS runs on it: among them DigitalOcean's DNS service and the
  `myshopify.com` zone behind Shopify's storefront CDN. 42 sites fail only
  through such a cascade.

The full table is in the release notes and in `blastmap report`.

## How it works

```
ranked list ──► collector ──► raw records ──► attribution ──► snapshot ──► analysis
 (Tranco)      DNS over HTTPS   NS, CNAME,     provider         JSONL +      radius,
               iptoasn table    addresses,     catalogue        manifest     explain,
               TLS (optional)   AS, issuer                                    concentration
```

1. **Collect.** For each site: the NS records of its zone, the CNAME chain
   and addresses of its web front (`www.` if it exists, otherwise the apex),
   the origin AS of each address, and, optionally, the issuer and names of
   its TLS certificate. Then, for every zone those name servers live in
   (catalogued or not) and every catalogued provider zone: its own NS set
   and SOA, so that dependencies *between* providers are measured too.
2. **Attribute.** A reviewed [provider catalogue](crates/blastmap-core/catalog/providers.toml)
   maps NS patterns, CNAME patterns, AS numbers and certificate issuers to
   organisations, and records who owns what. Attribution is pure and
   deterministic: raw records are kept, so `blastmap reattribute` re-reads
   any old snapshot with a newer catalogue.
3. **Analyse.** A site fails when every provider it uses for some service
   has failed. A provider fails when the DNS of a zone carrying its service
   fails. Failures propagate until nothing changes.

The full rules, their sources and their known limitations are in
[docs/METHODOLOGY.md](docs/METHODOLOGY.md).

## Quick start

```sh
cargo install --locked blastmap --version 0.1.0
blastmap --version
```

Run the example from the repository root so the scripts and data paths resolve.

```sh
# Inputs: a Tranco list (by permanent id) and an iptoasn table.
scripts/fetch-inputs.sh data/            # prints the list id it fetched

blastmap measure \
  --list data/tranco.csv --list-id tranco:<ID> --top 1000 \
  --asn data/ip2asn-combined.tsv.gz --asn-id iptoasn:<DATE> \
  --out snapshots/$(date +%F) --vantage "where this ran" [--tls]

blastmap radius snapshots/<date> cloudflare --service dns
blastmap explain snapshots/<date> example.com
blastmap concentration snapshots/<date> --service cdn
```

At the default 40 queries per second, the top 1,000 sites and the
zones their name servers live in (279) took 76 seconds in the first run.

Large lists are measured in parts of the same list and merged:
`blastmap measure ... --after 10000 --top 20000` measures ranks 10,001 to
20,000, and `blastmap merge --out snapshots/large part-*` joins consecutive
parts into one snapshot. The `Measure (large)` workflow does this for the
top 100,000.

## Data, ethics and citation

- **Snapshots** are JSON Lines with a manifest that names the input list,
  resolver, AS table, catalogue fingerprint and vantage point
  ([docs/DATA.md](docs/DATA.md)). Published snapshots are licensed
  CC BY 4.0 and archived on Zenodo with a DOI for each release
  ([10.5281/zenodo.25034197](https://doi.org/10.5281/zenodo.25034197), all
  versions).
- **Measurement ethics.** blastmap asks a public resolver for records that
  are already public. With `--tls` it also opens one TLS handshake per site
  and sends no HTTP request. It collects no personal data, respects an
  [opt-out list](OPT-OUT.txt) and rate-limits itself
  ([docs/ETHICS.md](docs/ETHICS.md)).
- **Citing.** See [CITATION.cff](CITATION.cff). This work builds on
  Kashaf, Sekar and Agarwal, *Analyzing Third Party Service Dependencies in
  Modern Web Services: Have We Learned from the Mirai-Dyn Incident?* (IMC
  2020), and on the Tranco list (Le Pochat et al., NDSS 2019).

### Weekly snapshots on Zenodo

To reproduce a result, cite the DOI for the week you analysed.
Each archive includes the observations, the measurement manifest and a
separate SHA-256 checksum.

| Snapshot | Dataset DOI |
| --- | --- |
| 28 Dec 2026 | [10.5281/zenodo.25862754](https://doi.org/10.5281/zenodo.25862754) |
| 21 Dec 2026 | [10.5281/zenodo.25862738](https://doi.org/10.5281/zenodo.25862738) |
| 14 Dec 2026 | [10.5281/zenodo.25208423](https://doi.org/10.5281/zenodo.25208423) |

Source code · Software Heritage [`swh:1:rev:f6a1517ff56ea69f214f6f3db86c0f559c69a230`](https://archive.softwareheritage.org/swh:1:rev:f6a1517ff56ea69f214f6f3db86c0f559c69a230/)

## Project layout

| Path | What |
|---|---|
| `crates/blastmap-core` | data model, catalogue, attribution, graph analyses (no network; builds for WebAssembly) |
| `crates/blastmap-collect` | DNS over HTTPS, IP-to-AS table, TLS issuer, measurement runs |
| `crates/blastmap-cli` | the `blastmap` command |
| `crates/blastmap-wasm`, `web/` | the browser explorer |
| `crates/blastmap-core/catalog/providers.toml` | the provider catalogue ([how to contribute](docs/CATALOGUE.md)) |
| `docs/` | methodology, ethics, data format, architecture |

## Licence

Code: [Apache-2.0](LICENSE). Snapshots: CC BY 4.0 (see
[docs/DATA.md](docs/DATA.md)).

Built by [Koray Öner](https://korayoner.dev/koray-oner/).
