use crate::cms_builder;
use crate::{CertificateInfo, CertificateSource, PdfSigner, SignError, SignResult};
use cryptoki::context::{CInitializeArgs, CInitializeFlags, Pkcs11};
use cryptoki::mechanism::Mechanism;
use cryptoki::object::{Attribute, AttributeType, CertificateType, KeyType, ObjectClass};
use cryptoki::session::UserType;
use cryptoki::types::AuthPin;
use der::Decode;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::Path;
use x509_cert::Certificate;

const STANDARD_PKCS11_PATHS: &[&str] = &[
    "/opt/homebrew/lib/opensc-pkcs11.so",
    "/usr/local/lib/opensc-pkcs11.so",
    "/Library/OpenSC/lib/opensc-pkcs11.so",
    "/usr/lib/ssh-keychain.dylib",
    "/usr/lib/x86_64-linux-gnu/opensc-pkcs11.so",
];

/// Scan standard macOS/Linux locations and the `PKCS11_MODULE` environment variable
/// for installed PKCS#11 smartcard/CAC shared libraries.
pub fn discover_pkcs11_modules() -> Vec<String> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();

    if let Ok(env_path) = std::env::var("PKCS11_MODULE") {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() && Path::new(trimmed).exists() && seen.insert(trimmed.to_string()) {
            found.push(trimmed.to_string());
        }
    }

    for &candidate in STANDARD_PKCS11_PATHS {
        if Path::new(candidate).exists() && seen.insert(candidate.to_string()) {
            found.push(candidate.to_string());
        }
    }

    found
}

/// Enumerate all X.509 certificates on tokens accessible via the given PKCS#11 module.
pub fn list_pkcs11_certificates(module_path: &str) -> SignResult<Vec<CertificateInfo>> {
    let pkcs11 = Pkcs11::new(module_path).map_err(|e| {
        SignError::Pkcs11(format!("Failed to load PKCS#11 module '{module_path}': {e}"))
    })?;
    pkcs11
        .initialize(CInitializeArgs::new(CInitializeFlags::OS_LOCKING_OK))
        .map_err(|e| SignError::Pkcs11(format!("Failed to initialize PKCS#11 module: {e}")))?;

    let slots = pkcs11
        .get_slots_with_token()
        .map_err(|e| SignError::Pkcs11(format!("Failed to enumerate PKCS#11 slots: {e}")))?;

    let mut certs = Vec::new();

    for slot in slots {
        let token_label = pkcs11
            .get_token_info(slot)
            .map(|info| info.label().trim().to_string())
            .unwrap_or_else(|_| format!("Slot {}", slot.id()));

        let Ok(session) = pkcs11.open_ro_session(slot) else {
            continue;
        };

        let template = vec![
            Attribute::Class(ObjectClass::CERTIFICATE),
            Attribute::CertificateType(CertificateType::X_509),
        ];

        let Ok(handles) = session.find_objects(&template) else {
            continue;
        };

        for handle in handles {
            let Ok(attrs) = session.get_attributes(
                handle,
                &[
                    AttributeType::Value,
                    AttributeType::Id,
                    AttributeType::Label,
                ],
            ) else {
                continue;
            };

            let mut cert_der: Option<Vec<u8>> = None;
            let mut key_id: Vec<u8> = Vec::new();
            let mut cert_label = String::new();

            for attr in attrs {
                match attr {
                    Attribute::Value(v) => cert_der = Some(v),
                    Attribute::Id(id) => key_id = id,
                    Attribute::Label(lbl) => {
                        cert_label = String::from_utf8_lossy(&lbl).trim().to_string();
                    }
                    _ => {}
                }
            }

            let Some(der) = cert_der else {
                continue;
            };

            let Ok(meta) = cms_builder::parse_cert_metadata(&der) else {
                continue;
            };

            certs.push(CertificateInfo {
                subject_cn: meta.subject_cn,
                issuer_cn: meta.issuer_cn,
                serial_hex: meta.serial_hex,
                not_before: meta.not_before,
                not_after: meta.not_after,
                is_cac_or_smartcard: true,
                source: CertificateSource::Pkcs11 {
                    module_path: module_path.to_string(),
                    slot_id: slot.id(),
                    token_label: token_label.clone(),
                    cert_label,
                    key_id_hex: cms_builder::bytes_to_hex_lower(&key_id),
                },
            });
        }
    }

    Ok(certs)
}

