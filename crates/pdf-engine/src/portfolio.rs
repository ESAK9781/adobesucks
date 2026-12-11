use crate::types::*;
use lopdf::Document;

pub fn inspect_portfolio(_doc: &Document) -> PortfolioInfo {
    PortfolioInfo::default()
}

pub fn extract_embedded_file(_doc: &Document, _name: &str) -> PdfResult<Vec<u8>> {
    Err(PdfError::Portfolio("Not yet implemented".into()))
}

pub fn flatten_portfolio(_doc: &Document, _opts: &PortfolioFlattenOptions) -> PdfResult<(Vec<u8>, PortfolioFlattenReport)> {
    Err(PdfError::Portfolio("Not yet implemented".into()))
}
