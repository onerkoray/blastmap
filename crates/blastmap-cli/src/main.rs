//! `blastmap` — measure the web's infrastructure dependencies and ask what
//! fails when a provider does.

use std::io::BufReader;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use blastmap_collect::{Collector, Run, asn::AsnTable, doh::Doh, read_list, read_opt_out, read_snapshot};
use blastmap_core::model::dependence;
use blastmap_core::{Catalog, Graph, Outage, Service, classify};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "blastmap", version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Measure the top of a ranked list and every catalogued provider zone
    /// into a snapshot directory.
    Measure {
        /// Ranked list as `rank,domain` CSV (a Tranco list).
        #[arg(long)]
        list: PathBuf,
        /// Name of the list for the manifest, e.g. `tranco:GQ5JK`.
        #[arg(long)]
        list_id: String,
        /// The last rank to measure.
        #[arg(long, default_value_t = 1000)]
        top: u32,
        /// Start after this rank (to measure a large list in parts; see `merge`).
        #[arg(long, default_value_t = 0)]
        after: u32,
        /// iptoasn table (`ip2asn-combined.tsv.gz`).
        #[arg(long)]
        asn: PathBuf,
        /// Name of the AS table for the manifest, e.g. `iptoasn:2026-12-01`.
        #[arg(long)]
        asn_id: String,
        /// Output directory.
        #[arg(long)]
        out: PathBuf,
        /// DNS-over-HTTPS endpoint (JSON form).
        #[arg(long, default_value = "https://cloudflare-dns.com/dns-query")]
        resolver: String,
        /// Further DoH endpoints asked for each site's web front (repeatable),
        /// e.g. https://dns.google/resolve: providers seen through any of
        /// them are recorded.
        #[arg(long = "also-resolver")]
        also_resolver: Vec<String>,
        /// Queries per second, across all workers.
        #[arg(long, default_value_t = 40)]
        qps: u32,
        /// Subjects measured at the same time.
        #[arg(long, default_value_t = 16)]
        concurrency: usize,
        /// Also read the issuer of each site's TLS certificate (direct
        /// connections to port 443; not possible behind an intercepting proxy).
        #[arg(long)]
        tls: bool,
        /// Where this runs, recorded in the manifest.
        #[arg(long, default_value = "unspecified")]
        vantage: String,
        /// Domains whose owners asked not to be measured.
        #[arg(long, default_value = "OPT-OUT.txt")]
        opt_out: PathBuf,
    },
    /// Which sites fail if a provider (or one of its services) goes down.
    Radius {
        snapshot: PathBuf,
        /// Provider id, e.g. `cloudflare`, `zone:example-dns.net`, `as:64500`.
        provider: String,
        /// Limit the outage to these services (dns, cdn, hosting); default all.
        #[arg(long, value_delimiter = ',')]
        service: Vec<String>,
        /// Print every affected site.
        #[arg(long)]
        all: bool,
        #[arg(long)]
        json: bool,
    },
    /// A site's providers and its single points of failure, direct and
    /// transitive.
    Explain { snapshot: PathBuf, site: String },
    /// Provider shares and concentration (HHI) per service.
    Concentration {
        snapshot: PathBuf,
        #[arg(long, default_value = "dns")]
        service: String,
        #[arg(long, default_value_t = 15)]
        limit: usize,
        /// Only the sites ranked up to this (compare a 10,000-site snapshot's
        /// top 1,000 with other top-1,000 figures).
        #[arg(long)]
        ranked: Option<u32>,
        #[arg(long)]
        json: bool,
    },
    /// The standard summary of a snapshot as Markdown: dependence per
    /// service, concentration, and the largest blast radii.
    Report {
        snapshot: PathBuf,
        /// Rows in the blast-radius table.
        #[arg(long, default_value_t = 15)]
        top: usize,
        /// Only the sites ranked up to this.
        #[arg(long)]
        ranked: Option<u32>,
        #[arg(long)]
        json: bool,
    },
    /// Draw a reproducible stratified sample of attributions as a CSV
    /// review sheet: per service, sites with the provider attributed and
    /// the raw records that led to it.
    Sample {
        snapshot: PathBuf,
        /// Attributions per service (dns, cdn, hosting, ca).
        #[arg(long, default_value_t = 50)]
        per_service: usize,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        #[arg(long)]
        out: PathBuf,
    },
    /// What changed between two snapshots: provider moves, new and ended
    /// single points of failure, blast-radius changes.
    Diff {
        before: PathBuf,
        after: PathBuf,
        /// Rows to print per section.
        #[arg(long, default_value_t = 20)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Combine snapshots measured in parts (`measure --after`) into one.
    Merge {
        #[arg(long)]
        out: PathBuf,
        parts: Vec<PathBuf>,
    },
    /// Re-attribute a snapshot's raw records with this build's catalogue,
    /// writing a new snapshot. No network access.
    Reattribute {
        snapshot: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Check the built-in provider catalogue and print a summary.
    Catalog,
}

/// Reads a snapshot and warns when it was attributed with a different
/// catalogue than the one this build analyses it with.
fn load(dir: &std::path::Path) -> Result<(blastmap_core::Manifest, Vec<blastmap_core::Observation>)> {
    let (m, obs) = read_snapshot(dir)?;
    let here = Catalog::builtin();
    if m.catalog != here.fingerprint() {
        eprintln!(
            "note: snapshot attributed with catalogue {}, this build has {}; `blastmap reattribute` brings it up to date",
            m.catalog,
            here.fingerprint()
        );
    }
    Ok((m, obs))
}

/// `println!` that returns an error instead of panicking, so piping into
/// `head` ends quietly.
macro_rules! out {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        writeln!(std::io::stdout(), $($t)*)?
    }};
}

