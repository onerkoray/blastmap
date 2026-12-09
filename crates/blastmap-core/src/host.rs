//! Host names: normalisation, registrable domains and the glob patterns the
//! provider catalogue uses.

/// Lower-cases a host name and removes the trailing root dot.
pub fn normalise(host: &str) -> String {
    host.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// The registrable domain ("eTLD+1") of a host under the ICANN section of
/// the Public Suffix List: `ns1.example.co.uk` → `example.co.uk`.
///
/// The list's private section is ignored on purpose. It names customer
/// namespaces inside a provider (`cloudfront.net`, `github.io`), which is the
/// right boundary for cookies but the wrong one here: `d1.cloudfront.net` is
/// infrastructure of the operator of `cloudfront.net`.
///
/// Returns `None` for a public suffix itself, a host under an unknown
/// top-level domain, or input that is not a host name.
pub fn registrable(host: &str) -> Option<String> {
    let host = normalise(host);
    if host.is_empty() || host.contains(['/', ' ', ':', '@']) || host.split('.').any(str::is_empty) {
        return None;
    }
    let labels: Vec<&str> = host.split('.').collect();
    let mut icann = 0usize;
    for k in 1..=labels.len() {
        let tail = labels[labels.len() - k..].join(".");
        let is_icann_suffix = psl::suffix(tail.as_bytes())
            .is_some_and(|s| s.as_bytes() == tail.as_bytes() && s.typ() == Some(psl::Type::Icann));
        if is_icann_suffix {
            icann = k;
        }
    }
    if icann == 0 || icann >= labels.len() {
        return None;
    }
    Some(labels[labels.len() - icann - 1..].join("."))
}

/// Matches a host against a catalogue pattern.
///
/// A pattern is a lower-case host name in which `*` stands for any run of
/// characters, dots included: `*.ns.cloudflare.com` matches
/// `kate.ns.cloudflare.com`, and `ns-*.awsdns-*` matches
/// `ns-1234.awsdns-15.co.uk`. Matching is anchored at both ends.
pub fn glob_match(pattern: &str, host: &str) -> bool {
    let p = pattern.as_bytes();
    let h = host.as_bytes();
    // Iterative wildcard matching with a single back-track point.
    let (mut pi, mut hi) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while hi < h.len() {
        if pi < p.len() && p[pi] == b'*' {
            star = Some(pi);
            pi += 1;
            mark = hi;
        } else if pi < p.len() && p[pi] == h[hi] {
            pi += 1;
            hi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            hi = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises() {
        assert_eq!(normalise(" Kate.NS.Cloudflare.com. "), "kate.ns.cloudflare.com");
    }

    #[test]
    fn registrable_domains() {
        assert_eq!(registrable("ns1.example.co.uk").as_deref(), Some("example.co.uk"));
        assert_eq!(registrable("d111111abcdef8.cloudfront.net.").as_deref(), Some("cloudfront.net"));
        assert_eq!(registrable("www.example.com").as_deref(), Some("example.com"));
        assert_eq!(registrable("co.uk"), None);
        assert_eq!(registrable(""), None);
        assert_eq!(registrable("http://x.com/"), None);
        // Private-section suffixes are not boundaries here.
        assert_eq!(registrable("site.github.io").as_deref(), Some("github.io"));
        assert_eq!(registrable("x.s3.amazonaws.com").as_deref(), Some("amazonaws.com"));
        assert_eq!(registrable("pki.goog").as_deref(), Some("pki.goog"));
        assert_eq!(registrable("printer.local"), None);
        assert_eq!(registrable("a..com"), None);
    }

    #[test]
    fn globs() {
        assert!(glob_match("*.ns.cloudflare.com", "kate.ns.cloudflare.com"));
        assert!(!glob_match("*.ns.cloudflare.com", "ns.cloudflare.com"));
        assert!(glob_match("ns-*.awsdns-*", "ns-1234.awsdns-15.co.uk"));
        assert!(!glob_match("ns-*.awsdns-*", "x.ns-1.awsdns-2.com"));
        assert!(glob_match("*.akamaiedge.net", "e1234.a.akamaiedge.net"));
        assert!(glob_match("cname.vercel-dns.com", "cname.vercel-dns.com"));
        assert!(!glob_match("cname.vercel-dns.com", "xcname.vercel-dns.com"));
        assert!(glob_match("*", "anything.example"));
    }
}
