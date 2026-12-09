//! IP-to-AS lookup from the tables iptoasn.com publishes
//! (`ip2asn-combined.tsv.gz`), built from public BGP data.
//!
//! A local table instead of an online lookup service keeps measurement
//! reproducible: the manifest names the table's date, and the same table
//! always gives the same answer.

use std::io::{BufRead, BufReader, Read};
use std::net::IpAddr;
use std::path::Path;

use anyhow::{Context, Result, bail};

/// Sorted, non-overlapping ranges of origin AS numbers.
#[derive(Debug, Default)]
pub struct AsnTable {
    v4: Vec<(u32, u32, u32)>,
    v6: Vec<(u128, u128, u32)>,
}

impl AsnTable {
    /// Reads a `.tsv` or `.tsv.gz` file.
    pub fn open(path: &Path) -> Result<AsnTable> {
        let file = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let reader: Box<dyn Read> = if path.extension().is_some_and(|e| e == "gz") {
            Box::new(flate2::read::GzDecoder::new(file))
        } else {
            Box::new(file)
        };
        AsnTable::read(BufReader::new(reader))
    }

    /// Reads tab-separated `start end asn country description` lines.
    /// AS 0 ("not routed") ranges are skipped.
    pub fn read(reader: impl BufRead) -> Result<AsnTable> {
        let mut t = AsnTable::default();
        for (n, line) in reader.lines().enumerate() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let mut f = line.split('\t');
            let (Some(a), Some(b), Some(asn)) = (f.next(), f.next(), f.next()) else {
                bail!("line {}: expected at least three tab-separated fields", n + 1);
            };
            let asn: u32 = asn.trim().parse().with_context(|| format!("line {}: AS number", n + 1))?;
            if asn == 0 {
                continue;
            }
            let a: IpAddr = a.parse().with_context(|| format!("line {}: start address", n + 1))?;
            let b: IpAddr = b.parse().with_context(|| format!("line {}: end address", n + 1))?;
            match (a, b) {
                (IpAddr::V4(a), IpAddr::V4(b)) => t.v4.push((a.into(), b.into(), asn)),
                (IpAddr::V6(a), IpAddr::V6(b)) => t.v6.push((a.into(), b.into(), asn)),
                _ => bail!("line {}: range mixes IPv4 and IPv6", n + 1),
            }
        }
        t.v4.sort_unstable();
        t.v6.sort_unstable();
        Ok(t)
    }

    pub fn len(&self) -> usize {
        self.v4.len() + self.v6.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The origin AS of an address, if routed.
    pub fn lookup(&self, ip: IpAddr) -> Option<u32> {
        fn find<T: Ord + Copy>(ranges: &[(T, T, u32)], x: T) -> Option<u32> {
            let i = ranges.partition_point(|r| r.0 <= x);
            let r = ranges.get(i.checked_sub(1)?)?;
            (x <= r.1).then_some(r.2)
        }
        match ip {
            IpAddr::V4(v) => find(&self.v4, u32::from(v)),
            IpAddr::V6(v) => find(&self.v6, u128::from(v)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "1.0.0.0\t1.0.0.255\t13335\tUS\tCLOUDFLARENET\n\
        1.0.1.0\t1.0.3.255\t0\tNone\tNot routed\n\
        18.0.0.0\t18.0.255.255\t16509\tUS\tAMAZON-02\n\
        2606:4700::\t2606:4700:ffff:ffff:ffff:ffff:ffff:ffff\t13335\tUS\tCLOUDFLARENET\n";

    #[test]
    fn looks_up_both_families() {
        let t = AsnTable::read(SAMPLE.as_bytes()).unwrap();
        assert_eq!(t.len(), 3);
        assert_eq!(t.lookup("1.0.0.1".parse().unwrap()), Some(13335));
        assert_eq!(t.lookup("1.0.2.1".parse().unwrap()), None, "not routed");
        assert_eq!(t.lookup("18.0.12.1".parse().unwrap()), Some(16509));
        assert_eq!(t.lookup("0.0.0.1".parse().unwrap()), None);
        assert_eq!(t.lookup("2606:4700::6810:84e5".parse().unwrap()), Some(13335));
        assert_eq!(t.lookup("::1".parse().unwrap()), None);
    }

    #[test]
    fn rejects_malformed_lines() {
        assert!(AsnTable::read("1.0.0.0\t1.0.0.255\n".as_bytes()).is_err());
        assert!(AsnTable::read("1.0.0.0\t::1\t5\n".as_bytes()).is_err());
    }
}
