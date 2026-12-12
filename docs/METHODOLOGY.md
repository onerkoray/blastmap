# Methodology

This document defines what blastmap measures, how it attributes what it
measures, and what its numbers mean. Results from blastmap should be read
against this document and against the manifest of the snapshot they come
from. The rules here are implemented in `blastmap-core::classify` and
`blastmap-core::graph`; where this text and the code disagree, it is a bug.

## 1. Population

Sites are the top *N* registrable domains of a [Tranco](https://tranco-list.eu)
list (Le Pochat et al., *Tranco: A Research-Oriented Top Sites Ranking
Hardened Against Manipulation*, NDSS 2019). Each snapshot names its list by
Tranco's permanent id (`tranco:GQ5JK`), so the population can be rebuilt
exactly. Tranco ranks pay-level domains. A site is the domain on the list,
not every service its organisation runs.

Domains on [`OPT-OUT.txt`](../OPT-OUT.txt) are skipped.

In addition, every snapshot measures two kinds of zones:

- every infrastructure zone listed in the provider catalogue
  (`zones = [...]`), where providers' own name servers and CDN hostnames
  live (`cloudfront.net`, `nsone.net`);
- every zone that a site's name servers live in, when the catalogue does not
  cover it and it is not the site's own domain (`ringpublishing.net` for
  `onet.pl`). These appear as providers named `zone:<domain>`.

For these zones blastmap records only their own NS set and SOA. They make
dependencies *between* providers visible.

## 2. What is collected

For every subject (site or provider zone):

