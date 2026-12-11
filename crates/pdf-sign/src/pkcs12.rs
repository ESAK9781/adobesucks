use crate::cms_builder;
use crate::{CertificateInfo, CertificateSource, PdfSigner, SignError, SignResult};
use der::Encode;
use p12_keystore::{KeyStore, Pkcs12ImportPolicy};
use p256::ecdsa::{DerSignature as P256DerSignature, SigningKey as P256SigningKey};
use pkcs8::DecodePrivateKey;
use rsa::pkcs1v15::SigningKey as RsaSigningKey;
use rsa::RsaPrivateKey;
use sha2::Sha256;
use signature::{SignatureEncoding, Signer};
use std::path::Path;
use x509_cert::Certificate;

/// Software private key supporting RSA PKCS#1 v1.5 (SHA-256) and ECDSA P-256 (SHA-256).
enum SoftwareKey {
    Rsa(RsaPrivateKey),
    P256(P256SigningKey),
}

impl SoftwareKey {
    fn from_der(key_der: &[u8]) -> SignResult<Self> {
        if let Ok(rsa_key) = RsaPrivateKey::from_pkcs8_der(key_der) {
            return Ok(Self::Rsa(rsa_key));
        }
        if let Ok(ec_key) = P256SigningKey::from_pkcs8_der(key_der) {
            return Ok(Self::P256(ec_key));
        }
        if let Ok(sec1) = p256::SecretKey::from_sec1_der(key_der) {
            return Ok(Self::P256(P256SigningKey::from(sec1)));
        }
        Err(SignError::Pkcs12(
            "Unsupported private key format (expected PKCS#8 RSA or ECDSA P-256)".into(),
        ))
    }

    fn from_pem(key_pem: &str) -> SignResult<Self> {
        if let Ok(rsa_key) = RsaPrivateKey::from_pkcs8_pem(key_pem) {
            return Ok(Self::Rsa(rsa_key));
        }
        if let Ok(ec_key) = P256SigningKey::from_pkcs8_pem(key_pem) {
            return Ok(Self::P256(ec_key));
        }
        if let Ok(sec1) = p256::SecretKey::from_sec1_pem(key_pem) {
            return Ok(Self::P256(P256SigningKey::from(sec1)));
        }
        Err(SignError::Pkcs12(
            "Unsupported PEM private key (expected PKCS#8 RSA or ECDSA P-256)".into(),
        ))
    }

    fn sign_sha256(&self, data: &[u8]) -> SignResult<Vec<u8>> {
        match self {
            Self::Rsa(rsa_key) => {
                let signing_key = RsaSigningKey::<Sha256>::new(rsa_key.clone());
                let sig = signing_key.sign(data);
                Ok(sig.to_vec())
            }
            Self::P256(ec_key) => {
                let sig: P256DerSignature = ec_key.sign(data);
                Ok(sig.as_bytes().to_vec())
            }
        }
    }

    fn algorithm(&self) -> &'static str {
        match self {
            Self::Rsa(_) => "rsa-sha256",
            Self::P256(_) => "ecdsa-sha256",
        }
    }
}

/// Load certificate metadata from a `.p12` / `.pfx` PKCS#12 file.
pub fn load_pkcs12_info(path: &Path, password: &str) -> SignResult<CertificateInfo> {
    let data = std::fs::read(path)?;
    let ks = parse_keystore(&data, password)?;
    let (_alias, chain) = ks.private_key_chain().ok_or_else(|| {
        SignError::NoCertificate("No private key + certificate chain found in PKCS#12 file".into())
    })?;

    let leaf = chain
        .certs()
        .first()
        .ok_or_else(|| SignError::NoCertificate("PKCS#12 keychain contains no certificate".into()))?;

    let meta = cms_builder::parse_cert_metadata(leaf.as_der())?;
    Ok(CertificateInfo {
        subject_cn: meta.subject_cn,
        issuer_cn: meta.issuer_cn,
        serial_hex: meta.serial_hex,
        not_before: meta.not_before,
        not_after: meta.not_after,
        is_cac_or_smartcard: false,
        source: CertificateSource::Pkcs12 {
            path: path.display().to_string(),
        },
    })
}

/// PDF signer backed by a PKCS#12 (`.p12` / `.pfx`) keystore.
pub struct Pkcs12Signer {
    subject_cn: String,
    cert_chain_der: Vec<Vec<u8>>,
    key: SoftwareKey,
}

impl Pkcs12Signer {
    /// Load a `Pkcs12Signer` from a `.p12` / `.pfx` file on disk.
    pub fn from_file(path: &Path, password: &str) -> SignResult<Self> {
        let data = std::fs::read(path)?;
        Self::from_bytes(&data, password)
    }

