use crate::SignResult;

pub fn build_detached_cms(_data: &[u8], _cert_chain_der: &[Vec<u8>], _signature: &[u8], _alg: &str) -> SignResult<Vec<u8>> {
    Err(crate::SignError::Crypto("Not yet implemented".into()))
}
