use crate::types::*;
use lopdf::Document;

pub fn extract_metadata(doc: &Document, file_size_bytes: u64) -> DocumentMetadata {
    DocumentMetadata {
        pdf_version: doc.version.clone(),
        page_count: doc.get_pages().len(),
        file_size_bytes,
        ..Default::default()
    }
}

pub fn list_page_infos(_doc: &Document) -> Vec<PageInfo> {
    Vec::new()
}

pub fn extract_outline(_doc: &Document) -> Vec<OutlineItem> {
    Vec::new()
}

pub fn merge_documents(_docs: &[Document]) -> PdfResult<Document> {
    Err(PdfError::Other("Not yet implemented".into()))
}

pub fn split_document(_doc: &Document, _ranges: &[(usize, usize)]) -> PdfResult<Vec<Document>> {
    Err(PdfError::Other("Not yet implemented".into()))
}

pub fn rotate_page(_doc: &mut Document, _page_index: usize, _delta_deg: i32) -> PdfResult<()> {
    Err(PdfError::Other("Not yet implemented".into()))
}

pub fn delete_pages(_doc: &mut Document, _page_indices: &[usize]) -> PdfResult<()> {
    Err(PdfError::Other("Not yet implemented".into()))
}

pub fn reorder_pages(_doc: &mut Document, _new_order: &[usize]) -> PdfResult<()> {
    Err(PdfError::Other("Not yet implemented".into()))
}

pub fn add_watermark(_doc: &mut Document, _opts: &WatermarkOptions) -> PdfResult<()> {
    Err(PdfError::Other("Not yet implemented".into()))
}

pub fn add_bates_numbers(_doc: &mut Document, _opts: &BatesOptions) -> PdfResult<()> {
    Err(PdfError::Other("Not yet implemented".into()))
}
