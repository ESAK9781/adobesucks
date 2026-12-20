pub mod cms_builder;
pub mod keychain;
#[cfg(target_os = "macos")]
pub mod keychain_signer;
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

pub use cms_builder::CmsVerifyResult;
#[cfg(target_os = "macos")]
pub use keychain_signer::KeychainSigner;
pub use pkcs11::Pkcs11Signer;
pub use pkcs12::{InMemoryRsaSigner, PemSigner, Pkcs12Signer};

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

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{Dictionary, Document, Object, Stream};
    use pkcs8::EncodePrivateKey;
    use rand::rngs::OsRng;
    use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair};
    use rsa::RsaPrivateKey;

    fn make_minimal_pdf(with_unsigned_sig_field: Option<&str>) -> Vec<u8> {
        let mut doc = Document::with_version("1.7");
        let pages_id = doc.new_object_id();

        let content = Stream::new(
            Dictionary::new(),
            b"BT /F1 12 Tf 72 720 Td (Hello adobesucks Signature Test) Tj ET".to_vec(),
        );
        let content_id = doc.add_object(content);

        let mut font = Dictionary::new();
        font.set("Type", Object::Name(b"Font".to_vec()));
        font.set("Subtype", Object::Name(b"Type1".to_vec()));
        font.set("BaseFont", Object::Name(b"Helvetica".to_vec()));
        let font_id = doc.add_object(font);

        let mut fonts = Dictionary::new();
        fonts.set("F1", Object::Reference(font_id));
        let mut resources = Dictionary::new();
        resources.set("Font", Object::Dictionary(fonts));

        let mut page = Dictionary::new();
        page.set("Type", Object::Name(b"Page".to_vec()));
        page.set("Parent", Object::Reference(pages_id));
        page.set(
            "MediaBox",
            Object::Array(vec![
                Object::Integer(0),
                Object::Integer(0),
                Object::Integer(612),
                Object::Integer(792),
            ]),
        );
        page.set("Resources", Object::Dictionary(resources));
        page.set("Contents", Object::Reference(content_id));

        let page_id = doc.new_object_id();
        let mut acroform_id = None;

        if let Some(sig_name) = with_unsigned_sig_field {
            let mut widget = Dictionary::new();
            widget.set("Type", Object::Name(b"Annot".to_vec()));
            widget.set("Subtype", Object::Name(b"Widget".to_vec()));
            widget.set("FT", Object::Name(b"Sig".to_vec()));
            widget.set("T", Object::string_literal(sig_name.as_bytes()));
            widget.set(
                "Rect",
                Object::Array(vec![
                    Object::Real(100.0),
                    Object::Real(100.0),
                    Object::Real(300.0),
                    Object::Real(160.0),
                ]),
            );
            widget.set("P", Object::Reference(page_id));
            let widget_id = doc.add_object(Object::Dictionary(widget));

            page.set("Annots", Object::Array(vec![Object::Reference(widget_id)]));

            let mut af = Dictionary::new();
            af.set("Fields", Object::Array(vec![Object::Reference(widget_id)]));
            acroform_id = Some(doc.add_object(Object::Dictionary(af)));
        }

        doc.objects.insert(page_id, Object::Dictionary(page));

        let mut pages = Dictionary::new();
        pages.set("Type", Object::Name(b"Pages".to_vec()));
        pages.set("Kids", Object::Array(vec![Object::Reference(page_id)]));
        pages.set("Count", Object::Integer(1));
        doc.objects.insert(pages_id, Object::Dictionary(pages));

        let mut catalog = Dictionary::new();
        catalog.set("Type", Object::Name(b"Catalog".to_vec()));
        catalog.set("Pages", Object::Reference(pages_id));
        if let Some(af_id) = acroform_id {
            catalog.set("AcroForm", Object::Reference(af_id));
        }
        let catalog_id = doc.add_object(Object::Dictionary(catalog));
        doc.trailer.set("Root", Object::Reference(catalog_id));

        let mut out = Vec::new();
        doc.save_to(&mut out).expect("save minimal PDF");
        out
    }

    fn generate_rsa_test_signer(cn: &str) -> (PemSigner, Vec<u8>, Vec<u8>) {
        let rsa_key = RsaPrivateKey::new(&mut OsRng, 2048).expect("RSA keygen");
        let pkcs8_pem = rsa_key
            .to_pkcs8_pem(pkcs8::LineEnding::LF)
            .expect("PKCS8 PEM");
        let pkcs8_der = rsa_key.to_pkcs8_der().expect("PKCS8 DER");

        let key_pair = KeyPair::from_pem(&pkcs8_pem).expect("rcgen RSA KeyPair");
        let mut params = CertificateParams::new(vec!["localhost".to_string()]).expect("params");
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, cn);
        dn.push(DnType::OrganizationName, "adobesucks Test Org");
        params.distinguished_name = dn;
        let cert = params.self_signed(&key_pair).expect("self_signed cert");

        let signer = PemSigner::from_pem(&cert.pem(), &pkcs8_pem).expect("PemSigner RSA");
        (
            signer,
            cert.der().to_vec(),
            pkcs8_der.as_bytes().to_vec(),
        )
    }

    fn generate_ecdsa_test_signer(cn: &str) -> (PemSigner, Vec<u8>, Vec<u8>) {
        let key_pair = KeyPair::generate().expect("P-256 KeyPair");
        let mut params = CertificateParams::new(vec!["localhost".to_string()]).expect("params");
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, cn);
        dn.push(DnType::OrganizationName, "adobesucks ECDSA Org");
        params.distinguished_name = dn;
        let cert = params.self_signed(&key_pair).expect("self_signed cert");

        let key_pem = key_pair.serialize_pem();
        let key_der = key_pair.serialize_der();
        let signer = PemSigner::from_pem(&cert.pem(), &key_pem).expect("PemSigner ECDSA");
        (signer, cert.der().to_vec(), key_der)
    }

    #[test]
    fn test_cms_build_and_verify_rsa() {
        let (signer, _, _) = generate_rsa_test_signer("Alice RSA Signer");
        assert_eq!(signer.algorithm(), "rsa-sha256");

        let payload = b"Document byte range payload for RSA CMS test";
        let cms_der = cms_builder::build_cms_with_signer(payload, &signer).expect("build CMS");

        let verified = cms_builder::verify_detached_cms(payload, &cms_der).expect("verify CMS");
        assert!(verified.digest_matches);
        assert!(verified.signature_valid);
        assert!(verified.is_valid());
        assert_eq!(verified.signer_cn.as_deref(), Some("Alice RSA Signer"));
        assert_eq!(verified.issuer_cn.as_deref(), Some("Alice RSA Signer"));
        assert!(verified.signing_time.is_some());
        assert_eq!(verified.signature_algorithm, cms_builder::OID_RSA_SHA256);

        // Tampered payload must fail digest check
        let tampered = cms_builder::verify_detached_cms(b"tampered payload", &cms_der)
            .expect("verify tampered");
        assert!(!tampered.digest_matches);
        assert!(!tampered.is_valid());

        // Also test direct build_detached_cms without signedAttrs
        let raw_sig = signer.sign_sha256(payload).expect("raw sign");
        let direct_cms = cms_builder::build_detached_cms(
            payload,
            &signer.cert_chain_der().unwrap(),
            &raw_sig,
            signer.algorithm(),
        )
        .expect("direct CMS");
        let direct_verify =
            cms_builder::verify_detached_cms(payload, &direct_cms).expect("verify direct CMS");
        assert!(direct_verify.is_valid());
    }

    #[test]
    fn test_cms_build_and_verify_ecdsa_p256() {
        let (signer, _, _) = generate_ecdsa_test_signer("Bob ECDSA Signer");
        assert_eq!(signer.algorithm(), "ecdsa-sha256");

        let payload = b"Document byte range payload for ECDSA P-256 CMS test";
        let cms_der = cms_builder::build_cms_with_signer(payload, &signer).expect("build CMS");

        let verified = cms_builder::verify_detached_cms(payload, &cms_der).expect("verify CMS");
        assert!(verified.is_valid());
        assert_eq!(verified.signer_cn.as_deref(), Some("Bob ECDSA Signer"));
        assert_eq!(verified.signature_algorithm, cms_builder::OID_ECDSA_SHA256);

        let tampered = cms_builder::verify_detached_cms(b"wrong data", &cms_der)
            .expect("verify tampered ECDSA");
        assert!(!tampered.is_valid());
    }

    #[test]
    fn test_sign_pdf_rsa_inspect_and_tamper_detection() {
        let (signer, _, _) = generate_rsa_test_signer("Jane Doe CAC");
        let pdf_bytes = make_minimal_pdf(None);

        let appearance = SignatureAppearance {
            page_index: 0,
            rect: [72.0, 72.0, 290.0, 132.0],
            visible: true,
            reason: Some("Approved for release".to_string()),
            location: Some("Washington, DC".to_string()),
            contact_info: Some("jane.doe@example.mil".to_string()),
            field_name: None,
        };

        let signed_pdf = sign_pdf_bytes(&pdf_bytes, &signer, &appearance).expect("sign PDF");

        // Verify signed PDF parses cleanly and passes inspection
        let inspections = inspect_signatures(&signed_pdf).expect("inspect signed PDF");
        assert_eq!(inspections.len(), 1);
        let sig = &inspections[0];
        assert!(sig.is_signed);
        assert_eq!(sig.status, SignatureStatus::Valid);
        assert_eq!(sig.signer_name.as_deref(), Some("Jane Doe CAC"));
        assert_eq!(sig.issuer.as_deref(), Some("Jane Doe CAC"));
        assert_eq!(sig.reason.as_deref(), Some("Approved for release"));
        assert_eq!(sig.location.as_deref(), Some("Washington, DC"));
        assert!(sig.signing_time.is_some());
        assert!(sig.byte_range.is_some());
        assert_eq!(sig.page_index, 0);

        // Tamper with a byte inside the signed PDF content stream (well before /Contents)
        let mut tampered_pdf = signed_pdf.clone();
        let needle = b"Hello adobesucks";
        let pos = tampered_pdf
            .windows(needle.len())
            .position(|w| w == needle)
            .expect("locate text in PDF");
        tampered_pdf[pos] = b'X';

        let tampered_inspections =
            inspect_signatures(&tampered_pdf).expect("inspect tampered PDF");
        assert_eq!(tampered_inspections.len(), 1);
        assert_eq!(
            tampered_inspections[0].status,
            SignatureStatus::DigestMismatch
        );
    }

    #[test]
    fn test_sign_existing_unsigned_signature_field_ecdsa() {
        let (signer, _, _) = generate_ecdsa_test_signer("Capt. ECDSA Approver");
        let pdf_bytes = make_minimal_pdf(Some("ApproverSig"));

        // Before signing, should report Unsigned
        let before = inspect_signatures(&pdf_bytes).expect("inspect unsigned PDF");
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].field_name, "ApproverSig");
        assert!(!before[0].is_signed);
        assert_eq!(before[0].status, SignatureStatus::Unsigned);

        let appearance = SignatureAppearance {
            page_index: 0,
            rect: [100.0, 100.0, 300.0, 160.0],
            visible: true,
            reason: Some("Concur".to_string()),
            location: None,
            contact_info: None,
            field_name: Some("ApproverSig".to_string()),
        };

        let signed_pdf = sign_pdf_bytes(&pdf_bytes, &signer, &appearance).expect("sign field");
        let after = inspect_signatures(&signed_pdf).expect("inspect signed field");
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].field_name, "ApproverSig");
        assert!(after[0].is_signed);
        assert_eq!(after[0].status, SignatureStatus::Valid);
        assert_eq!(after[0].signer_name.as_deref(), Some("Capt. ECDSA Approver"));
    }

    #[test]
    fn test_pkcs12_roundtrip_and_sign_pdf() {
        let (_pem_signer, cert_der, key_der) = generate_ecdsa_test_signer("PFX Test User");

        // Build a real PKCS#12 archive in memory using p12-keystore
        let mut ks = p12_keystore::KeyStore::new();
        let p12_cert = p12_keystore::Certificate::from_der(&cert_der).expect("p12 cert");
        let p12_key = p12_keystore::PrivateKey::from_der(&key_der).expect("p12 key");
        let chain = p12_keystore::PrivateKeyChain::new("test-key-1", p12_key, vec![p12_cert]);
        ks.add_entry("test", p12_keystore::KeyStoreEntry::PrivateKeyChain(chain));
        let p12_bytes = ks.writer("secret123").write().expect("write p12");

        // Write to a temporary file to test load_pkcs12_info
        let tmp_path = std::env::temp_dir().join("adobesucks_test_signer.p12");
        std::fs::write(&tmp_path, &p12_bytes).expect("write temp p12");

        let info = pkcs12::load_pkcs12_info(&tmp_path, "secret123").expect("load p12 info");
        assert_eq!(info.subject_cn, "PFX Test User");
        assert!(!info.is_cac_or_smartcard);

        let p12_signer = Pkcs12Signer::from_file(&tmp_path, "secret123").expect("Pkcs12Signer");
        let _ = std::fs::remove_file(&tmp_path);

        let pdf_bytes = make_minimal_pdf(None);
        let appearance = SignatureAppearance {
            page_index: 0,
            rect: [50.0, 50.0, 250.0, 110.0],
            visible: true,
            reason: None,
            location: None,
            contact_info: None,
            field_name: None,
        };
        let signed = sign_pdf_bytes(&pdf_bytes, &p12_signer, &appearance).expect("sign with p12");
        let inspected = inspect_signatures(&signed).expect("inspect p12 signed pdf");
        assert_eq!(inspected.len(), 1);
        assert_eq!(inspected[0].status, SignatureStatus::Valid);
        assert_eq!(inspected[0].signer_name.as_deref(), Some("PFX Test User"));
    }

    #[test]
    fn test_discovery_smoke() {
        let _modules = pkcs11::discover_pkcs11_modules();
        let _identities = keychain::list_keychain_identities().expect("keychain query");
    }
}
