# Roadmap

## v0.1 — foundations (this release)

- [x] Snapshot model with raw records, attribution and manifest
- [x] Reviewed, validated provider catalogue
- [x] Collector: DNS over HTTPS, iptoasn lookup, TLS issuer
- [x] Blast radius with transitive provider failures; single points of failure per site; concentration (HHI)
- [x] Re-attribution of old snapshots with a newer catalogue
- [x] First development run: top 1,000, one vantage point

## v0.2 — first public dataset

- [ ] Weekly scheduled measurement (top 10,000, with TLS) published as releases with a DOI
- [x] Ownership inference from SOA records and certificate SANs (fewer false "third parties")
- [x] Unlisted name-server zones measured as providers, so their own DNS dependencies cascade
- [ ] Validation against Kashaf et al. (IMC 2020) and Internet Society Pulse ([METHODOLOGY.md §7](docs/METHODOLOGY.md#7-validation-plan))
- [ ] CA infrastructure: OCSP and CRL hosts and their DNS
- [ ] Repeated web-front lookups through several resolvers, so DNS-steered multi-CDN sites count as redundant

## v0.3 — the series and the explorer

- [x] Week-over-week change between two snapshots (`blastmap diff`)
- [ ] Columnar storage of all snapshots; "as of" queries across the series
- [x] Browser explorer (`web/`): pick a provider, see its blast radius; enter a domain, see its single points of failure
- [ ] Serve it at blastmap.korayoner.dev with each weekly snapshot
- [ ] Country views from multiple vantage points (RIPE Atlas)

## Later

- [ ] Top 100,000 and per-country lists
- [ ] Third-party scripts and APIs loaded by pages
- [ ] A short paper describing the dataset
