//! # blastmap-wasm
//!
//! The explorer's engine: loads a snapshot (manifest + observations) and
//! answers the page's questions with `blastmap-core`, so the browser runs
//! exactly the analysis the CLI runs. Every method returns JSON.
//!
//! The logic is plain Rust ([`Explorer`]) and tested natively; the
//! `wasm-bindgen` wrapper only exists on WebAssembly targets.

use std::collections::{BTreeMap, BTreeSet};

use blastmap_core::model::{Dependence, dependence};
use blastmap_core::{Catalog, Graph, Manifest, Observation, Outage, Party, Service, Subject};
use serde::Serialize;
use serde_json::json;

/// A loaded snapshot.
pub struct Explorer {
    manifest: Manifest,
    obs: Vec<Observation>,
    graph: Graph,
    catalog: Catalog,
}

#[derive(Serialize)]
struct ProviderRow {
    id: String,
    name: String,
    kind: &'static str,
    affected: usize,
    direct: usize,
    indirect: usize,
    own: usize,
    share: f64,
    services: BTreeMap<&'static str, usize>,
}

fn services_of(filter: &str) -> Result<Vec<Service>, String> {
    match filter {
        "" | "all" => Ok(vec![]),
        s => match Service::parse(s) {
            Some(v) if v.is_availability() => Ok(vec![v]),
            _ => Err(format!("unknown service {s:?}")),
        },
    }
}

