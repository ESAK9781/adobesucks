//! Page & thumbnail rasterization via `hayro`.
//!
//! Pages are rendered onto an opaque white background, so the returned RGBA8
//! buffer is fully opaque (premultiplied == straight alpha).

use crate::types::*;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::peniko::ImageAlphaType;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

/// Maximum rendered edge length in pixels (guards memory and `u16` limits).
pub const MAX_RENDER_DIMENSION: f32 = 16_384.0;

fn load_pdf(bytes: &[u8]) -> PdfResult<Pdf> {
    if bytes.is_empty() {
        return Err(PdfError::Render("empty PDF data".into()));
    }
    Pdf::new(bytes.to_vec()).map_err(|e| PdfError::Render(format!("failed to load PDF: {e:?}")))
}

/// Clamp `scale` so that the rendered page is at least 1px and at most
/// `MAX_RENDER_DIMENSION` on each side.
fn effective_scale(scale: f32, w: f32, h: f32) -> f32 {
    let max_side = w.max(h).max(1.0);
    let min_side = w.min(h).max(1e-3);
    scale.min(MAX_RENDER_DIMENSION / max_side).max(1.0 / min_side)
}

fn render_loaded(pdf: &Pdf, page_index: usize, scale: f32) -> PdfResult<RenderedPage> {
    if !scale.is_finite() || scale <= 0.0 {
        return Err(PdfError::Render(format!("invalid render scale {scale}")));
    }
    let pages = pdf.pages();
    let page = pages.get(page_index).ok_or(PdfError::InvalidPage(page_index, pages.len()))?;
    let (w_pt, h_pt) = page.render_dimensions();
    let scale = effective_scale(scale, w_pt, h_pt);

    let cache = RenderCache::new();
    let pixmap = hayro::render(
        page,
        &cache,
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE },
    );
    let (width, height) = (pixmap.width() as u32, pixmap.height() as u32);
    let mut rgba = pixmap.take_rgba8(ImageAlphaType::AlphaPremultiplied);
    composite_over_white(&mut rgba);
    Ok(RenderedPage { page_index, width, height, rgba, scale, page_width_pt: w_pt, page_height_pt: h_pt })
}

/// Composite premultiplied RGBA over opaque white so no pixel is transparent.
fn composite_over_white(rgba: &mut [u8]) {
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3];
        if a != 255 {
            let inv = 255 - a;
            px[0] = px[0].saturating_add(inv);
            px[1] = px[1].saturating_add(inv);
            px[2] = px[2].saturating_add(inv);
            px[3] = 255;
        }
    }
}

/// A parsed document ready for repeated rasterization. Parsing happens once; render
/// calls only pay for the page they draw. Cheap to share across threads.
pub struct RenderDoc {
    pdf: Pdf,
}

impl RenderDoc {
    pub fn new(bytes: &[u8]) -> PdfResult<Self> {
        Ok(Self { pdf: load_pdf(bytes)? })
    }

    pub fn render_page(&self, page_index: usize, scale: f32) -> PdfResult<RenderedPage> {
        render_loaded(&self.pdf, page_index, scale)
    }

    pub fn render_thumbnail(&self, page_index: usize, max_width: u32) -> PdfResult<RenderedPage> {
        if max_width == 0 {
            return Err(PdfError::Render("thumbnail width must be > 0".into()));
        }
        let pages = self.pdf.pages();
        let page = pages.get(page_index).ok_or(PdfError::InvalidPage(page_index, pages.len()))?;
        let (w_pt, _) = page.render_dimensions();
        render_loaded(&self.pdf, page_index, max_width as f32 / w_pt.max(1.0))
    }
}

/// Render a page at `scale` (1.0 = 72 DPI). Returns opaque straight RGBA8.
pub fn render_page_from_bytes(bytes: &[u8], page_index: usize, scale: f32) -> PdfResult<RenderedPage> {
    let pdf = load_pdf(bytes)?;
    render_loaded(&pdf, page_index, scale)
}

/// Render a thumbnail whose width is `max_width` pixels (aspect preserved).
pub fn render_thumbnail_from_bytes(bytes: &[u8], page_index: usize, max_width: u32) -> PdfResult<RenderedPage> {
    if max_width == 0 {
        return Err(PdfError::Render("thumbnail width must be > 0".into()));
    }
    let pdf = load_pdf(bytes)?;
    let pages = pdf.pages();
    let page = pages.get(page_index).ok_or(PdfError::InvalidPage(page_index, pages.len()))?;
    let (w_pt, _) = page.render_dimensions();
    let scale = max_width as f32 / w_pt.max(1.0);
    render_loaded(&pdf, page_index, scale)
}

