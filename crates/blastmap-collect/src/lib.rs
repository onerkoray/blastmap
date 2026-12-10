//! # blastmap-collect
//!
//! Measures subjects over the network and writes snapshots:
//!
//! * NS records of the zone, and the CNAME chain and addresses of the web
//!   front, over DNS-over-HTTPS ([`doh`]);
//! * the origin AS of each address from a local iptoasn table ([`asn`]);
//! * optionally, the issuer of the TLS certificate ([`tls`]).
//!
//! Attribution is done by `blastmap-core`; this crate only collects.

pub mod asn;
pub mod doh;
pub mod tls;

use std::io::{BufRead, Write};
use std::net::IpAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use blastmap_core::{Catalog, Manifest, Observation, Raw, Subject, classify, host};

use futures::StreamExt;

use crate::asn::AsnTable;
use crate::doh::{Doh, RType};

/// The User-Agent every request carries, so operators can identify the
/// measurement and find how to opt out.
pub fn user_agent() -> String {
    format!("blastmap/{} (+https://github.com/onerkoray/blastmap/blob/main/docs/ETHICS.md)", env!("CARGO_PKG_VERSION"))
}

/// One entry of the input list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub rank: u32,
    pub domain: String,
}

/// Reads a Tranco-style `rank,domain` CSV, keeping the first `top` rows and
/// dropping domains on the opt-out list.
pub fn read_list(reader: impl BufRead, top: u32, opt_out: &[String]) -> Result<Vec<Target>> {
    let mut out = Vec::new();
    for (n, line) in reader.lines().enumerate() {
        let line = line?;
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((rank, domain)) = line.split_once(',') else {
            bail!("line {}: expected rank,domain", n + 1);
        };
        let Ok(rank) = rank.trim().parse::<u32>() else {
            if n == 0 {
                continue; // header
            }
            bail!("line {}: rank is not a number", n + 1);
        };
        if rank > top {
            break;
        }
        let domain = host::normalise(domain);
        if opt_out.contains(&domain) {
            continue;
        }
        out.push(Target { rank, domain });
    }
    Ok(out)
}

/// Reads the opt-out list: one registrable domain per line, `#` comments.
pub fn read_opt_out(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .map(host::normalise)
        .collect()
}

/// Shared state of a measurement run.
pub struct Collector {
    pub doh: Doh,
    /// Further resolvers asked for the web front only. DNS-steered CDNs can
    /// answer differently per resolver location; the union of the answers
    /// shows every provider a site's traffic may go to.
    pub also: Vec<Doh>,
    pub asn: AsnTable,
    pub catalog: Catalog,
    pub tls: Option<tokio_rustls::TlsConnector>,
    pub tls_timeout: Duration,
}

impl Collector {
    /// Measures one subject and attributes it.
    pub async fn observe(&self, subject: Subject, rank: Option<u32>) -> Observation {
        let domain = subject.domain().to_owned();
        let mut raw = Raw::default();
        let mut errors = Vec::new();

        match self.doh.query(&domain, RType::Ns).await {
            Ok(r) => raw.ns = r.data_of(RType::Ns).map(str::to_owned).collect(),
            Err(e) => errors.push(format!("ns: {e:#}")),
        }
        raw.ns.sort();
        raw.ns.dedup();
        // Name servers inside the site's own domain: its SOA says whether a
        // DNS service runs them under the site's name.
        if let Some(own) = host::registrable(&domain) {
            let inside = raw.ns.iter().any(|h| {
                host::registrable(h).as_ref() == Some(&own)
                    && self.catalog.dns_provider(h).is_none()
                    && self.catalog.owner_of(h).is_none()
            });
            if inside {
                match self.doh.query(&own, RType::Soa).await {
                    Ok(r) => {
                        if let Some(a) = r.answer.iter().find(|a| a.rtype == RType::Soa as u16) {
                            raw.ns_soa.insert(own, soa_head(&a.data));
                        }
                    }
                    Err(e) => errors.push(format!("soa: {e:#}")),
                }
            }
        }

        // The web front: www.<domain> when it resolves, else the apex.
        for name in [format!("www.{domain}"), domain.clone()] {
            match self.doh.query(&name, RType::A).await {
                Ok(r) if r.status == 0 && r.data_of(RType::A).next().is_some() => {
                    raw.cname = r.data_of(RType::Cname).map(str::to_owned).collect();
                    raw.addrs = r.data_of(RType::A).filter_map(|a| a.parse::<IpAddr>().ok()).collect();
                    raw.web_name = Some(name);
                    break;
                }
                Ok(_) => {}
                Err(e) => errors.push(format!("a {name}: {e:#}")),
            }
        }
        if raw.web_name.is_none() {
            // IPv6-only fronts exist; look before giving up.
            match self.doh.query(&domain, RType::Aaaa).await {
                Ok(r) if r.status == 0 => {
                    raw.cname = r.data_of(RType::Cname).map(str::to_owned).collect();
                    raw.addrs = r.data_of(RType::Aaaa).filter_map(|a| a.parse::<IpAddr>().ok()).collect();
                    if !raw.addrs.is_empty() {
                        raw.web_name = Some(domain.clone());
                    }
                }
                Ok(_) => {}
                Err(e) => errors.push(format!("aaaa {domain}: {e:#}")),
            }
        }
        if let Some(web) = raw.web_name.clone() {
            let rtype = if raw.addrs.iter().any(IpAddr::is_ipv4) { RType::A } else { RType::Aaaa };
            for doh in &self.also {
                match doh.query(&web, rtype).await {
                    Ok(r) if r.status == 0 => {
                        for c in r.data_of(RType::Cname) {
                            if !raw.cname.iter().any(|x| x == c) {
                                raw.cname.push(c.to_owned());
                            }
                        }
                        raw.addrs.extend(r.data_of(rtype).filter_map(|a| a.parse::<IpAddr>().ok()));
                    }
                    Ok(_) => {}
                    Err(e) => errors.push(format!("{} {web} via {}: {e:#}", rtype_name(rtype), doh.endpoint())),
                }
            }
        }
        raw.addrs.sort();
        raw.addrs.dedup();
        raw.asns = raw.addrs.iter().map(|a| self.asn.lookup(*a)).collect();

        if let (Some(connector), Some(web)) = (&self.tls, raw.web_name.clone()) {
            match tls::certificate(connector, &web, self.tls_timeout).await {
                Ok(c) => {
                    raw.issuer_org = c.issuer_org;
                    raw.san_domains = c.san_domains;
                }
                Err(e) => errors.push(format!("tls: {e:#}")),
            }
        }

        let uses = classify(&subject, &raw, &self.catalog);
        Observation { subject, rank, raw, uses, errors }
    }

