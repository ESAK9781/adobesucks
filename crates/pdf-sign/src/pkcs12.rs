use crate::SignResult;
use std::path::Path;

pub fn load_pkcs12_info(_path: &Path, _password: &str) -> SignResult<crate::CertificateInfo> {
    Err(crate::SignError::Pkcs12("Not yet implemented".into()))
}