/// Displayed page dimensions in points (crop box, with `/Rotate` applied).
pub fn page_dimensions_from_bytes(bytes: &[u8]) -> PdfResult<Vec<(f32, f32)>> {
    let pdf = load_pdf(bytes)?;
    Ok(pdf.pages().iter().map(|p| p.render_dimensions()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::test_util::*;
    use lopdf::{Dictionary, Object, Stream};

    fn doc_with_black_box() -> Vec<u8> {
        let mut doc = make_doc_sized(&["Hi"], 200.0, 100.0);
        let pid = crate::pages::page_id_at(&doc, 0).unwrap();
        let cid = doc.add_object(Stream::new(Dictionary::new(), b"0 0 0 rg 50 25 100 50 re f".to_vec()));
        doc.get_dictionary_mut(pid).unwrap().set("Contents", Object::Reference(cid));
        save(&mut doc)
    }

    fn px(p: &RenderedPage, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * p.width + x) * 4) as usize;
        [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2], p.rgba[i + 3]]
    }

    #[test]
    fn renders_opaque_white_background_and_content() {
        let bytes = doc_with_black_box();
        let page = render_page_from_bytes(&bytes, 0, 2.0).unwrap();
        assert_eq!((page.width, page.height), (400, 200));
        assert_eq!(page.rgba.len(), 400 * 200 * 4);
        assert_eq!((page.page_width_pt, page.page_height_pt), (200.0, 100.0));
        assert_eq!(px(&page, 2, 2), [255, 255, 255, 255]);
        assert_eq!(px(&page, 200, 100), [0, 0, 0, 255]);
        assert!(page.rgba.chunks(4).all(|c| c[3] == 255));
    }

    #[test]
    fn thumbnail_and_dimensions() {
        let bytes = doc_with_black_box();
        let t = render_thumbnail_from_bytes(&bytes, 0, 100).unwrap();
        assert_eq!(t.width, 100);
        assert_eq!(t.height, 50);
        assert_eq!(page_dimensions_from_bytes(&bytes).unwrap(), vec![(200.0, 100.0)]);
        assert!(render_thumbnail_from_bytes(&bytes, 0, 0).is_err());
    }

    #[test]
    fn rotation_swaps_dimensions() {
        let mut doc = make_doc_sized(&["x"], 200.0, 100.0);
        crate::pages::rotate_page(&mut doc, 0, 90).unwrap();
        let bytes = save(&mut doc);
        assert_eq!(page_dimensions_from_bytes(&bytes).unwrap(), vec![(100.0, 200.0)]);
        let p = render_page_from_bytes(&bytes, 0, 1.0).unwrap();
        assert_eq!((p.width, p.height), (100, 200));
    }

    #[test]
    fn render_doc_is_shareable_and_cached_per_version() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<RenderDoc>();
        let bytes = doc_with_black_box();
        let doc = crate::PdfDocument::from_bytes(bytes).unwrap();
        let a = doc.render_doc().unwrap();
        let b = doc.render_doc().unwrap();
        assert!(std::sync::Arc::ptr_eq(&a, &b));
        assert_eq!(a.render_page(0, 1.0).unwrap().width, 200);
    }

    #[test]
    fn errors() {
        let bytes = doc_with_black_box();
        assert!(matches!(render_page_from_bytes(&bytes, 5, 1.0), Err(PdfError::InvalidPage(5, 1))));
        assert!(render_page_from_bytes(&bytes, 0, 0.0).is_err());
        assert!(render_page_from_bytes(&bytes, 0, f32::NAN).is_err());
        assert!(render_page_from_bytes(b"", 0, 1.0).is_err());
        assert!(render_page_from_bytes(b"not a pdf", 0, 1.0).is_err());
    }

    #[test]
    fn huge_scale_is_clamped() {
        assert_eq!(effective_scale(1000.0, 200.0, 100.0), MAX_RENDER_DIMENSION / 200.0);
        assert_eq!(effective_scale(2.0, 200.0, 100.0), 2.0);
        // Tiny scales still produce at least one pixel.
        assert!(effective_scale(1e-6, 200.0, 100.0) * 100.0 >= 1.0);
    }
}