/// Up to `per_service` attributions per service, chosen by a hash of the
/// site and `seed`: `[service, rank, site, provider, party, dependence,
/// evidence, records]`.
fn sample(obs: &[blastmap_core::Observation], per_service: usize, seed: u64) -> Vec<[String; 8]> {
    let mut out = Vec::new();
    for service in Service::ALL {
        let mut rows: Vec<(u64, [String; 8])> = Vec::new();
        for o in obs.iter().filter(|o| matches!(o.subject, blastmap_core::Subject::Site { .. })) {
            let Some(uses) = o.uses.get(&service).filter(|u| !u.is_empty()) else { continue };
            let records = match service {
                Service::Dns => format!("NS {}", o.raw.ns.join(" ")),
                Service::Cdn | Service::Hosting => format!(
                    "{} → CNAME {} → AS {}",
                    o.raw.web_name.clone().unwrap_or_default(),
                    if o.raw.cname.is_empty() { "-".into() } else { o.raw.cname.join(" ") },
                    o.raw
                        .asns
                        .iter()
                        .map(|a| a.map(|n| n.to_string()).unwrap_or("?".into()))
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
                Service::Ca => format!("issuer O={}", o.raw.issuer_org.clone().unwrap_or_default()),
            };
            let key =
                blastmap_core::model::fnv1a(format!("{seed}:{}:{}", service.as_str(), o.subject.domain()).as_bytes());
            for u in uses {
                rows.push((
                    key,
                    [
                        service.as_str().to_owned(),
                        o.rank.map(|r| r.to_string()).unwrap_or_default(),
                        o.subject.domain().to_owned(),
                        u.provider.clone(),
                        format!("{:?}", u.party).to_lowercase(),
                        format!("{:?}", dependence(uses)).to_lowercase(),
                        u.evidence.join(" "),
                        records.clone(),
                    ],
                ));
            }
        }
        rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        out.extend(rows.into_iter().take(per_service).map(|(_, r)| r));
    }
    out
}

/// Keeps provider zones and the sites ranked up to `ranked`.
fn ranked_only(obs: Vec<blastmap_core::Observation>, ranked: Option<u32>) -> Vec<blastmap_core::Observation> {
    match ranked {
        None => obs,
        Some(n) => obs
            .into_iter()
            .filter(|o| !matches!(o.subject, blastmap_core::Subject::Site { .. }) || o.rank.is_some_and(|r| r <= n))
            .collect(),
    }
}

fn main() -> std::process::ExitCode {
    match run(Cli::parse()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe) => {
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e:#}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Measure {
            list,
            list_id,
            top,
            after,
            asn,
            asn_id,
            out,
            resolver,
            also_resolver,
            qps,
            concurrency,
            tls,
            vantage,
            opt_out,
        } => {
            let opt = match std::fs::read_to_string(&opt_out) {
                Ok(t) => read_opt_out(&t),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Err(e) => return Err(e).with_context(|| format!("reading {}", opt_out.display())),
            };
            let file = std::fs::File::open(&list).with_context(|| format!("opening {}", list.display()))?;
            let mut targets = read_list(BufReader::new(file), top, &opt)?;
            targets.retain(|t| t.rank > after);
            if targets.is_empty() {
                bail!("{} has no entries", list.display());
            }
            let asn_table = AsnTable::open(&asn)?;
            eprintln!(
                "{} sites, {} AS ranges, resolver {resolver}, {qps} q/s{}",
                targets.len(),
                asn_table.len(),
                if tls { ", with TLS" } else { "" }
            );
            let collector = Arc::new(Collector {
                doh: Doh::new(&resolver, qps, &blastmap_collect::user_agent())?,
                also: also_resolver
                    .iter()
                    .map(|r| Doh::new(r, qps, &blastmap_collect::user_agent()))
                    .collect::<anyhow::Result<_>>()?,
                asn: asn_table,
                catalog: Catalog::builtin(),
                tls: tls.then(blastmap_collect::tls::connector),
                tls_timeout: Duration::from_secs(8),
            });
            let runtime = tokio::runtime::Runtime::new()?;
            let settings = Run { list: list_id, top, first_rank: after + 1, vantage, asn_table: asn_id, concurrency };
            let m = runtime.block_on(blastmap_collect::run(collector, targets, settings, &out))?;
            out!(
                "snapshot {}: {} sites, {} provider zones, {} with lookup errors",
                out.display(),
                m.sites,
                m.provider_zones,
                m.errors
            );
        }
        Command::Radius { snapshot, provider, service, all, json } => {
            let (_, obs) = load(&snapshot)?;
            let services = service
                .iter()
                .map(|s| match Service::parse(s) {
                    Some(v) if v.is_availability() => Ok(v),
                    Some(_) => bail!("a CA outage does not take sites down; see `concentration --service ca`"),
                    None => bail!("unknown service {s:?} (dns, cdn, hosting)"),
                })
                .collect::<Result<Vec<_>>>()?;
            let g = Graph::new(&obs, Catalog::builtin().zone_roles());
            let r = g.blast_radius(&Outage { provider: provider.clone(), services });
            if json {
                out!("{}", serde_json::to_string_pretty(&r)?);
                return Ok(());
            }
            let pct = 100.0 * r.affected.len() as f64 / r.sites.max(1) as f64;
            out!(
                "{provider} down: {} of {} sites fail ({pct:.1}%); {} only through another provider, {} on the provider's own infrastructure",
                r.affected.len(),
                r.sites,
                r.indirect(),
                r.own()
            );
            for c in &r.cascade {
                let what: Vec<&str> = c.services.iter().map(|s| s.as_str()).collect();
                out!(
                    "  cascade: {} {} fails ({} of {} via {})",
                    c.provider,
                    what.join("+"),
                    c.service.as_str(),
                    c.zone,
                    c.through.join("+")
                );
            }
            let shown = if all { r.affected.len() } else { r.affected.len().min(20) };
            for a in &r.affected[..shown] {
                let rank = a.rank.map(|r| format!("#{r}")).unwrap_or_default();
                out!("  {rank:>7} {:<40} {} via {}", a.site, a.service.as_str(), a.through.join("+"));
            }
            if shown < r.affected.len() {
                out!("  … {} more (--all)", r.affected.len() - shown);
            }
        }
        Command::Explain { snapshot, site } => {
            let (_, obs) = load(&snapshot)?;
            let g = Graph::new(&obs, Catalog::builtin().zone_roles());
            let site = blastmap_core::host::normalise(&site);
            let Some(uses) = g.site_uses(&site) else { bail!("{site} is not in this snapshot") };
            out!("{site}");
            for (service, list) in uses {
                out!("  {:<8} {:?}", service.as_str(), dependence(list));
                for u in list {
                    out!("           {} ({:?}) ← {}", u.provider, u.party, u.evidence.join(", "));
                }
            }
            let spof = g.single_points_of_failure(&site).unwrap_or_default();
            if spof.is_empty() {
                out!("  no single provider takes it down");
            } else {
                out!("  single points of failure:");
                for s in spof {
                    out!("    {}: {}", s.provider, s.describe());
                }
            }
        }
        Command::Concentration { snapshot, service, limit, ranked, json } => {
            let Some(service) = Service::parse(&service) else { bail!("unknown service {service:?}") };
            let (_, obs) = load(&snapshot)?;
            let obs = ranked_only(obs, ranked);
            let c = Graph::new(&obs, Catalog::builtin().zone_roles()).concentration(service);
            if json {
                out!("{}", serde_json::to_string_pretty(&c)?);
                return Ok(());
            }
            out!(
                "{}: {} of {} sites attributed; {} depend on a single third party; HHI {:.0}",
                service.as_str(),
                c.with_service,
                c.sites,
                c.critical_sites,
                c.hhi
            );
            out!("  {:<34} {:>7} {:>9} {:>8}", "provider", "share", "sites", "critical");
            for p in c.providers.iter().take(limit) {
                out!("  {:<34} {:>6.1}% {:>9} {:>8}", p.provider, p.share * 100.0, p.sites, p.critical);
            }
        }
        Command::Report { snapshot, top, ranked, json } => {
            let (mut m, obs) = load(&snapshot)?;
            let obs = ranked_only(obs, ranked);
            if let Some(r) = ranked {
                m.top = m.top.min(r);
            }
            let r = blastmap_core::report::report(&obs, &Catalog::builtin().zone_roles(), top);
            if json {
                out!("{}", serde_json::to_string_pretty(&r)?);
            } else {
                out!("{}", r.to_markdown(&m));
            }
        }
        Command::Sample { snapshot, per_service, seed, out: path } => {
            let (m, obs) = load(&snapshot)?;
            let rows = sample(&obs, per_service, seed);
            let field = |v: &str| {
                if v.contains([',', '"', '\n']) { format!("\"{}\"", v.replace('"', "\"\"")) } else { v.to_owned() }
            };
            let mut csv = String::from("service,rank,site,provider,party,dependence,evidence,records,verdict,note\n");
            for r in &rows {
                csv.push_str(&r.iter().map(|c| field(c)).collect::<Vec<_>>().join(","));
                csv.push_str(",,\n");
            }
            std::fs::write(&path, csv).with_context(|| format!("writing {}", path.display()))?;
            out!(
                "{} attributions from {} ({}) in {} (seed {seed}); fill in verdict: correct / wrong / unclear",
                rows.len(),
                snapshot.display(),
                m.finished_at,
                path.display()
            );
        }
        Command::Diff { before, after, limit, json } => {
            let (mb, ob) = load(&before)?;
            let (ma, oa) = load(&after)?;
            let d = blastmap_core::diff::diff(&ob, &oa, &Catalog::builtin().zone_roles());
            if json {
                out!("{}", serde_json::to_string_pretty(&d)?);
                return Ok(());
            }
            out!("{} ({}) → {} ({})", mb.finished_at, mb.list, ma.finished_at, ma.list);
            out!(
                "sites: {} → {}; {} in both, {} new to the list, {} left it",
                d.sites_before,
                d.sites_after,
                d.common,
                d.added.len(),
                d.removed.len()
            );
            out!(
                "{} provider changes; {} created a single point of failure, {} removed one, {} moved one to another provider",
                d.changes.len(),
                d.became_critical,
                d.stopped_being_critical,
                d.critical_moved
            );
            if !d.radius.is_empty() {
                out!("blast radius:");
                for r in d.radius.iter().take(limit) {
                    out!(
                        "  {:<34} {:>5} → {:<5} ({:+.1} points)",
                        r.provider,
                        r.before,
                        r.after,
                        100.0 * (r.share_after - r.share_before)
                    );
                }
            }
            if !d.changes.is_empty() {
                out!("changes:");
                for c in d.changes.iter().take(limit) {
                    let rank = c.rank.map(|r| format!("#{r}")).unwrap_or_default();
                    out!(
                        "  {rank:>7} {:<32} {:<8} {} → {} ({:?} → {:?})",
                        c.site,
                        c.service.as_str(),
                        if c.before.is_empty() { "-".into() } else { c.before.join("+") },
                        if c.after.is_empty() { "-".into() } else { c.after.join("+") },
                        c.dependence_before,
                        c.dependence_after
                    );
                }
                if d.changes.len() > limit {
                    out!("  … {} more (--limit)", d.changes.len() - limit);
                }
            }
        }
        Command::Merge { out: dir, parts } => {
            let loaded = parts.iter().map(|p| read_snapshot(p)).collect::<Result<Vec<_>>>()?;
            let (m, obs) = blastmap_core::model::merge(loaded).map_err(anyhow::Error::msg)?;
            std::fs::create_dir_all(&dir)?;
            let mut text = String::new();
            for o in &obs {
                text.push_str(&serde_json::to_string(o)?);
                text.push('\n');
            }
            std::fs::write(dir.join("observations.jsonl"), text)?;
            std::fs::write(dir.join("manifest.json"), serde_json::to_string_pretty(&m)? + "\n")?;
            out!(
                "merged {} parts: {} sites (ranks 1–{}), {} provider zones",
                parts.len(),
                m.sites,
                m.top,
                m.provider_zones
            );
        }
        Command::Reattribute { snapshot, out } => {
            let (mut manifest, mut obs) = read_snapshot(&snapshot)?;
            let catalog = Catalog::builtin();
            for o in &mut obs {
                o.uses = classify(&o.subject, &o.raw, &catalog);
            }
            manifest.catalog = catalog.fingerprint().to_owned();
            std::fs::create_dir_all(&out)?;
            let mut text = String::new();
            for o in &obs {
                text.push_str(&serde_json::to_string(o)?);
                text.push('\n');
            }
            std::fs::write(out.join("observations.jsonl"), text)?;
            std::fs::write(out.join("manifest.json"), serde_json::to_string_pretty(&manifest)? + "\n")?;
            out!("re-attributed {} observations with catalogue {}", obs.len(), manifest.catalog);
        }
        Command::Catalog => {
            let c = Catalog::builtin();
            out!("{} providers, {} infrastructure zones, {}", c.providers().len(), c.zones().len(), c.fingerprint());
            for p in c.providers() {
                let mut what = Vec::new();
                if !p.dns.is_empty() {
                    what.push("dns");
                }
                if !p.cdn_cname.is_empty() || !p.cdn_asn.is_empty() {
                    what.push("cdn");
                }
                if !p.hosting_asn.is_empty() {
                    what.push("hosting");
                }
                if !p.ca_org.is_empty() {
                    what.push("ca");
                }
                out!("  {:<14} {:<32} {}", p.id, p.name, what.join(" "));
            }
        }
    }
    Ok(())
}