| Record | How | Notes |
|---|---|---|
| NS set | `NS` query for the registrable domain | the zone's authoritative name servers, as published in the zone |
| Web front | `A` query for `www.<domain>`; if it has no address, the apex; if neither, `AAAA` for the apex | the name that was used is kept as `web_name` |
| CNAME chain | the CNAME records returned while resolving the web front, in order | |
| Addresses | the final `A` (or `AAAA`) records | |
| Origin AS | longest-prefix lookup of each address in an [iptoasn](https://iptoasn.com) table | the table's date is in the manifest |
| Certificate | with `--tls`: a TLS handshake to `web_name:443` with SNI, reading the issuer organisation (O=) and the registrable domains of the subject alternative names of the leaf certificate | no HTTP request; certificate not validated (§6 of [ETHICS.md](ETHICS.md)) |
| Name-server zone SOA | `SOA` of each zone in §1's second list, copied into the site's record as `ns_soa` | |
| Own-zone SOA | when some NS host lies inside the site's own registrable domain and matches no catalogue pattern: `SOA` of that domain, also in `ns_soa` | one extra query for those sites |

DNS is resolved through a public DNS-over-HTTPS resolver (JSON form), by
default Cloudflare's `https://cloudflare-dns.com/dns-query`. With
`--also-resolver`, the web front is looked up again through each further
resolver (the weekly snapshots add Google's `https://dns.google/resolve`),
and the CNAME targets and addresses of all answers are kept: a site whose
traffic DNS steers between CDNs shows every CDN any resolver returned. The resolver
does all recursion, so blastmap never contacts a site's name servers
directly. Lookups are retried once on SERVFAIL or a transport error. A
lookup that still fails is recorded in the observation's `errors`, and the
affected service counts as *unknown*, not *none*.

**Vantage point.** CDNs and some DNS providers answer differently by
location. Cloudflare's resolver does not forward the client's subnet (EDNS
Client Subnet), so answers reflect the resolver location nearest to the
machine that runs blastmap. A snapshot describes the web as seen from its
`vantage`. Multi-vantage measurement is on the roadmap.

## 3. Attribution

The [provider catalogue](../crates/blastmap-core/catalog/providers.toml) is reviewed data. Each
entry is one organisation with:

- `owns`: registrable domains it owns;
- `dns`: NS host patterns of its DNS service;
- `cdn_cname`, `cdn_asn`: CNAME patterns and AS numbers of its CDN or proxy;
- `hosting_asn`: AS numbers of its hosting network;
- `ca_org`: issuer organisations of its certificate authority;
- `zones`: zones of its own infrastructure (§1);
- `source`: where the entry can be checked.

Registrable domains are computed under the **ICANN section** of the Public
Suffix List only. The private section (`cloudfront.net`, `github.io`) marks
namespaces handed to a provider's customers. That boundary is right for
browser cookies, but here `d1.cloudfront.net` is infrastructure operated by
whoever runs `cloudfront.net`.

Rules, applied per subject:

1. **DNS.** Each NS host is matched against `dns` patterns. If no pattern
   matches, the NS host's registrable domain is looked up in `owns`. If it
   is still unmatched and lies inside the subject's own registrable domain,
   it is self-operated (`self:<domain>`), unless the domain's SOA mailbox is
   one a DNS service writes into every zone it serves (`dns_soa`): then the
   name servers are that service's, under the site's name ("vanity" name
   servers; `ns10.pinterest.com` with mailbox `dns.cloudflare.com` is
   Cloudflare, a third party). Otherwise it is attributed to its
   zone (`zone:<registrable domain>`), and the zone's SOA decides the party:
   - if the SOA's primary server (`mname`) or responsible mailbox (`rname`)
     is in the subject's own domain, a domain on its certificate, or a
     domain its catalogued owner owns, the zone is the subject's own
     (*private*). `twtrdns.net`, whose SOA mailbox is `noc.twitter.com`, is
     Twitter's own;
   - if the zone serves itself (`mname` inside the zone) and its mailbox
     belongs to a catalogued provider, the zone is that provider's
     (`ns3.dnsv5.com` with mailbox `…@dnspod.com` is Tencent's DNSPod);
   - otherwise it is an unlisted third party. A zone merely *hosted* by a
     provider (its `mname` is the provider's server) is not attributed to
     that provider: that is the zone's own dependency, measured separately
     (§1).
2. **CDN.** A CNAME target that matches a `cdn_cname` pattern, or an address
   in a `cdn_asn`, attributes the CDN. Unmatched CNAME targets are kept in
   the raw record but not attributed.
3. **Hosting.** Only when no CDN was found, because a CDN hides the origin's
   network. Each address's AS is matched against `hosting_asn`; an unlisted
   AS becomes `as:<number>` with party *unknown*.
4. **CA.** The issuer organisation is matched against `ca_org`. If nothing
   matches, it becomes `ca:<organisation>`.
5. **Party.** A provider is *private* to a subject when it owns the
   subject's domain (`youtube.com` on Google's DNS) or is the subject (a
   provider's own zone). Otherwise it is a *third party*.

Because raw records are stored, a snapshot can be re-attributed with a later
catalogue (`blastmap reattribute`). The manifest records the fingerprint of
the catalogue that produced its attributions.

### Dependence classes

For each service, a subject's uses fall into one class:

| Class | Meaning |
|---|---|
| none | nothing attributed (or a lookup failed: see `errors`) |
| private | only self-operated or owned providers |
| redundant | more than one provider, or a private one beside a third party |
| **critical** | exactly one third-party provider: the subject fails when it does |
| unattributed | exactly one provider that could not be identified (an unlisted AS) |

*Critical* follows the definition of a critical dependency in Kashaf, Sekar
and Agarwal, *Analyzing Third Party Service Dependencies in Modern Web
Services: Have We Learned from the Mirai-Dyn Incident?* (IMC 2020).

## 4. What the blast radius means

`blastmap radius` answers: *if provider P (or only some of its services)
stopped answering, which sites would become unreachable?*

- A subject **fails** when, for some availability service (DNS, CDN,
  hosting), *every* provider it uses for that service has failed.
- A provider zone **fails** when its own DNS fails. Its failure then fails
  the provider services that live in it. A zone carries the provider's DNS
  service when the provider's `dns` patterns fall under it, and its CDN
  service when its `cdn_cname` patterns do. A zone that carries neither (a
  corporate website) affects nothing.
- Failures propagate until nothing changes. Every step is reported as a
  *cascade*, and every affected site is marked *direct* (the failed provider
  is among its own providers), *indirect* (only through a cascade) or *own*
  (the failure is in the site's own infrastructure).
- **Certificate authorities are excluded.** A CA outage stops issuance and
  revocation checking, but certificates already issued keep working, so CA
  dependence is reported as concentration only.

The radius is an **upper bound for a sustained, complete outage**. Real
outages are partial and regional. Resolvers keep serving cached DNS answers
until their TTLs expire. Some sites fail over to an origin or another CDN by
configuration that DNS cannot see. The radius is the set of sites that
*cannot* survive the outage on the evidence measured, not a prediction of
the sites that *did* go down in a particular incident.

## 5. Concentration

`blastmap concentration` reports, per service, each provider's share of the
sites with that service attributed. A site using *k* providers counts 1/*k*
for each, so shares sum to 100%. It also reports the
Herfindahl–Hirschman index (0–10,000) over those shares and the number of
sites with a critical dependency on each provider.

These shares are comparable in spirit to the Internet Society Pulse
[market concentration](https://pulse.internetsociety.org/concentration)
figures, but not equal to them. Pulse derives market share from W3Techs
technology surveys. blastmap derives it from the records of each site in a
fixed list, with fractional counting for multi-provider sites.

## 6. Known limitations

- **Ownership coverage.** An organisation that runs its own name servers
  under a separate domain is recognised only when the catalogue records the
  domain, the zone's SOA names the site, or (with `--tls`) the site's
  certificate names the zone. Other cases still count as third parties,
  which over-counts third-party dependence for large organisations. These
  are the SOA and certificate heuristics of Kashaf et al., applied more
  strictly: a shared hosting provider's SOA does not make two zones one
  organisation.
- **AS-based attribution.** An AS identifies a network, not a service. A
  site on Amazon's network may be using any of several AWS services, and a
  reseller's customers appear under the network that hosts the reseller.
- **CDNs without CNAMEs or a catalogued AS** are not detected.
- **One vantage point and one resolver per snapshot** (§2).
- **One answer per name.** Some sites steer traffic between CDNs by DNS,
  so two lookups minutes apart can name different providers. Two runs of
  the same list two hours apart (`blastmap diff`) disagreed on the CDN of 6
  of 1,000 sites and on the hosting network of 11, among them pinterest.com
  (Fastly → Akamai) and php.net (bunny.net + CDN77 → bunny.net). Such a site is redundant in practice but can look
  critical in one snapshot. Weekly snapshots ask two resolvers for the web
  front and keep both answers (§2), which catches steering that differs
  by resolver but not steering that differs only over time.
- **Transitive dependencies are followed only through catalogued zones.**
  A dependency through an unlisted provider's own infrastructure is not
  seen.
- **The web front only.** APIs, mail, and third-party scripts and assets
  loaded by pages are out of scope for now.

## 7. Validation plan

The first comparisons and the review sheet are in [VALIDATION.md](VALIDATION.md).

Before the first dataset release:

1. Repeat the top-100K measurement and compare the direct/indirect critical
   dependency rates with Kashaf et al. (2020), allowing for six years of
   change. *Done for direct rates (`large-2026-12-10`); the CDN comparison
   needs a CNAME-only count of subresources to be like for like.*
2. Compare provider shares with Internet Society Pulse for the same month.
   *Done for the top 1,000; the DNS gap is explained in VALIDATION §2.1.*
3. Hand-check a stratified sample of 200 attributions against public
   documentation and publish the sample with its error rate.
4. Measure the same list from at least three vantage points and report how
   much attribution differs between them.
