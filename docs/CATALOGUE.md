# Contributing to the provider catalogue

[`crates/blastmap-core/catalog/providers.toml`](../crates/blastmap-core/catalog/providers.toml) decides which
organisation a name server, CNAME target, network or certificate issuer
belongs to. Changing it changes every result, so changes are reviewed like
code.

## What makes a good entry

- **One organisation per entry.** Brands of the same company share an
  entry (Route 53 and CloudFront are both `amazon`). Separate companies get
  separate entries even when one resells the other.
- **A checkable source.** `source` must be an `https://` page where a
  reviewer can confirm the patterns: the provider's own setup
  documentation for NS and CNAME patterns, a
  [PeeringDB](https://www.peeringdb.com) network page for AS numbers, the CA's
  certificate repository for issuer names.
- **Patterns only as wide as the evidence.** `*.ns.cloudflare.com` is right.
  `*.cloudflare.com` would also capture Cloudflare's corporate hosts.
- **`owns` lists only domains the organisation actually owns**, because it
  decides when a dependency counts as private.
- **`dns_soa` lists only mailboxes the service writes itself**, into every
  zone it serves, and that customers cannot choose freely. Give the
  evidence in the pull request: zones known to be on the service that carry
  the mailbox. A mailbox an administrator might type for a self-run server
  (a webmail domain, say) must never appear.
- **`zones` lists only zones that carry the provider's DNS or CDN
  hostnames.** Other zones are measured but cannot affect the blast radius.

## Rules the tests enforce

- ids are unique, lower-case `[a-z0-9-]`;
- each pattern, AS number, issuer organisation, SOA mailbox and owned domain appears in
  one entry only;
- `owns` and `zones` are registrable domains under the ICANN section of the
  Public Suffix List;
- unknown fields are rejected.

## Proposing a change

1. Edit `crates/blastmap-core/catalog/providers.toml`.
2. Run `cargo test -p blastmap-core` and `blastmap catalog`.
3. If you have a snapshot, run `blastmap reattribute <snapshot> --out /tmp/new`
   and include in the pull request how the change moves the numbers
   (`blastmap concentration` before and after).
