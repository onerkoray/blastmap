//! End-to-end tests of the analysis commands on a small synthetic snapshot.
//! (Measurement itself needs the network and is exercised by the scheduled
//! workflow, not here.)

use std::path::Path;
use std::process::Command;

use blastmap_core::{Catalog, Manifest, Observation, Raw, Subject, classify};

fn write_snapshot(dir: &Path, catalog_fingerprint: &str) {
    let catalog = Catalog::builtin();
    let mut lines = String::new();
    let mut add = |subject: Subject, rank: Option<u32>, raw: Raw| {
        let uses = classify(&subject, &raw, &catalog);
        let o = Observation { subject, rank, raw, uses, errors: vec![] };
        lines.push_str(&serde_json::to_string(&o).unwrap());
        lines.push('\n');
    };
    let site = |d: &str| Subject::Site { domain: d.into() };
    add(
        site("only-cloudflare.example"),
        Some(1),
        Raw { ns: vec!["kate.ns.cloudflare.com".into()], asns: vec![Some(13335)], ..Raw::default() },
    );
    add(
        site("two-dns.example"),
        Some(2),
        Raw { ns: vec!["kate.ns.cloudflare.com".into(), "dns1.p01.nsone.net".into()], ..Raw::default() },
    );
    add(
        site("on-a-small-dns.example"),
        Some(3),
        Raw { ns: vec!["ns1.smalldns.net".into()], issuer_org: Some("Let's Encrypt".into()), ..Raw::default() },
    );
    add(site("aws.example"), Some(4), Raw { ns: vec!["ns-1.awsdns-01.org".into()], ..Raw::default() });
    // DigitalOcean's DNS zone on Cloudflare: its DNS customers fail with Cloudflare.
    add(site("droplet.example"), Some(5), Raw { ns: vec!["ns1.digitalocean.com".into()], ..Raw::default() });
    add(
        Subject::Provider { id: "digitalocean".into(), zone: "digitalocean.com".into() },
        None,
        Raw { ns: vec!["bob.ns.cloudflare.com".into()], ..Raw::default() },
    );
    std::fs::write(dir.join("observations.jsonl"), lines).unwrap();
    let m = Manifest {
        schema_version: blastmap_core::model::SCHEMA_VERSION,
        tool_version: "test".into(),
        started_at: "2026-12-09T00:00:00Z".into(),
        finished_at: "2026-12-09T00:01:00Z".into(),
        list: "test".into(),
        top: 5,
        first_rank: 1,
        resolver: "none".into(),
        asn_table: "none".into(),
        tls: false,
        catalog: catalog_fingerprint.into(),
        vantage: "test".into(),
        sites: 5,
        provider_zones: 1,
        errors: 0,
    };
    std::fs::write(dir.join("manifest.json"), serde_json::to_string(&m).unwrap()).unwrap();
}

