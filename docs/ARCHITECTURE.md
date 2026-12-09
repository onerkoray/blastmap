# Architecture

```
                 ┌─────────────────────────── blastmap-collect ───────────────────────────┐
 Tranco list ──► │ read_list ─► Collector::observe ─► DoH (NS, A/AAAA, CNAME)              │
 opt-out list    │                    │            ─► AsnTable (iptoasn, local)           │
                 │                    │            ─► TLS issuer (optional)               │
                 │                    ▼                                                    │
                 │               blastmap_core::classify  ──►  Observation               │
                 │  run(): 1 sites · 2 catalogue + name-server zones (NS, SOA) ·          │
                 │         3 SOA copied into sites, attribution repeated                  │
                 └───────────────────────────────┬────────────────────────────────────────┘
                                                 ▼
                                  snapshot/ manifest.json + observations.jsonl
                                                 │
                 ┌────────────────────────── blastmap-core ────────────────────────────────┐
                 │ Catalog (providers.toml, validated, fingerprinted)                      │
                 │ classify (pure)   Graph::blast_radius   single_points_of_failure        │
                 │                   Graph::concentration  zone_roles                      │
                 └─────────────────────────────────────────────────────────────────────────┘
                                                 │
                                     blastmap CLI (radius, explain, concentration,
                                     reattribute, catalog) · later: browser explorer
```

## Principles

- **Raw first, attribution second.** The collector stores the records it saw.
  Attribution is a pure function of those records and the catalogue, so it
  can be repeated, audited and improved without re-measuring.
- **The core has no I/O.** `blastmap-core` does no networking or file access
  and does not depend on tokio. It builds for WebAssembly, so the same
  analysis can run in a browser over a published snapshot.
- **Every snapshot names its inputs.** The manifest identifies the list, the
  resolver, the AS table, the catalogue fingerprint and the vantage point. A
  result without its manifest is not a result.
- **Deterministic output.** Observations are written in a fixed order (sites
  by rank, then provider zones by id), so two runs with the same inputs
  produce files that diff cleanly.

## Failure model

`Graph` keeps sites and provider zones apart. A provider zone carries
services, which `Catalog::zone_roles` derives from where the provider's
patterns live; an unlisted name-server zone (`zone:<domain>`) carries DNS. Propagation is a monotone fixpoint over a map from provider
to failed services. It only ever adds services, so it terminates even when
providers depend on each other in a cycle. See
[METHODOLOGY.md §4](METHODOLOGY.md#4-what-the-blast-radius-means).

## Planned components

- `blastmap-store`: columnar storage of the snapshot series (Parquet) and
  "as of" queries across snapshots.
- A static browser explorer (WebAssembly build of the core over published
  snapshots).
- Additional collectors: multi-vantage measurement through RIPE Atlas, and
  OCSP/CRL hosts of certificate authorities.
