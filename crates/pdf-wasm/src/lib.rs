//! WebAssembly bindings for `adobesucks` (`pdf-engine`).
//!
//! Runs 100% client-side in the browser: PDF rasterization (`hayro`),
//! structural editing (`lopdf` + `pdf-writer`), restriction stripping,
//! Nuke pipeline, XFA-to-Standard-PDF conversion, Portfolio flattening,
//! form filling, annotations, page operations, watermarks, Bates numbering,
//! and full-text search.

use js_sys::{Array, Uint8Array};
use pdf_engine::{
    AnnotationInfo, BatesOptions, DocumentMetadata, FormFieldInfo, NukeOptions, OutlineItem,
    PageInfo, PdfDocument, PortfolioFlattenOptions, PortfolioInfo, SearchMatch, SecurityReport,
    WatermarkOptions, XfaInfo,
};
use serde::Serialize;
use wasm_bindgen::prelude::*;

fn js_err(err: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&err.to_string())
}

/// Complete inspection snapshot returned to the web UI in a single call.
#[derive(Serialize)]
struct DocumentSnapshot {
    metadata: DocumentMetadata,
    page_count: usize,
    pages: Vec<PageInfo>,
    security: SecurityReport,
    xfa: XfaInfo,
    portfolio: PortfolioInfo,
    form_fields: Vec<FormFieldInfo>,
    annotations: Vec<AnnotationInfo>,
    outline: Vec<OutlineItem>,
    dirty: bool,
}

/// Rasterized RGBA8 pixel buffer ready to blit directly into an HTML5 `<canvas>`.
#[wasm_bindgen]
pub struct RenderedPageBuffer {
    width: u32,
    height: u32,
    page_width_pt: f32,
    page_height_pt: f32,
    rgba: Vec<u8>,
}

#[wasm_bindgen]
impl RenderedPageBuffer {
    #[wasm_bindgen(getter)]
    pub fn width(&self) -> u32 {
        self.width
    }

    #[wasm_bindgen(getter)]
    pub fn height(&self) -> u32 {
        self.height
    }

    #[wasm_bindgen(getter)]
    pub fn page_width_pt(&self) -> f32 {
        self.page_width_pt
    }

    #[wasm_bindgen(getter)]
    pub fn page_height_pt(&self) -> f32 {
        self.page_height_pt
    }

    /// Returns a copy of the RGBA8 pixel data as a `Uint8Array` (length = `width * height * 4`).
    pub fn rgba(&self) -> Uint8Array {
        Uint8Array::from(self.rgba.as_slice())
    }
}

/// Stateful in-browser PDF document backed by `pdf-engine`.
#[wasm_bindgen]
pub struct WasmPdfDoc {
    doc: PdfDocument,
}

