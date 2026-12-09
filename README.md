# blastmap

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
$ blastmap radius snapshots/2026-12-09 cloudflare
cloudflare down: 186 of 1000 sites fail (18.6%); 0 only through another provider, 5 on the provider's own infrastructure
  cascade: digitalocean dns fails (dns of digitalocean.com via cloudflare)
       #2 cloudflare.com                           dns via cloudflare
      #16 linkedin.com                             cdn via cloudflare
      …

$ blastmap explain snapshots/2026-12-09 linkedin.com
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
> are tested. The figures in this README come from a first development run:
> one vantage point, no TLS data, the top 1,000 sites of Tranco list
> [`GQ5JK`](https://tranco-list.eu/list/GQ5JK/1000000), 9 December 2026.
> They show what the tool does. They are not yet a published dataset. See
> [ROADMAP.md](ROADMAP.md).

## What it answers

| Question | Command |
|---|---|
| If provider *P* (or only its DNS, or only its CDN) fails, which sites go down, including the sites that fail only because *another* provider depends on *P*? | `blastmap radius` |
| Which providers can each take a given site down on their own? | `blastmap explain` |
| How concentrated is each market, and how many sites depend on a single third party? | `blastmap concentration` |
| How do these answers change from week to week? | one snapshot per run, each with a manifest |

From the first development run (top 1,000, 9 December 2026):

- **771 of the 1,000 sites** depend critically on a single third-party
  provider for at least one service they need to stay reachable (DNS, CDN or
  hosting).
- **628 sites** have all of their name servers with one third-party
  provider. Only 176 spread DNS across more than one provider.
- A complete outage would take down **27.7%** of the 1,000 sites at Amazon,
  **18.6%** at Cloudflare and **15.2%** at Akamai, if every cached DNS
  answer had expired. That is an upper bound: see
  [the methodology](docs/METHODOLOGY.md#what-the-blast-radius-means).

## How it works

```
ranked list ──► collector ──► raw records ──► attribution ──► snapshot ──► analysis
 (Tranco)      DNS over HTTPS   NS, CNAME,     provider         JSONL +      radius,
               iptoasn table    addresses,     catalogue        manifest     explain,
               TLS (optional)   AS, issuer                                    concentration
```

1. **Collect.** For each site: the NS records of its zone, the CNAME chain
   and addresses of its web front (`www.` if it exists, otherwise the apex),
   the origin AS of each address, and, optionally, the issuer of its TLS
   certificate. Every catalogued provider's own infrastructure zones are
   measured the same way.
2. **Attribute.** A reviewed [provider catalogue](catalog/providers.toml)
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
cargo install --git https://github.com/onerkoray/blastmap blastmap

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
catalogue's provider zones took 78 seconds in the first run.

## Data, ethics and citation

- **Snapshots** are JSON Lines with a manifest that names the input list,
  resolver, AS table, catalogue fingerprint and vantage point
  ([docs/DATA.md](docs/DATA.md)). Published snapshots will be licensed
  CC BY 4.0, with a DOI for each release.
- **Measurement ethics.** blastmap asks a public resolver for records that
  are already public. With `--tls` it also opens one TLS handshake per site
  and sends no HTTP request. It collects no personal data, respects an
  [opt-out list](OPT-OUT.txt) and rate-limits itself
  ([docs/ETHICS.md](docs/ETHICS.md)).
- **Citing.** See [CITATION.cff](CITATION.cff). This work builds on
  Kashaf, Sekar and Agarwal, *Analyzing Third Party Service Dependencies in
  Modern Web Services: Have We Learned from the Mirai-Dyn Incident?* (IMC
  2020), and on the Tranco list (Le Pochat et al., NDSS 2019).

## Project layout

| Path | What |
|---|---|
| `crates/blastmap-core` | data model, catalogue, attribution, graph analyses (no network; builds for WebAssembly) |
| `crates/blastmap-collect` | DNS over HTTPS, IP-to-AS table, TLS issuer, measurement runs |
| `crates/blastmap-cli` | the `blastmap` command |
| `catalog/providers.toml` | the provider catalogue ([how to contribute](docs/CATALOGUE.md)) |
| `docs/` | methodology, ethics, data format, architecture |

## Licence

Code: [Apache-2.0](LICENSE). Snapshots: CC BY 4.0 (see
[docs/DATA.md](docs/DATA.md)).

Built by [Koray Öner](https://korayoner.dev/koray-oner/).
