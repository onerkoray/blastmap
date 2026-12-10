//! The records a measurement writes and the analysis reads.
//!
//! One [`Observation`] per subject per snapshot. A subject is either a site
//! (a registrable domain from the input list) or one infrastructure zone of
//! a catalogued provider, measured so that dependencies between providers
//! can be followed (a CDN whose own DNS is run by someone else).

use std::collections::BTreeMap;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

/// Version of the snapshot format. Bumped on any incompatible change to
/// [`Observation`] or [`Manifest`].
pub const SCHEMA_VERSION: u32 = 1;

/// The infrastructure services blastmap attributes to providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    /// Authoritative DNS: who answers for the zone (NS records).
    Dns,
    /// Content delivery / reverse proxy in front of the site.
    Cdn,
    /// The network that hosts the address the site resolves to, when no
    /// CDN sits in front of it.
    Hosting,
    /// The certificate authority that issued the site's TLS certificate.
    Ca,
}

impl Service {
    pub const ALL: [Service; 4] = [Service::Dns, Service::Cdn, Service::Hosting, Service::Ca];

    /// Services whose failure makes a site unreachable. A CA outage stops
    /// issuance and revocation checks, but certificates already issued keep
    /// working, so CA dependence is reported as concentration, not as part
    /// of an outage's blast radius.
    pub fn is_availability(self) -> bool {
        !matches!(self, Service::Ca)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Service::Dns => "dns",
            Service::Cdn => "cdn",
            Service::Hosting => "hosting",
            Service::Ca => "ca",
        }
    }

    pub fn parse(s: &str) -> Option<Service> {
        Service::ALL.into_iter().find(|v| v.as_str().eq_ignore_ascii_case(s))
    }
}

/// Who operates a service relative to the subject that uses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Party {
    /// Run by the subject itself or by the organisation that owns it
    /// (youtube.com on Google's DNS).
    Private,
    /// Run by a different organisation.
    Third,
    /// Not attributable with the evidence collected (an autonomous system
    /// that is not in the catalogue).
    Unknown,
}

/// One provider used for one service, with the evidence for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Use {
    /// Catalogue id (`cloudflare`), or a derived id for providers that are
    /// not catalogued: `zone:<registrable domain>`, `as:<number>`,
    /// `ca:<issuer organisation>`, `self:<site>`.
    pub provider: String,
    pub party: Party,
    /// The records that led to this attribution (NS host, CNAME target,
    /// `AS13335`, issuer organisation).
    pub evidence: Vec<String>,
}

/// What a subject is.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Subject {
    /// A site from the input list, by registrable domain.
    Site { domain: String },
    /// An infrastructure zone of a catalogued provider.
    Provider { id: String, zone: String },
}

impl Subject {
    /// The domain that was measured.
    pub fn domain(&self) -> &str {
        match self {
            Subject::Site { domain } => domain,
            Subject::Provider { zone, .. } => zone,
        }
    }
}

/// The raw records collected for a subject, kept next to the attribution so
/// that every attribution can be re-derived when the catalogue changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Raw {
    /// NS host names of the zone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ns: Vec<String>,
    /// The name that was resolved for the web front (`www.<domain>` when it
    /// exists, otherwise the apex).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_name: Option<String>,
    /// CNAME targets followed from `web_name`: the first resolver's chain in
    /// order, then any target only another resolver returned.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cname: Vec<String>,
    /// Addresses `web_name` finally resolved to, through any resolver.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addrs: Vec<IpAddr>,
    /// Origin AS of each address, same order as `addrs`; `None` where the
    /// IP-to-AS table has no entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asns: Vec<Option<u32>>,
    /// Organisation (O=) of the leaf certificate's issuer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer_org: Option<String>,
    /// Registrable domains named in the leaf certificate's subject
    /// alternative names (at most 100), used to recognise infrastructure the
    /// site's own organisation runs under another domain.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub san_domains: Vec<String>,
    /// The zone's own SOA record as `mname rname` (provider zones and
    /// unlisted name-server zones).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soa: Option<String>,
    /// SOA (`mname rname`) of each unlisted zone the subject's name servers
    /// live in, keyed by zone. Lets attribution tell a third-party DNS
    /// operator from the site's own organisation.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ns_soa: BTreeMap<String, String>,
}

