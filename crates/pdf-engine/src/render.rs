use crate::types::*;

pub fn render_page_from_bytes(_bytes: &[u8], _page_index: usize, _scale: f32) -> PdfResult<RenderedPage> {
    Err(PdfError::Render("Not yet implemented".into()))
}

pub fn render_thumbnail_from_bytes(_bytes: &[u8], _page_index: usize, _max_width: u32) -> PdfResult<RenderedPage> {
    Err(PdfError::Render("Not yet implemented".into()))
}
