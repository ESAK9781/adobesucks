use crate::types::*;
use lopdf::Document;

pub fn inspect_xfa(_doc: &Document) -> XfaInfo {
    XfaInfo::default()
}

pub fn convert_xfa_to_standard_pdf(_doc: &Document) -> PdfResult<(Vec<u8>, XfaConvertReport)> {
    Err(PdfError::Xfa("Not yet implemented".into()))
}
