//! The web service certificate: a self-signed one made on first start (no openssl needed),
//! replaceable with an uploaded certificate and key.

use super::config::{fix_owner, host_ips, hostname, write_private, WebConfig};
use anyhow::{anyhow, bail, Context, Result};
use chrono::{Datelike, Duration, Utc};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Serialize, Clone, Default)]
pub struct CertInfo {
    pub subject: String,
    pub issuer: String,
    pub not_before: String,
    pub not_after: String,
    pub days_left: i64,
    pub names: Vec<String>,
    pub sha256: String,
    pub self_signed: bool,
    pub is_ca: bool,
}

fn rfc3339(t: &x509_parser::time::ASN1Time) -> (String, i64) {
    let ts = t.timestamp();
    let s = chrono::DateTime::<Utc>::from_timestamp(ts, 0).map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string()).unwrap_or_default();
    (s, ts)
}

pub fn info_der(der: &[u8]) -> Result<CertInfo> {
    let (_, c) = x509_parser::parse_x509_certificate(der).map_err(|e| anyhow!("not a valid X.509 certificate: {e}"))?;
    let (nb, _) = rfc3339(&c.validity().not_before);
    let (na, na_ts) = rfc3339(&c.validity().not_after);
    let mut names = Vec::new();
    if let Ok(Some(san)) = c.subject_alternative_name() {
        for n in &san.value.general_names {
            match n {
                x509_parser::extensions::GeneralName::DNSName(d) => names.push(d.to_string()),
                x509_parser::extensions::GeneralName::IPAddress(b) => {
                    if b.len() == 4 {
                        names.push(std::net::Ipv4Addr::new(b[0], b[1], b[2], b[3]).to_string());
                    } else if b.len() == 16 {
                        let mut a = [0u8; 16];
                        a.copy_from_slice(b);
                        names.push(std::net::Ipv6Addr::from(a).to_string());
                    }
                }
                _ => {}
            }
        }
    }
    let is_ca = c.basic_constraints().ok().flatten().map(|b| b.value.ca).unwrap_or(false);
    Ok(CertInfo {
        subject: c.subject().to_string(),
        issuer: c.issuer().to_string(),
        not_before: nb,
        not_after: na,
        days_left: (na_ts - Utc::now().timestamp()).div_euclid(86_400),
        names,
        sha256: Sha256::digest(der).iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":"),
        self_signed: c.subject() == c.issuer(),
        is_ca,
    })
}

pub fn certs_from_pem(pem: &[u8]) -> Result<Vec<CertificateDer<'static>>> {
    let certs: Vec<CertificateDer<'static>> =
        CertificateDer::pem_slice_iter(pem).collect::<Result<_, _>>().map_err(|e| anyhow!("cannot read the PEM file: {e:?}"))?;
    if certs.is_empty() {
        bail!("no certificate found (expected -----BEGIN CERTIFICATE-----)");
    }
    Ok(certs)
}

/// Checks that the certificate chain and key belong together and can serve TLS.
pub fn validate_pair(cert_pem: &[u8], key_pem: &[u8]) -> Result<CertInfo> {
    let certs = certs_from_pem(cert_pem)?;
    let key = PrivateKeyDer::from_pem_slice(key_pem).map_err(|_| anyhow!("no private key found (PKCS#8, PKCS#1 RSA or SEC1 EC key in PEM form; it must not be encrypted)"))?;
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    rustls::sign::CertifiedKey::from_der(certs.clone(), key, &provider).map_err(|e| anyhow!("the private key does not match the certificate or is not supported: {e}"))?;
    let info = info_der(&certs[0])?;
    if info.days_left < 0 {
        bail!("the certificate expired on {}", info.not_after);
    }
    Ok(info)
}

/// Creates a self-signed certificate for this host (825 days, like the VEAT appliance).
pub fn self_signed(extra_names: &[String]) -> Result<(String, String)> {
    let host = hostname();
    let mut names: Vec<String> = vec![host.clone()];
    if let Some(short) = host.split('.').next()
        && short != host
    {
        names.push(short.to_string());
    }
    names.push("localhost".into());
    names.push("127.0.0.1".into());
    for ip in host_ips() {
        names.push(ip.to_string());
    }
    for n in extra_names {
        let n = n.trim();
        if !n.is_empty() {
            names.push(n.to_string());
        }
    }
    let mut seen = std::collections::HashSet::new();
    names.retain(|n| seen.insert(n.to_ascii_lowercase()));
    let mut p = rcgen::CertificateParams::new(names).context("invalid certificate name")?;
    let mut dn = rcgen::DistinguishedName::new();
    dn.push(rcgen::DnType::CommonName, host);
    dn.push(rcgen::DnType::OrganizationName, "VEAT Collector");
    p.distinguished_name = dn;
    let start = Utc::now() - Duration::days(1);
    let end = Utc::now() + Duration::days(825);
    p.not_before = rcgen::date_time_ymd(start.year(), start.month() as u8, start.day() as u8);
    p.not_after = rcgen::date_time_ymd(end.year(), end.month() as u8, end.day() as u8);
    p.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
    p.key_usages = vec![rcgen::KeyUsagePurpose::DigitalSignature, rcgen::KeyUsagePurpose::KeyEncipherment];
    let kp = rcgen::KeyPair::generate().context("cannot create a key")?;
    let cert = p.self_signed(&kp).context("cannot sign the certificate")?;
    Ok((cert.pem(), kp.serialize_pem()))
}

pub fn install(cfg: &WebConfig, cert_pem: &[u8], key_pem: &[u8]) -> Result<()> {
    write_private(&cfg.tls_key, key_pem, 0o600, &cfg.data)?;
    write_private(&cfg.tls_cert, cert_pem, 0o644, &cfg.data)?;
    if let Some(p) = cfg.tls_cert.parent() {
        fix_owner(p, &cfg.data);
    }
    Ok(())
}

/// Makes sure a usable certificate exists; creates a self-signed one when none does.
pub fn ensure(cfg: &WebConfig, force: bool, extra: &[String]) -> Result<(bool, CertInfo)> {
    if !force
        && let (Ok(c), Ok(k)) = (std::fs::read(&cfg.tls_cert), std::fs::read(&cfg.tls_key))
    {
        return Ok((false, validate_pair(&c, &k).with_context(|| format!("{} / {}", cfg.tls_cert.display(), cfg.tls_key.display()))?));
    }
    let (c, k) = self_signed(extra)?;
    install(cfg, c.as_bytes(), k.as_bytes())?;
    Ok((true, validate_pair(c.as_bytes(), k.as_bytes())?))
}

pub fn current(cfg: &WebConfig) -> Result<CertInfo> {
    let c = std::fs::read(&cfg.tls_cert).with_context(|| format!("cannot read {}", cfg.tls_cert.display()))?;
    info_der(&certs_from_pem(&c)?[0])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn self_signed_roundtrip() {
        let (c, k) = self_signed(&["veat.example.local".into(), "10.1.2.3".into()]).unwrap();
        let i = validate_pair(c.as_bytes(), k.as_bytes()).unwrap();
        assert!(i.self_signed && i.days_left > 800);
        assert!(i.names.iter().any(|n| n == "veat.example.local") && i.names.iter().any(|n| n == "10.1.2.3"));
        let (c2, _) = self_signed(&[]).unwrap();
        assert!(validate_pair(c2.as_bytes(), k.as_bytes()).is_err(), "mismatched key must be refused");
    }
}