impl Explorer {
    /// Parses a snapshot. Attribution is taken as stored; the graph uses
    /// this build's catalogue for zone roles.
    pub fn new(manifest_json: &str, observations_jsonl: &str) -> Result<Explorer, String> {
        let manifest: Manifest = serde_json::from_str(manifest_json).map_err(|e| format!("manifest: {e}"))?;
        let obs = observations_jsonl
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty())
            .map(|(n, l)| serde_json::from_str(l).map_err(|e| format!("observations line {}: {e}", n + 1)))
            .collect::<Result<Vec<Observation>, String>>()?;
        let catalog = Catalog::builtin();
        let graph = Graph::new(&obs, catalog.zone_roles());
        Ok(Explorer { manifest, obs, graph, catalog })
    }

    fn sites(&self) -> impl Iterator<Item = &Observation> {
        self.obs.iter().filter(|o| matches!(o.subject, Subject::Site { .. }))
    }

    /// A readable name for a provider id.
    pub fn name(&self, id: &str) -> String {
        if let Some(p) = self.catalog.get(id) {
            return p.name.clone();
        }
        if let Some(z) = id.strip_prefix("zone:") {
            return format!("{z} (name servers)");
        }
        if let Some(a) = id.strip_prefix("as:") {
            return format!("AS{a}");
        }
        if let Some(c) = id.strip_prefix("ca:") {
            return c.to_owned();
        }
        id.to_owned()
    }

    fn kind(id: &str) -> &'static str {
        if id.starts_with("zone:") {
            "zone"
        } else if id.starts_with("as:") {
            "network"
        } else if id.starts_with("self:") {
            "self"
        } else {
            "catalogued"
        }
    }

    /// Snapshot facts and headline numbers.
    pub fn summary(&self) -> String {
        let mut critical_any = 0usize;
        let mut dns_single = 0usize;
        let mut dns_redundant = 0usize;
        for o in self.sites() {
            let dep = |s: Service| o.uses.get(&s).map(|u| dependence(u)).unwrap_or(Dependence::None);
            if [Service::Dns, Service::Cdn, Service::Hosting].into_iter().any(|s| dep(s) == Dependence::Critical) {
                critical_any += 1;
            }
            match dep(Service::Dns) {
                Dependence::Critical => dns_single += 1,
                Dependence::Redundant => dns_redundant += 1,
                _ => {}
            }
        }
        json!({
            "manifest": self.manifest,
            "sites": self.graph.site_count(),
            "critical_any": critical_any,
            "dns_single_third_party": dns_single,
            "dns_redundant": dns_redundant,
        })
        .to_string()
    }

    /// Every provider that appears as an availability dependency, with the
    /// blast radius of its outage (optionally one service), largest first.
    pub fn providers(&self, service: &str) -> Result<String, String> {
        let services = services_of(service)?;
        // Rank candidates by how many subjects use them, then compute the exact
        // radius for the 150 most used: enough for every provider that can
        // take more than a handful of sites down, and fast on 10,000 sites.
        let mut used: BTreeMap<String, usize> = BTreeMap::new();
        for o in &self.obs {
            for (s, uses) in &o.uses {
                if s.is_availability() && (services.is_empty() || services.contains(s)) {
                    let mut seen = BTreeSet::new();
                    for u in uses.iter().filter(|u| !u.provider.starts_with("self:")) {
                        if seen.insert(&u.provider) {
                            *used.entry(u.provider.clone()).or_default() += 1;
                        }
                    }
                }
            }
        }
        let mut ranked: Vec<(String, usize)> = used.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let ids: Vec<String> = ranked.into_iter().take(150).map(|(id, _)| id).collect();
        let total = self.graph.site_count().max(1) as f64;
        let mut rows: Vec<ProviderRow> = ids
            .into_iter()
            .map(|id| {
                let r = self.graph.blast_radius(&Outage { provider: id.clone(), services: services.clone() });
                let mut by: BTreeMap<&'static str, usize> = BTreeMap::new();
                for a in &r.affected {
                    *by.entry(a.service.as_str()).or_default() += 1;
                }
                ProviderRow {
                    name: self.name(&id),
                    kind: Self::kind(&id),
                    affected: r.affected.len(),
                    direct: r.affected.iter().filter(|a| a.direct && !a.own).count(),
                    indirect: r.indirect(),
                    own: r.own(),
                    share: r.affected.len() as f64 / total,
                    services: by,
                    id,
                }
            })
            .filter(|r| r.affected > 0)
            .collect();
        rows.sort_by(|a, b| b.affected.cmp(&a.affected).then_with(|| a.id.cmp(&b.id)));
        serde_json::to_string(&rows).map_err(|e| e.to_string())
    }

    /// The blast radius of one provider's outage, with names.
    pub fn radius(&self, provider: &str, service: &str) -> Result<String, String> {
        let services = services_of(service)?;
        let r = self.graph.blast_radius(&Outage { provider: provider.to_owned(), services });
        let names: BTreeMap<String, String> = r
            .cascade
            .iter()
            .flat_map(|c| std::iter::once(c.provider.clone()).chain(c.through.iter().cloned()))
            .chain(r.affected.iter().flat_map(|a| a.through.iter().cloned()))
            .chain(std::iter::once(provider.to_owned()))
            .map(|id| (self.name(&id), id))
            .map(|(n, id)| (id, n))
            .collect();
        Ok(json!({ "radius": r, "names": names }).to_string())
    }

    /// One site's providers per service, dependence classes and single
    /// points of failure.
    pub fn explain(&self, site: &str) -> Result<String, String> {
        let site = blastmap_core::host::normalise(site);
        let o = self
            .sites()
            .find(|o| o.subject.domain() == site)
            .ok_or_else(|| format!("{site} is not in this snapshot"))?;
        let services: Vec<_> = o
            .uses
            .iter()
            .map(|(s, uses)| {
                json!({
                    "service": s.as_str(),
                    "dependence": format!("{:?}", dependence(uses)).to_lowercase(),
                    "uses": uses.iter().map(|u| json!({
                        "provider": u.provider,
                        "name": self.name(&u.provider),
                        "party": match u.party { Party::Private => "private", Party::Third => "third", Party::Unknown => "unknown" },
                        "evidence": u.evidence,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        let spof: Vec<_> = self
            .graph
            .single_points_of_failure(&site)
            .unwrap_or_default()
            .into_iter()
            .map(|s| {
                let names: BTreeMap<String, String> = std::iter::once(s.provider.clone())
                    .chain(s.through.iter().cloned())
                    .chain(
                        s.cascade
                            .iter()
                            .flat_map(|c| std::iter::once(c.provider.clone()).chain(c.through.iter().cloned())),
                    )
                    .map(|id| (self.name(&id), id))
                    .map(|(n, id)| (id, n))
                    .collect();
                json!({ "provider": s.provider, "name": self.name(&s.provider), "spof": s, "names": names })
            })
            .collect();
        Ok(json!({
            "site": site,
            "rank": o.rank,
            "web_name": o.raw.web_name,
            "services": services,
            "single_points_of_failure": spof,
            "errors": o.errors,
        })
        .to_string())
    }

    /// Site names by rank, for search.
    pub fn site_names(&self) -> String {
        let names: Vec<(&str, Option<u32>)> = self.sites().map(|o| (o.subject.domain(), o.rank)).collect();
        serde_json::to_string(&names).unwrap_or_default()
    }

    /// Provider shares and HHI for one service.
    pub fn concentration(&self, service: &str) -> Result<String, String> {
        let s = Service::parse(service).ok_or_else(|| format!("unknown service {service:?}"))?;
        let c = self.graph.concentration(s);
        let names: BTreeMap<String, String> =
            c.providers.iter().map(|p| (p.provider.clone(), self.name(&p.provider))).collect();
        Ok(json!({ "concentration": c, "names": names }).to_string())
    }
}

#[cfg(target_family = "wasm")]
mod bindings {
    use wasm_bindgen::prelude::*;

    /// The explorer, as JavaScript sees it.
    #[wasm_bindgen]
    pub struct Snapshot(super::Explorer);

    #[wasm_bindgen]
    impl Snapshot {
        #[wasm_bindgen(constructor)]
        pub fn new(manifest_json: &str, observations_jsonl: &str) -> Result<Snapshot, JsError> {
            super::Explorer::new(manifest_json, observations_jsonl).map(Snapshot).map_err(|e| JsError::new(&e))
        }
        pub fn summary(&self) -> String {
            self.0.summary()
        }
        pub fn providers(&self, service: &str) -> Result<String, JsError> {
            self.0.providers(service).map_err(|e| JsError::new(&e))
        }
        pub fn radius(&self, provider: &str, service: &str) -> Result<String, JsError> {
            self.0.radius(provider, service).map_err(|e| JsError::new(&e))
        }
        pub fn explain(&self, site: &str) -> Result<String, JsError> {
            self.0.explain(site).map_err(|e| JsError::new(&e))
        }
        pub fn site_names(&self) -> String {
            self.0.site_names()
        }
        pub fn concentration(&self, service: &str) -> Result<String, JsError> {
            self.0.concentration(service).map_err(|e| JsError::new(&e))
        }
    }

    #[wasm_bindgen]
    pub fn version() -> String {
        env!("CARGO_PKG_VERSION").to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blastmap_core::{Raw, classify};

    fn snapshot() -> (String, String) {
        let c = Catalog::builtin();
        let mut lines = String::new();
        let mut add = |subject: Subject, rank: Option<u32>, raw: Raw| {
            let uses = classify(&subject, &raw, &c);
            lines.push_str(&serde_json::to_string(&Observation { subject, rank, raw, uses, errors: vec![] }).unwrap());
            lines.push('\n');
        };
        let site = |d: &str| Subject::Site { domain: d.into() };
        add(
            site("a.example"),
            Some(1),
            Raw { ns: vec!["kate.ns.cloudflare.com".into()], asns: vec![Some(13335)], ..Raw::default() },
        );
        add(
            site("b.example"),
            Some(2),
            Raw { ns: vec!["ns-1.awsdns-01.org".into(), "dns1.p01.nsone.net".into()], ..Raw::default() },
        );
        add(site("c.example"), Some(3), Raw { ns: vec!["ns1.smalldns.net".into()], ..Raw::default() });
        add(
            Subject::Provider { id: "zone:smalldns.net".into(), zone: "smalldns.net".into() },
            None,
            Raw { ns: vec!["ns-2.awsdns-02.com".into()], ..Raw::default() },
        );
        let m = Manifest {
            schema_version: 1,
            tool_version: "t".into(),
            started_at: "2026-12-09T00:00:00Z".into(),
            finished_at: "2026-12-09T00:01:00Z".into(),
            list: "test".into(),
            top: 3,
            first_rank: 1,
            resolver: "-".into(),
            asn_table: "-".into(),
            tls: false,
            catalog: c.fingerprint().into(),
            vantage: "test".into(),
            sites: 3,
            provider_zones: 1,
            errors: 0,
        };
        (serde_json::to_string(&m).unwrap(), lines)
    }

    #[test]
    fn answers_the_pages_questions() {
        let (m, l) = snapshot();
        let e = Explorer::new(&m, &l).unwrap();
        let s: serde_json::Value = serde_json::from_str(&e.summary()).unwrap();
        assert_eq!(s["sites"], 3);
        assert_eq!(s["critical_any"], 2);
        assert_eq!(s["dns_redundant"], 1);

        let p: serde_json::Value = serde_json::from_str(&e.providers("all").unwrap()).unwrap();
        assert_eq!(p[0]["id"], "amazon", "amazon takes c.example down through its name-server zone");
        assert_eq!(p[0]["indirect"], 1);
        assert_eq!(p[0]["name"], "Amazon Web Services");
        assert!(
            p.as_array()
                .unwrap()
                .iter()
                .any(|r| r["id"] == "zone:smalldns.net" && r["name"] == "smalldns.net (name servers)")
        );

        let r: serde_json::Value = serde_json::from_str(&e.radius("cloudflare", "dns").unwrap()).unwrap();
        assert_eq!(r["radius"]["affected"].as_array().unwrap().len(), 1);
        assert_eq!(r["names"]["cloudflare"], "Cloudflare");

        let x: serde_json::Value = serde_json::from_str(&e.explain("C.example").unwrap()).unwrap();
        assert_eq!(x["single_points_of_failure"][0]["provider"], "amazon");
        assert!(e.explain("nope.example").is_err());
        assert!(e.providers("ca").is_err());

        let c: serde_json::Value = serde_json::from_str(&e.concentration("dns").unwrap()).unwrap();
        assert_eq!(c["concentration"]["with_service"], 3);
        let names: Vec<(String, Option<u32>)> = serde_json::from_str(&e.site_names()).unwrap();
        assert_eq!(names[0], ("a.example".into(), Some(1)));
    }

    #[test]
    fn rejects_bad_input() {
        assert!(Explorer::new("{}", "").is_err());
        let (m, _) = snapshot();
        assert!(Explorer::new(&m, "{not json}").err().unwrap().contains("line 1"));
    }
}
