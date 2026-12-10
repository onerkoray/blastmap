# Changelog

## Unreleased

### Changed

- The page follows the korayoner.dev site kit (scripts/kit/): one head with canonical address, theme colours, a favicon set (SVG, ICO, 96 px PNG, touch icon) and a social card (og.png); the family logo tile; a footer with the licence, the source and the other projects. CI checks that the page still matches the kit.

### Added

- Zenodo: software releases (`v*`) are archived by `software.yml` as a software record of their own; large snapshots get a dataset record of their own (`measure-large.yml`, and `zenodo.yml` for `large-*` tags). The GitHub integration is retired for this repository: it archived the data release `large-2026-12-10` as a software version.
- docs/VALIDATION.md: the top-100K comparison with Kashaf et al. and where the DNS gap with Internet Society Pulse comes from (market definition, and which sites are the top 1,000); `validation/dns_market.py` recomputes it.
- Vanity name servers: when a site's name servers sit in its own domain, its SOA is read, and a mailbox that a DNS service writes into every zone it serves (`dns_soa` in the catalogue: Cloudflare, Route 53, Azure DNS, NS1, UltraDNS) attributes them to that service instead of `self:`. In the first snapshot `pinterest.com`, `hostinger.com` and `nokia.com` (name servers in Cloudflare's address space) were counted as self-operated.
- Large runs in parts: `measure --after N` measures ranks N+1 to `--top`, and `blastmap merge` combines consecutive parts of one list into one snapshot (provider zones kept once). The `Measure (large)` workflow measures the top 100,000 in ten parts, four at a time, and can publish a `large-YYYY-MM-DD` release.
- `--ranked N` on `concentration` and `report`; `blastmap sample`, a reproducible 200-row attribution review sheet; docs/VALIDATION.md compares the first snapshot with Kashaf et al. (2020) and Internet Society Pulse, including where they disagree.
- Each published snapshot is deposited on Zenodo as a new version of one dataset record (`scripts/zenodo_deposit.py`, tested against a fake of the deposit API); drafts until `ZENODO_PUBLISH` is turned on.
- `blastmap report`: the standard Markdown summary of a snapshot (dependence per service, critical share on the three largest providers, HHI, largest blast radii); weekly release notes use it.
- `--also-resolver`: the web front is looked up through further DoH resolvers and every answer is kept.
- Weekly measurement workflow publishes `snapshot-YYYY-MM-DD` releases (archive, checksum, change since the previous release) and rebuilds the explorer on the newest one; the explorer ranks the 150 most-used providers, so it stays fast on 10,000 sites.
- `blastmap diff`: provider changes per site and service between two snapshots, single points of failure created, removed or moved, and blast-radius changes per provider.
- Snapshot data model (`schema_version` 1): raw DNS/AS/certificate records, per-service attribution and a manifest naming every input.
- Provider catalogue (`catalog/providers.toml`) with 43 organisations, validated by the test suite and fingerprinted in each snapshot.
- Collector: DNS over HTTPS (JSON) with pacing and retry, IP-to-AS lookup from iptoasn tables, optional TLS issuer collection.
- Analyses: blast radius with transitive provider failures, single points of failure per site, concentration with HHI.
- `blastmap` CLI: `measure`, `radius`, `explain`, `concentration`, `reattribute`, `catalog`.
- Name-server zones outside the catalogue are measured (NS and SOA) and act as providers (`zone:<domain>`), so a site whose name servers sit in a zone served by another provider fails with that provider.
- SOA-based attribution: a name-server zone whose SOA names the site (or a domain on its certificate) is the site's own; a self-served zone whose SOA mailbox belongs to a catalogued provider is that provider's.
- Certificates: subject alternative names are recorded as registrable domains (`san_domains`).
- Browser explorer (`web/`, `blastmap-wasm`): blast radius per provider and service, cascades, single points of failure per site, over the snapshot the page ships; same palette and byline as the other korayoner.dev tools.
- Methodology, ethics, data-format and catalogue documentation.
