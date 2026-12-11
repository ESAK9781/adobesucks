use crate::{PdfSigner, SignError, SignResult};
use chrono::{DateTime, Datelike, Timelike, Utc};
use der::{Decode, Encode};
use p256::ecdsa::{DerSignature, Signature as P256Signature, VerifyingKey as P256VerifyingKey};
use rsa::pkcs1v15::{Signature as RsaSignature, VerifyingKey as RsaVerifyingKey};
use rsa::pkcs8::DecodePublicKey;
use rsa::RsaPublicKey;
use sha2::{Digest, Sha256, Sha384, Sha512};
use signature::Verifier;
use x509_cert::name::Name;
use x509_cert::Certificate;

// Standard OIDs (DER value bytes without tag/length, plus dotted strings)
pub const OID_SIGNED_DATA: &str = "1.2.840.113549.1.7.2";
pub const OID_DATA: &str = "1.2.840.113549.1.7.1";
pub const OID_SHA256: &str = "2.16.840.1.101.3.4.2.1";
pub const OID_SHA384: &str = "2.16.840.1.101.3.4.2.2";
pub const OID_SHA512: &str = "2.16.840.1.101.3.4.2.3";
pub const OID_CONTENT_TYPE: &str = "1.2.840.113549.1.9.3";
pub const OID_MESSAGE_DIGEST: &str = "1.2.840.113549.1.9.4";
pub const OID_SIGNING_TIME: &str = "1.2.840.113549.1.9.5";
pub const OID_RSA_ENCRYPTION: &str = "1.2.840.113549.1.1.1";
pub const OID_RSA_SHA256: &str = "1.2.840.113549.1.1.11";
pub const OID_RSA_SHA384: &str = "1.2.840.113549.1.1.12";
pub const OID_RSA_SHA512: &str = "1.2.840.113549.1.1.13";
pub const OID_ECDSA_SHA256: &str = "1.2.840.10045.4.3.2";
pub const OID_EC_PUBLIC_KEY: &str = "1.2.840.10045.2.1";
pub const OID_COMMON_NAME: &str = "2.5.4.3";
pub const OID_ORGANIZATION: &str = "2.5.4.10";

/// Result of verifying a detached CMS / PKCS#7 signature.
#[derive(Debug, Clone)]
pub struct CmsVerifyResult {
    /// Whether the embedded `messageDigest` matches the computed hash of `data`
    /// (or whether the direct signature over `data` verified when no `signedAttrs` exist).
    pub digest_matches: bool,
    /// Whether the cryptographic RSA/ECDSA signature verified against the leaf certificate.
    pub signature_valid: bool,
    /// Common Name (or fallback subject) of the signing certificate.
    pub signer_cn: Option<String>,
    /// Common Name (or fallback issuer) of the signing certificate's issuer.
    pub issuer_cn: Option<String>,
    /// Signing time extracted from `signedAttrs` (RFC 3339 / UTC string), if present.
    pub signing_time: Option<String>,
    /// Digest algorithm OID used.
    pub digest_algorithm: String,
    /// Signature algorithm OID used.
    pub signature_algorithm: String,
}

impl CmsVerifyResult {
    pub fn is_valid(&self) -> bool {
        self.digest_matches && self.signature_valid
    }
}

/// Extracted metadata from an X.509 certificate.
#[derive(Debug, Clone)]
pub struct ParsedCertMetadata {
    pub subject_cn: String,
    pub issuer_cn: String,
    pub serial_hex: String,
    pub not_before: String,
    pub not_after: String,
    pub full_subject: String,
    pub full_issuer: String,
}

/// Parse an X.509 DER certificate into display metadata.
pub fn parse_cert_metadata(cert_der: &[u8]) -> SignResult<ParsedCertMetadata> {
    let cert = Certificate::from_der(cert_der)
        .map_err(|e| SignError::Crypto(format!("Failed to parse X.509 certificate: {e}")))?;
    let tbs = &cert.tbs_certificate;
    let full_subject = tbs.subject.to_string();
    let full_issuer = tbs.issuer.to_string();
    let subject_cn = extract_cn_from_name(&tbs.subject).unwrap_or_else(|| full_subject.clone());
    let issuer_cn = extract_cn_from_name(&tbs.issuer).unwrap_or_else(|| full_issuer.clone());
    let serial_hex = bytes_to_hex_upper(tbs.serial_number.as_bytes());
    let not_before = format_x509_time(&tbs.validity.not_before);
    let not_after = format_x509_time(&tbs.validity.not_after);

    Ok(ParsedCertMetadata {
        subject_cn,
        issuer_cn,
        serial_hex,
        not_before,
        not_after,
        full_subject,
        full_issuer,
    })
}

