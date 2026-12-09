//! What changed between two snapshots: which sites moved to other providers,
//! which gained or lost a single point of failure, and how each provider's
//! blast radius grew or shrank.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::catalog::ZoneRoles;
use crate::graph::{Graph, Outage};
use crate::model::{Dependence, Observation, Service, Subject, dependence};

/// One site's change for one service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProviderChange {
    pub site: String,
    pub rank: Option<u32>,
    pub service: Service,
    pub before: Vec<String>,
    pub after: Vec<String>,
    pub dependence_before: Dependence,
    pub dependence_after: Dependence,
}

/// A provider's blast radius in both snapshots (all availability services).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RadiusChange {
    pub provider: String,
    pub before: usize,
    pub after: usize,
    pub share_before: f64,
    pub share_after: f64,
}

/// The result of [`diff`].
#[derive(Debug, Clone, Serialize)]
pub struct SnapshotDiff {
    pub sites_before: usize,
    pub sites_after: usize,
    /// Sites in both snapshots: only these are compared.
    pub common: usize,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    /// Provider changes of common sites, by rank.
    pub changes: Vec<ProviderChange>,
    /// Changes that created a critical dependency where there was none.
    pub became_critical: usize,
    /// Changes that swapped one critical provider for another.
    pub critical_moved: usize,
    /// Changes that ended a critical dependency.
    pub stopped_being_critical: usize,
    /// Providers whose blast radius changed, largest change first.
    pub radius: Vec<RadiusChange>,
}

fn sites(obs: &[Observation]) -> BTreeMap<&str, &Observation> {
    obs.iter().filter(|o| matches!(o.subject, Subject::Site { .. })).map(|o| (o.subject.domain(), o)).collect()
}

fn providers(o: &Observation, s: Service) -> Vec<String> {
    let mut v: Vec<String> = o.uses.get(&s).into_iter().flatten().map(|u| u.provider.clone()).collect();
    v.sort();
    v.dedup();
    v
}

