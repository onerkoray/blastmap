# Roadmap

## v0.1 — foundations (this release)

- [x] Snapshot model with raw records, attribution and manifest
- [x] Reviewed, validated provider catalogue
- [x] Collector: DNS over HTTPS, iptoasn lookup, TLS issuer
- [x] Blast radius with transitive provider failures; single points of failure per site; concentration (HHI)
- [x] Re-attribution of old snapshots with a newer catalogue
- [x] First development run: top 1,000, one vantage point

## v0.2 — first public dataset

- [x] Weekly scheduled measurement (top 10,000, with TLS, two resolvers) published as releases `snapshot-YYYY-MM-DD`, with the change since the previous one; the explorer rebuilds on each
- [x] A DOI for each release (Zenodo dataset record [10.5281/zenodo.25034197](https://doi.org/10.5281/zenodo.25034197))
- [x] Ownership inference from SOA records and certificate SANs (fewer false "third parties")
- [x] Unlisted name-server zones measured as providers, so their own DNS dependencies cascade
- [x] First comparison with Kashaf et al. (IMC 2020) and Internet Society Pulse, and an attribution review sheet ([docs/VALIDATION.md](docs/VALIDATION.md))
- [x] A top-100K run (`large-2026-12-10`, measured in parts and merged) compared with Kashaf et al.; the DNS HHI gap with Pulse explained
- [x] Vanity name servers attributed to the DNS service behind them (own-domain SOA)
- [ ] Review the attribution sheet
- [ ] CDN detection comparable with Kashaf et al.: CNAMEs of a landing page's own-domain resources
- [ ] CA infrastructure: OCSP and CRL hosts and their DNS
- [x] Web-front lookups through a second resolver, so CDNs steered per resolver count as redundant
- [ ] Repeated lookups over time, for steering that changes by the minute

## v0.3 — the series and the explorer

- [x] Week-over-week change between two snapshots (`blastmap diff`)
- [ ] Columnar storage of all snapshots; "as of" queries across the series
- [x] Browser explorer (`web/`): pick a provider, see its blast radius; enter a domain, see its single points of failure
- [ ] Serve it at blastmap.korayoner.dev with each weekly snapshot
- [ ] Country views from multiple vantage points (RIPE Atlas)

## Later

- [ ] Per-country lists
- [ ] A top-100K snapshot each quarter
- [ ] Third-party scripts and APIs loaded by pages
- [ ] A short paper describing the dataset
