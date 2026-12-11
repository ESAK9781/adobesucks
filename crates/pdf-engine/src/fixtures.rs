//! Programmatic PDF test fixture generator for integration tests & UI demos.
use crate::types::PdfResult;

pub fn make_simple_pdf(_title: &str, _pages: usize) -> PdfResult<Vec<u8>> {
    Ok(Vec::new())
}
