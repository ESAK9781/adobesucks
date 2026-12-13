//! Signer backed by a macOS Keychain identity (including CryptoTokenKit smartcards).

use crate::{PdfSigner, SignError, SignResult, cms_builder};
use security_framework::certificate::SecCertificate;
use security_framework::identity::SecIdentity;
use security_framework::item::{ItemClass, ItemSearchOptions, Limit, Reference, SearchResult};
use security_framework::key::{Algorithm, SecKey};
use security_framework::policy::SecPolicy;
use security_framework::trust::SecTrust;
use sha1::{Digest, Sha1};

const OID_RSA: &str = "1.2.840.113549.1.1.1";

pub struct KeychainSigner {
    subject_cn: String,
    chain: Vec<Vec<u8>>,
    key: SecKey,
    is_rsa: bool,
}

fn kc(e: impl std::fmt::Display) -> SignError {
    SignError::Keychain(e.to_string())
}

fn sha1_hex(der: &[u8]) -> String {
    cms_builder::bytes_to_hex_upper(&Sha1::digest(der))
}

impl KeychainSigner {
    /// Look up the identity whose certificate SHA-1 matches `identity_hash` (as shown by
    /// `security find-identity`). The OS may prompt for Keychain access or a token PIN at sign time.
    pub fn from_identity_hash(identity_hash: &str) -> SignResult<Self> {
        let found = ItemSearchOptions::new()
            .class(ItemClass::identity())
            .load_refs(true)
            .limit(Limit::All)
            .search()
            .map_err(kc)?;
        Self::select(found, identity_hash)
    }

    pub(crate) fn select(found: Vec<SearchResult>, identity_hash: &str) -> SignResult<Self> {
        let want = identity_hash.trim().to_uppercase();
        for r in found {
            if let SearchResult::Ref(Reference::Identity(id)) = r {
                let cert = id.certificate().map_err(kc)?;
                if sha1_hex(&cert.to_der()) == want {
                    return Self::from_identity(&id);
                }
            }
        }
        Err(SignError::NoCertificate(format!(
            "Keychain identity {want} not found"
        )))
    }

    pub fn from_identity(id: &SecIdentity) -> SignResult<Self> {
        let cert = id.certificate().map_err(kc)?;
        let key = id.private_key().map_err(kc)?;
        let leaf = cert.to_der();
        let meta = cms_builder::parse_cert_metadata(&leaf)?;
        let is_rsa = leaf_is_rsa(&leaf)?;
        let mut chain = vec![leaf];
        // Best-effort: ask the OS to build the chain from the leaf.
        if let Ok(trust) =
            SecTrust::create_with_certificates(std::slice::from_ref(&cert), &[SecPolicy::create_x509()])
        {
            let _ = trust.evaluate_with_error();
            for c in trust.chain().iter().skip(1) {
                chain.push(c.to_der());
            }
        }
        Ok(Self { subject_cn: meta.subject_cn, chain, key, is_rsa })
    }
}

fn leaf_is_rsa(der_bytes: &[u8]) -> SignResult<bool> {
    use der::Decode;
    let cert = x509_cert::Certificate::from_der(der_bytes)
        .map_err(|e| SignError::Crypto(format!("Bad certificate: {e}")))?;
    Ok(cert
        .tbs_certificate
        .subject_public_key_info
        .algorithm
        .oid
        .to_string()
        == OID_RSA)
}

impl PdfSigner for KeychainSigner {
    fn subject_cn(&self) -> String {
        self.subject_cn.clone()
    }
    fn cert_chain_der(&self) -> SignResult<Vec<Vec<u8>>> {
        Ok(self.chain.clone())
    }
    fn sign_sha256(&self, data: &[u8]) -> SignResult<Vec<u8>> {
        let alg = if self.is_rsa {
            Algorithm::RSASignatureMessagePKCS1v15SHA256
        } else {
            Algorithm::ECDSASignatureMessageX962SHA256
        };
        self.key
            .create_signature(alg, data)
            .map_err(|e| SignError::Keychain(format!("Keychain signing failed: {e}")))
    }
    fn algorithm(&self) -> &'static str {
        if self.is_rsa { "rsa-sha256" } else { "ecdsa-sha256" }
    }
}

#[allow(dead_code)]
fn _assert_send_sync() {
    fn f<T: Send + Sync>() {}
    f::<KeychainSigner>();
    let _ = SecCertificate::from_der;
}

#[cfg(test)]
mod tests {
    use super::*;
    use security_framework::import_export::Pkcs12ImportOptions;
    use security_framework::os::macos::keychain::CreateOptions;
    use std::process::Command;

    /// Plumbing test: import a throwaway self-signed identity into a temporary keychain,
    /// sign through `KeychainSigner`, and verify the resulting CMS.
    #[test]
    fn signs_with_temporary_keychain_identity() {
        let dir = std::env::temp_dir().join(format!("kcsign-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (key, crt, p12) = (dir.join("k.pem"), dir.join("c.pem"), dir.join("i.p12"));
        let ok = Command::new("openssl")
            .args(["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj", "/CN=Keychain Test"])
            .arg("-keyout").arg(&key).arg("-out").arg(&crt)
            .output().map(|o| o.status.success()).unwrap_or(false)
            && Command::new("openssl")
                .args(["pkcs12", "-export", "-passout", "pass:pw", "-keypbe", "PBE-SHA1-3DES", "-certpbe", "PBE-SHA1-3DES", "-macalg", "sha1"])
                .arg("-inkey").arg(&key).arg("-in").arg(&crt).arg("-out").arg(&p12)
                .output().map(|o| o.status.success()).unwrap_or(false);
        if !ok {
            eprintln!("skipping: openssl unavailable");
            return;
        }
        let kc_path = dir.join("test.keychain");
        let keychain = match CreateOptions::new().password("pw").create(&kc_path) {
            Ok(k) => k,
            Err(e) => {
                eprintln!("skipping: cannot create keychain: {e}");
                return;
            }
        };
        let imported = Pkcs12ImportOptions::new()
            .passphrase("pw")
            .keychain(keychain.clone())
            .import(&std::fs::read(&p12).unwrap());
        let id = match imported.ok().and_then(|v| v.into_iter().find_map(|i| i.identity)) {
            Some(id) => id,
            None => {
                eprintln!("skipping: import failed");
                return;
            }
        };
        let signer = KeychainSigner::from_identity(&id).expect("signer");
        assert_eq!(signer.subject_cn(), "Keychain Test");
        let cms = cms_builder::build_cms_with_signer(b"hello", &signer);
        let _ = Command::new("security").arg("delete-keychain").arg(&kc_path).output();
        let _ = std::fs::remove_dir_all(&dir);
        let cms = cms.expect("cms");
        let res = cms_builder::verify_detached_cms(b"hello", &cms).expect("verify");
        assert!(res.is_valid());
    }

    #[test]
    #[ignore = "requires a real Keychain identity and may prompt"]
    fn signs_with_first_real_identity() {
        let ids = crate::keychain::list_keychain_identities().unwrap();
        let Some(crate::CertificateInfo { source: crate::CertificateSource::MacKeychain { identity_hash }, .. }) = ids.into_iter().next() else { return };
        let s = KeychainSigner::from_identity_hash(&identity_hash).unwrap();
        let cms = cms_builder::build_cms_with_signer(b"hello", &s).unwrap();
        assert!(cms_builder::verify_detached_cms(b"hello", &cms).unwrap().is_valid());
    }
}
