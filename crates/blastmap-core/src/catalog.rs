//! The provider catalogue: which host-name patterns, autonomous systems and
//! certificate issuers belong to which organisation.
//!
//! The catalogue is data (`catalog/providers.toml`), reviewed like code:
//! every entry says what it matches and where the fact can be checked. It is
//! compiled into the binary so a snapshot and the catalogue that attributed
//! it travel together; [`Catalog::fingerprint`] goes into the manifest.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::host::{glob_match, normalise, registrable};
use crate::model::{Service, fnv1a};

/// Zone → the provider services that depend on it. See [`Catalog::zone_roles`].
pub type ZoneRoles = BTreeMap<String, BTreeSet<Service>>;

/// The catalogue shipped with this version.
pub const BUILTIN: &str = include_str!("../../../catalog/providers.toml");

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    provider: Vec<Provider>,
}

/// One organisation.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provider {
    /// Stable id, lower-case `[a-z0-9-]`.
    pub id: String,
    pub name: String,
    /// Where the patterns below can be checked (documentation, PeeringDB,
    /// certificate policy).
    pub source: String,
    /// Registrable domains the organisation owns: sites under them use this
    /// provider privately.
    #[serde(default)]
    pub owns: Vec<String>,
    /// Zones the provider's own infrastructure lives in. Measured in every
    /// snapshot so dependencies between providers can be followed.
    #[serde(default)]
    pub zones: Vec<String>,
    /// NS host patterns of its authoritative DNS service.
    #[serde(default)]
    pub dns: Vec<String>,
    /// SOA mailboxes (RNAME, written as a domain name) that its DNS service
    /// puts into every zone it serves. They identify the service behind
    /// name servers named after the customer's own domain ("vanity" name
    /// servers).
    #[serde(default)]
    pub dns_soa: Vec<String>,
    /// CNAME target patterns of its CDN or edge service.
    #[serde(default)]
    pub cdn_cname: Vec<String>,
    /// Autonomous systems whose addresses mean "behind this CDN or proxy".
    #[serde(default)]
    pub cdn_asn: Vec<u32>,
    /// Autonomous systems whose addresses mean "hosted on this network".
    #[serde(default)]
    pub hosting_asn: Vec<u32>,
    /// Issuer organisation (O=) values of its certificate authority.
    #[serde(default)]
    pub ca_org: Vec<String>,
}

/// What an autonomous system tells us.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsnRole {
    Cdn,
    Hosting,
}

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("catalogue is not valid TOML: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("catalogue entry {id:?}: {problem}")]
    Entry { id: String, problem: String },
}

/// The parsed, validated catalogue.
#[derive(Debug, Clone)]
pub struct Catalog {
    providers: Vec<Provider>,
    by_id: BTreeMap<String, usize>,
    owner: BTreeMap<String, usize>,
    asn: BTreeMap<u32, (usize, AsnRole)>,
    ca: BTreeMap<String, usize>,
    soa: BTreeMap<String, usize>,
    fingerprint: String,
}

impl Catalog {
    /// The catalogue compiled into this build.
    pub fn builtin() -> Catalog {
        Catalog::parse(BUILTIN).expect("the built-in catalogue is validated by the test suite")
    }

