//! Attribution: from raw records to "this subject uses that provider for
//! that service". Pure and deterministic, so any snapshot can be
//! re-attributed with a newer catalogue without measuring again.

use std::collections::BTreeMap;

use crate::catalog::{AsnRole, Catalog, Provider};
use crate::host::{normalise, registrable};
use crate::model::{Party, Raw, Service, Subject, Use, soa_domains};

/// Attributes the raw records of one subject.
///
/// Rules, in order (see `docs/METHODOLOGY.md`):
///
/// * **DNS** — each NS host is matched against catalogue patterns. An
///   unmatched NS host inside the subject's own registrable domain is
///   self-operated (`self:<domain>`). Any other unmatched host is attributed
///   to its zone (`zone:<registrable domain>`), which the zone's SOA can
///   refine: a zone whose SOA names the subject's own domain (or a domain in
///   its certificate) is the subject's own, private; a self-hosted zone whose
///   SOA mailbox belongs to a catalogued provider is that provider. Name
///   servers inside the site's own domain are self-operated unless the
///   domain's SOA carries a DNS service's mailbox (`dns_soa` in the
///   catalogue), as with "vanity" name servers.
/// * **CDN** — a CNAME target matching a catalogue pattern, or an address in
///   an autonomous system the catalogue marks as a CDN or proxy.
/// * **Hosting** — only when no CDN was found: the autonomous system of each
///   address; systems the catalogue does not know are `as:<number>`, party
///   unknown.
/// * **CA** — the issuer organisation of the leaf certificate.
///
/// A provider that owns the subject's domain (or is the subject) is
/// [`Party::Private`]; any other is [`Party::Third`].
pub fn classify(subject: &Subject, raw: &Raw, catalog: &Catalog) -> BTreeMap<Service, Vec<Use>> {
    let owner: Option<&Provider> = match subject {
        Subject::Site { domain } => catalog.owner_of(domain),
        Subject::Provider { id, .. } => catalog.get(id),
    };
    let own_zone = registrable(subject.domain());
    let party = |p: &Provider| {
        if owner.is_some_and(|o| o.id == p.id) { Party::Private } else { Party::Third }
    };
    // Domains that stand for the subject's own organisation.
    let mut own_domains: Vec<String> = own_zone.iter().cloned().collect();
    own_domains.extend(raw.san_domains.iter().cloned());
    if let Some(o) = owner {
        own_domains.extend(o.owns.iter().cloned());
    }
    let mut out: BTreeMap<Service, Vec<Use>> = BTreeMap::new();

    for host in &raw.ns {
        let host = normalise(host);
        let (provider, who) = if let Some(p) = catalog.dns_provider(&host) {
            (p.id.clone(), party(p))
        } else if let Some(p) = catalog.owner_of(&host) {
            (p.id.clone(), party(p))
        } else {
            match registrable(&host) {
                Some(z) if Some(&z) == own_zone.as_ref() => {
                    // Name servers named after the site may still be run by a
                    // DNS service, which then writes its own SOA mailbox.
                    let service = raw
                        .ns_soa
                        .get(&z)
                        .and_then(|s| s.split_whitespace().nth(1))
                        .and_then(|rname| catalog.dns_by_soa_mailbox(rname));
                    if let Some(p) = service {
                        add(&mut out, Service::Dns, p.id.clone(), party(p), host.clone());
                        add(&mut out, Service::Dns, p.id.clone(), party(p), format!("SOA {}", raw.ns_soa[&z]));
                        continue;
                    }
                    (format!("self:{z}"), Party::Private)
                }
                Some(z) => {
                    let (mname, rname) = raw.ns_soa.get(&z).map(|s| soa_domains(s)).unwrap_or((None, None));
                    let names_us = [&mname, &rname].into_iter().flatten().any(|d| own_domains.contains(d));
                    let operator = rname
                        .as_deref()
                        .filter(|_| mname.as_deref() == Some(z.as_str()))
                        .and_then(|r| catalog.owner_of(r));
                    if names_us {
                        add(&mut out, Service::Dns, format!("zone:{z}"), Party::Private, host.clone());
                        add(
                            &mut out,
                            Service::Dns,
                            format!("zone:{z}"),
                            Party::Private,
                            format!("SOA {}", raw.ns_soa[&z]),
                        );
                        continue;
                    } else if let Some(p) = operator {
                        add(&mut out, Service::Dns, p.id.clone(), party(p), host.clone());
                        add(&mut out, Service::Dns, p.id.clone(), party(p), format!("SOA {}", raw.ns_soa[&z]));
                        continue;
                    }
                    (format!("zone:{z}"), Party::Third)
                }
                None => continue,
            }
        };
        add(&mut out, Service::Dns, provider, who, host);
    }

    for target in &raw.cname {
        if let Some(p) = catalog.cdn_provider(target) {
            add(&mut out, Service::Cdn, p.id.clone(), party(p), normalise(target));
        }
    }
    for asn in raw.asns.iter().flatten() {
        if let Some((p, AsnRole::Cdn)) = catalog.asn(*asn) {
            add(&mut out, Service::Cdn, p.id.clone(), party(p), format!("AS{asn}"));
        }
    }
    if !out.contains_key(&Service::Cdn) {
        for asn in raw.asns.iter().flatten() {
            match catalog.asn(*asn) {
                Some((p, AsnRole::Hosting)) => {
                    add(&mut out, Service::Hosting, p.id.clone(), party(p), format!("AS{asn}"))
                }
                Some((_, AsnRole::Cdn)) => {}
                None => add(&mut out, Service::Hosting, format!("as:{asn}"), Party::Unknown, format!("AS{asn}")),
            }
        }
    }

    if let Some(org) = raw.issuer_org.as_deref().map(str::trim).filter(|o| !o.is_empty()) {
        match catalog.ca_provider(org) {
            Some(p) => add(&mut out, Service::Ca, p.id.clone(), party(p), org.to_owned()),
            None => add(&mut out, Service::Ca, format!("ca:{org}"), Party::Third, org.to_owned()),
        }
    }
    out
}

