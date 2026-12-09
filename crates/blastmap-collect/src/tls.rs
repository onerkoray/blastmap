//! Reads who issued a site's certificate.
//!
//! The collector completes a TLS handshake on port 443 with the site's name
//! as SNI, reads the leaf certificate's issuer organisation and closes the
//! connection. No HTTP request is sent. The certificate is *not* validated:
//! the question is who issued it, not whether to trust the site, and an
//! expired or mis-chained certificate still names its issuer.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use rustls::DigitallySignedStruct;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

#[derive(Debug)]
struct IssuerOnly(Arc<rustls::crypto::CryptoProvider>);

impl ServerCertVerifier for IssuerOnly {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// The rustls crypto provider used for every connection: *ring*, which
/// builds without a C toolchain on all three platforms. It lacks
/// post-quantum key exchange, which does not matter for reading DNS answers
/// from a public resolver or an issuer name.
pub fn crypto() -> Arc<rustls::crypto::CryptoProvider> {
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    // reqwest picks up the process default; installing twice is harmless.
    let _ = rustls::crypto::CryptoProvider::install_default((*provider).clone());
    provider
}

/// A reusable connector for [`issuer_org`].
pub fn connector() -> TlsConnector {
    let provider = crypto();
    let config = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .expect("ring supports the default protocol versions")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(IssuerOnly(provider)))
        .with_no_client_auth();
    TlsConnector::from(Arc::new(config))
}

/// What blastmap reads from a certificate.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CertInfo {
    /// Issuer organisation (O=), when the issuer has one.
    pub issuer_org: Option<String>,
    /// Registrable domains of the subject alternative names, sorted, at
    /// most 100.
    pub san_domains: Vec<String>,
}

/// Reads the certificate `host:443` presents.
pub async fn certificate(connector: &TlsConnector, host: &str, timeout: Duration) -> Result<CertInfo> {
    let name = ServerName::try_from(host.to_owned()).map_err(|_| anyhow!("{host} is not a valid server name"))?;
    let handshake = async {
        let tcp = TcpStream::connect((host, 443)).await.with_context(|| format!("connecting to {host}:443"))?;
        let tls = connector.connect(name, tcp).await.with_context(|| format!("TLS handshake with {host}"))?;
        let (_, session) = tls.get_ref();
        let leaf =
            session.peer_certificates().and_then(|c| c.first()).ok_or_else(|| anyhow!("{host}: no certificate"))?;
        cert_info(leaf.as_ref())
    };
    tokio::time::timeout(timeout, handshake).await.map_err(|_| anyhow!("TLS to {host} timed out"))?
}

/// Issuer organisation and SAN domains of a DER certificate.
pub fn cert_info(der: &[u8]) -> Result<CertInfo> {
    let (_, cert) = x509_parser::parse_x509_certificate(der).map_err(|e| anyhow!("unparsable certificate: {e}"))?;
    let issuer_org = cert.issuer().iter_organization().next().and_then(|o| o.as_str().ok()).map(str::to_owned);
    let mut san_domains: Vec<String> = Vec::new();
    if let Ok(Some(san)) = cert.subject_alternative_name() {
        for name in &san.value.general_names {
            if let x509_parser::extensions::GeneralName::DNSName(d) = name
                && let Some(r) = blastmap_core::host::registrable(d.trim_start_matches("*."))
            {
                san_domains.push(r);
            }
        }
    }
    san_domains.sort();
    san_domains.dedup();
    san_domains.truncate(100);
    Ok(CertInfo { issuer_org, san_domains })
}

/// The issuer organisation of a DER certificate.
pub fn issuer_org_of(der: &[u8]) -> Result<Option<String>> {
    Ok(cert_info(der)?.issuer_org)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_garbage_certificates() {
        assert!(issuer_org_of(b"not a certificate").is_err());
    }

    #[test]
    fn reads_the_issuer_organisation() {
        let mut params = rcgen::CertificateParams::new(vec!["example.test".into()]).unwrap();
        params.distinguished_name.push(rcgen::DnType::OrganizationName, "Example Trust Ltd");
        params.distinguished_name.push(rcgen::DnType::CommonName, "Example Issuing CA");
        let key = rcgen::KeyPair::generate().unwrap();
        let cert = params.self_signed(&key).unwrap();
        assert_eq!(issuer_org_of(cert.der()).unwrap().as_deref(), Some("Example Trust Ltd"));

        let bare = rcgen::CertificateParams::new(vec!["x.test".into()]).unwrap().self_signed(&key).unwrap();
        assert_eq!(issuer_org_of(bare.der()).unwrap(), None);

        let sans = rcgen::CertificateParams::new(vec![
            "www.twitter.com".into(),
            "*.twimg.com".into(),
            "x.com".into(),
            "api.x.com".into(),
        ])
        .unwrap()
        .self_signed(&key)
        .unwrap();
        assert_eq!(cert_info(sans.der()).unwrap().san_domains, ["twimg.com", "twitter.com", "x.com"]);
    }

    #[test]
    fn builds_a_connector() {
        let _ = connector();
    }
}
