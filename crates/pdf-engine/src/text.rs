use crate::types::*;
use lopdf::Document;

pub fn extract_page_text(_doc: &Document, _page_index: usize) -> PdfResult<String> {
    Ok(String::new())
}

pub fn search_text(_doc: &Document, _query: &str, _case_sensitive: bool) -> Vec<SearchMatch> {
    Vec::new()
}