/// Extract Common Name (CN, OID 2.5.4.3) from an X.509 `Name`, falling back to Organization (O, 2.5.4.10).
pub fn extract_cn_from_name(name: &Name) -> Option<String> {
    let mut org_fallback: Option<String> = None;
    for rdn in name.0.iter() {
        for atv in rdn.0.iter() {
            let oid_str = atv.oid.to_string();
            if let Ok(val) = decode_asn1_string(&atv.value.to_der().unwrap_or_default()) {
                if oid_str == OID_COMMON_NAME {
                    return Some(val);
                }
                if oid_str == OID_ORGANIZATION && org_fallback.is_none() {
                    org_fallback = Some(val);
                }
            }
        }
    }
    org_fallback
}

fn format_x509_time(time: &x509_cert::time::Time) -> String {
    let sys_time: std::time::SystemTime = (*time).into();
    let dt: DateTime<Utc> = sys_time.into();
    dt.format("%Y-%m-%d %H:%M:%S UTC").to_string()
}

pub fn bytes_to_hex_upper(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02X}");
    }
    s
}

pub fn bytes_to_hex_lower(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

/// Convert raw ECDSA `(r || s)` signature (e.g. from PKCS#11 CKM_ECDSA) into ASN.1 DER `Ecdsa-Sig-Value`.
pub fn raw_ecdsa_to_der(raw: &[u8]) -> SignResult<Vec<u8>> {
    if raw.len() < 2 || !raw.len().is_multiple_of(2) {
        return Err(SignError::Crypto(format!(
            "Invalid raw ECDSA signature length: {}",
            raw.len()
        )));
    }
    let half = raw.len() / 2;
    let r = encode_der_integer_unsigned(&raw[..half]);
    let s = encode_der_integer_unsigned(&raw[half..]);
    let mut body = Vec::with_capacity(r.len() + s.len());
    body.extend_from_slice(&r);
    body.extend_from_slice(&s);
    Ok(encode_tlv(0x30, &body))
}

/// Build a detached RFC 5652 CMS `ContentInfo(SignedData)` using a `PdfSigner`.
///
/// The signer signs the DER-encoded `SET OF Attribute` (`signedAttrs`) containing
/// `contentType` (id-data), `signingTime` (UTC), and `messageDigest` (SHA-256 of `data`),
/// which matches the standard Adobe Acrobat / PAdES / PKCS#7 detached signature format.
pub fn build_cms_with_signer(data: &[u8], signer: &dyn PdfSigner) -> SignResult<Vec<u8>> {
    build_cms_with_signer_at(data, signer, Utc::now())
}

/// Build a detached CMS `ContentInfo(SignedData)` with an explicit UTC signing timestamp.
pub fn build_cms_with_signer_at(
    data: &[u8],
    signer: &dyn PdfSigner,
    signing_time: DateTime<Utc>,
) -> SignResult<Vec<u8>> {
    let cert_chain_der = signer.cert_chain_der()?;
    if cert_chain_der.is_empty() {
        return Err(SignError::NoCertificate(
            "Signer returned an empty certificate chain".into(),
        ));
    }

    let digest = Sha256::digest(data);
    let signed_attrs_inner = build_signed_attrs_inner(&digest, signing_time)?;

    // RFC 5652 §5.4: Message digest / signature input for signedAttrs is the DER encoding
    // with the EXPLICIT SET OF tag (0x31) instead of the IMPLICIT [0] tag (0xA0).
    let signed_attrs_for_signing = encode_tlv(0x31, &signed_attrs_inner);
    let sig_bytes = signer.sign_sha256(&signed_attrs_for_signing)?;

    assemble_signed_data(
        &cert_chain_der,
        Some(&signed_attrs_inner),
        &sig_bytes,
        signer.algorithm(),
    )
}

/// Build a detached RFC 5652 CMS `ContentInfo(SignedData)` from a precomputed signature over `data`.
///
/// When a precomputed signature over raw `data` is supplied, `signedAttrs` is omitted so the
/// CMS `SignerInfo` validly signs `encapContentInfo` (`data`) directly per RFC 5652 §5.4.
pub fn build_detached_cms(
    _data: &[u8],
    cert_chain_der: &[Vec<u8>],
    signature: &[u8],
    alg: &str,
) -> SignResult<Vec<u8>> {
    if cert_chain_der.is_empty() {
        return Err(SignError::NoCertificate(
            "Certificate chain must not be empty".into(),
        ));
    }
    assemble_signed_data(cert_chain_der, None, signature, alg)
}

fn assemble_signed_data(
    cert_chain_der: &[Vec<u8>],
    signed_attrs_inner: Option<&[u8]>,
    signature: &[u8],
    alg: &str,
) -> SignResult<Vec<u8>> {
    // Parse leaf certificate to extract exact DER issuer & serialNumber
    let leaf_cert = Certificate::from_der(&cert_chain_der[0])
        .map_err(|e| SignError::Crypto(format!("Invalid leaf X.509 certificate: {e}")))?;

    let issuer_der = leaf_cert
        .tbs_certificate
        .issuer
        .to_der()
        .map_err(|e| SignError::Crypto(format!("Failed to encode issuer DER: {e}")))?;
    let serial_der = leaf_cert
        .tbs_certificate
        .serial_number
        .to_der()
        .map_err(|e| SignError::Crypto(format!("Failed to encode serialNumber DER: {e}")))?;

    // IssuerAndSerialNumber ::= SEQUENCE { issuer, serialNumber }
    let mut sid_body = Vec::with_capacity(issuer_der.len() + serial_der.len());
    sid_body.extend_from_slice(&issuer_der);
    sid_body.extend_from_slice(&serial_der);
    let sid = encode_tlv(0x30, &sid_body);

    // DigestAlgorithmIdentifier: SHA-256 with NULL parameter
    let sha256_alg_id = encode_algorithm_identifier(OID_SHA256, true)?;

    // SignatureAlgorithmIdentifier
    let sig_alg_id = match alg {
        "ecdsa-sha256" | "ecdsa" => encode_algorithm_identifier(OID_ECDSA_SHA256, false)?,
        "rsa-sha256" | "rsa" | "" => encode_algorithm_identifier(OID_RSA_SHA256, true)?,
        other => {
            return Err(SignError::Crypto(format!(
                "Unsupported signature algorithm: {other}"
            )))
        }
    };

    // SignerInfo ::= SEQUENCE { version(1), sid, digestAlgorithm, [0] IMPLICIT signedAttrs?, signatureAlgorithm, signature }
    let mut signer_info_body = Vec::new();
    signer_info_body.extend_from_slice(&encode_der_integer_u8(1));
    signer_info_body.extend_from_slice(&sid);
    signer_info_body.extend_from_slice(&sha256_alg_id);
    if let Some(attrs_inner) = signed_attrs_inner {
        // [0] IMPLICIT SignedAttributes
        signer_info_body.extend_from_slice(&encode_tlv(0xA0, attrs_inner));
    }
    signer_info_body.extend_from_slice(&sig_alg_id);
    signer_info_body.extend_from_slice(&encode_tlv(0x04, signature));
    let signer_info = encode_tlv(0x30, &signer_info_body);

    // digestAlgorithms SET OF AlgorithmIdentifier
    let digest_algorithms = encode_tlv(0x31, &sha256_alg_id);

    // encapContentInfo SEQUENCE { eContentType id-data } (detached: no eContent)
    let id_data_oid = encode_oid(OID_DATA)?;
    let encap_content_info = encode_tlv(0x30, &id_data_oid);

    // certificates [0] IMPLICIT CertificateSet
    let mut certs_inner = Vec::new();
    for cert_der in cert_chain_der {
        certs_inner.extend_from_slice(cert_der);
    }
    let certificates = encode_tlv(0xA0, &certs_inner);

    // signerInfos SET OF SignerInfo
    let signer_infos = encode_tlv(0x31, &signer_info);

    // SignedData ::= SEQUENCE { version(1), digestAlgorithms, encapContentInfo, certificates, signerInfos }
    let mut signed_data_body = Vec::new();
    signed_data_body.extend_from_slice(&encode_der_integer_u8(1));
    signed_data_body.extend_from_slice(&digest_algorithms);
    signed_data_body.extend_from_slice(&encap_content_info);
    signed_data_body.extend_from_slice(&certificates);
    signed_data_body.extend_from_slice(&signer_infos);
    let signed_data = encode_tlv(0x30, &signed_data_body);

    // ContentInfo ::= SEQUENCE { contentType id-signedData, content [0] EXPLICIT SignedData }
    let signed_data_oid = encode_oid(OID_SIGNED_DATA)?;
    let explicit_content = encode_tlv(0xA0, &signed_data);
    let mut content_info_body = Vec::with_capacity(signed_data_oid.len() + explicit_content.len());
    content_info_body.extend_from_slice(&signed_data_oid);
    content_info_body.extend_from_slice(&explicit_content);

    Ok(encode_tlv(0x30, &content_info_body))
}

fn build_signed_attrs_inner(digest: &[u8], signing_time: DateTime<Utc>) -> SignResult<Vec<u8>> {
    // 1. contentType attribute: id-data
    let attr_content_type = encode_attribute(OID_CONTENT_TYPE, &encode_oid(OID_DATA)?)?;

    // 2. signingTime attribute: UTCTime (through 2049) or GeneralizedTime (2050+)
    let time_tlv = encode_cms_time(signing_time);
    let attr_signing_time = encode_attribute(OID_SIGNING_TIME, &time_tlv)?;

    // 3. messageDigest attribute: OCTET STRING digest
    let attr_message_digest = encode_attribute(OID_MESSAGE_DIGEST, &encode_tlv(0x04, digest))?;

    // DER SET OF requires elements sorted in ascending lexicographical order of their DER encodings
    let mut attrs = vec![attr_content_type, attr_signing_time, attr_message_digest];
    attrs.sort();

    let mut inner = Vec::new();
    for attr in attrs {
        inner.extend_from_slice(&attr);
    }
    Ok(inner)
}

fn encode_attribute(oid: &str, value_tlv: &[u8]) -> SignResult<Vec<u8>> {
    let oid_tlv = encode_oid(oid)?;
    let values_set = encode_tlv(0x31, value_tlv);
    let mut body = Vec::with_capacity(oid_tlv.len() + values_set.len());
    body.extend_from_slice(&oid_tlv);
    body.extend_from_slice(&values_set);
    Ok(encode_tlv(0x30, &body))
}

fn encode_algorithm_identifier(oid: &str, include_null: bool) -> SignResult<Vec<u8>> {
    let mut body = encode_oid(oid)?;
    if include_null {
        body.extend_from_slice(&[0x05, 0x00]); // ASN.1 NULL
    }
    Ok(encode_tlv(0x30, &body))
}

fn encode_cms_time(dt: DateTime<Utc>) -> Vec<u8> {
    if (1950..=2049).contains(&dt.year()) {
        let s = format!(
            "{:02}{:02}{:02}{:02}{:02}{:02}Z",
            dt.year() % 100,
            dt.month(),
            dt.day(),
            dt.hour(),
            dt.minute(),
            dt.second()
        );
        encode_tlv(0x17, s.as_bytes()) // UTCTime
    } else {
        let s = format!(
            "{:04}{:02}{:02}{:02}{:02}{:02}Z",
            dt.year(),
            dt.month(),
            dt.day(),
            dt.hour(),
            dt.minute(),
            dt.second()
        );
        encode_tlv(0x18, s.as_bytes()) // GeneralizedTime
    }
}

/// Verify a detached CMS / PKCS#7 `ContentInfo(SignedData)` against `data`.
pub fn verify_detached_cms(data: &[u8], cms_der: &[u8]) -> SignResult<CmsVerifyResult> {
    // Trim trailing zero padding that PDF `/Contents <...>` commonly adds
    let (ci_tlv, _) = parse_tlv(cms_der)?;
    if ci_tlv.tag != 0x30 {
        return Err(SignError::Crypto(format!(
            "CMS ContentInfo must be SEQUENCE (0x30), got 0x{:02x}",
            ci_tlv.tag
        )));
    }

    let ci_children = parse_tlv_children(ci_tlv.value)?;
    if ci_children.len() < 2 {
        return Err(SignError::Crypto(
            "CMS ContentInfo missing contentType or content".into(),
        ));
    }

    let content_type_oid = decode_oid(ci_children[0].value)?;
    if content_type_oid != OID_SIGNED_DATA {
        return Err(SignError::Crypto(format!(
            "Expected SignedData OID ({OID_SIGNED_DATA}), got {content_type_oid}"
        )));
    }

    if ci_children[1].tag != 0xA0 {
        return Err(SignError::Crypto(format!(
            "Expected [0] EXPLICIT SignedData (0xA0), got 0x{:02x}",
            ci_children[1].tag
        )));
    }

    let (sd_tlv, _) = parse_tlv(ci_children[1].value)?;
    if sd_tlv.tag != 0x30 {
        return Err(SignError::Crypto("SignedData must be SEQUENCE".into()));
    }

    let sd_children = parse_tlv_children(sd_tlv.value)?;
    // SignedData: version(0), digestAlgorithms(1), encapContentInfo(2), [0] certs?, [1] crls?, signerInfos(last)
    if sd_children.len() < 4 {
        return Err(SignError::Crypto("SignedData truncated".into()));
    }

    let mut certs: Vec<Certificate> = Vec::new();
    let mut signer_infos_tlv: Option<Tlv<'_>> = None;

    for child in &sd_children[3..] {
        match child.tag {
            0xA0 => {
                // certificates [0] IMPLICIT CertificateSet
                let mut rest = child.value;
                while !rest.is_empty() {
                    let (cert_tlv, next) = parse_tlv(rest)?;
                    let cert_raw = &rest[..rest.len() - next.len()];
                    if let Ok(cert) = Certificate::from_der(cert_raw) {
                        certs.push(cert);
                    }
                    let _ = cert_tlv;
                    rest = next;
                }
            }
            0xA1 => {
                // crls [1] IMPLICIT — ignore
            }
            0x31 => {
                signer_infos_tlv = Some(*child);
            }
            _ => {}
        }
    }

    let signer_infos_set = signer_infos_tlv
        .ok_or_else(|| SignError::Crypto("SignedData missing signerInfos".into()))?;
    let signer_infos = parse_tlv_children(signer_infos_set.value)?;
    if signer_infos.is_empty() {
        return Err(SignError::Crypto("SignedData has no SignerInfo".into()));
    }

    let si = &signer_infos[0];
    if si.tag != 0x30 {
        return Err(SignError::Crypto("SignerInfo must be SEQUENCE".into()));
    }
    let si_children = parse_tlv_children(si.value)?;
    if si_children.len() < 5 {
        return Err(SignError::Crypto("SignerInfo truncated".into()));
    }

    // Parse SignerIdentifier (index 1)
    let sid_tlv = si_children[1];
    let leaf_cert = match_signer_cert(&certs, sid_tlv)?;

    // Parse digestAlgorithm (index 2)
    let digest_alg_oid = parse_algorithm_oid(si_children[2])?;

    // Check optional [0] signedAttrs at index 3
    let mut idx = 3;
    let mut signed_attrs_tlv: Option<Tlv<'_>> = None;
    if idx < si_children.len() && si_children[idx].tag == 0xA0 {
        signed_attrs_tlv = Some(si_children[idx]);
        idx += 1;
    }

    if idx + 1 >= si_children.len() {
        return Err(SignError::Crypto(
            "SignerInfo missing signatureAlgorithm or signature".into(),
        ));
    }

    let sig_alg_oid = parse_algorithm_oid(si_children[idx])?;
    let sig_octet = si_children[idx + 1];
    if sig_octet.tag != 0x04 {
        return Err(SignError::Crypto(
            "SignerInfo signature must be OCTET STRING".into(),
        ));
    }
    let signature_bytes = sig_octet.value;

    let signer_cn = leaf_cert.map(|c| {
        extract_cn_from_name(&c.tbs_certificate.subject)
            .unwrap_or_else(|| c.tbs_certificate.subject.to_string())
    });
    let issuer_cn = leaf_cert.map(|c| {
        extract_cn_from_name(&c.tbs_certificate.issuer)
            .unwrap_or_else(|| c.tbs_certificate.issuer.to_string())
    });

    let mut signing_time: Option<String> = None;
    let digest_matches: bool;
    let signed_payload: Vec<u8>;

    if let Some(attrs_tlv) = signed_attrs_tlv {
        let attrs = parse_tlv_children(attrs_tlv.value)?;
        let mut expected_digest: Option<Vec<u8>> = None;

        for attr in attrs {
            if attr.tag != 0x30 {
                continue;
            }
            let parts = parse_tlv_children(attr.value)?;
            if parts.len() < 2 {
                continue;
            }
            let attr_oid = decode_oid(parts[0].value)?;
            let values = parse_tlv_children(parts[1].value)?;
            if values.is_empty() {
                continue;
            }
            if attr_oid == OID_MESSAGE_DIGEST && values[0].tag == 0x04 {
                expected_digest = Some(values[0].value.to_vec());
            } else if attr_oid == OID_SIGNING_TIME {
                signing_time = parse_cms_time(values[0]);
            }
        }

        let computed_digest = compute_digest(&digest_alg_oid, data)?;
        digest_matches = expected_digest
            .as_deref()
            .map(|d| d == computed_digest.as_slice())
            .unwrap_or(false);

        // Re-tag [0] IMPLICIT (0xA0) as SET OF (0x31) preserving exact attribute DER bytes
        signed_payload = encode_tlv(0x31, attrs_tlv.value);
    } else {
        // Direct signature over content (no signedAttrs)
        signed_payload = data.to_vec();
        // Will be set equal to signature_valid below
        digest_matches = true;
    }

    let signature_valid = if let Some(cert) = leaf_cert {
        verify_signature_with_cert(
            cert,
            &signed_payload,
            signature_bytes,
            &digest_alg_oid,
            &sig_alg_oid,
        )?
    } else {
        false
    };

    let final_digest_matches = if signed_attrs_tlv.is_some() {
        digest_matches
    } else {
        signature_valid
    };

    Ok(CmsVerifyResult {
        digest_matches: final_digest_matches,
        signature_valid,
        signer_cn,
        issuer_cn,
        signing_time,
        digest_algorithm: digest_alg_oid,
        signature_algorithm: sig_alg_oid,
    })
}

fn match_signer_cert<'a>(
    certs: &'a [Certificate],
    sid_tlv: Tlv<'_>,
) -> SignResult<Option<&'a Certificate>> {
    if certs.is_empty() {
        return Ok(None);
    }
    if sid_tlv.tag == 0x30 {
        // IssuerAndSerialNumber ::= SEQUENCE { issuer, serialNumber }
        if let Ok(parts) = parse_tlv_children(sid_tlv.value)
            && parts.len() >= 2 {
                let target_issuer = parts[0].full_der;
                let target_serial = parts[1].full_der;
                for cert in certs {
                    let issuer_ok = cert
                        .tbs_certificate
                        .issuer
                        .to_der()
                        .map(|d| d.as_slice() == target_issuer)
                        .unwrap_or(false);
                    let serial_ok = cert
                        .tbs_certificate
                        .serial_number
                        .to_der()
                        .map(|d| d.as_slice() == target_serial)
                        .unwrap_or(false);
                    if issuer_ok && serial_ok {
                        return Ok(Some(cert));
                    }
                }
            }
    }
    Ok(certs.first())
}

