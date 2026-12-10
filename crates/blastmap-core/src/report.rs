//! The standard summary of a snapshot, as Markdown: the table each weekly
//! release carries and the figures a paper would cite.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;

use crate::catalog::ZoneRoles;
use crate::graph::{Graph, Outage};
use crate::model::{Dependence, Manifest, Observation, Party, Service, Subject, dependence};

/// Per-service dependence counts over the sites of a snapshot.
#[derive(Debug, Clone, Serialize)]
pub struct ServiceRow {
    pub service: Service,
    /// Sites with at least one provider attributed for the service.
    pub attributed: usize,
    /// Sites using at least one third-party provider.
    pub third_party: usize,
    pub critical: usize,
    pub redundant: usize,
    pub private_only: usize,
    /// Sites critically dependent on one of the three largest providers.
    pub top3_critical: usize,
    pub top3: Vec<String>,
    pub hhi: f64,
}

/// One provider's outage.
#[derive(Debug, Clone, Serialize)]
pub struct RadiusRow {
    pub provider: String,
    pub affected: usize,
    pub indirect: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub sites: usize,
    /// Sites with a critical third-party dependency for DNS, CDN or hosting.
    pub critical_any: usize,
    pub services: Vec<ServiceRow>,
    pub radius: Vec<RadiusRow>,
}

/// Summarises a snapshot. `top` limits the blast-radius table.
pub fn report(obs: &[Observation], roles: &ZoneRoles, top: usize) -> Report {
    let sites: Vec<&Observation> = obs.iter().filter(|o| matches!(o.subject, Subject::Site { .. })).collect();
    let graph = Graph::new(obs, roles.clone());
    let dep = |o: &Observation, s: Service| o.uses.get(&s).map(|u| dependence(u)).unwrap_or(Dependence::None);

    let critical_any = sites
        .iter()
        .filter(|o| Service::ALL.into_iter().filter(|s| s.is_availability()).any(|s| dep(o, s) == Dependence::Critical))
        .count();

    let mut services = Vec::new();
    for s in Service::ALL {
        let c = graph.concentration(s);
        let mut by_critical: Vec<(&str, usize)> =
            c.providers.iter().map(|p| (p.provider.as_str(), p.critical)).collect();
        by_critical.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        let top3: Vec<String> = by_critical.iter().take(3).map(|(p, _)| (*p).to_owned()).collect();
        let mut row = ServiceRow {
            service: s,
            attributed: 0,
            third_party: 0,
            critical: 0,
            redundant: 0,
            private_only: 0,
            top3_critical: 0,
            top3: top3.clone(),
            hhi: c.hhi,
        };
        for o in &sites {
            let Some(uses) = o.uses.get(&s).filter(|u| !u.is_empty()) else { continue };
            row.attributed += 1;
            if uses.iter().any(|u| u.party == Party::Third) {
                row.third_party += 1;
            }
            match dependence(uses) {
                Dependence::Critical => {
                    row.critical += 1;
                    if top3.contains(&uses[0].provider) {
                        row.top3_critical += 1;
                    }
                }
                Dependence::Redundant => row.redundant += 1,
                Dependence::Private => row.private_only += 1,
                _ => {}
            }
        }
        services.push(row);
    }

    // Blast radius of every provider any site depends on, largest first.
    let mut ids: BTreeMap<String, usize> = BTreeMap::new();
    for o in &sites {
        for (s, uses) in &o.uses {
            if s.is_availability() {
                for u in uses.iter().filter(|u| !u.provider.starts_with("self:")) {
                    *ids.entry(u.provider.clone()).or_default() += 1;
                }
            }
        }
    }
    let mut candidates: Vec<(String, usize)> = ids.into_iter().collect();
    candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut radius: Vec<RadiusRow> = candidates
        .into_iter()
        .take(top.max(1) * 4)
        .map(|(p, _)| {
            let r = graph.blast_radius(&Outage { provider: p.clone(), services: vec![] });
            RadiusRow { provider: p, affected: r.affected.len(), indirect: r.indirect() }
        })
        .collect();
    radius.sort_by(|a, b| b.affected.cmp(&a.affected).then_with(|| a.provider.cmp(&b.provider)));
    radius.truncate(top);

    Report { sites: sites.len(), critical_any, services, radius }
}

