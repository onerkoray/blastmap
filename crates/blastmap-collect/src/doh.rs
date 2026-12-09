//! DNS over HTTPS, JSON form (`application/dns-json`), as served by
//! Cloudflare (`https://cloudflare-dns.com/dns-query`) and Google
//! (`https://dns.google/resolve`).
//!
//! The JSON form is not an IETF standard but both public resolvers serve it
//! identically, it passes through HTTP proxies, and it keeps the collector
//! free of a DNS wire-format dependency. The resolver used is recorded in
//! every snapshot's manifest.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use tokio::sync::Mutex;
use tokio::time::Instant;

/// Record types the collector asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RType {
    A = 1,
    Ns = 2,
    Cname = 5,
    Soa = 6,
    Aaaa = 28,
}

impl RType {
    fn name(self) -> &'static str {
        match self {
            RType::A => "A",
            RType::Ns => "NS",
            RType::Cname => "CNAME",
            RType::Soa => "SOA",
            RType::Aaaa => "AAAA",
        }
    }
}

/// One answer record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub name: String,
    pub rtype: u16,
    pub data: String,
}

/// A parsed response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// DNS RCODE: 0 NOERROR, 2 SERVFAIL, 3 NXDOMAIN.
    pub status: u32,
    pub answer: Vec<Record>,
}

impl Response {
    pub fn data_of(&self, rtype: RType) -> impl Iterator<Item = &str> {
        self.answer.iter().filter(move |r| r.rtype == rtype as u16).map(|r| r.data.as_str())
    }
}

#[derive(Deserialize)]
struct Wire {
    #[serde(rename = "Status")]
    status: u32,
    #[serde(rename = "Answer", default)]
    answer: Vec<WireRecord>,
}

#[derive(Deserialize)]
struct WireRecord {
    name: String,
    #[serde(rename = "type")]
    rtype: u16,
    data: String,
}

/// Parses a `application/dns-json` body.
pub fn parse(body: &str) -> Result<Response> {
    let w: Wire = serde_json::from_str(body).context("not a DNS JSON response")?;
    Ok(Response {
        status: w.status,
        answer: w
            .answer
            .into_iter()
            .map(|r| Record {
                name: blastmap_core::host::normalise(&r.name),
                rtype: r.rtype,
                data: blastmap_core::host::normalise(r.data.trim_matches('"')),
            })
            .collect(),
    })
}

/// A rate-limited DoH client.
pub struct Doh {
    http: reqwest::Client,
    endpoint: String,
    gap: Duration,
    next: Mutex<Instant>,
}

impl Doh {
    /// `qps` caps queries per second across all tasks sharing the client.
    pub fn new(endpoint: &str, qps: u32, user_agent: &str) -> Result<Doh> {
        if !endpoint.starts_with("https://") {
            bail!("the DoH endpoint must be an https:// URL");
        }
        crate::tls::crypto();
        let http = reqwest::Client::builder()
            .user_agent(user_agent)
            .timeout(Duration::from_secs(10))
            .build()
            .context("building the HTTP client")?;
        Ok(Doh {
            http,
            endpoint: endpoint.to_owned(),
            gap: Duration::from_secs(1) / qps.max(1),
            next: Mutex::new(Instant::now()),
        })
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    async fn pace(&self) {
        let wait = {
            let mut next = self.next.lock().await;
            let now = Instant::now();
            let slot = (*next).max(now);
            *next = slot + self.gap;
            slot
        };
        tokio::time::sleep_until(wait).await;
    }

    /// Queries `name` for `rtype`, retrying once on a transport error or
    /// SERVFAIL.
    pub async fn query(&self, name: &str, rtype: RType) -> Result<Response> {
        let mut last = None;
        for _ in 0..2 {
            self.pace().await;
            let res = self
                .http
                .get(&self.endpoint)
                .query(&[("name", name), ("type", rtype.name())])
                .header("accept", "application/dns-json")
                .send()
                .await;
            match res {
                Ok(r) if r.status().is_success() => {
                    let body = r.text().await.context("reading the DoH response")?;
                    let parsed = parse(&body)?;
                    if parsed.status == 2 {
                        last = Some(anyhow::anyhow!("SERVFAIL for {name} {}", rtype.name()));
                        continue;
                    }
                    return Ok(parsed);
                }
                Ok(r) => last = Some(anyhow::anyhow!("HTTP {} for {name} {}", r.status(), rtype.name())),
                Err(e) => last = Some(anyhow::Error::new(e).context(format!("{name} {}", rtype.name()))),
            }
        }
        Err(last.expect("the loop ran"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_cname_chain() {
        let body = r#"{"Status":0,"TC":false,"RD":true,"RA":true,"AD":false,"CD":false,
            "Question":[{"name":"www.example.com","type":1}],
            "Answer":[{"name":"www.example.com.","type":5,"TTL":300,"data":"d111.cloudfront.net."},
                      {"name":"d111.cloudfront.net.","type":1,"TTL":60,"data":"18.0.0.1"}]}"#;
        let r = parse(body).unwrap();
        assert_eq!(r.status, 0);
        assert_eq!(r.data_of(RType::Cname).collect::<Vec<_>>(), ["d111.cloudfront.net"]);
        assert_eq!(r.data_of(RType::A).collect::<Vec<_>>(), ["18.0.0.1"]);
        assert_eq!(r.answer[0].name, "www.example.com");
    }

    #[test]
    fn parses_nxdomain_without_answer() {
        let r = parse(r#"{"Status":3,"Question":[{"name":"nope.example","type":2}]}"#).unwrap();
        assert_eq!(r.status, 3);
        assert!(r.answer.is_empty());
    }

    #[test]
    fn rejects_non_json() {
        assert!(parse("<html>").is_err());
        assert!(Doh::new("http://x", 10, "t").is_err());
    }
}