/// The domain an SOA record's `mname` and `rname` point to: the registrable
/// domain of the primary name server, and of the responsible mailbox
/// (`hostmaster.example.com` → `example.com`; the first label is the
/// mailbox's local part).
pub fn soa_domains(soa: &str) -> (Option<String>, Option<String>) {
    let mut parts = soa.split_whitespace();
    let mname = parts.next().and_then(crate::host::registrable);
    let rname = parts.next().and_then(|r| {
        // Skip the local part, honouring an escaped dot ("first\.last.example.com").
        let bytes = r.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => i += 2,
                b'.' => return crate::host::registrable(&r[i + 1..]),
                _ => i += 1,
            }
        }
        None
    });
    (mname, rname)
}

/// One subject, measured once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observation {
    pub subject: Subject,
    /// Rank in the input list (sites only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<u32>,
    pub raw: Raw,
    /// Attributed providers per service.
    pub uses: BTreeMap<Service, Vec<Use>>,
    /// Lookups that failed; an empty service in `uses` with an error here
    /// means "unknown", not "none".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

/// How a subject depends on one service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dependence {
    /// Nothing was attributed.
    None,
    /// Only private (self-operated) providers.
    Private,
    /// More than one provider, or a private provider alongside a third
    /// party: one of them failing leaves another.
    Redundant,
    /// Exactly one third-party provider and nothing else: the subject fails
    /// when it does. This is the "critical dependency" of Kashaf et al. (2020).
    Critical,
    /// Exactly one provider that could not be attributed.
    Unattributed,
}

/// Classifies a list of uses for one service.
pub fn dependence(uses: &[Use]) -> Dependence {
    let mut providers: Vec<&str> = uses.iter().map(|u| u.provider.as_str()).collect();
    providers.sort_unstable();
    providers.dedup();
    match providers.len() {
        0 => Dependence::None,
        1 => match uses[0].party {
            Party::Third => Dependence::Critical,
            Party::Private => Dependence::Private,
            Party::Unknown => Dependence::Unattributed,
        },
        _ => {
            if uses.iter().all(|u| u.party == Party::Private) {
                Dependence::Private
            } else {
                Dependence::Redundant
            }
        }
    }
}

/// Describes a snapshot: when, from where and with which inputs it was
/// measured. Written next to `observations.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema_version: u32,
    pub tool_version: String,
    pub started_at: String,
    pub finished_at: String,
    /// The input list, e.g. `tranco:GQ5JK` (a permanent Tranco list id).
    pub list: String,
    /// The last rank measured.
    pub top: u32,
    /// The first rank measured (1 unless the run was one part of a larger
    /// one; merged snapshots start at 1 again).
    #[serde(default = "first_rank", skip_serializing_if = "is_first_rank")]
    pub first_rank: u32,
    /// DNS resolver used, e.g. `doh:https://cloudflare-dns.com/dns-query`.
    pub resolver: String,
    /// The IP-to-AS table, e.g. `iptoasn:2026-11-01`.
    pub asn_table: String,
    /// Whether TLS certificates were collected.
    pub tls: bool,
    /// Fingerprint of the provider catalogue the attribution used,
    /// `fnv1a:<hex>`, so a snapshot names the catalogue it was read with.
    pub catalog: String,
    /// Where the measurement ran (free text: "GitHub Actions, ubuntu-24.04,
    /// Azure us-east"). Results differ by vantage point.
    pub vantage: String,
    pub sites: u32,
    pub provider_zones: u32,
    pub errors: u32,
}

fn first_rank() -> u32 {
    1
}

fn is_first_rank(r: &u32) -> bool {
    *r == 1
}