    /// Load a `Pkcs12Signer` from in-memory PKCS#12 bytes.
    pub fn from_bytes(p12_bytes: &[u8], password: &str) -> SignResult<Self> {
        let ks = parse_keystore(p12_bytes, password)?;
        let (_alias, chain) = ks.private_key_chain().ok_or_else(|| {
            SignError::NoCertificate("No private key chain found in PKCS#12 archive".into())
        })?;

        let cert_chain_der: Vec<Vec<u8>> = chain
            .certs()
            .iter()
            .map(|c| c.as_der().to_vec())
            .collect();
        if cert_chain_der.is_empty() {
            return Err(SignError::NoCertificate(
                "PKCS#12 archive contains no certificates".into(),
            ));
        }

        let meta = cms_builder::parse_cert_metadata(&cert_chain_der[0])?;
        let key = SoftwareKey::from_der(chain.key().as_der())?;

        Ok(Self {
            subject_cn: meta.subject_cn,
            cert_chain_der,
            key,
        })
    }
}

impl PdfSigner for Pkcs12Signer {
    fn subject_cn(&self) -> String {
        self.subject_cn.clone()
    }

    fn cert_chain_der(&self) -> SignResult<Vec<Vec<u8>>> {
        Ok(self.cert_chain_der.clone())
    }

    fn sign_sha256(&self, data: &[u8]) -> SignResult<Vec<u8>> {
        self.key.sign_sha256(data)
    }

    fn algorithm(&self) -> &'static str {
        self.key.algorithm()
    }
}

/// Software PDF signer initialized from PEM or DER X.509 certificate(s) and PKCS#8 private key.
/// Useful for software keys, CLI signing, and unit/integration tests.
pub struct PemSigner {
    subject_cn: String,
    cert_chain_der: Vec<Vec<u8>>,
    key: SoftwareKey,
}

/// Convenient alias for in-memory software signing (supports both RSA and ECDSA P-256).
pub type InMemoryRsaSigner = PemSigner;

impl PemSigner {
    /// Construct from PEM-encoded certificate chain and PKCS#8 PEM private key.
    pub fn from_pem(cert_chain_pem: &str, private_key_pem: &str) -> SignResult<Self> {
        let certs = Certificate::load_pem_chain(cert_chain_pem.as_bytes())
            .map_err(|e| SignError::Crypto(format!("Failed to parse PEM certificate chain: {e}")))?;
        if certs.is_empty() {
            return Err(SignError::NoCertificate(
                "No certificates found in PEM input".into(),
            ));
        }

        let cert_chain_der = certs
            .iter()
            .map(|c| {
                c.to_der()
                    .map_err(|e| SignError::Crypto(format!("Failed to encode cert DER: {e}")))
            })
            .collect::<SignResult<Vec<_>>>()?;

        let meta = cms_builder::parse_cert_metadata(&cert_chain_der[0])?;
        let key = SoftwareKey::from_pem(private_key_pem)?;

        Ok(Self {
            subject_cn: meta.subject_cn,
            cert_chain_der,
            key,
        })
    }

    /// Construct from DER-encoded certificate chain and PKCS#8 DER private key.
    pub fn from_der(cert_chain_der: Vec<Vec<u8>>, private_key_der: &[u8]) -> SignResult<Self> {
        if cert_chain_der.is_empty() {
            return Err(SignError::NoCertificate(
                "Certificate chain must not be empty".into(),
            ));
        }
        let meta = cms_builder::parse_cert_metadata(&cert_chain_der[0])?;
        let key = SoftwareKey::from_der(private_key_der)?;

        Ok(Self {
            subject_cn: meta.subject_cn,
            cert_chain_der,
            key,
        })
    }
}

impl PdfSigner for PemSigner {
    fn subject_cn(&self) -> String {
        self.subject_cn.clone()
    }

    fn cert_chain_der(&self) -> SignResult<Vec<Vec<u8>>> {
        Ok(self.cert_chain_der.clone())
    }

    fn sign_sha256(&self, data: &[u8]) -> SignResult<Vec<u8>> {
        self.key.sign_sha256(data)
    }

    fn algorithm(&self) -> &'static str {
        self.key.algorithm()
    }
}

fn parse_keystore(data: &[u8], password: &str) -> SignResult<KeyStore> {
    KeyStore::from_pkcs12(data, password, Pkcs12ImportPolicy::Strict)
        .or_else(|_| KeyStore::from_pkcs12(data, password, Pkcs12ImportPolicy::Relaxed))
        .map_err(|e| SignError::Pkcs12(format!("Failed to unlock PKCS#12 keystore: {e}")))
}
