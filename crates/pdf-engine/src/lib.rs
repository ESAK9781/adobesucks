pub mod annotations;
pub mod fixtures;
pub mod forms;
pub mod nuke;
pub mod pages;
pub mod portfolio;
pub mod render;
pub mod security;
pub mod text;
pub mod types;
pub mod xfa;

pub use types::*;

use lopdf::Document;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// High-level loaded PDF document wrapping both `lopdf::Document` (for structural
/// manipulation) and raw bytes (for fast `hayro` rasterization).
pub struct PdfDocument {
    pub doc: Document,
    pub raw_bytes: Arc<Vec<u8>>,
    pub source_path: Option<PathBuf>,
    pub dirty: bool,
}

impl PdfDocument {
    /// Load a PDF from a file path on disk.
    pub fn open(path: impl AsRef<Path>) -> PdfResult<Self> {
        let path = path.as_ref();
        let bytes = std::fs::read(path)?;
        let mut doc = Self::from_bytes(bytes)?;
        doc.source_path = Some(path.to_path_buf());
        Ok(doc)
    }

    /// Load a PDF from in-memory bytes.
    pub fn from_bytes(bytes: Vec<u8>) -> PdfResult<Self> {
        let doc = Document::load_mem(&bytes)?;
        Ok(Self {
            doc,
            raw_bytes: Arc::new(bytes),
            source_path: None,
            dirty: false,
        })
    }

    /// Serialize the current `lopdf::Document` to bytes and refresh `raw_bytes`
    /// so `hayro` renders the latest edits.
    pub fn sync_bytes(&mut self) -> PdfResult<Arc<Vec<u8>>> {
        let mut buf = Vec::new();
        self.doc.save_to(&mut buf)?;
        self.raw_bytes = Arc::new(buf);
        Ok(self.raw_bytes.clone())
    }

    /// Save the document to `path` (or its `source_path` if `None`).
    pub fn save(&mut self, path: Option<&Path>) -> PdfResult<PathBuf> {
        let target = match path {
            Some(p) => p.to_path_buf(),
            None => self
                .source_path
                .clone()
                .ok_or_else(|| PdfError::Other("No save path specified".into()))?,
        };
        let bytes = self.sync_bytes()?;
        std::fs::write(&target, bytes.as_slice())?;
        self.source_path = Some(target.clone());
        self.dirty = false;
        Ok(target)
    }

    /// Number of pages in the document.
    pub fn page_count(&self) -> usize {
        self.doc.get_pages().len()
    }

    /// Inspect document metadata.
    pub fn metadata(&self) -> DocumentMetadata {
        pages::extract_metadata(&self.doc, self.raw_bytes.len() as u64)
    }

    /// List page dimensions and rotations.
    pub fn page_infos(&self) -> Vec<PageInfo> {
        pages::list_page_infos(&self.doc)
    }

    /// Render a single page at `scale` (1.0 = 72 DPI, 2.0 = 144 DPI, etc.).
    pub fn render_page(&self, page_index: usize, scale: f32) -> PdfResult<RenderedPage> {
        render::render_page_from_bytes(&self.raw_bytes, page_index, scale)
    }

    /// Render a thumbnail fitting within `max_width` pixels.
    pub fn render_thumbnail(&self, page_index: usize, max_width: u32) -> PdfResult<RenderedPage> {
        render::render_thumbnail_from_bytes(&self.raw_bytes, page_index, max_width)
    }

    /// Inspect security restrictions.
    pub fn inspect_security(&self) -> SecurityReport {
        security::inspect_security(&self.doc)
    }

    /// Strip all security restrictions, locks, DocMDP, UR3, FieldMDP, and encryption.
    pub fn strip_all_restrictions(&mut self) -> PdfResult<StripReport> {
        let report = security::strip_all_restrictions(&mut self.doc)?;
        self.dirty = true;
        self.sync_bytes()?;
        Ok(report)
    }

    /// Inspect form fields.
    pub fn form_fields(&self) -> Vec<FormFieldInfo> {
        forms::extract_form_fields(&self.doc)
    }

    /// Inspect annotations on a page (or all pages if `None`).
    pub fn annotations(&self, page_index: Option<usize>) -> Vec<AnnotationInfo> {
        annotations::extract_annotations(&self.doc, page_index)
    }

    /// Detect XFA status.
    pub fn inspect_xfa(&self) -> XfaInfo {
        xfa::inspect_xfa(&self.doc)
    }

    /// Detect Portfolio status.
    pub fn inspect_portfolio(&self) -> PortfolioInfo {
        portfolio::inspect_portfolio(&self.doc)
    }

    /// Extract outline / bookmarks.
    pub fn outline(&self) -> Vec<OutlineItem> {
        pages::extract_outline(&self.doc)
    }

    /// Search text across all pages.
    pub fn search_text(&self, query: &str, case_sensitive: bool) -> Vec<SearchMatch> {
        text::search_text(&self.doc, query, case_sensitive)
    }

    /// Extract plain text from a page.
    pub fn extract_page_text(&self, page_index: usize) -> PdfResult<String> {
        text::extract_page_text(&self.doc, page_index)
    }
}