    /// Parses and validates a catalogue.
    pub fn parse(text: &str) -> Result<Catalog, CatalogError> {
        let file: File = toml::from_str(text)?;
        let mut cat = Catalog {
            providers: Vec::new(),
            by_id: BTreeMap::new(),
            owner: BTreeMap::new(),
            asn: BTreeMap::new(),
            ca: BTreeMap::new(),
            soa: BTreeMap::new(),
            fingerprint: format!("fnv1a:{:016x}", fnv1a(text.as_bytes())),
        };
        let mut patterns: BTreeMap<String, String> = BTreeMap::new();
        for (i, p) in file.provider.into_iter().enumerate() {
            let bad = |problem: String| CatalogError::Entry { id: p.id.clone(), problem };
            if p.id.is_empty() || !p.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
                return Err(bad("id must be lower-case letters, digits and '-'".into()));
            }
            if p.name.trim().is_empty() || !p.source.starts_with("https://") {
                return Err(bad("needs a name and an https:// source".into()));
            }
            if cat.by_id.insert(p.id.clone(), i).is_some() {
                return Err(bad("duplicate id".into()));
            }
            for d in p.owns.iter().chain(&p.zones) {
                if registrable(d).as_deref() != Some(d.as_str()) {
                    return Err(bad(format!("{d:?} is not a lower-case registrable domain")));
                }
            }
            for d in &p.owns {
                if let Some(prev) = cat.owner.insert(d.clone(), i) {
                    return Err(bad(format!("{d:?} is already owned by entry #{prev}")));
                }
            }
            for pat in p.dns.iter().chain(&p.cdn_cname) {
                if pat != &normalise(pat) || pat.is_empty() || pat.contains(char::is_whitespace) {
                    return Err(bad(format!("pattern {pat:?} must be a lower-case host pattern")));
                }
                if let Some(other) = patterns.insert(pat.clone(), p.id.clone()) {
                    return Err(bad(format!("pattern {pat:?} is also listed by {other:?}")));
                }
            }
            for m in &p.dns_soa {
                if m != &normalise(m) || !m.contains('.') || m.contains(char::is_whitespace) {
                    return Err(bad(format!(
                        "SOA mailbox {m:?} must be a lower-case domain name without a trailing dot"
                    )));
                }
                if cat.soa.insert(m.clone(), i).is_some() {
                    return Err(bad(format!("SOA mailbox {m:?} is listed twice")));
                }
            }
            for (list, role) in [(&p.cdn_asn, AsnRole::Cdn), (&p.hosting_asn, AsnRole::Hosting)] {
                for asn in list {
                    if cat.asn.insert(*asn, (i, role)).is_some() {
                        return Err(bad(format!("AS{asn} is listed twice")));
                    }
                }
            }
            for org in &p.ca_org {
                if cat.ca.insert(org.to_lowercase(), i).is_some() {
                    return Err(bad(format!("issuer {org:?} is listed twice")));
                }
            }
            cat.providers.push(p);
        }
        Ok(cat)
    }

    pub fn providers(&self) -> &[Provider] {
        &self.providers
    }

    pub fn get(&self, id: &str) -> Option<&Provider> {
        self.by_id.get(id).map(|i| &self.providers[*i])
    }

    /// `fnv1a:<hex>` of the catalogue text.
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// The organisation that owns a registrable domain, if catalogued.
    pub fn owner_of(&self, domain: &str) -> Option<&Provider> {
        let reg = registrable(domain)?;
        self.owner.get(&reg).map(|i| &self.providers[*i])
    }

    /// The provider whose DNS service an NS host belongs to.
    pub fn dns_provider(&self, ns_host: &str) -> Option<&Provider> {
        let h = normalise(ns_host);
        self.providers.iter().find(|p| p.dns.iter().any(|pat| glob_match(pat, &h)))
    }

    /// The DNS service that writes this SOA mailbox (`dns.cloudflare.com`,
    /// with or without a trailing dot) into the zones it serves.
    pub fn dns_by_soa_mailbox(&self, rname: &str) -> Option<&Provider> {
        self.soa.get(&normalise(rname)).map(|i| &self.providers[*i])
    }

    /// The provider whose CDN a CNAME target belongs to.
    pub fn cdn_provider(&self, cname: &str) -> Option<&Provider> {
        let h = normalise(cname);
        self.providers.iter().find(|p| p.cdn_cname.iter().any(|pat| glob_match(pat, &h)))
    }

    /// The provider and role of an autonomous system.
    pub fn asn(&self, asn: u32) -> Option<(&Provider, AsnRole)> {
        self.asn.get(&asn).map(|(i, r)| (&self.providers[*i], *r))
    }

    /// The certificate authority with this issuer organisation.
    pub fn ca_provider(&self, issuer_org: &str) -> Option<&Provider> {
        self.ca.get(&issuer_org.trim().to_lowercase()).map(|i| &self.providers[*i])
    }

    /// What each provider zone carries: [`Service::Dns`] when NS hosts of the
    /// provider's DNS service live under it, [`Service::Cdn`] when CNAME
    /// targets of its CDN do. When the zone's own DNS fails, those services
    /// of the provider fail with it; a zone that carries neither (a
    /// corporate website) affects nothing.
    pub fn zone_roles(&self) -> ZoneRoles {
        let under = |pattern: &str, zone: &str| pattern == zone || pattern.ends_with(&format!(".{zone}"));
        let mut roles = ZoneRoles::new();
        for p in &self.providers {
            for z in &p.zones {
                let set = roles.entry(z.clone()).or_default();
                if p.dns.iter().any(|pat| under(pat, z)) {
                    set.insert(Service::Dns);
                }
                if p.cdn_cname.iter().any(|pat| under(pat, z)) {
                    set.insert(Service::Cdn);
                }
            }
        }
        roles
    }

    /// All provider infrastructure zones, `(provider id, zone)`, deduplicated.
    pub fn zones(&self) -> Vec<(String, String)> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for p in &self.providers {
            for z in &p.zones {
                if seen.insert(z.clone()) {
                    out.push((p.id.clone(), z.clone()));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_catalogue_is_valid() {
        let c = Catalog::builtin();
        assert!(c.providers().len() >= 20);
        assert!(c.fingerprint().starts_with("fnv1a:"));
        assert_eq!(c.dns_provider("kate.ns.cloudflare.com").unwrap().id, "cloudflare");
        assert_eq!(c.dns_provider("ns-1234.awsdns-15.co.uk.").unwrap().id, "amazon");
        assert_eq!(c.cdn_provider("d1.cloudfront.net").unwrap().id, "amazon");
        assert_eq!(c.cdn_provider("e1.a.akamaiedge.net").unwrap().id, "akamai");
        assert_eq!(c.asn(13335).map(|(p, r)| (p.id.as_str(), r)), Some(("cloudflare", AsnRole::Cdn)));
        assert_eq!(c.asn(16509).map(|(p, r)| (p.id.as_str(), r)), Some(("amazon", AsnRole::Hosting)));
        assert_eq!(c.ca_provider("Let's Encrypt").unwrap().id, "lets-encrypt");
        assert_eq!(c.dns_by_soa_mailbox("dns.cloudflare.com.").unwrap().id, "cloudflare");
        assert!(c.dns_by_soa_mailbox("hostmaster.example.com").is_none());
        assert_eq!(c.owner_of("www.youtube.com").unwrap().id, "google");
        assert!(c.zones().iter().any(|(id, z)| id == "amazon" && z == "cloudfront.net"));
        let roles = c.zone_roles();
        assert_eq!(roles["cloudfront.net"], [Service::Cdn].into());
        assert_eq!(roles["cloudflare.com"], [Service::Dns].into());
        assert_eq!(roles["vercel-dns.com"], [Service::Dns, Service::Cdn].into());
        assert!(roles["lencr.org"].is_empty());
    }

    #[test]
    fn rejects_bad_entries() {
        let base =
            |extra: &str| format!("[[provider]]\nid = \"a\"\nname = \"A\"\nsource = \"https://a.example\"\n{extra}\n");
        assert!(Catalog::parse(&base("")).is_ok());
        let dup = format!("{}{}", base(""), base(""));
        assert!(Catalog::parse(&dup).unwrap_err().to_string().contains("duplicate id"));
        assert!(Catalog::parse(&base("owns = [\"www.a.com\"]")).is_err());
        assert!(Catalog::parse(&base("dns_soa = [\"Dns.Example.com.\"]")).is_err());
        assert!(Catalog::parse(&base("dns = [\"NS.A.COM\"]")).is_err());
        assert!(Catalog::parse(&base("hosting_asn = [1]\ncdn_asn = [1]")).is_err());
        assert!(Catalog::parse(&base("colour = \"red\"")).is_err());
        assert!(Catalog::parse("[[provider]]\nid = \"B\"\nname = \"B\"\nsource = \"https://b\"").is_err());
    }
}