fn compute_digest(oid: &str, data: &[u8]) -> SignResult<Vec<u8>> {
    match oid {
        OID_SHA256 => Ok(Sha256::digest(data).to_vec()),
        OID_SHA384 => Ok(Sha384::digest(data).to_vec()),
        OID_SHA512 => Ok(Sha512::digest(data).to_vec()),
        other => Err(SignError::Crypto(format!(
            "Unsupported digest algorithm OID: {other}"
        ))),
    }
}

fn verify_signature_with_cert(
    cert: &Certificate,
    message: &[u8],
    signature_bytes: &[u8],
    digest_alg_oid: &str,
    sig_alg_oid: &str,
) -> SignResult<bool> {
    let spki_der = cert
        .tbs_certificate
        .subject_public_key_info
        .to_der()
        .map_err(|e| SignError::Crypto(format!("Failed to encode SPKI DER: {e}")))?;

    let key_alg_oid = cert
        .tbs_certificate
        .subject_public_key_info
        .algorithm
        .oid
        .to_string();

    if sig_alg_oid == OID_ECDSA_SHA256 || key_alg_oid == OID_EC_PUBLIC_KEY {
        let verifying_key = P256VerifyingKey::from_public_key_der(&spki_der)
            .map_err(|e| SignError::Crypto(format!("Failed to parse P-256 public key: {e}")))?;
        if let Ok(der_sig) = DerSignature::from_bytes(signature_bytes) {
            return Ok(verifying_key.verify(message, &der_sig).is_ok());
        }
        if let Ok(fixed_sig) = P256Signature::from_slice(signature_bytes) {
            return Ok(verifying_key.verify(message, &fixed_sig).is_ok());
        }
        return Ok(false);
    }

    // RSA PKCS#1 v1.5 verification
    let rsa_pub = RsaPublicKey::from_public_key_der(&spki_der)
        .map_err(|e| SignError::Crypto(format!("Failed to parse RSA public key: {e}")))?;
    let Ok(rsa_sig) = RsaSignature::try_from(signature_bytes) else {
        return Ok(false);
    };

    let effective_digest = match sig_alg_oid {
        OID_RSA_SHA256 => OID_SHA256,
        OID_RSA_SHA384 => OID_SHA384,
        OID_RSA_SHA512 => OID_SHA512,
        OID_RSA_ENCRYPTION => digest_alg_oid,
        _ => digest_alg_oid,
    };

    match effective_digest {
        OID_SHA256 => {
            let vk = RsaVerifyingKey::<Sha256>::new(rsa_pub);
            Ok(vk.verify(message, &rsa_sig).is_ok())
        }
        OID_SHA384 => {
            let vk = RsaVerifyingKey::<Sha384>::new(rsa_pub);
            Ok(vk.verify(message, &rsa_sig).is_ok())
        }
        OID_SHA512 => {
            let vk = RsaVerifyingKey::<Sha512>::new(rsa_pub);
            Ok(vk.verify(message, &rsa_sig).is_ok())
        }
        other => Err(SignError::Crypto(format!(
            "Unsupported RSA digest algorithm OID: {other}"
        ))),
    }
}