/// Compares two snapshots. `roles` is the zone-role table both graphs use
/// (normally the current catalogue's).
pub fn diff(before: &[Observation], after: &[Observation], roles: &ZoneRoles) -> SnapshotDiff {
    let (a, b) = (sites(before), sites(after));
    let added: Vec<String> = b.keys().filter(|k| !a.contains_key(*k)).map(|k| (*k).to_owned()).collect();
    let removed: Vec<String> = a.keys().filter(|k| !b.contains_key(*k)).map(|k| (*k).to_owned()).collect();

    let mut changes = Vec::new();
    let (mut became, mut moved, mut stopped) = (0, 0, 0);
    for (site, old) in &a {
        let Some(new) = b.get(site) else { continue };
        for s in Service::ALL {
            let (pb, pa) = (providers(old, s), providers(new, s));
            if pb == pa {
                continue;
            }
            // A failed lookup is not a change of provider.
            if pa.is_empty() && !new.errors.is_empty() || pb.is_empty() && !old.errors.is_empty() {
                continue;
            }
            let db = old.uses.get(&s).map(|u| dependence(u)).unwrap_or(Dependence::None);
            let da = new.uses.get(&s).map(|u| dependence(u)).unwrap_or(Dependence::None);
            if s.is_availability() {
                match (db == Dependence::Critical, da == Dependence::Critical) {
                    (false, true) => became += 1,
                    (true, true) => moved += 1,
                    (true, false) => stopped += 1,
                    (false, false) => {}
                }
            }
            changes.push(ProviderChange {
                site: (*site).to_owned(),
                rank: new.rank,
                service: s,
                before: pb,
                after: pa,
                dependence_before: db,
                dependence_after: da,
            });
        }
    }
    changes
        .sort_by(|x, y| x.rank.cmp(&y.rank).then_with(|| x.site.cmp(&y.site)).then_with(|| x.service.cmp(&y.service)));

    // Radius of every provider either snapshot depends on.
    let ids = |obs: &[Observation]| -> BTreeSet<String> {
        obs.iter()
            .flat_map(|o| o.uses.iter().filter(|(s, _)| s.is_availability()).flat_map(|(_, u)| u.iter()))
            .map(|u| u.provider.clone())
            .filter(|p| !p.starts_with("self:"))
            .collect()
    };
    let (ga, gb) = (Graph::new(before, roles.clone()), Graph::new(after, roles.clone()));
    let mut radius: Vec<RadiusChange> = ids(before)
        .union(&ids(after))
        .filter_map(|p| {
            let o = Outage { provider: p.clone(), services: vec![] };
            let (x, y) = (ga.blast_radius(&o).affected.len(), gb.blast_radius(&o).affected.len());
            (x != y).then(|| RadiusChange {
                provider: p.clone(),
                before: x,
                after: y,
                share_before: x as f64 / a.len().max(1) as f64,
                share_after: y as f64 / b.len().max(1) as f64,
            })
        })
        .collect();
    radius.sort_by(|x, y| {
        (y.after as i64 - y.before as i64)
            .abs()
            .cmp(&(x.after as i64 - x.before as i64).abs())
            .then_with(|| x.provider.cmp(&y.provider))
    });

    SnapshotDiff {
        sites_before: a.len(),
        sites_after: b.len(),
        common: a.keys().filter(|k| b.contains_key(*k)).count(),
        added,
        removed,
        changes,
        became_critical: became,
        critical_moved: moved,
        stopped_being_critical: stopped,
        radius,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Party, Raw, Use};

    fn site(d: &str, rank: u32, dns: &[(&str, Party)], errors: bool) -> Observation {
        let mut uses = BTreeMap::new();
        if !dns.is_empty() {
            uses.insert(
                Service::Dns,
                dns.iter().map(|(p, party)| Use { provider: (*p).into(), party: *party, evidence: vec![] }).collect(),
            );
        }
        Observation {
            subject: Subject::Site { domain: d.into() },
            rank: Some(rank),
            raw: Raw::default(),
            uses,
            errors: if errors { vec!["ns: timeout".into()] } else { vec![] },
        }
    }

    #[test]
    fn finds_moves_new_spofs_and_radius_changes() {
        use Party::*;
        let before = vec![
            site("a.com", 1, &[("cloudflare", Third)], false),
            site("b.com", 2, &[("ns1", Third), ("amazon", Third)], false),
            site("c.com", 3, &[("godaddy", Third)], false),
            site("gone.com", 4, &[("cloudflare", Third)], false),
            site("flaky.com", 5, &[("amazon", Third)], false),
        ];
        let after = vec![
            site("a.com", 1, &[("cloudflare", Third), ("ns1", Third)], false), // now redundant
            site("b.com", 2, &[("amazon", Third)], false),                     // now critical
            site("c.com", 3, &[("cloudflare", Third)], false),                 // moved
            site("new.com", 4, &[("cloudflare", Third)], false),
            site("flaky.com", 5, &[], true), // lookup failed: not a change
        ];
        let d = diff(&before, &after, &ZoneRoles::new());
        assert_eq!(
            (d.common, d.added.as_slice(), d.removed.as_slice()),
            (4, &["new.com".to_string()][..], &["gone.com".to_string()][..])
        );
        let sites: Vec<&str> = d.changes.iter().map(|c| c.site.as_str()).collect();
        assert_eq!(sites, ["a.com", "b.com", "c.com"]);
        assert_eq!(d.changes[1].dependence_after, Dependence::Critical);
        assert_eq!(d.became_critical, 1, "b.com");
        assert_eq!(d.critical_moved, 1, "c.com swapped one critical provider for another");
        assert_eq!(d.stopped_being_critical, 1);
        // Cloudflare: a.com and gone.com before, c.com and new.com after (a.com
        // is redundant now) — the same size, so not listed.
        assert!(!d.radius.iter().any(|r| r.provider == "cloudflare"));
        let gd = d.radius.iter().find(|r| r.provider == "godaddy").unwrap();
        assert_eq!((gd.before, gd.after), (1, 0));
    }
}
