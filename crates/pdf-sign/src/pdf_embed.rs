use crate::{PdfSigner, SignResult, SignatureAppearance, SignatureInspection};

pub fn inspect_signatures(_pdf_bytes: &[u8]) -> SignResult<Vec<SignatureInspection>> {
    Ok(Vec::new())
}

pub fn sign_pdf_bytes(
    _pdf_bytes: &[u8],
    _signer: &dyn PdfSigner,
    _appearance: &SignatureAppearance,
) -> SignResult<Vec<u8>> {
    Err(crate::SignError::Pdf("Not yet implemented".into()))
}