fn add(out: &mut BTreeMap<Service, Vec<Use>>, service: Service, provider: String, party: Party, evidence: String) {
    let uses = out.entry(service).or_default();
    match uses.iter_mut().find(|u| u.provider == provider) {
        Some(u) => {
            if !u.evidence.contains(&evidence) {
                u.evidence.push(evidence);
            }
        }
        None => uses.push(Use { provider, party, evidence: vec![evidence] }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Dependence, dependence};

    fn site(d: &str) -> Subject {
        Subject::Site { domain: d.into() }
    }

    fn ids(uses: &BTreeMap<Service, Vec<Use>>, s: Service) -> Vec<(String, Party)> {
        uses.get(&s).map(|v| v.iter().map(|u| (u.provider.clone(), u.party)).collect()).unwrap_or_default()
    }

    #[test]
    fn cloudflare_proxied_site() {
        let c = Catalog::builtin();
        let raw = Raw {
            ns: vec!["kate.ns.cloudflare.com.".into(), "bob.ns.cloudflare.com".into()],
            addrs: vec!["104.16.1.1".parse().unwrap()],
            asns: vec![Some(13335)],
            issuer_org: Some("Google Trust Services".into()),
            ..Raw::default()
        };
        let u = classify(&site("example.org"), &raw, &c);
        assert_eq!(ids(&u, Service::Dns), [("cloudflare".to_string(), Party::Third)]);
        assert_eq!(u[&Service::Dns][0].evidence.len(), 2);
        assert_eq!(ids(&u, Service::Cdn), [("cloudflare".to_string(), Party::Third)]);
        assert!(!u.contains_key(&Service::Hosting), "a CDN hides the origin's network");
        assert_eq!(ids(&u, Service::Ca), [("google".to_string(), Party::Third)]);
        assert_eq!(dependence(&u[&Service::Dns]), Dependence::Critical);
    }

    #[test]
    fn redundant_dns_and_cloudfront() {
        let c = Catalog::builtin();
        let raw = Raw {
            ns: vec!["ns-1.awsdns-01.org".into(), "dns1.p01.nsone.net".into()],
            web_name: Some("www.shop.example".into()),
            cname: vec!["d111.cloudfront.net".into()],
            addrs: vec!["18.0.0.1".parse().unwrap()],
            asns: vec![Some(16509)],
            ..Raw::default()
        };
        let u = classify(&site("shop.example"), &raw, &c);
        assert_eq!(ids(&u, Service::Dns).len(), 2);
        assert_eq!(dependence(&u[&Service::Dns]), Dependence::Redundant);
        assert_eq!(ids(&u, Service::Cdn), [("amazon".to_string(), Party::Third)]);
        assert!(!u.contains_key(&Service::Hosting));
    }

    #[test]
    fn self_operated_and_owned() {
        let c = Catalog::builtin();
        // Wikipedia-style: its own name servers and its own network.
        let raw = Raw { ns: vec!["ns0.wikimedia.org".into()], asns: vec![Some(14907)], ..Raw::default() };
        let u = classify(&site("wikimedia.org"), &raw, &c);
        assert_eq!(ids(&u, Service::Dns), [("self:wikimedia.org".to_string(), Party::Private)]);
        assert_eq!(ids(&u, Service::Hosting), [("as:14907".to_string(), Party::Unknown)]);
        // YouTube on Google's DNS is Google's own infrastructure.
        let raw = Raw { ns: vec!["ns1.google.com".into()], asns: vec![Some(15169)], ..Raw::default() };
        let u = classify(&site("youtube.com"), &raw, &c);
        assert_eq!(ids(&u, Service::Dns), [("google".to_string(), Party::Private)]);
        assert_eq!(ids(&u, Service::Hosting), [("google".to_string(), Party::Private)]);
        assert_eq!(dependence(&u[&Service::Dns]), Dependence::Private);
    }

    #[test]
    fn unlisted_third_parties_keep_their_zone() {
        let c = Catalog::builtin();
        let raw = Raw {
            ns: vec!["ns1.example-dns.net".into(), "ns2.example-dns.net".into()],
            issuer_org: Some("Example Trust Ltd".into()),
            ..Raw::default()
        };
        let u = classify(&site("customer.com"), &raw, &c);
        assert_eq!(ids(&u, Service::Dns), [("zone:example-dns.net".to_string(), Party::Third)]);
        assert_eq!(dependence(&u[&Service::Dns]), Dependence::Critical);
        assert_eq!(ids(&u, Service::Ca), [("ca:Example Trust Ltd".to_string(), Party::Third)]);
    }

    #[test]
    fn soa_refines_unlisted_name_server_zones() {
        let c = Catalog::builtin();
        // A site on socialdns.net, whose SOA mailbox is at socialsite.com (the
        // pattern of twitter.com on twtrdns.net).
        let mut raw = Raw { ns: vec!["a.u06.socialdns.net".into()], ..Raw::default() };
        raw.ns_soa.insert("socialdns.net".into(), "edns101.ultradns.net. noc.socialsite.com. 1 2 3 4 5".into());
        let u = classify(&site("unrelated.com"), &raw, &c);
        assert_eq!(ids(&u, Service::Dns), [("zone:socialdns.net".to_string(), Party::Third)], "SOA names another org");
        let u = classify(&site("socialsite.com"), &raw, &c);
        assert_eq!(ids(&u, Service::Dns), [("zone:socialdns.net".to_string(), Party::Private)], "SOA names the site");
        let u =
            classify(&site("social.example"), &Raw { san_domains: vec!["socialsite.com".into()], ..raw.clone() }, &c);
        assert_eq!(ids(&u, Service::Dns), [("zone:socialdns.net".to_string(), Party::Private)], "certificate names it");
        // A self-hosted zone whose SOA mailbox is at a catalogued provider: that provider.
        let mut raw = Raw { ns: vec!["ns3.qcloud-dns.com".into()], ..Raw::default() };
        raw.ns_soa.insert("qcloud-dns.com".into(), "ns3.qcloud-dns.com. enterprise3dnsadmin.dnspod.com. 1".into());
        let u = classify(&site("shop.cn"), &raw, &c);
        assert_eq!(ids(&u, Service::Dns), [("tencent".to_string(), Party::Third)]);
        assert!(u[&Service::Dns][0].evidence.iter().any(|e| e.starts_with("SOA ")));
        // Name servers named after the site, run by a DNS service that writes
        // its own SOA mailbox: that service, as a third party.
        let mut raw = Raw { ns: vec!["ns10.bigsite.com".into(), "ns11.bigsite.com".into()], ..Raw::default() };
        raw.ns_soa.insert("bigsite.com".into(), "ns10.bigsite.com. dns.cloudflare.com. 1".into());
        let u = classify(&site("bigsite.com"), &raw, &c);
        assert_eq!(ids(&u, Service::Dns), [("cloudflare".to_string(), Party::Third)]);
        assert_eq!(dependence(&u[&Service::Dns]), Dependence::Critical);
        // The same names with a mailbox of the site's own: self-operated.
        raw.ns_soa.insert("bigsite.com".into(), "ns10.bigsite.com. hostmaster.bigsite.com. 1".into());
        let u = classify(&site("bigsite.com"), &raw, &c);
        assert_eq!(ids(&u, Service::Dns), [("self:bigsite.com".to_string(), Party::Private)]);
        // A zone merely *hosted* on a provider is not that provider.
        let mut raw = Raw { ns: vec!["ns1.smallhost.net".into()], ..Raw::default() };
        raw.ns_soa.insert("smallhost.net".into(), "kate.ns.cloudflare.com. dns.cloudflare.com. 1".into());
        let u = classify(&site("customer.com"), &raw, &c);
        assert_eq!(ids(&u, Service::Dns), [("zone:smallhost.net".to_string(), Party::Third)]);
    }

    #[test]
    fn provider_zone_uses_its_own_dns_privately() {
        let c = Catalog::builtin();
        let raw = Raw { ns: vec!["ns-5.awsdns-05.com".into()], ..Raw::default() };
        let subject = Subject::Provider { id: "amazon".into(), zone: "cloudfront.net".into() };
        let u = classify(&subject, &raw, &c);
        assert_eq!(ids(&u, Service::Dns), [("amazon".to_string(), Party::Private)]);
    }
}
