//! The dependency graph of one snapshot, and what fails when a provider does.
//!
//! A subject fails when, for some availability service it uses, *every*
//! provider it uses for that service has failed. Redundancy (two DNS
//! providers, or a private one beside a third party) therefore protects it.
//! A provider zone fails when its own DNS fails, and takes down the provider
//! services that live in it ([`Catalog::zone_roles`](crate::Catalog::zone_roles)):
//! if the DNS behind `cloudfront.net` were down, CloudFront would be
//! unreachable whatever else works, while a provider's corporate website
//! going down changes nothing. Failures propagate until nothing changes.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::catalog::ZoneRoles;
use crate::model::{Observation, Party, Service, Subject, Use, dependence};

#[derive(Debug, Clone)]
struct Node {
    name: String,
    rank: Option<u32>,
    uses: BTreeMap<Service, Vec<Use>>,
}

/// The sites and provider zones of one snapshot.
#[derive(Debug, Clone, Default)]
pub struct Graph {
    sites: Vec<Node>,
    providers: BTreeMap<String, Vec<Node>>,
    roles: ZoneRoles,
}

/// A hypothetical outage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outage {
    pub provider: String,
    /// The services that fail; empty means all availability services.
    pub services: Vec<Service>,
}

/// A provider that fails because of the outage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Cascade {
    pub provider: String,
    pub zone: String,
    /// The zone's service that failed (its DNS).
    pub service: Service,
    /// The provider's services that fail with the zone.
    pub services: Vec<Service>,
    /// Providers whose failure took the zone's `service` down.
    pub through: Vec<String>,
}

/// A site that fails.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Affected {
    pub site: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rank: Option<u32>,
    pub service: Service,
    pub through: Vec<String>,
    /// `true` when the outage's own provider is among `through`; `false`
    /// when the site only fails through a cascade.
    pub direct: bool,
    /// `true` when the failing service is the site's own infrastructure
    /// (cloudflare.com when Cloudflare is down).
    pub own: bool,
}

/// The result of [`Graph::blast_radius`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Radius {
    pub outage: Outage,
    pub sites: usize,
    pub cascade: Vec<Cascade>,
    pub affected: Vec<Affected>,
}

impl Radius {
    pub fn indirect(&self) -> usize {
        self.affected.iter().filter(|a| !a.direct).count()
    }

    /// Sites that fail on their own infrastructure.
    pub fn own(&self) -> usize {
        self.affected.iter().filter(|a| a.own).count()
    }
}

type Failed = BTreeMap<String, BTreeSet<Service>>;

fn availability() -> BTreeSet<Service> {
    Service::ALL.into_iter().filter(|s| s.is_availability()).collect()
}

/// The first availability service of `uses` whose providers have all failed.
fn failing(uses: &BTreeMap<Service, Vec<Use>>, failed: &Failed) -> Option<(Service, Vec<String>)> {
    uses.iter().filter(|(s, u)| s.is_availability() && !u.is_empty()).find_map(|(s, u)| {
        let all_down = u.iter().all(|u| failed.get(&u.provider).is_some_and(|set| set.contains(s)));
        all_down.then(|| {
            let mut through: Vec<String> = u.iter().map(|u| u.provider.clone()).collect();
            through.dedup();
            (*s, through)
        })
    })
}