/// Combines snapshots measured in parts (rank ranges of one list, at the
/// same time, with the same catalogue) into one. Sites are kept as they are;
/// provider zones measured by several parts are kept once (the first part's).
pub fn merge(parts: Vec<(Manifest, Vec<Observation>)>) -> Result<(Manifest, Vec<Observation>), String> {
    let mut parts = parts;
    parts.sort_by_key(|(m, _)| m.first_rank);
    let Some((first, _)) = parts.first() else { return Err("nothing to merge".into()) };
    let mut m = first.clone();
    for (p, _) in &parts[1..] {
        if p.list != m.list || p.catalog != m.catalog || p.schema_version != m.schema_version {
            return Err(format!(
                "parts differ in list, catalogue or schema: {} / {} vs {} / {}",
                m.list, m.catalog, p.list, p.catalog
            ));
        }
    }
    let mut expected = 1;
    for (p, _) in &parts {
        if p.first_rank != expected {
            return Err(format!("parts do not cover consecutive ranks: expected {expected}, got {}", p.first_rank));
        }
        expected = p.top + 1;
    }
    m.first_rank = 1;
    m.top = parts.last().map(|(p, _)| p.top).unwrap_or(m.top);
    m.started_at = parts.iter().map(|(p, _)| p.started_at.clone()).min().unwrap_or_default();
    m.finished_at = parts.iter().map(|(p, _)| p.finished_at.clone()).max().unwrap_or_default();
    m.tls = parts.iter().all(|(p, _)| p.tls);
    let mut vantages: Vec<String> = parts.iter().map(|(p, _)| p.vantage.clone()).collect();
    vantages.dedup();
    m.vantage = vantages.join("; ");
    let mut sites = Vec::new();
    let mut zones: std::collections::BTreeMap<Subject, Observation> = std::collections::BTreeMap::new();
    for (_, obs) in parts {
        for o in obs {
            match o.subject {
                Subject::Site { .. } => sites.push(o),
                Subject::Provider { .. } => {
                    zones.entry(o.subject.clone()).or_insert(o);
                }
            }
        }
    }
    sites.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.subject.cmp(&b.subject)));
    m.sites = sites.len() as u32;
    m.provider_zones = zones.len() as u32;
    let mut all = sites;
    all.extend(zones.into_values());
    m.errors = all.iter().filter(|o| !o.errors.is_empty()).count() as u32;
    Ok((m, all))
}

/// FNV-1a 64-bit hash, used to fingerprint the catalogue in a manifest.
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(p: &str, party: Party) -> Use {
        Use { provider: p.into(), party, evidence: vec![] }
    }

    #[test]
    fn dependence_kinds() {
        assert_eq!(dependence(&[]), Dependence::None);
        assert_eq!(dependence(&[u("cloudflare", Party::Third)]), Dependence::Critical);
        // Several NS hosts of the same provider are still one provider.
        assert_eq!(dependence(&[u("cloudflare", Party::Third), u("cloudflare", Party::Third)]), Dependence::Critical);
        assert_eq!(dependence(&[u("ns1", Party::Third), u("amazon", Party::Third)]), Dependence::Redundant);
        assert_eq!(dependence(&[u("self:x.com", Party::Private), u("akamai", Party::Third)]), Dependence::Redundant);
        assert_eq!(dependence(&[u("google", Party::Private)]), Dependence::Private);
        assert_eq!(dependence(&[u("as:64500", Party::Unknown)]), Dependence::Unattributed);
    }

    #[test]
    fn observation_round_trips() {
        let mut uses = BTreeMap::new();
        uses.insert(Service::Dns, vec![u("cloudflare", Party::Third)]);
        let o = Observation {
            subject: Subject::Site { domain: "example.com".into() },
            rank: Some(7),
            raw: Raw { ns: vec!["kate.ns.cloudflare.com".into()], ..Raw::default() },
            uses,
            errors: vec![],
        };
        let line = serde_json::to_string(&o).unwrap();
        assert!(line.contains(r#""subject":{"kind":"site","domain":"example.com"}"#), "{line}");
        assert!(line.contains(r#""dns":[{"provider":"cloudflare","party":"third""#), "{line}");
        assert_eq!(serde_json::from_str::<Observation>(&line).unwrap(), o);
    }

    #[test]
    fn services_parse() {
        assert_eq!(Service::parse("DNS"), Some(Service::Dns));
        assert_eq!(Service::parse("cdn"), Some(Service::Cdn));
        assert_eq!(Service::parse("x"), None);
        assert!(!Service::Ca.is_availability());
    }

    #[test]
    fn soa_domains_split_mname_and_rname() {
        assert_eq!(
            soa_domains("edns101.ultradns.net. noc.twitter.com. 2024011601 3600 600 604800 3600"),
            (Some("ultradns.net".into()), Some("twitter.com".into()))
        );
        assert_eq!(
            soa_domains("ns1.x.org. first\\.last.example.co.uk. 1"),
            (Some("x.org".into()), Some("example.co.uk".into()))
        );
        assert_eq!(soa_domains(""), (None, None));
    }

    #[test]
    fn fnv_is_stable() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
