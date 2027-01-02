//! Real DKIM keypair generation for domain provisioning (F-023/F-035).
//!
//! Uses the system `openssl` CLI — ring cannot generate RSA keys and adding
//! an RSA crate for one call is not worth it. Returns the PEM private key,
//! the base64 public key for DNS, and the ready-to-publish DNS records.

use serde_json::{json, Value};
use std::io;
use std::path::Path;

use crate::stats::server_ip;

pub struct DkimKeypair {
    pub selector: String,
    pub public_key: String,
    pub private_key_pem: String,
    pub dns_records: Vec<Value>,
}

/// Format a DKIM TXT DNS record from the base64 public key.
pub fn dkim_dns_record(public_key: &str) -> String {
    format!("v=DKIM1; k=rsa; p={}", public_key)
}

/// Path where Rspamd expects the DKIM private key for a given domain and selector suffix.
/// Domain/selector values are interpolated into a filesystem path; reject
/// anything outside a strict DNS-label charset (GLM review, 2026-11-28:
/// path traversal via a crafted domain name).
fn validate_key_name_part(v: &str) -> io::Result<()> {
    let ok = !v.is_empty()
        && !v.contains("..")
        && !v.starts_with(['.', '-'])
        && !v.ends_with(['.', '-'])
        && v.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-');
    if ok {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid domain/selector for key path"))
    }
}

pub fn dkim_key_file_path(domain: &str, selector_suffix: &str) -> String {
    format!("/var/lib/rspamd/dkim/{}.{}.key", domain, selector_suffix)
}

/// Write the PEM private key to the Rspamd DKIM key file.
/// Caller must ensure the directory /var/lib/rspamd/dkim/ exists and is writable.
/// If the write fails, the caller should log the error and continue — domain
/// creation must not fail because of permissions (PM handles deploy-time setup).
///
/// The write is atomic: the PEM lands in a sibling temp file and is renamed
/// over the target, so a live signer either reads the old key or the new one,
/// never a half-written file. Never delete the old key before this returns Ok.
pub fn write_dkim_key_file(domain: &str, selector_suffix: &str, pem: &str) -> io::Result<()> {
    validate_key_name_part(domain)?;
    validate_key_name_part(selector_suffix)?;
    let path = dkim_key_file_path(domain, selector_suffix);
    let tmp = format!("{}.tmp.{}", path, std::process::id());
    std::fs::write(&tmp, pem)?;
    if let Err(e) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// Read the PEM private key for `domain`/`selector_suffix` from the Rspamd DKIM
/// dir. Validates the name parts so a crafted domain cannot escape the dir.
pub fn read_dkim_key_file(domain: &str, selector_suffix: &str) -> io::Result<String> {
    validate_key_name_part(domain)?;
    validate_key_name_part(selector_suffix)?;
    std::fs::read_to_string(dkim_key_file_path(domain, selector_suffix))
}

/// Delete the Rspamd DKIM key file for a given domain and selector suffix (best‑effort).
pub fn delete_dkim_key_file(domain: &str, selector_suffix: &str) -> io::Result<()> {
    validate_key_name_part(domain)?;
    validate_key_name_part(selector_suffix)?;
    let path = dkim_key_file_path(domain, selector_suffix);
    if Path::new(&path).exists() {
        std::fs::remove_file(&path)?;
    }
    Ok(())
}

/// Best-effort: remove every DKIM key file for `domain` in the Rspamd DKIM dir.
/// The exact selector (with its date suffix) is not persisted, so scan the dir.
pub fn delete_all_dkim_keys_for_domain(domain: &str) -> io::Result<()> {
    let dir = "/var/lib/rspamd/dkim";
    let prefix = format!("{}.", domain);
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(&prefix) && name.ends_with(".key") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    Ok(())
}

/// Derive the DKIM DNS public key (base64 of the raw RSA modulus+exponent) from
/// a PEM private key, via the system `openssl` CLI. Empty string on failure.
/// This is the same derivation the generator uses, so the published TXT record
/// always matches the key Rspamd signs with.
pub fn public_key_from_pem(pem: &str) -> String {
    if pem.is_empty() {
        return String::new();
    }
    std::process::Command::new("openssl")
        .args(["rsa", "-pubout", "-outform", "DER"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            use std::io::Write;
            c.stdin.as_mut().unwrap().write_all(pem.as_bytes())?;
            let out = c.wait_with_output()?;
            Ok(out)
        })
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            let der = o.stdout;
            // Strip the 24-byte RSA SubjectPublicKeyInfo header to get the
            // raw modulus+exponent blob that DKIM TXT records expect.
            let key = if der.len() > 24 && &der[..9] == [0x30, 0x82, 0x01, 0x22, 0x30, 0x0d, 0x06, 0x09, 0x2a] {
                der[24..].to_vec()
            } else {
                der
            };
            use base64::Engine;
            base64::engine::general_purpose::STANDARD.encode(key)
        })
        .unwrap_or_default()
}