impl Graph {
    /// Builds the graph; `roles` says which provider services each measured
    /// zone carries (normally [`Catalog::zone_roles`](crate::Catalog::zone_roles)).
    pub fn new<'a>(observations: impl IntoIterator<Item = &'a Observation>, roles: ZoneRoles) -> Graph {
        let mut g = Graph { roles, ..Graph::default() };
        for o in observations {
            let node = Node { name: o.subject.domain().to_owned(), rank: o.rank, uses: o.uses.clone() };
            match &o.subject {
                Subject::Site { .. } => g.sites.push(node),
                Subject::Provider { id, zone } => {
                    // An unlisted name-server zone (`zone:<domain>`) carries DNS.
                    if id.starts_with("zone:") {
                        g.roles.entry(zone.clone()).or_default().insert(Service::Dns);
                    }
                    g.providers.entry(id.clone()).or_default().push(node)
                }
            }
        }
        g.sites.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.name.cmp(&b.name)));
        g
    }

    pub fn site_count(&self) -> usize {
        self.sites.len()
    }

    /// Runs failure propagation for `outage`, returning the failed set and
    /// the cascade that led to it.
    fn propagate(&self, outage: &Outage) -> (Failed, Vec<Cascade>) {
        let mut failed: Failed = BTreeMap::new();
        let first: BTreeSet<Service> =
            if outage.services.is_empty() { availability() } else { outage.services.iter().copied().collect() };
        failed.insert(outage.provider.clone(), first);
        let mut cascade = Vec::new();
        loop {
            let mut changed = false;
            for (id, zones) in &self.providers {
                for zone in zones {
                    let carries = self.roles.get(&zone.name).cloned().unwrap_or_default();
                    let already = failed.get(id).cloned().unwrap_or_default();
                    if carries.is_empty() || carries.is_subset(&already) {
                        continue;
                    }
                    // Only the zone's own DNS matters for what it carries.
                    let dns: BTreeMap<Service, Vec<Use>> =
                        zone.uses.iter().filter(|(s, _)| **s == Service::Dns).map(|(s, u)| (*s, u.clone())).collect();
                    if let Some((service, through)) = failing(&dns, &failed) {
                        failed.entry(id.clone()).or_default().extend(carries.iter().copied());
                        cascade.push(Cascade {
                            provider: id.clone(),
                            zone: zone.name.clone(),
                            service,
                            services: carries.into_iter().collect(),
                            through,
                        });
                        changed = true;
                    }
                }
            }
            if !changed {
                return (failed, cascade);
            }
        }
    }

    /// Which sites become unreachable if `outage` happens.
    pub fn blast_radius(&self, outage: &Outage) -> Radius {
        let (failed, cascade) = self.propagate(outage);
        let affected = self
            .sites
            .iter()
            .filter_map(|n| {
                failing(&n.uses, &failed).map(|(service, through)| Affected {
                    site: n.name.clone(),
                    rank: n.rank,
                    service,
                    direct: through.contains(&outage.provider),
                    own: n.uses[&service].iter().all(|u| u.party == Party::Private),
                    through,
                })
            })
            .collect();
        Radius { outage: outage.clone(), sites: self.sites.len(), cascade, affected }
    }

    /// Every provider whose complete outage would take `site` down, with
    /// the path that does it: the site's single points of failure,
    /// including the ones it only reaches through another provider.
    pub fn single_points_of_failure(&self, site: &str) -> Option<Vec<Spof>> {
        let node = self.sites.iter().find(|n| n.name == site)?;
        // Candidates: every provider reachable from the site's uses.
        let mut candidates: BTreeSet<String> = BTreeSet::new();
        let mut queue: Vec<String> = node.uses.values().flatten().map(|u| u.provider.clone()).collect();
        while let Some(p) = queue.pop() {
            if candidates.insert(p.clone()) {
                for z in self.providers.get(&p).into_iter().flatten() {
                    queue.extend(z.uses.values().flatten().map(|u| u.provider.clone()));
                }
            }
        }
        let mut out = Vec::new();
        let own: BTreeSet<&str> =
            node.uses.values().flatten().filter(|u| u.party == Party::Private).map(|u| u.provider.as_str()).collect();
        for p in candidates {
            // The site's own infrastructure is not a third party it depends on.
            if p.starts_with("self:") || own.contains(p.as_str()) {
                continue;
            }
            let outage = Outage { provider: p.clone(), services: vec![] };
            let (failed, cascade) = self.propagate(&outage);
            if let Some((service, through)) = failing(&node.uses, &failed) {
                // Only the cascade steps that lead to this site.
                let mut wanted: Vec<String> = through.clone();
                let mut steps: Vec<Cascade> = Vec::new();
                while let Some(id) = wanted.pop() {
                    if let Some(c) = cascade.iter().find(|c| c.provider == id && !steps.contains(c)) {
                        steps.push(c.clone());
                        wanted.extend(c.through.iter().cloned());
                    }
                }
                out.push(Spof { provider: p, service, through, cascade: steps });
            }
        }
        Some(out)
    }

    /// The uses of a site, for display.
    pub fn site_uses(&self, site: &str) -> Option<&BTreeMap<Service, Vec<Use>>> {
        self.sites.iter().find(|n| n.name == site).map(|n| &n.uses)
    }

    /// Per-service provider shares across sites.
    pub fn concentration(&self, service: Service) -> Concentration {
        let mut share: BTreeMap<String, f64> = BTreeMap::new();
        let mut users: BTreeMap<String, usize> = BTreeMap::new();
        let mut critical: BTreeMap<String, usize> = BTreeMap::new();
        let mut with_service = 0usize;
        let mut critical_sites = 0usize;
        for n in &self.sites {
            let Some(uses) = n.uses.get(&service).filter(|u| !u.is_empty()) else { continue };
            with_service += 1;
            let mut ids: Vec<&str> = uses.iter().map(|u| u.provider.as_str()).collect();
            ids.sort_unstable();
            ids.dedup();
            for id in &ids {
                *share.entry((*id).to_owned()).or_default() += 1.0 / ids.len() as f64;
                *users.entry((*id).to_owned()).or_default() += 1;
            }
            if dependence(uses) == crate::model::Dependence::Critical {
                critical_sites += 1;
                *critical.entry(ids[0].to_owned()).or_default() += 1;
            }
        }
        let total = with_service.max(1) as f64;
        let mut providers: Vec<ProviderShare> = share
            .into_iter()
            .map(|(id, s)| ProviderShare {
                sites: users[&id],
                critical: critical.get(&id).copied().unwrap_or(0),
                share: s / total,
                provider: id,
            })
            .collect();
        providers.sort_by(|a, b| b.share.total_cmp(&a.share).then_with(|| a.provider.cmp(&b.provider)));
        // `+ 0.0` turns the empty sum (-0.0 for f64) into 0.
        let hhi = providers.iter().map(|p| (p.share * 100.0).powi(2)).sum::<f64>() + 0.0;
        Concentration { service, sites: self.sites.len(), with_service, critical_sites, hhi, providers }
    }
}