/// PDF signer backed by a PKCS#11 hardware token (CAC, PIV, YubiKey, OpenSC smartcard).
pub struct Pkcs11Signer {
    module_path: String,
    slot_id: u64,
    key_id: Vec<u8>,
    pin: String,
    cert_chain_der: Vec<Vec<u8>>,
    subject_cn: String,
    is_ec: bool,
}

impl Pkcs11Signer {
    /// Create a new `Pkcs11Signer` with explicit certificate chain and binary `CKA_ID`.
    pub fn new(
        module_path: impl Into<String>,
        slot_id: u64,
        key_id: Vec<u8>,
        pin: impl Into<String>,
        cert_chain_der: Vec<Vec<u8>>,
    ) -> SignResult<Self> {
        if cert_chain_der.is_empty() {
            return Err(SignError::NoCertificate(
                "Pkcs11Signer requires at least a leaf certificate".into(),
            ));
        }

        let meta = cms_builder::parse_cert_metadata(&cert_chain_der[0])?;
        let is_ec = detect_ec_cert(&cert_chain_der[0]);

        Ok(Self {
            module_path: module_path.into(),
            slot_id,
            key_id,
            pin: pin.into(),
            cert_chain_der,
            subject_cn: meta.subject_cn,
            is_ec,
        })
    }

    /// Load a `Pkcs11Signer` by reading the matching X.509 certificate directly from the token
    /// using its hex-encoded `CKA_ID`.
    pub fn from_token(
        module_path: impl Into<String>,
        slot_id: u64,
        key_id_hex: &str,
        pin: impl Into<String>,
    ) -> SignResult<Self> {
        let module_path = module_path.into();
        let key_id = hex_to_bytes(key_id_hex)?;

        let pkcs11 = Pkcs11::new(&module_path).map_err(|e| {
            SignError::Pkcs11(format!("Failed to load PKCS#11 module '{module_path}': {e}"))
        })?;
        pkcs11
            .initialize(CInitializeArgs::new(CInitializeFlags::OS_LOCKING_OK))
            .map_err(|e| SignError::Pkcs11(format!("Failed to initialize PKCS#11 module: {e}")))?;

        let slots = pkcs11
            .get_slots_with_token()
            .map_err(|e| SignError::Pkcs11(format!("Failed to list PKCS#11 slots: {e}")))?;
        let slot = slots
            .into_iter()
            .find(|s| s.id() == slot_id)
            .ok_or_else(|| SignError::Pkcs11(format!("PKCS#11 slot {slot_id} not found")))?;

        let session = pkcs11
            .open_ro_session(slot)
            .map_err(|e| SignError::Pkcs11(format!("Failed to open PKCS#11 session: {e}")))?;

        let mut template = vec![
            Attribute::Class(ObjectClass::CERTIFICATE),
            Attribute::CertificateType(CertificateType::X_509),
        ];
        if !key_id.is_empty() {
            template.push(Attribute::Id(key_id.clone()));
        }

        let handles = session
            .find_objects(&template)
            .map_err(|e| SignError::Pkcs11(format!("Failed to search token certificates: {e}")))?;
        let handle = handles.into_iter().next().ok_or_else(|| {
            SignError::NoCertificate(format!(
                "No X.509 certificate with CKA_ID '{key_id_hex}' on slot {slot_id}"
            ))
        })?;

        let attrs = session
            .get_attributes(handle, &[AttributeType::Value])
            .map_err(|e| SignError::Pkcs11(format!("Failed to read certificate value: {e}")))?;

        let cert_der = attrs
            .into_iter()
            .find_map(|a| match a {
                Attribute::Value(v) => Some(v),
                _ => None,
            })
            .ok_or_else(|| SignError::NoCertificate("Certificate object missing CKA_VALUE".into()))?;

        Self::new(module_path, slot_id, key_id, pin, vec![cert_der])
    }
}

impl PdfSigner for Pkcs11Signer {
    fn subject_cn(&self) -> String {
        self.subject_cn.clone()
    }

    fn cert_chain_der(&self) -> SignResult<Vec<Vec<u8>>> {
        Ok(self.cert_chain_der.clone())
    }

