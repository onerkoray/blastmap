# Measurement ethics

blastmap studies the infrastructure of websites, not people. This page says
what it sends, to whom, how often, and how to opt out. It follows the
community practice summarised in Partridge and Allman, *Ethical
Considerations in Network Measurement Papers* (Communications of the ACM,
2016), and in Durumeric et al.'s good-practice recommendations for
Internet-wide scanning (ZMap, USENIX Security 2013).

## 1. What is sent

| To | What | How much |
|---|---|---|
| A public DNS-over-HTTPS resolver (default: Cloudflare) | standard `NS`, `SOA`, `A` and `AAAA` queries | 3–5 queries per site and 2 per name-server zone, capped at 40 per second across the whole run by default |
| (large runs) the same resolvers | the same queries, from up to four parts measured side by side | at most 4 × 40 = 160 per second per resolver, for about an hour; run occasionally, by hand |
| The site's own server, only with `--tls` | one TLS handshake to port 443 with the site's name as SNI, then the connection is closed | one connection per site per snapshot |

blastmap does **not** send HTTP requests, follow links, load pages, scan
ports other than 443, probe for vulnerabilities, or contact a site's
authoritative name servers directly (the resolver does the recursion, as it
would for any user).

## 2. Identification

DNS-over-HTTPS requests carry the User-Agent
`blastmap/<version> (+https://github.com/onerkoray/blastmap/blob/main/docs/ETHICS.md)`.
Only the resolver sees it. A TLS handshake has no User-Agent, so a site
operator cannot tell from the handshake that it came from blastmap.
Scheduled runs happen on GitHub-hosted runners, at most once a week.

## 3. Data collected

Only public infrastructure records: name-server host names, CNAME targets,
IP addresses of public web servers, autonomous-system numbers, and the
organisation name in a certificate's issuer field. No page content, no
WHOIS or registrant data, no e-mail addresses and no data about visitors.
The input list (Tranco) contains domain names, some of which may be
registered by individuals. blastmap records only the infrastructure behind
them and removes any domain on request.

## 4. Opting out

Domain owners can ask for their domain to be excluded from future
measurements and removed from published snapshots:

- open an issue in this repository, or
- write to iletisim@korayoner.dev from an address at the domain, or
  through any channel that shows control of it.

Excluded domains are listed in [`OPT-OUT.txt`](../OPT-OUT.txt), which every
run reads. Requests are acted on within 14 days. Published snapshot
releases are re-issued without the domain.

## 5. Use of results

Aggregate results (concentration, blast radius) are meant for resilience
research, operations and policy discussion. Per-site results describe
single points of failure that anyone can derive from public DNS. They are
published because redundancy decisions are easier with the evidence in
view. They do not point to vulnerabilities in any site. Reports of harm
caused by publication are handled like opt-out requests.

## 6. Why certificates are not validated

The TLS handshake reads the issuer of whatever certificate the server
presents. Validation would reject expired or mis-chained certificates,
which still name their issuer and still show which CA the site depends on.
No data is sent over the connection, so skipping validation exposes nothing.