/// A single point of failure of a site: `provider`'s outage takes the
/// site's `service` down through `through`, after `cascade`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Spof {
    pub provider: String,
    pub service: Service,
    pub through: Vec<String>,
    pub cascade: Vec<Cascade>,
}

impl Spof {
    /// One line: `dns via smallcdn; smallcdn cdn fails: dns of smallcdn.net via cloudflare`.
    pub fn describe(&self) -> String {
        let mut parts = vec![format!("{} via {}", self.service.as_str(), self.through.join("+"))];
        parts.extend(self.cascade.iter().map(|c| {
            let what: Vec<&str> = c.services.iter().map(|s| s.as_str()).collect();
            format!(
                "{} {} fails: {} of {} via {}",
                c.provider,
                what.join("+"),
                c.service.as_str(),
                c.zone,
                c.through.join("+")
            )
        }));
        parts.join("; ")
    }
}

/// Market concentration of one service.
#[derive(Debug, Clone, Serialize)]
pub struct Concentration {
    pub service: Service,
    pub sites: usize,
    /// Sites with at least one attributed provider for the service.
    pub with_service: usize,
    /// Sites with a critical (single third-party) dependency.
    pub critical_sites: usize,
    /// Herfindahl–Hirschman index, 0–10 000, over fractional shares: a site
    /// using two providers counts half for each.
    pub hhi: f64,
    pub providers: Vec<ProviderShare>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProviderShare {
    pub provider: String,
    /// Sites using the provider at all.
    pub sites: usize,
    /// Sites that depend on it critically.
    pub critical: usize,
    /// Fractional share of `with_service`.
    pub share: f64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Raw;

    fn roles(list: &[(&str, &[Service])]) -> ZoneRoles {
        list.iter().map(|(z, s)| ((*z).to_owned(), s.iter().copied().collect())).collect()
    }
    fn test_roles() -> ZoneRoles {
        roles(&[("smallcdn.net", &[Cdn]), ("cloudflare.com", &[Dns]), ("p.net", &[Cdn]), ("q.net", &[Dns])])
    }

    fn obs(subject: Subject, rank: Option<u32>, uses: &[(Service, &str, Party)]) -> Observation {
        let mut map: BTreeMap<Service, Vec<Use>> = BTreeMap::new();
        for (s, p, party) in uses {
            map.entry(*s).or_default().push(Use { provider: (*p).into(), party: *party, evidence: vec![] });
        }
        Observation { subject, rank, raw: Raw::default(), uses: map, errors: vec![] }
    }
    fn site(d: &str, r: u32, uses: &[(Service, &str, Party)]) -> Observation {
        obs(Subject::Site { domain: d.into() }, Some(r), uses)
    }
    fn zone(id: &str, z: &str, uses: &[(Service, &str, Party)]) -> Observation {
        obs(Subject::Provider { id: id.into(), zone: z.into() }, None, uses)
    }
    use Party::*;
    use Service::*;

    fn snapshot() -> Vec<Observation> {
        vec![
            // a: Cloudflare DNS only → fails with Cloudflare.
            site("a.com", 1, &[(Dns, "cloudflare", Third), (Cdn, "cloudflare", Third)]),
            // b: DNS on two providers → survives either.
            site("b.com", 2, &[(Dns, "cloudflare", Third), (Dns, "ns1", Third)]),
            // c: own DNS, but behind a CDN whose zone is on Cloudflare DNS → cascade.
            site("c.com", 3, &[(Dns, "self:c.com", Private), (Cdn, "smallcdn", Third)]),
            // d: unaffected.
            site("d.com", 4, &[(Dns, "amazon", Third), (Ca, "cloudflare", Third)]),
            zone("smallcdn", "smallcdn.net", &[(Dns, "cloudflare", Third)]),
            zone("cloudflare", "cloudflare.com", &[(Dns, "cloudflare", Private)]),
        ]
    }

    #[test]
    fn direct_redundant_and_transitive() {
        let obs = snapshot();
        let g = Graph::new(&obs, test_roles());
        let r = g.blast_radius(&Outage { provider: "cloudflare".into(), services: vec![] });
        let names: Vec<(&str, bool)> = r.affected.iter().map(|a| (a.site.as_str(), a.direct)).collect();
        assert_eq!(names, [("a.com", true), ("c.com", false)]);
        assert_eq!(r.indirect(), 1);
        assert_eq!(r.own(), 0);
        assert_eq!(r.cascade.len(), 1);
        assert_eq!(r.cascade[0].provider, "smallcdn");
        assert_eq!(r.cascade[0].services, [Cdn]);
        // A CA outage does not take sites down.
        assert!(!r.affected.iter().any(|a| a.site == "d.com"));
    }

    #[test]
    fn service_scoped_outage() {
        let obs = snapshot();
        let g = Graph::new(&obs, test_roles());
        // Only Cloudflare's CDN fails: a.com goes down through its CDN, c.com's
        // CDN is not Cloudflare's and its zone's DNS still works.
        let r = g.blast_radius(&Outage { provider: "cloudflare".into(), services: vec![Cdn] });
        let names: Vec<&str> = r.affected.iter().map(|a| a.site.as_str()).collect();
        assert_eq!(names, ["a.com"]);
        assert_eq!(r.affected[0].service, Cdn);
        assert!(r.cascade.is_empty());
    }

    #[test]
    fn single_points_of_failure_include_transitive_ones() {
        let obs = snapshot();
        let g = Graph::new(&obs, test_roles());
        let spof = g.single_points_of_failure("c.com").unwrap();
        let ids: Vec<&str> = spof.iter().map(|s| s.provider.as_str()).collect();
        assert_eq!(ids, ["cloudflare", "smallcdn"]);
        assert!(g.single_points_of_failure("b.com").unwrap().is_empty());
        assert!(g.single_points_of_failure("nope.com").is_none());
    }

    #[test]
    fn concentration_uses_fractional_shares() {
        let obs = snapshot();
        let g = Graph::new(&obs, test_roles());
        let c = g.concentration(Dns);
        assert_eq!(c.with_service, 4);
        assert_eq!(c.critical_sites, 2); // a.com (cloudflare), d.com (amazon)
        let cf = c.providers.iter().find(|p| p.provider == "cloudflare").unwrap();
        assert_eq!(cf.sites, 2);
        assert!((cf.share - 1.5 / 4.0).abs() < 1e-9);
        let sum: f64 = c.providers.iter().map(|p| p.share).sum();
        assert!((sum - 1.0).abs() < 1e-9);
        assert!(c.hhi > 0.0 && c.hhi <= 10_000.0);
    }

    #[test]
    fn a_zone_without_infrastructure_does_not_cascade() {
        // The provider's corporate site is behind Cloudflare; its DNS service
        // lives in another zone and keeps working.
        let obs = vec![
            site("x.com", 1, &[(Dns, "dnsco", Third)]),
            zone("dnsco", "dnsco.com", &[(Dns, "self:dnsco.com", Private), (Cdn, "cloudflare", Third)]),
            zone("dnsco", "dnsco-ns.net", &[(Dns, "dnsco", Private)]),
        ];
        let g = Graph::new(&obs, roles(&[("dnsco.com", &[]), ("dnsco-ns.net", &[Dns])]));
        let r = g.blast_radius(&Outage { provider: "cloudflare".into(), services: vec![] });
        assert!(r.affected.is_empty() && r.cascade.is_empty());
        // Hosting on a provider whose DNS zone fails is unaffected; its DNS users are not.
        let obs = vec![
            site("dns-user.com", 1, &[(Dns, "dnsco", Third)]),
            site("hosted.com", 2, &[(Dns, "self:hosted.com", Private), (Hosting, "dnsco", Third)]),
            zone("dnsco", "dnsco-ns.net", &[(Dns, "cloudflare", Third)]),
        ];
        let g = Graph::new(&obs, roles(&[("dnsco-ns.net", &[Dns])]));
        let r = g.blast_radius(&Outage { provider: "cloudflare".into(), services: vec![] });
        let names: Vec<&str> = r.affected.iter().map(|a| a.site.as_str()).collect();
        assert_eq!(names, ["dns-user.com"]);
    }

    #[test]
    fn unlisted_name_server_zones_cascade() {
        // A site on its own name servers in socialdns.net, whose zone is served by UltraDNS.
        let obs = vec![
            site("social.com", 1, &[(Dns, "zone:socialdns.net", Private)]),
            zone("zone:socialdns.net", "socialdns.net", &[(Dns, "ultradns", Third)]),
        ];
        let g = Graph::new(&obs, ZoneRoles::new());
        let r = g.blast_radius(&Outage { provider: "ultradns".into(), services: vec![] });
        assert_eq!(r.affected.len(), 1);
        assert!(!r.affected[0].direct);
        assert_eq!(r.cascade[0].provider, "zone:socialdns.net");
    }

    #[test]
    fn cascades_terminate_on_cycles() {
        let obs = vec![
            site("x.com", 1, &[(Cdn, "p", Third)]),
            zone("p", "p.net", &[(Dns, "q", Third)]),
            zone("q", "q.net", &[(Dns, "p", Third)]),
        ];
        let g = Graph::new(&obs, test_roles());
        let r = g.blast_radius(&Outage { provider: "q".into(), services: vec![Dns] });
        assert_eq!(r.affected.len(), 1);
        assert!(r.cascade.iter().any(|c| c.provider == "p"));
        // p's zone carries its CDN; q's carries q's DNS. Failing p's CDN
        // takes x.com down but not q.
        let r = g.blast_radius(&Outage { provider: "p".into(), services: vec![Cdn] });
        assert_eq!(r.affected.len(), 1);
    }
}
