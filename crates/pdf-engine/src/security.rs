use crate::types::*;
use lopdf::Document;

pub fn inspect_security(_doc: &Document) -> SecurityReport {
    SecurityReport::default()
}

pub fn strip_all_restrictions(_doc: &mut Document) -> PdfResult<StripReport> {
    Ok(StripReport::default())
}