fn pct(n: usize, d: usize) -> String {
    format!("{:.1}%", 100.0 * n as f64 / d.max(1) as f64)
}

impl Report {
    /// The report as Markdown, headed by the snapshot's manifest.
    pub fn to_markdown(&self, m: &Manifest) -> String {
        let mut s = String::new();
        let n = self.sites;
        let _ = writeln!(
            s,
            "**{n} sites** of `{}` (top {}), measured {} → {}.",
            m.list, m.top, m.started_at, m.finished_at
        );
        let _ = writeln!(
            s,
            "Vantage: {}. Resolvers: {}. AS table: `{}`. Catalogue: `{}`. TLS: {}.\n",
            m.vantage,
            m.resolver,
            m.asn_table,
            m.catalog,
            if m.tls { "yes" } else { "no" }
        );
        let _ = writeln!(
            s,
            "**{} ({})** depend critically on a single third party for DNS, CDN or hosting.\n",
            self.critical_any,
            pct(self.critical_any, n)
        );
        let _ = writeln!(
            s,
            "| Service | Attributed | Any third party | Critical | Redundant | Own only | Critical on top 3 | Top 3 by critical | HHI |"
        );
        let _ = writeln!(s, "|---|---:|---:|---:|---:|---:|---:|---|---:|");
        for r in &self.services {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {:.0} |",
                r.service.as_str(),
                r.attributed,
                pct(r.third_party, n),
                pct(r.critical, n),
                pct(r.redundant, n),
                pct(r.private_only, n),
                pct(r.top3_critical, n),
                r.top3.join(", "),
                r.hhi
            );
        }
        let _ = writeln!(
            s,
            "\nPercentages are of all {n} sites. A CA outage is not counted as taking a site down (see METHODOLOGY §4).\n"
        );
        let _ = writeln!(s, "| Outage of | Sites down | Share | Only through another provider |");
        let _ = writeln!(s, "|---|---:|---:|---:|");
        for r in &self.radius {
            let _ = writeln!(s, "| {} | {} | {} | {} |", r.provider, r.affected, pct(r.affected, n), r.indirect);
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Raw, Use};

    fn site(d: &str, uses: &[(Service, &str, Party)]) -> Observation {
        let mut map: BTreeMap<Service, Vec<Use>> = BTreeMap::new();
        for (s, p, party) in uses {
            map.entry(*s).or_default().push(Use { provider: (*p).into(), party: *party, evidence: vec![] });
        }
        Observation {
            subject: Subject::Site { domain: d.into() },
            rank: None,
            raw: Raw::default(),
            uses: map,
            errors: vec![],
        }
    }

    #[test]
    fn counts_and_renders() {
        use Party::*;
        use Service::*;
        let obs = vec![
            site("a.com", &[(Dns, "cloudflare", Third), (Ca, "lets-encrypt", Third)]),
            site("b.com", &[(Dns, "cloudflare", Third), (Dns, "ns1", Third)]),
            site("c.com", &[(Dns, "self:c.com", Private)]),
            site("d.com", &[(Dns, "amazon", Third), (Cdn, "akamai", Third)]),
        ];
        let r = report(&obs, &ZoneRoles::new(), 5);
        assert_eq!(r.sites, 4);
        assert_eq!(r.critical_any, 2);
        let dns = r.services.iter().find(|s| s.service == Dns).unwrap();
        assert_eq!((dns.attributed, dns.third_party, dns.critical, dns.redundant, dns.private_only), (4, 3, 2, 1, 1));
        assert_eq!(dns.top3_critical, 2);
        assert_eq!(r.radius[0].affected, 1);
        let m = Manifest {
            schema_version: 1,
            tool_version: "t".into(),
            started_at: "s".into(),
            finished_at: "f".into(),
            list: "tranco:X".into(),
            top: 4,
            first_rank: 1,
            resolver: "r".into(),
            asn_table: "a".into(),
            tls: true,
            catalog: "c".into(),
            vantage: "v".into(),
            sites: 4,
            provider_zones: 0,
            errors: 0,
        };
        let md = r.to_markdown(&m);
        assert!(md.contains("**2 (50.0%)** depend critically"), "{md}");
        assert!(md.contains("| dns | 4 | 75.0% | 50.0% | 25.0% | 25.0% | 50.0% |"), "{md}");
    }
}
