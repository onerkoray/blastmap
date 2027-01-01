# Snapshot format

A snapshot is a directory:

```
2026-12-09/
├── manifest.json        how, when, where and with which inputs it was measured
└── observations.jsonl   one observation per line: sites by rank, then provider zones
```

The format is versioned by `manifest.schema_version` (currently **1**).
Readers must reject versions they do not know. Additive changes (new
optional fields) do not bump the version.

## manifest.json

| Field | Example | Meaning |
|---|---|---|
| `schema_version` | `1` | format version |
| `tool_version` | `"0.1.0"` | blastmap version that measured |
| `started_at`, `finished_at` | `"2026-12-09T09:24:56Z"` | UTC |
| `list` | `"tranco:GQ5JK"` | input list, by permanent id |
| `top` | `1000` | the last rank measured |
| `first_rank` | `10001` | the first rank measured; present only for one part of a larger run (`measure --after`), absent (1) otherwise and in merged snapshots |
| `resolver` | `"doh:https://cloudflare-dns.com/dns-query; doh:https://dns.google/resolve (web front)"` | DNS resolvers; the second and later ones were asked for the web front only |
| `asn_table` | `"iptoasn:2026-11-01"` | IP-to-AS table and its date |
| `tls` | `false` | whether certificate issuers were collected |
| `catalog` | `"fnv1a:7c91a7593c5fddf9"` | fingerprint of the provider catalogue used for attribution |
| `vantage` | `"GitHub Actions, ubuntu-24.04"` | where the measurement ran |
| `sites`, `provider_zones`, `errors` | `1000`, `279`, `2` | counts (provider zones include unlisted name-server zones) |

## observations.jsonl

```json
{"subject":{"kind":"site","domain":"linkedin.com"},"rank":16,
 "raw":{"ns":["dns1.p09.nsone.net","…","ns1-42.azure-dns.com","…"],
        "web_name":"www.linkedin.com",
        "cname":["www.es.lnkdns.net","www.linkedin.com.cdn.cloudflare.net"],
        "addrs":["104.18.41.41","172.64.146.215"],"asns":[13335,13335]},
 "uses":{"dns":[{"provider":"ns1","party":"third","evidence":["dns1.p09.nsone.net","…"]},
                {"provider":"microsoft","party":"private","evidence":["ns1-42.azure-dns.com","…"]}],
         "cdn":[{"provider":"cloudflare","party":"third","evidence":["www.linkedin.com.cdn.cloudflare.net","AS13335"]}]}}
```

- `subject`: `{"kind":"site","domain":…}` or
  `{"kind":"provider","id":…,"zone":…}`. Provider zones carry only `ns`
  and `soa`; `id` is a catalogue id or `zone:<domain>` for an unlisted
  name-server zone.
- `raw`: the records as collected (see
  [METHODOLOGY.md §2](METHODOLOGY.md#2-what-is-collected)). Empty fields are
  omitted. `asns[i]` is `null` when the address is not routed in the AS
  table. `san_domains` (with TLS) lists the certificate's registrable
  domains; `ns_soa` maps each name-server zone to its SOA (`mname rname`);
  `soa` is a zone subject's own SOA.
- `uses`: attribution per service (`dns`, `cdn`, `hosting`, `ca`). `party`
  is `private`, `third` or `unknown`. Provider ids are catalogue ids or
  derived ids: `zone:<domain>`, `as:<number>`, `ca:<organisation>`,
  `self:<domain>`.
- `errors`: lookups that failed after a retry.

## Licence and provenance

Weekly snapshots are published as GitHub releases named
`snapshot-YYYY-MM-DD`, each with `snapshot-YYYY-MM-DD.tar.gz` (this
directory layout), its SHA-256 checksum and, in the release notes, the
change since the previous release (`blastmap diff`).

Each release is also deposited on Zenodo as a new version of one dataset
record, which gives every snapshot a DOI:

- weekly snapshots: [10.5281/zenodo.25034197](https://doi.org/10.5281/zenodo.25034197)
  (all versions; `snapshot-2026-12-09` is
  [10.5281/zenodo.25034198](https://doi.org/10.5281/zenodo.25034198));
- large snapshots (`large-YYYY-MM-DD`, top 100,000, occasional): a record
  of their own, "blastmap: large snapshots (top 100,000) of …".

### Weekly publication

After Monday's scheduled Measure run, Weekly dataset publication matches
the release to the successful publication step on the same main revision.
It checks the manifest date, expected files, sensitive strings and SHA-256
digests before publishing a CC BY 4.0 version of the weekly Zenodo series.
The daily retry at 04:11 UTC processes outstanding scheduled releases in
date order. Manual runs of Weekly dataset publication only sync public links.
Manual Measure runs keep their draft and publication controls.

The public [weekly index](weekly.json) covers regular releases since
14 December 2026. Each new entry requires matching GitHub and Zenodo bytes
and a findable DataCite DOI with the correct author identifier, series,
date and licence. The README retains the history and the explorer shows
the latest three. Run `python3 -B scripts/weekly_links.py --check` from the
repository root to recheck the entire index without writing changes.

On Mondays at 14:11 UTC a second link sync handles late DOI registrations.
It has no deposit step. A citation block that exactly matches the preceding
edition can be restored after its missing version is verified again.
Custom edits require review. The sync compares both live data files with
the verified archive even when the citation looks current. It requests
a Pages rebuild only for missing or stale content and skips an active
deployment. Registry conflicts and service errors block the repair.
The directory and research catalogue retry their import at 15:43 UTC
before the last scheduled check.

If an older GitHub release needs manual recovery, run
**Measure** with `archive_tag` set to the exact `snapshot-YYYY-MM-DD` tag.
This path checks both release digests and the checksum file, then verifies
the Zenodo files. It does not collect data or create a GitHub release.
Leave `archive_publish` off for draft review. Finish an earlier pending
version before starting the next week.

### Checking a publication

[Weekly publication check](https://github.com/onerkoray/blastmap/actions/workflows/publication-check.yml)
verifies the current Monday's snapshot. It checks GitHub and Zenodo files,
the SHA-256 checksum, DataCite registration, DOI resolution, the public
ORCID work, the index, README, live explorer data and citation, project
directory, research page and BibTeX. A previous snapshot cannot satisfy
the current week's checks.

Monday's 03:40 and 04:40 UTC reports show progress while the catalogue
refresh is pending. Full checks run at 06:40, 09:40, 13:40 and 18:40 UTC
on Monday and Tuesday. A missing or inconsistent result fails a full
check. Later scheduled runs skip downloads after a successful full check
that week. Use **Run workflow** to force a fresh check, or run
`python3 -B scripts/monitor_weekly.py` from the repository root.

The monitor has read-only access. It does not deposit data, edit ORCID
or trigger another measurement. The run summary contains check results
only. No observation files or profile responses are uploaded as artifacts.

Software releases (`v*` tags) are archived as a separate software record by
`.github/workflows/software.yml`. Zenodo's GitHub integration is not used,
because it would archive every data release as a software version.

Published snapshots are released under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Please cite the
release DOI (see [CITATION.cff](../CITATION.cff)).

Snapshots contain domain names and ranks taken from the Tranco list they
name, and AS numbers looked up in the iptoasn table they name. They do not
redistribute either input. Retrieve the list by its id from
[tranco-list.eu](https://tranco-list.eu); some of its source rankings carry
their own licences, which the Tranco site lists.