#[wasm_bindgen]
impl WasmPdfDoc {
    /// Load a PDF from raw bytes (`Uint8Array`).
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: &[u8]) -> Result<WasmPdfDoc, JsValue> {
        let doc = PdfDocument::from_bytes(bytes.to_vec()).map_err(js_err)?;
        Ok(Self { doc })
    }

    /// Number of pages in the document.
    pub fn page_count(&self) -> usize {
        self.doc.page_count()
    }

    /// Whether the document has unsaved edits.
    pub fn is_dirty(&self) -> bool {
        self.doc.dirty
    }

    /// Full JSON diagnostics: metadata, pages, security, XFA, portfolio, form fields, annotations, outline.
    pub fn inspect_json(&self) -> Result<String, JsValue> {
        let snapshot = DocumentSnapshot {
            metadata: self.doc.metadata(),
            page_count: self.doc.page_count(),
            pages: self.doc.page_infos(),
            security: self.doc.inspect_security(),
            xfa: self.doc.inspect_xfa(),
            portfolio: self.doc.inspect_portfolio(),
            form_fields: self.doc.form_fields(),
            annotations: self.doc.annotations(None),
            outline: self.doc.outline(),
            dirty: self.doc.dirty,
        };
        serde_json::to_string(&snapshot).map_err(js_err)
    }

    /// Render a single page at `scale` (1.0 = 72 DPI, 2.0 = 144 DPI).
    pub fn render_page(&self, page_index: usize, scale: f32) -> Result<RenderedPageBuffer, JsValue> {
        let rendered = self.doc.render_page(page_index, scale).map_err(js_err)?;
        Ok(RenderedPageBuffer {
            width: rendered.width,
            height: rendered.height,
            page_width_pt: rendered.page_width_pt,
            page_height_pt: rendered.page_height_pt,
            rgba: rendered.rgba,
        })
    }

    /// Render a thumbnail fitting within `max_width` pixels.
    pub fn render_thumbnail(
        &self,
        page_index: usize,
        max_width: u32,
    ) -> Result<RenderedPageBuffer, JsValue> {
        let rendered = self
            .doc
            .render_thumbnail(page_index, max_width)
            .map_err(js_err)?;
        Ok(RenderedPageBuffer {
            width: rendered.width,
            height: rendered.height,
            page_width_pt: rendered.page_width_pt,
            page_height_pt: rendered.page_height_pt,
            rgba: rendered.rgba,
        })
    }

    /// Extract plain text from a 0-based page.
    pub fn extract_page_text(&self, page_index: usize) -> Result<String, JsValue> {
        self.doc.extract_page_text(page_index).map_err(js_err)
    }

    /// Full-text search across all pages. Returns JSON array of `SearchMatch`.
    pub fn search_text_json(&self, query: &str, case_sensitive: bool) -> Result<String, JsValue> {
        let matches: Vec<SearchMatch> = self.doc.search_text(query, case_sensitive);
        serde_json::to_string(&matches).map_err(js_err)
    }

    // -----------------------------------------------------------------------
    // Adobe-restriction destruction pipelines
    // -----------------------------------------------------------------------

    /// Strip all Adobe security restrictions, locks, DocMDP, UR3, FieldMDP, and read-only bits.
    /// Returns JSON `StripReport`.
    pub fn strip_restrictions_json(&mut self) -> Result<String, JsValue> {
        let report = self.doc.strip_all_restrictions().map_err(js_err)?;
        serde_json::to_string(&report).map_err(js_err)
    }

    /// Run the Nuke pipeline: rasterize clean pages while preserving signed signatures,
    /// then restore form fields (with values) and unsigned signature blocks.
    /// Replaces the current document in place and returns JSON `NukeReport`.
    pub fn nuke_pdf_json(
        &mut self,
        dpi: f32,
        restore_fields: bool,
        restore_unsigned_sigs: bool,
    ) -> Result<String, JsValue> {
        let opts = NukeOptions {
            dpi: dpi.clamp(72.0, 300.0),
            restore_form_fields: restore_fields,
            restore_unsigned_signatures: restore_unsigned_sigs,
            ..Default::default()
        };
        let (mut nuked, report) = pdf_engine::nuke::nuke_document(&self.doc, &opts).map_err(js_err)?;
        nuked.dirty = true;
        self.doc = nuked;
        serde_json::to_string(&report).map_err(js_err)
    }

    /// Convert an Adobe dynamic XFA PDF into a standard interactive PDF with AcroForm fields.
    /// Replaces the current document in place and returns JSON `XfaConvertReport`.
    pub fn convert_xfa_json(&mut self) -> Result<String, JsValue> {
        let (bytes, report) =
            pdf_engine::xfa::convert_xfa_to_standard_pdf(&self.doc.doc).map_err(js_err)?;
        let mut converted = PdfDocument::from_bytes(bytes).map_err(js_err)?;
        converted.dirty = true;
        self.doc = converted;
        serde_json::to_string(&report).map_err(js_err)
    }

    /// Flatten a PDF Portfolio into a single standard bookmarked PDF.
    /// Replaces the current document in place and returns JSON `PortfolioFlattenReport`.
    pub fn flatten_portfolio_json(&mut self, skip_cover_sheet: bool) -> Result<String, JsValue> {
        let opts = PortfolioFlattenOptions {
            skip_cover_sheet,
            ..Default::default()
        };
        let (bytes, report) =
            pdf_engine::portfolio::flatten_portfolio(&self.doc.doc, &opts).map_err(js_err)?;
        let mut flattened = PdfDocument::from_bytes(bytes).map_err(js_err)?;
        flattened.dirty = true;
        self.doc = flattened;
        serde_json::to_string(&report).map_err(js_err)
    }

    /// Auto-run all applicable de-Adobe steps (portfolio flatten -> XFA convert -> strip restrictions)
    /// atomically on a working copy, replacing `self.doc` only if every step succeeds.
    /// Returns a JSON array of human-readable action strings.
    pub fn de_adobe_all_json(&mut self, also_nuke: bool, nuke_dpi: f32) -> Result<String, JsValue> {
        let mut working = PdfDocument::from_bytes((*self.doc.raw_bytes).clone()).map_err(js_err)?;
        let mut actions: Vec<String> = Vec::new();

        let port = working.inspect_portfolio();
        if port.is_portfolio && !port.embedded_files.is_empty() {
            let opts = PortfolioFlattenOptions::default();
            let (bytes, rep) =
                pdf_engine::portfolio::flatten_portfolio(&working.doc, &opts).map_err(js_err)?;
            working = PdfDocument::from_bytes(bytes).map_err(js_err)?;
            working.dirty = true;
            actions.push(format!(
                "Flattened portfolio ({} files -> {} pages)",
                rep.files_flattened, rep.total_pages
            ));
        }

        let xfa = working.inspect_xfa();
        if xfa.is_xfa {
            let (bytes, rep) =
                pdf_engine::xfa::convert_xfa_to_standard_pdf(&working.doc).map_err(js_err)?;
            working = PdfDocument::from_bytes(bytes).map_err(js_err)?;
            working.dirty = true;
            actions.push(format!(
                "Converted XFA -> standard PDF ({} pages, {} fields)",
                rep.pages_generated, rep.form_fields_created
            ));
        }

        let sec = working.inspect_security();
        if sec.has_any_restrictions() {
            let rep = working.strip_all_restrictions().map_err(js_err)?;
            actions.push(format!(
                "Stripped restrictions (locks={}, readonly_unlocked={})",
                rep.removed_lock_dicts, rep.unlocked_readonly_fields
            ));
        }

        if also_nuke {
            let opts = NukeOptions {
                dpi: nuke_dpi.clamp(72.0, 300.0),
                ..Default::default()
            };
            let (mut nuked, rep) =
                pdf_engine::nuke::nuke_document(&working, &opts).map_err(js_err)?;
            nuked.dirty = true;
            working = nuked;
            actions.push(format!(
                "Nuked {} pages ({} fields restored, {} signed sigs preserved)",
                rep.pages_nuked, rep.form_fields_restored, rep.signed_signatures_preserved
            ));
        }

        if !actions.is_empty() {
            self.doc = working;
        }

        serde_json::to_string(&actions).map_err(js_err)
    }

    /// Extract raw bytes of an embedded attachment by name.
    pub fn extract_embedded_file(&self, name: &str) -> Result<Vec<u8>, JsValue> {
        pdf_engine::portfolio::extract_embedded_file(&self.doc.doc, name).map_err(js_err)
    }

    // -----------------------------------------------------------------------
    // Page operations
    // -----------------------------------------------------------------------

    /// Rotate a 0-based page by `delta_deg` (e.g. 90, -90, 180).
    pub fn rotate_page(&mut self, page_index: usize, delta_deg: i32) -> Result<(), JsValue> {
        pdf_engine::pages::rotate_page(&mut self.doc.doc, page_index, delta_deg).map_err(js_err)?;
        self.doc.dirty = true;
        self.doc.sync_bytes().map_err(js_err)?;
        Ok(())
    }

    /// Delete a 0-based page (refuses to delete the last remaining page).
    pub fn delete_page(&mut self, page_index: usize) -> Result<(), JsValue> {
        pdf_engine::pages::delete_pages(&mut self.doc.doc, &[page_index]).map_err(js_err)?;
        self.doc.dirty = true;
        self.doc.sync_bytes().map_err(js_err)?;
        Ok(())
    }

    /// Move a page from `from_index` to `to_index` (0-based).
    pub fn move_page(&mut self, from_index: usize, to_index: usize) -> Result<(), JsValue> {
        let count = self.doc.page_count();
        if from_index >= count || to_index >= count {
            return Err(js_err(format!(
                "Page index out of bounds (from={from_index}, to={to_index}, count={count})"
            )));
        }
        let mut order: Vec<usize> = (0..count).collect();
        let moved = order.remove(from_index);
        order.insert(to_index, moved);
        pdf_engine::pages::reorder_pages(&mut self.doc.doc, &order).map_err(js_err)?;
        self.doc.dirty = true;
        self.doc.sync_bytes().map_err(js_err)?;
        Ok(())
    }

    /// Insert a blank page at `at_index` with given point dimensions (Letter = 612x792).
    pub fn insert_blank_page(
        &mut self,
        at_index: usize,
        width_pt: f32,
        height_pt: f32,
    ) -> Result<(), JsValue> {
        pdf_engine::pages::insert_blank_page(&mut self.doc.doc, at_index, width_pt, height_pt)
            .map_err(js_err)?;
        self.doc.dirty = true;
        self.doc.sync_bytes().map_err(js_err)?;
        Ok(())
    }

    /// Apply a diagonal text watermark across all pages.
    pub fn add_watermark(
        &mut self,
        text: &str,
        font_size: f32,
        opacity: f32,
        rotation_deg: f32,
    ) -> Result<(), JsValue> {
        let opts = WatermarkOptions {
            text: text.to_string(),
            font_size: font_size.clamp(8.0, 200.0),
            opacity: opacity.clamp(0.05, 1.0),
            rotation_deg,
            ..Default::default()
        };
        pdf_engine::pages::add_watermark(&mut self.doc.doc, &opts).map_err(js_err)?;
        self.doc.dirty = true;
        self.doc.sync_bytes().map_err(js_err)?;
        Ok(())
    }

    /// Apply sequential Bates numbering across all pages.
    pub fn add_bates_numbers(
        &mut self,
        prefix: &str,
        suffix: &str,
        start_number: u64,
        digits: usize,
        position: &str,
    ) -> Result<(), JsValue> {
        let opts = BatesOptions {
            prefix: prefix.to_string(),
            suffix: suffix.to_string(),
            start_number,
            digits: digits.clamp(1, 12),
            position: position.to_string(),
            ..Default::default()
        };
        pdf_engine::pages::add_bates_numbers(&mut self.doc.doc, &opts).map_err(js_err)?;
        self.doc.dirty = true;
        self.doc.sync_bytes().map_err(js_err)?;
        Ok(())
    }

    /// Extract a 1-based inclusive page range `[start_page, end_page]` into a new PDF.
    pub fn extract_page_range(&self, start_page: usize, end_page: usize) -> Result<Vec<u8>, JsValue> {
        if start_page == 0 || end_page < start_page {
            return Err(js_err(format!(
                "Invalid 1-based page range: {start_page}..={end_page}"
            )));
        }
        let mut parts = pdf_engine::pages::split_document(
            &self.doc.doc,
            &[(start_page - 1, end_page - 1)],
        )
        .map_err(js_err)?;
        let Some(mut extracted) = parts.pop() else {
            return Err(js_err("No pages extracted"));
        };
        let mut buf = Vec::new();
        extracted.save_to(&mut buf).map_err(js_err)?;
        Ok(buf)
    }

    // -----------------------------------------------------------------------
    // Form filling & annotations
    // -----------------------------------------------------------------------

    /// Set a text / dropdown / listbox form field value.
    pub fn set_field_value(&mut self, field_name: &str, value: &str) -> Result<(), JsValue> {
        pdf_engine::forms::set_field_value(&mut self.doc.doc, field_name, value).map_err(js_err)?;
        self.doc.dirty = true;
        self.doc.sync_bytes().map_err(js_err)?;
        Ok(())
    }

    /// Set a checkbox form field checked state.
    pub fn set_checkbox(&mut self, field_name: &str, checked: bool) -> Result<(), JsValue> {
        pdf_engine::forms::set_checkbox(&mut self.doc.doc, field_name, checked).map_err(js_err)?;
        self.doc.dirty = true;
        self.doc.sync_bytes().map_err(js_err)?;
        Ok(())
    }

    /// Set a radio button group selection.
    pub fn set_radio(
        &mut self,
        field_name: &str,
        export_value: Option<String>,
    ) -> Result<(), JsValue> {
        pdf_engine::forms::set_radio(&mut self.doc.doc, field_name, export_value.as_deref())
            .map_err(js_err)?;
        self.doc.dirty = true;
        self.doc.sync_bytes().map_err(js_err)?;
        Ok(())
    }

    /// Add an annotation serialized as `AnnotationInfo` JSON.
    pub fn add_annotation_json(&mut self, annot_json: &str) -> Result<(), JsValue> {
        let annot: AnnotationInfo = serde_json::from_str(annot_json).map_err(js_err)?;
        pdf_engine::annotations::add_annotation(&mut self.doc.doc, &annot).map_err(js_err)?;
        self.doc.dirty = true;
        self.doc.sync_bytes().map_err(js_err)?;
        Ok(())
    }

    /// Update the text contents of an existing annotation (e.g. FreeText or TextNote).
    pub fn set_annotation_contents(
        &mut self,
        page_index: usize,
        annot_id: &str,
        contents: &str,
    ) -> Result<bool, JsValue> {
        let updated = pdf_engine::annotations::set_annotation_contents(
            &mut self.doc.doc,
            page_index,
            annot_id,
            contents,
        )
        .map_err(js_err)?;
        if updated {
            self.doc.dirty = true;
            self.doc.sync_bytes().map_err(js_err)?;
        }
        Ok(updated)
    }

    /// Remove an annotation by page index and ID.
    pub fn remove_annotation(&mut self, page_index: usize, annot_id: &str) -> Result<bool, JsValue> {
        let removed =
            pdf_engine::annotations::remove_annotation(&mut self.doc.doc, page_index, annot_id)
                .map_err(js_err)?;
        if removed {
            self.doc.dirty = true;
            self.doc.sync_bytes().map_err(js_err)?;
        }
        Ok(removed)
    }

    /// Permanently burn in any Redact annotations.
    pub fn apply_redactions(&mut self) -> Result<usize, JsValue> {
        let count = pdf_engine::annotations::apply_redactions(&mut self.doc.doc).map_err(js_err)?;
        if count > 0 {
            self.doc.dirty = true;
            self.doc.sync_bytes().map_err(js_err)?;
        }
        Ok(count)
    }

    /// Update document metadata from JSON `DocumentMetadata`.
    pub fn set_metadata_json(&mut self, meta_json: &str) -> Result<(), JsValue> {
        let meta: DocumentMetadata = serde_json::from_str(meta_json).map_err(js_err)?;
        pdf_engine::pages::set_metadata(&mut self.doc.doc, &meta).map_err(js_err)?;
        self.doc.dirty = true;
        self.doc.sync_bytes().map_err(js_err)?;
        Ok(())
    }

    /// Serialize the current PDF to bytes for download.
    pub fn export_bytes(&mut self) -> Result<Vec<u8>, JsValue> {
        let bytes = self.doc.sync_bytes().map_err(js_err)?;
        Ok((*bytes).clone())
    }
}

