use crate::{CertificateInfo, SignResult};

#[cfg(target_os = "macos")]
use crate::cms_builder;
#[cfg(target_os = "macos")]
use crate::{CertificateSource, SignError};
#[cfg(target_os = "macos")]
use base64::Engine;
#[cfg(target_os = "macos")]
use std::collections::{HashMap, HashSet};
#[cfg(target_os = "macos")]
use std::process::Command;

/// List signing identities available in the macOS Keychain (including CryptoTokenKit CAC/PIV tokens).
/// Returns an empty list on non-macOS platforms.
pub fn list_keychain_identities() -> SignResult<Vec<CertificateInfo>> {
    #[cfg(target_os = "macos")]
    {
        list_macos_keychain_identities()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(Vec::new())
    }
}

#[cfg(target_os = "macos")]
fn list_macos_keychain_identities() -> SignResult<Vec<CertificateInfo>> {
    // 1. Query valid signing identities (all policies + codesigning)
    let mut identities: Vec<(String, String)> = Vec::new();
    let mut seen_hashes: HashSet<String> = HashSet::new();

    for args in [&["find-identity", "-v"][..], &["find-identity", "-v", "-p", "codesigning"][..]] {
        if let Ok(output) = Command::new("security").args(args).output()
            && output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                for (hash, label) in parse_find_identity_output(&stdout) {
                    if seen_hashes.insert(hash.clone()) {
                        identities.push((hash, label));
                    }
                }
            }
    }

    if identities.is_empty() {
        return Ok(Vec::new());
    }

    // 2. Fetch PEM certificates from Keychain to enrich each identity with X.509 metadata
    let cert_map = load_keychain_pem_certs_by_cn().unwrap_or_default();

    let mut results = Vec::with_capacity(identities.len());
    for (identity_hash, label) in identities {
        if let Some(meta) = cert_map.get(&label) {
            let is_cac = is_smartcard_indicator(&meta.full_subject)
                || is_smartcard_indicator(&meta.full_issuer)
                || is_smartcard_indicator(&label);
            results.push(CertificateInfo {
                subject_cn: meta.subject_cn.clone(),
                issuer_cn: meta.issuer_cn.clone(),
                serial_hex: meta.serial_hex.clone(),
                not_before: meta.not_before.clone(),
                not_after: meta.not_after.clone(),
                is_cac_or_smartcard: is_cac,
                source: CertificateSource::MacKeychain { identity_hash },
            });
        } else {
            let is_cac = is_smartcard_indicator(&label);
            results.push(CertificateInfo {
                subject_cn: label,
                issuer_cn: "macOS Keychain".to_string(),
                serial_hex: identity_hash.clone(),
                not_before: String::new(),
                not_after: String::new(),
                is_cac_or_smartcard: is_cac,
                source: CertificateSource::MacKeychain { identity_hash },
            });
        }
    }

    Ok(results)
}

#[cfg(target_os = "macos")]
fn parse_find_identity_output(stdout: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        // Format: `1) <40-hex-sha1> "Common Name"`
        let Some(after_paren) = trimmed.split_once(") ").map(|(_, rest)| rest.trim()) else {
            continue;
        };
        let Some((hash, rest)) = after_paren.split_once(' ') else {
            continue;
        };
        if hash.len() != 40 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let rest = rest.trim();
        let label = if let Some(start) = rest.find('"') {
            if let Some(end) = rest[start + 1..].find('"') {
                rest[start + 1..start + 1 + end].to_string()
            } else {
                rest.trim_matches('"').to_string()
            }
        } else {
            rest.to_string()
        };
        out.push((hash.to_uppercase(), label));
    }
    out
}

#[cfg(target_os = "macos")]
fn load_keychain_pem_certs_by_cn() -> SignResult<HashMap<String, cms_builder::ParsedCertMetadata>> {
    let output = Command::new("security")
        .args(["find-certificate", "-a", "-p"])
        .output()
        .map_err(|e| SignError::Keychain(format!("Failed to execute `security`: {e}")))?;

    if !output.status.success() {
        return Ok(HashMap::new());
    }

    let pem_text = String::from_utf8_lossy(&output.stdout);
    let mut map = HashMap::new();

    for der in extract_pem_certificate_ders(&pem_text) {
        if let Ok(meta) = cms_builder::parse_cert_metadata(&der) {
            map.entry(meta.subject_cn.clone()).or_insert(meta);
        }
    }

    Ok(map)
}

#[cfg(target_os = "macos")]
fn extract_pem_certificate_ders(pem: &str) -> Vec<Vec<u8>> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";

    let mut ders = Vec::new();
    let mut rest = pem;
    while let Some(start) = rest.find(BEGIN) {
        let after_begin = &rest[start + BEGIN.len()..];
        let Some(end) = after_begin.find(END) else {
            break;
        };
        let b64: String = after_begin[..end]
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        if let Ok(der) = base64::engine::general_purpose::STANDARD.decode(&b64) {
            ders.push(der);
        }
        rest = &after_begin[end + END.len()..];
    }
    ders
}

#[cfg(target_os = "macos")]
fn is_smartcard_indicator(text: &str) -> bool {
    let upper = text.to_uppercase();
    upper.contains("DOD")
        || upper.contains("DEPARTMENT OF DEFENSE")
        || upper.contains("PIV")
        || upper.contains("CAC")
        || upper.contains("COMMON ACCESS")
        || upper.contains("SMARTCARD")
        || upper.contains("YUBIKEY")
}