/// Generate a 2048-bit RSA keypair for `domain` with `label` as selector.
/// DNS records include the DKIM TXT plus the standard MX/SPF/DMARC/CNAME set
/// so the caller can render the full "copy all" table.
pub fn generate_dkim_keypair(domain: &str, label: &str) -> DkimKeypair {
    let selector = format!("{}-{}", label, chrono::Utc::now().format("%y%m%d"));

    // Private key via openssl CLI.
    let pem = std::process::Command::new("openssl")
        .args(["genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();

    let public_key = public_key_from_pem(&pem);

    let dns_records = vec![
        json!({ "type": "MX", "host": "@", "value": format!("mail.{}", domain), "priority": 10 }),
        json!({ "type": "TXT", "host": "@", "value": format!("v=spf1 a mx ip4:{} -all", server_ip()) }),
        json!({ "type": "TXT", "host": format!("{}._domainkey.{}", selector, domain),
                "value": format!("v=DKIM1; k=rsa; p={}", public_key) }),
        json!({ "type": "TXT", "host": "_dmarc",
                "value": format!("v=DMARC1; p=quarantine; rua=mailto:postmaster@{}", domain) }),
        json!({ "type": "CNAME", "host": "autodiscover", "value": format!("mail.{}", domain) }),
        json!({ "type": "CNAME", "host": "autoconfig", "value": format!("mail.{}", domain) }),
    ];

    DkimKeypair {
        selector,
        public_key,
        private_key_pem: pem,
        dns_records,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dkim_dns_record_format() {
        let record = dkim_dns_record("MIIBIjANBggqK");
        assert_eq!(record, "v=DKIM1; k=rsa; p=MIIBIjANBggqK");
    }

    #[test]
    fn generate_dkim_keypair_dns_records_format() {
        let keypair = generate_dkim_keypair("example.com", "affinmail");
        assert!(!keypair.selector.is_empty());
        assert!(!keypair.public_key.is_empty());
        assert!(!keypair.private_key_pem.is_empty());
        assert!(keypair.dns_records.len() >= 6);

        let mx = keypair.dns_records.iter().find(|r| r["type"] == "MX").unwrap();
        assert_eq!(mx["host"], "@");
        assert_eq!(mx["value"], "mail.example.com");

        let spf = keypair.dns_records.iter().find(|r| r["type"] == "TXT" && r["host"] == "@").unwrap();
        let spf_val = spf["value"].as_str().unwrap();
        assert!(spf_val.starts_with("v=spf1 a mx ip4:"), "SPF missing ip4: {spf_val}");
        assert!(spf_val.contains(&crate::stats::server_ip()), "SPF missing SERVER_IP: {spf_val}");
        assert!(spf_val.ends_with("-all"), "SPF should end with -all: {spf_val}");

        let dkim = keypair.dns_records.iter().find(|r| r["type"] == "TXT" && r["host"].as_str().unwrap().contains("_domainkey")).unwrap();
        let dkim_host = dkim["host"].as_str().unwrap();
        assert!(dkim_host.ends_with(".example.com"), "DKIM host missing domain: {dkim_host}");
        let dkim_val = dkim["value"].as_str().unwrap();
        assert!(dkim_val.starts_with("v=DKIM1; k=rsa; p="));

        let dmarc = keypair.dns_records.iter().find(|r| r["type"] == "TXT" && r["host"] == "_dmarc").unwrap();
        let dmarc_val = dmarc["value"].as_str().unwrap();
        assert!(dmarc_val.starts_with("v=DMARC1; p=quarantine;"), "DMARC not quarantine: {dmarc_val}");
        assert!(dmarc_val.contains("rua=mailto:postmaster@example.com"), "DMARC missing rua: {dmarc_val}");
    }
}
