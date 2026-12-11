pub mod cms_builder;
pub mod keychain;
pub mod pdf_embed;
pub mod pkcs11;
pub mod pkcs12;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SignError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("PDF error: {0}")]
    Pdf(String),
    #[error("PKCS#11 / CAC error: {0}")]
    Pkcs11(String),
    #[error("PKCS#12 error: {0}")]
    Pkcs12(String),
    #[error("Keychain error: {0}")]
    Keychain(String),
    #[error("Crypto / CMS error: {0}")]
    Crypto(String),
    #[error("No certificate found: {0}")]
    NoCertificate(String),
}

pub type SignResult<T> = Result<T, SignError>;

/// Source of a signing certificate / identity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CertificateSource {
    Pkcs11 {
        module_path: String,
        slot_id: u64,
        token_label: String,
        cert_label: String,
        key_id_hex: String,
    },
    Pkcs12 {
        path: String,
    },
    MacKeychain {
        identity_hash: String,
    },
}

/// Summary of a discovered signing certificate.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CertificateInfo {
    pub subject_cn: String,
    pub issuer_cn: String,
    pub serial_hex: String,
    pub not_before: String,
    pub not_after: String,
    pub is_cac_or_smartcard: bool,
    pub source: CertificateSource,
}

/// Visual appearance for a PDF signature.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignatureAppearance {
    pub page_index: usize,
    /// [x1, y1, x2, y2] in PDF user-space points.
    pub rect: [f32; 4],
    pub visible: bool,
    pub reason: Option<String>,
    pub location: Option<String>,
    pub contact_info: Option<String>,
    /// Existing unsigned signature field name to sign, or None to create a new field.
    pub field_name: Option<String>,
}

/// Signature verification status for an existing signature in a PDF.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignatureStatus {
    Valid,
    DigestMismatch,
    Unsigned,
    ParseError(String),
}

/// Detailed info about a signature field found in a PDF.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignatureInspection {
    pub field_name: String,
    pub page_index: usize,
    pub rect: [f32; 4],
    pub is_signed: bool,
    pub status: SignatureStatus,
    pub signer_name: Option<String>,
    pub issuer: Option<String>,
    pub signing_time: Option<String>,
    pub reason: Option<String>,
    pub location: Option<String>,
    pub byte_range: Option<[usize; 4]>,
    pub has_doc_mdp_lock: bool,
}

/// Abstract signer capable of signing a raw message (or SHA-256 digest) and returning its X.509 DER cert chain.
pub trait PdfSigner: Send + Sync {
    /// Subject common name for display in appearance stream.
    fn subject_cn(&self) -> String;
    /// DER-encoded leaf certificate followed by any intermediate certs.
    fn cert_chain_der(&self) -> SignResult<Vec<Vec<u8>>>;
    /// Sign `data` using SHA-256 + RSA PKCS#1 v1.5 (or ECDSA P-256).
    fn sign_sha256(&self, data: &[u8]) -> SignResult<Vec<u8>>;
    /// Algorithm OID identifier: "rsa-sha256" or "ecdsa-sha256".
    fn algorithm(&self) -> &'static str {
        "rsa-sha256"
    }
}

/// Inspect all signature fields in a PDF byte buffer.
pub fn inspect_signatures(pdf_bytes: &[u8]) -> SignResult<Vec<SignatureInspection>> {
    pdf_embed::inspect_signatures(pdf_bytes)
}

/// Sign a PDF byte buffer using any `PdfSigner` implementation.
pub fn sign_pdf_bytes(
    pdf_bytes: &[u8],
    signer: &dyn PdfSigner,
    appearance: &SignatureAppearance,
) -> SignResult<Vec<u8>> {
    pdf_embed::sign_pdf_bytes(pdf_bytes, signer, appearance)
}