    fn sign_sha256(&self, data: &[u8]) -> SignResult<Vec<u8>> {
        let pkcs11 = Pkcs11::new(&self.module_path).map_err(|e| {
            SignError::Pkcs11(format!(
                "Failed to load PKCS#11 module '{}': {e}",
                self.module_path
            ))
        })?;
        pkcs11
            .initialize(CInitializeArgs::new(CInitializeFlags::OS_LOCKING_OK))
            .map_err(|e| SignError::Pkcs11(format!("Failed to initialize PKCS#11 module: {e}")))?;

        let slots = pkcs11
            .get_slots_with_token()
            .map_err(|e| SignError::Pkcs11(format!("Failed to enumerate PKCS#11 slots: {e}")))?;
        let slot = slots
            .into_iter()
            .find(|s| s.id() == self.slot_id)
            .ok_or_else(|| {
                SignError::Pkcs11(format!("PKCS#11 slot {} not present", self.slot_id))
            })?;

        let session = pkcs11
            .open_ro_session(slot)
            .map_err(|e| SignError::Pkcs11(format!("Failed to open PKCS#11 R/O session: {e}")))?;

        let auth_pin = AuthPin::new(self.pin.clone().into_boxed_str());
        session
            .login(UserType::User, Some(&auth_pin))
            .map_err(|e| SignError::Pkcs11(format!("PKCS#11 user login failed (check PIN): {e}")))?;

        let mut key_template = vec![Attribute::Class(ObjectClass::PRIVATE_KEY)];
        if !self.key_id.is_empty() {
            key_template.push(Attribute::Id(self.key_id.clone()));
        }

        let keys = session
            .find_objects(&key_template)
            .map_err(|e| SignError::Pkcs11(format!("Failed to find private key on token: {e}")))?;
        let key_handle = keys.into_iter().next().ok_or_else(|| {
            SignError::Pkcs11("Matching private key not found on PKCS#11 token".into())
        })?;

        // Confirm key type from token if available, falling back to cert detection
        let is_ec = session
            .get_attributes(key_handle, &[AttributeType::KeyType])
            .ok()
            .and_then(|attrs| {
                attrs.into_iter().find_map(|a| match a {
                    Attribute::KeyType(kt) => Some(kt == KeyType::EC),
                    _ => None,
                })
            })
            .unwrap_or(self.is_ec);

        let signature_result = if is_ec {
            let digest = Sha256::digest(data);
            let raw_sig = session
                .sign(&Mechanism::Ecdsa, key_handle, &digest)
                .map_err(|e| SignError::Pkcs11(format!("PKCS#11 ECDSA sign failed: {e}")))?;
            // PKCS#11 CKM_ECDSA returns raw (r || s); CMS requires ASN.1 DER Ecdsa-Sig-Value
            cms_builder::raw_ecdsa_to_der(&raw_sig)
        } else {
            session
                .sign(&Mechanism::Sha256RsaPkcs, key_handle, data)
                .map_err(|e| SignError::Pkcs11(format!("PKCS#11 RSA-SHA256 sign failed: {e}")))
        };

        let _ = session.logout();
        signature_result
    }

    fn algorithm(&self) -> &'static str {
        if self.is_ec {
            "ecdsa-sha256"
        } else {
            "rsa-sha256"
        }
    }
}

fn detect_ec_cert(cert_der: &[u8]) -> bool {
    Certificate::from_der(cert_der)
        .map(|c| {
            c.tbs_certificate
                .subject_public_key_info
                .algorithm
                .oid
                .to_string()
                == cms_builder::OID_EC_PUBLIC_KEY
        })
        .unwrap_or(false)
}

fn hex_to_bytes(hex: &str) -> SignResult<Vec<u8>> {
    let cleaned = hex.trim();
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }
    if !cleaned.len().is_multiple_of(2) {
        return Err(SignError::Pkcs11(format!(
            "Invalid hex key ID length: {cleaned}"
        )));
    }
    let mut out = Vec::with_capacity(cleaned.len() / 2);
    for i in (0..cleaned.len()).step_by(2) {
        let byte = u8::from_str_radix(&cleaned[i..i + 2], 16)
            .map_err(|_| SignError::Pkcs11(format!("Invalid hex key ID: {cleaned}")))?;
        out.push(byte);
    }
    Ok(out)
}
