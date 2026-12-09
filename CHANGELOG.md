# Changelog

## Unreleased

### Added

- Snapshot data model (`schema_version` 1): raw DNS/AS/certificate records, per-service attribution and a manifest naming every input.
- Provider catalogue (`catalog/providers.toml`) with 40 organisations, validated by the test suite and fingerprinted in each snapshot.
- Collector: DNS over HTTPS (JSON) with pacing and retry, IP-to-AS lookup from iptoasn tables, optional TLS issuer collection.
- Analyses: blast radius with transitive provider failures, single points of failure per site, concentration with HHI.
- `blastmap` CLI: `measure`, `radius`, `explain`, `concentration`, `reattribute`, `catalog`.
- Methodology, ethics, data-format and catalogue documentation.