/// Merge an array of `Uint8Array` PDF buffers into a single PDF.
#[wasm_bindgen]
pub fn merge_pdfs(files: Array) -> Result<Vec<u8>, JsValue> {
    if files.length() == 0 {
        return Err(js_err("At least one PDF is required to merge"));
    }
    let mut docs = Vec::with_capacity(files.length() as usize);
    for item in files.iter() {
        let bytes = Uint8Array::new(&item).to_vec();
        let doc = lopdf::Document::load_mem(&bytes).map_err(js_err)?;
        docs.push(doc);
    }
    let mut merged = pdf_engine::pages::merge_documents(&docs).map_err(js_err)?;
    let mut buf = Vec::new();
    merged.save_to(&mut buf).map_err(js_err)?;
    Ok(buf)
}

/// Generate a built-in sample PDF fixture (`"locked"`, `"xfa"`, `"portfolio"`, `"form"`, `"simple"`).
#[wasm_bindgen]
pub fn sample_pdf(kind: &str) -> Result<Vec<u8>, JsValue> {
    let res = match kind {
        "locked" => pdf_engine::fixtures::make_locked_pdf(),
        "xfa" => pdf_engine::fixtures::make_xfa_pdf(),
        "portfolio" => pdf_engine::fixtures::make_portfolio_pdf(),
        "form" => pdf_engine::fixtures::make_form_pdf(),
        _ => pdf_engine::fixtures::make_simple_pdf("adobesucks Interactive Demo", 3),
    };
    res.map_err(js_err)
}

/// Version string of the WASM PDF engine.
#[wasm_bindgen]
pub fn engine_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}