fn blastmap(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_blastmap")).args(args).output().unwrap();
    (out.status.success(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

#[test]
fn radius_explain_concentration() {
    let dir = tempfile::tempdir().unwrap();
    write_snapshot(dir.path(), Catalog::builtin().fingerprint());
    let snap = dir.path().to_str().unwrap();

    let (ok, out, err) = blastmap(&["radius", snap, "cloudflare"]);
    assert!(ok, "{err}");
    assert!(out.starts_with("cloudflare down: 2 of 5 sites fail (40.0%); 1 only through another provider"), "{out}");
    assert!(out.contains("cascade: digitalocean dns fails (dns of digitalocean.com via cloudflare)"), "{out}");
    assert!(out.contains("only-cloudflare.example") && out.contains("droplet.example"), "{out}");
    assert!(!out.contains("two-dns.example"), "redundant DNS survives: {out}");
    assert!(err.is_empty(), "no catalogue note expected: {err}");

    let (ok, out, _) = blastmap(&["radius", snap, "cloudflare", "--json"]);
    assert!(ok);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["affected"].as_array().unwrap().len(), 2);

    let (ok, out, _) = blastmap(&["radius", snap, "zone:smalldns.net"]);
    assert!(ok);
    assert!(out.contains("on-a-small-dns.example"), "{out}");

    let (ok, out, err) = blastmap(&["explain", snap, "droplet.example"]);
    assert!(ok, "{err}");
    assert!(out.contains("digitalocean (Third) ← ns1.digitalocean.com"), "{out}");
    assert!(out.contains("cloudflare: dns via digitalocean; digitalocean dns fails"), "{out}");

    let (ok, out, _) = blastmap(&["concentration", snap, "--service", "dns"]);
    assert!(ok);
    assert!(out.starts_with("dns: 5 of 5 sites attributed; 4 depend on a single third party"), "{out}");
    let (ok, out, _) = blastmap(&["concentration", snap, "--service", "dns", "--ranked", "2"]);
    assert!(ok);
    assert!(out.starts_with("dns: 2 of 2 sites attributed"), "{out}");

    let (ok, _, err) = blastmap(&["radius", snap, "cloudflare", "--service", "ca"]);
    assert!(!ok && err.contains("CA outage"), "{err}");
}

#[test]
fn reattribute_updates_the_catalogue_fingerprint() {
    let dir = tempfile::tempdir().unwrap();
    write_snapshot(dir.path(), "fnv1a:old");
    let snap = dir.path().to_str().unwrap();
    let (_, _, err) = blastmap(&["radius", snap, "cloudflare"]);
    assert!(err.contains("blastmap reattribute"), "{err}");

    let out_dir = dir.path().join("new");
    let (ok, out, err) = blastmap(&["reattribute", snap, "--out", out_dir.to_str().unwrap()]);
    assert!(ok, "{err}");
    assert!(out.contains("re-attributed 6 observations"), "{out}");
    let (_, _, err) = blastmap(&["radius", out_dir.to_str().unwrap(), "cloudflare"]);
    assert!(err.is_empty(), "{err}");
}

#[test]
fn catalogue_summary() {
    let (ok, out, _) = blastmap(&["catalog"]);
    assert!(ok);
    assert!(out.contains("cloudflare") && out.contains("dns cdn"), "{out}");
}

#[test]
fn diff_two_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    write_snapshot(&a, Catalog::builtin().fingerprint());
    write_snapshot(&b, Catalog::builtin().fingerprint());
    // Same snapshot: nothing changed.
    let (ok, out, err) = blastmap(&["diff", a.to_str().unwrap(), b.to_str().unwrap()]);
    assert!(ok, "{err}");
    assert!(out.contains("0 provider changes"), "{out}");
    // Move only-cloudflare.example to Route 53 in the second.
    let text = std::fs::read_to_string(b.join("observations.jsonl")).unwrap();
    let moved = text.replacen(
        r#""provider":"cloudflare","party":"third","evidence":["kate.ns.cloudflare.com"]"#,
        r#""provider":"amazon","party":"third","evidence":["ns-1.awsdns-01.org"]"#,
        1,
    );
    assert_ne!(moved, text);
    std::fs::write(b.join("observations.jsonl"), moved).unwrap();
    let (ok, out, _) = blastmap(&["diff", a.to_str().unwrap(), b.to_str().unwrap()]);
    assert!(ok);
    assert!(out.contains("1 provider changes"), "{out}");
    assert!(out.contains("only-cloudflare.example") && out.contains("cloudflare → amazon"), "{out}");
    assert!(out.contains("blast radius:"), "{out}");
}

#[test]
fn sample_sheet() {
    let dir = tempfile::tempdir().unwrap();
    write_snapshot(dir.path(), Catalog::builtin().fingerprint());
    let sheet = dir.path().join("s.csv");
    let (ok, out, err) =
        blastmap(&["sample", dir.path().to_str().unwrap(), "--per-service", "2", "--out", sheet.to_str().unwrap()]);
    assert!(ok, "{err}");
    assert!(out.starts_with("4 attributions"), "{out}"); // 2 dns, 1 cdn, 1 ca
    let csv = std::fs::read_to_string(&sheet).unwrap();
    assert!(csv.starts_with("service,rank,site,provider,party,dependence,evidence,records,verdict,note\n"));
    assert!(csv.contains(",NS kate.ns.cloudflare.com,") || csv.contains("NS "), "{csv}");
    let again = std::fs::read_to_string(&sheet).unwrap();
    assert_eq!(csv, again);
}

#[test]
fn merge_parts() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    for (d, first, top) in [(&a, 1, 3), (&b, 4, 5)] {
        std::fs::create_dir_all(d).unwrap();
        write_snapshot(d, Catalog::builtin().fingerprint());
        // Keep only this part's ranks, and mark the range.
        let text = std::fs::read_to_string(d.join("observations.jsonl")).unwrap();
        let kept: String = text
            .lines()
            .filter(|l| {
                let o: blastmap_core::Observation = serde_json::from_str(l).unwrap();
                o.rank.is_none_or(|r| r >= first && r <= top)
            })
            .map(|l| format!("{l}\n"))
            .collect();
        std::fs::write(d.join("observations.jsonl"), kept).unwrap();
        let mut m: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(d.join("manifest.json")).unwrap()).unwrap();
        m["first_rank"] = first.into();
        m["top"] = top.into();
        std::fs::write(d.join("manifest.json"), m.to_string()).unwrap();
    }
    let out = dir.path().join("all");
    let (ok, text, err) =
        blastmap(&["merge", "--out", out.to_str().unwrap(), b.to_str().unwrap(), a.to_str().unwrap()]);
    assert!(ok, "{err}");
    assert_eq!(text, "merged 2 parts: 5 sites (ranks 1–5), 1 provider zones\n");
    let (ok, text, _) = blastmap(&["radius", out.to_str().unwrap(), "cloudflare"]);
    assert!(ok && text.starts_with("cloudflare down: 2 of 5 sites fail"), "{text}");
    // A gap in the ranks is refused.
    let (ok, _, err) = blastmap(&["merge", "--out", dir.path().join("x").to_str().unwrap(), b.to_str().unwrap()]);
    assert!(!ok && err.contains("consecutive"), "{err}");
}