    /// Measures a zone's own DNS only: its NS set and SOA. Used for provider
    /// zones and for the unlisted zones sites' name servers live in.
    pub async fn observe_zone(&self, subject: Subject) -> Observation {
        let zone = subject.domain().to_owned();
        let mut raw = Raw::default();
        let mut errors = Vec::new();
        match self.doh.query(&zone, RType::Ns).await {
            Ok(r) => raw.ns = r.data_of(RType::Ns).map(str::to_owned).collect(),
            Err(e) => errors.push(format!("ns: {e:#}")),
        }
        raw.ns.sort();
        raw.ns.dedup();
        match self.doh.query(&zone, RType::Soa).await {
            Ok(r) => raw.soa = r.answer.iter().find(|a| a.rtype == RType::Soa as u16).map(|a| soa_head(&a.data)),
            Err(e) => errors.push(format!("soa: {e:#}")),
        }
        let uses = classify(&subject, &raw, &self.catalog);
        Observation { subject, rank: None, raw, uses, errors }
    }
}

fn rtype_name(r: RType) -> &'static str {
    if r == RType::A { "a" } else { "aaaa" }
}

/// The `mname rname` part of an SOA record's data.
fn soa_head(data: &str) -> String {
    data.split_whitespace().take(2).collect::<Vec<_>>().join(" ")
}

/// Unlisted zones that the name servers in `obs` live in: not matched by
/// the catalogue and not inside the subject's own domain.
pub fn unlisted_ns_zones(obs: &[Observation], catalog: &Catalog) -> Vec<String> {
    let mut zones: Vec<String> = obs
        .iter()
        .flat_map(|o| {
            let own = host::registrable(o.subject.domain());
            o.raw.ns.iter().filter_map(move |h| {
                let z = host::registrable(h)?;
                let listed = catalog.dns_provider(h).is_some() || catalog.owner_of(h).is_some();
                (!listed && Some(&z) != own.as_ref()).then_some(z)
            })
        })
        .collect();
    zones.sort();
    zones.dedup();
    zones
}

/// Settings for [`run`].
pub struct Run {
    pub list: String,
    pub top: u32,
    pub first_rank: u32,
    pub vantage: String,
    pub asn_table: String,
    pub concurrency: usize,
}

