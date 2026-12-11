use crate::types::*;
use lopdf::Document;

pub fn extract_annotations(_doc: &Document, _page_index: Option<usize>) -> Vec<AnnotationInfo> {
    Vec::new()
}

pub fn add_annotation(_doc: &mut Document, _annot: &AnnotationInfo) -> PdfResult<()> {
    Err(PdfError::Other("Not yet implemented".into()))
}

pub fn remove_annotation(_doc: &mut Document, _page_index: usize, _annot_id: &str) -> PdfResult<bool> {
    Ok(false)
}