fn parse_algorithm_oid(alg_id_tlv: Tlv<'_>) -> SignResult<String> {
    if alg_id_tlv.tag != 0x30 {
        return Err(SignError::Crypto(
            "AlgorithmIdentifier must be SEQUENCE".into(),
        ));
    }
    let parts = parse_tlv_children(alg_id_tlv.value)?;
    if parts.is_empty() || parts[0].tag != 0x06 {
        return Err(SignError::Crypto(
            "AlgorithmIdentifier missing OID".into(),
        ));
    }
    decode_oid(parts[0].value)
}

fn parse_cms_time(tlv: Tlv<'_>) -> Option<String> {
    let s = std::str::from_utf8(tlv.value).ok()?;
    match tlv.tag {
        0x17 if s.len() >= 12 => {
            // UTCTime: YYMMDDHHMMSSZ
            let yy: i32 = s[0..2].parse().ok()?;
            let year = if yy >= 50 { 1900 + yy } else { 2000 + yy };
            Some(format!(
                "{:04}-{}-{} {}:{}:{} UTC",
                year,
                &s[2..4],
                &s[4..6],
                &s[6..8],
                &s[8..10],
                &s[10..12]
            ))
        }
        0x18 if s.len() >= 14 => {
            // GeneralizedTime: YYYYMMDDHHMMSSZ
            Some(format!(
                "{}-{}-{} {}:{}:{} UTC",
                &s[0..4],
                &s[4..6],
                &s[6..8],
                &s[8..10],
                &s[10..12],
                &s[12..14]
            ))
        }
        _ => Some(s.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Minimal, strict ASN.1 DER encoder & parser helpers
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Tlv<'a> {
    tag: u8,
    value: &'a [u8],
    full_der: &'a [u8],
}

fn parse_tlv(input: &[u8]) -> SignResult<(Tlv<'_>, &[u8])> {
    if input.len() < 2 {
        return Err(SignError::Crypto("Truncated ASN.1 DER TLV".into()));
    }
    let tag = input[0];
    let len_byte = input[1];
    let (length, header_len) = if len_byte & 0x80 == 0 {
        (len_byte as usize, 2)
    } else {
        let num_bytes = (len_byte & 0x7F) as usize;
        if num_bytes == 0 || num_bytes > 4 || input.len() < 2 + num_bytes {
            return Err(SignError::Crypto("Invalid ASN.1 DER length".into()));
        }
        let mut len: usize = 0;
        for &b in &input[2..2 + num_bytes] {
            len = (len << 8) | (b as usize);
        }
        (len, 2 + num_bytes)
    };

    let end = header_len
        .checked_add(length)
        .ok_or_else(|| SignError::Crypto("ASN.1 DER length overflow".into()))?;
    if end > input.len() {
        return Err(SignError::Crypto("ASN.1 DER value exceeds buffer".into()));
    }

    Ok((
        Tlv {
            tag,
            value: &input[header_len..end],
            full_der: &input[..end],
        },
        &input[end..],
    ))
}

fn parse_tlv_children(mut input: &[u8]) -> SignResult<Vec<Tlv<'_>>> {
    let mut children = Vec::new();
    while !input.is_empty() {
        let (tlv, rest) = parse_tlv(input)?;
        children.push(tlv);
        input = rest;
    }
    Ok(children)
}

fn encode_tlv(tag: u8, value: &[u8]) -> Vec<u8> {
    let len = value.len();
    let mut out = Vec::with_capacity(1 + 5 + len);
    out.push(tag);
    if len < 0x80 {
        out.push(len as u8);
    } else if len <= 0xFF {
        out.push(0x81);
        out.push(len as u8);
    } else if len <= 0xFFFF {
        out.push(0x82);
        out.push((len >> 8) as u8);
        out.push((len & 0xFF) as u8);
    } else if len <= 0xFF_FFFF {
        out.push(0x83);
        out.push((len >> 16) as u8);
        out.push(((len >> 8) & 0xFF) as u8);
        out.push((len & 0xFF) as u8);
    } else {
        out.push(0x84);
        out.push((len >> 24) as u8);
        out.push(((len >> 16) & 0xFF) as u8);
        out.push(((len >> 8) & 0xFF) as u8);
        out.push((len & 0xFF) as u8);
    }
    out.extend_from_slice(value);
    out
}

fn encode_der_integer_u8(val: u8) -> Vec<u8> {
    encode_tlv(0x02, &[val])
}

fn encode_der_integer_unsigned(bytes: &[u8]) -> Vec<u8> {
    // Strip leading zeros
    let mut slice = bytes;
    while slice.len() > 1 && slice[0] == 0 {
        slice = &slice[1..];
    }
    if slice.is_empty() {
        return encode_tlv(0x02, &[0]);
    }
    if slice[0] & 0x80 != 0 {
        let mut buf = Vec::with_capacity(slice.len() + 1);
        buf.push(0x00);
        buf.extend_from_slice(slice);
        encode_tlv(0x02, &buf)
    } else {
        encode_tlv(0x02, slice)
    }
}

fn encode_oid(oid: &str) -> SignResult<Vec<u8>> {
    let arcs: Vec<u64> = oid
        .split('.')
        .map(|part| {
            part.parse::<u64>()
                .map_err(|_| SignError::Crypto(format!("Invalid OID component in {oid}")))
        })
        .collect::<SignResult<Vec<_>>>()?;

    if arcs.len() < 2 {
        return Err(SignError::Crypto(format!("OID too short: {oid}")));
    }

    let mut encoded = Vec::new();
    encoded.push((arcs[0] * 40 + arcs[1]) as u8);
    for &arc in &arcs[2..] {
        let mut tmp = Vec::new();
        let mut v = arc;
        tmp.push((v & 0x7F) as u8);
        v >>= 7;
        while v > 0 {
            tmp.push(((v & 0x7F) as u8) | 0x80);
            v >>= 7;
        }
        tmp.reverse();
        encoded.extend_from_slice(&tmp);
    }
    Ok(encode_tlv(0x06, &encoded))
}

fn decode_oid(bytes: &[u8]) -> SignResult<String> {
    if bytes.is_empty() {
        return Err(SignError::Crypto("Empty OID".into()));
    }
    let first = bytes[0];
    let (arc0, arc1) = if first < 40 {
        (0u64, first as u64)
    } else if first < 80 {
        (1u64, (first - 40) as u64)
    } else {
        (2u64, (first - 80) as u64)
    };

    let mut arcs = vec![arc0, arc1];
    let mut value: u64 = 0;
    let mut in_arc = false;
    for &b in &bytes[1..] {
        in_arc = true;
        value = (value << 7) | ((b & 0x7F) as u64);
        if b & 0x80 == 0 {
            arcs.push(value);
            value = 0;
            in_arc = false;
        }
    }
    if in_arc {
        return Err(SignError::Crypto("Truncated OID base-128 arc".into()));
    }

    Ok(arcs
        .iter()
        .map(|a| a.to_string())
        .collect::<Vec<_>>()
        .join("."))
}

fn decode_asn1_string(der_bytes: &[u8]) -> SignResult<String> {
    let (tlv, _) = parse_tlv(der_bytes)?;
    match tlv.tag {
        // UTF8String, PrintableString, IA5String, TeletexString
        0x0C | 0x13 | 0x16 | 0x14 => Ok(String::from_utf8_lossy(tlv.value).into_owned()),
        // BMPString (UTF-16BE)
        0x1E if tlv.value.len() % 2 == 0 => {
            let units: Vec<u16> = tlv
                .value
                .as_chunks::<2>().0.iter()
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            Ok(String::from_utf16_lossy(&units))
        }
        _ => Ok(String::from_utf8_lossy(tlv.value).into_owned()),
    }
}