/// Measures every target and every catalogued provider zone, writing
/// `observations.jsonl` and `manifest.json` into `out`.
pub async fn run(collector: Arc<Collector>, targets: Vec<Target>, settings: Run, out: &Path) -> Result<Manifest> {
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    let started_at = now_rfc3339();
    let path = out.join("observations.jsonl");
    let mut file =
        std::io::BufWriter::new(std::fs::File::create(&path).with_context(|| format!("creating {}", path.display()))?);

    let catalog_zones = collector.catalog.zones();
    let sites: Vec<Target> = targets;
    let total = sites.len();

    // Phase 1: sites.
    let mut all: Vec<Observation> = Vec::with_capacity(total + catalog_zones.len());
    let mut done = 0usize;
    let mut stream = futures::stream::iter(sites)
        .map(|t| {
            let c = collector.clone();
            async move { c.observe(Subject::Site { domain: t.domain }, Some(t.rank)).await }
        })
        .buffer_unordered(settings.concurrency.max(1));
    while let Some(o) = stream.next().await {
        done += 1;
        if done.is_multiple_of(100) || done == total {
            eprintln!("sites {done}/{total}");
        }
        all.push(o);
    }
    drop(stream);

    // Phase 2: zones — the catalogue's, and the unlisted ones sites' name
    // servers live in, for their SOA and their own DNS.
    let mut zones: Vec<Subject> = catalog_zones.into_iter().map(|(id, zone)| Subject::Provider { id, zone }).collect();
    let listed: std::collections::BTreeSet<String> = zones.iter().map(|z| z.domain().to_owned()).collect();
    zones.extend(
        unlisted_ns_zones(&all, &collector.catalog)
            .into_iter()
            .filter(|z| !listed.contains(z))
            .map(|z| Subject::Provider { id: format!("zone:{z}"), zone: z }),
    );
    let provider_zones = zones.len() as u32;
    eprintln!("zones: {provider_zones}");
    let zone_obs: Vec<Observation> = futures::stream::iter(zones)
        .map(|z| {
            let c = collector.clone();
            async move { c.observe_zone(z).await }
        })
        .buffer_unordered(settings.concurrency.max(1))
        .collect()
        .await;

    // Phase 3: give each site the SOA of its name-server zones and attribute again.
    let soa: std::collections::BTreeMap<&str, &str> =
        zone_obs.iter().filter_map(|o| o.raw.soa.as_deref().map(|s| (o.subject.domain(), s))).collect();
    for o in &mut all {
        let zones: Vec<String> = o.raw.ns.iter().filter_map(|h| host::registrable(h)).collect();
        for z in zones {
            if let Some(s) = soa.get(z.as_str()) {
                o.raw.ns_soa.insert(z, (*s).to_owned());
            }
        }
        o.uses = classify(&o.subject, &o.raw, &collector.catalog);
    }
    all.extend(zone_obs);
    let sites = total as u32;
    let errors = all.iter().filter(|o| !o.errors.is_empty()).count() as u32;

    // Deterministic order: sites by rank, then provider zones by id.
    all.sort_by(|a, b| {
        (matches!(a.subject, Subject::Provider { .. }), a.rank, &a.subject).cmp(&(
            matches!(b.subject, Subject::Provider { .. }),
            b.rank,
            &b.subject,
        ))
    });
    for o in &all {
        serde_json::to_writer(&mut file, o)?;
        file.write_all(b"\n")?;
    }
    file.flush()?;

    let manifest = Manifest {
        schema_version: blastmap_core::model::SCHEMA_VERSION,
        tool_version: env!("CARGO_PKG_VERSION").to_owned(),
        started_at,
        finished_at: now_rfc3339(),
        list: settings.list,
        top: settings.top,
        first_rank: settings.first_rank,
        resolver: std::iter::once(format!("doh:{}", collector.doh.endpoint()))
            .chain(collector.also.iter().map(|d| format!("doh:{} (web front)", d.endpoint())))
            .collect::<Vec<_>>()
            .join("; "),
        asn_table: settings.asn_table,
        tls: collector.tls.is_some(),
        catalog: collector.catalog.fingerprint().to_owned(),
        vantage: settings.vantage,
        sites,
        provider_zones,
        errors,
    };
    std::fs::write(out.join("manifest.json"), serde_json::to_string_pretty(&manifest)? + "\n")?;
    Ok(manifest)
}

/// Reads a snapshot directory back.
pub fn read_snapshot(dir: &Path) -> Result<(Manifest, Vec<Observation>)> {
    let manifest: Manifest = serde_json::from_str(
        &std::fs::read_to_string(dir.join("manifest.json"))
            .with_context(|| format!("reading {}/manifest.json", dir.display()))?,
    )
    .context("manifest.json")?;
    if manifest.schema_version != blastmap_core::model::SCHEMA_VERSION {
        bail!("snapshot schema {} is not supported by this version", manifest.schema_version);
    }
    let text = std::fs::read_to_string(dir.join("observations.jsonl"))
        .with_context(|| format!("reading {}/observations.jsonl", dir.display()))?;
    let obs = text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(n, l)| serde_json::from_str(l).with_context(|| format!("observations.jsonl line {}", n + 1)))
        .collect::<Result<Vec<Observation>>>()?;
    Ok((manifest, obs))
}

/// Current UTC time as `YYYY-MM-DDTHH:MM:SSZ`, without a date crate.
pub fn now_rfc3339() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    rfc3339(secs)
}

fn rfc3339(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_tranco_list() {
        let csv = "1,google.com\n2,Facebook.com.\n3,optout.example\n4,amazon.com\n";
        let opt = read_opt_out("# owners who asked\noptout.example  # 2026-12-01\n");
        let t = read_list(csv.as_bytes(), 3, &opt).unwrap();
        assert_eq!(
            t,
            [Target { rank: 1, domain: "google.com".into() }, Target { rank: 2, domain: "facebook.com".into() }]
        );
        assert!(read_list("rank,domain\n1,a.com\n".as_bytes(), 10, &[]).unwrap().len() == 1);
        assert!(read_list("1;a.com\n".as_bytes(), 10, &[]).is_err());
    }

    #[test]
    fn formats_utc_times() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_765_282_000), "2025-12-09T12:06:40Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn user_agent_points_to_the_ethics_page() {
        assert!(user_agent().contains("docs/ETHICS.md"));
    }
}
