use crate::{CertificateInfo, SignResult};

pub fn discover_pkcs11_modules() -> Vec<String> {
    Vec::new()
}

pub fn list_pkcs11_certificates(_module_path: &str) -> SignResult<Vec<CertificateInfo>> {
    Ok(Vec::new())
}
