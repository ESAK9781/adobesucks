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

/// Stateful in-browser PDF document backed by `pdf-engine` with shared Rust Undo/Redo history.
#[wasm_bindgen]
pub struct WasmPdfDoc {
    doc: PdfDocument,
    original_bytes: std::sync::Arc<Vec<u8>>,
    current_page: usize,
    history: pdf_engine::UndoHistory,
}

impl WasmPdfDoc {
    fn with_undo<T>(
        &mut self,
        label: &str,
        page: usize,
        coalesce_key: Option<&str>,
        f: impl FnOnce(&mut PdfDocument) -> Result<T, JsValue>,
    ) -> Result<T, JsValue> {
        let snap = self.doc.raw_bytes.clone();
        let was_dirty = self.doc.dirty;
        let pushed = match coalesce_key {
            Some(key) => self.history.push_coalesced(key, label, snap.clone(), page),
            None => {
                self.history.push(label, snap.clone(), page);
                true
            }
        };
        match f(&mut self.doc) {
            Ok(v) => Ok(v),
            Err(err) => {
                if pushed {
                    self.history.pop_last();
                }
                if let Ok(mut restored) = PdfDocument::from_bytes((*snap).clone()) {
                    restored.dirty = was_dirty;
                    self.doc = restored;
                }
                Err(err)
            }
        }
    }
}

#[wasm_bindgen]
impl WasmPdfDoc {
    /// Load a PDF from raw bytes (`Uint8Array`).
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: &[u8]) -> Result<WasmPdfDoc, JsValue> {
        let doc = PdfDocument::from_bytes(bytes.to_vec()).map_err(js_err)?;
        let original_bytes = doc.raw_bytes.clone();
        Ok(Self {
            doc,
            original_bytes,
            current_page: 0,
            history: pdf_engine::UndoHistory::default(),
        })
    }

    /// Record the currently viewed 0-based page so Undo returns the user to the right page.
    pub fn set_current_page(&mut self, page_index: usize) {
        self.current_page = page_index;
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn undo_label(&self) -> Option<String> {
        self.history.undo_label().map(str::to_string)
    }

    pub fn redo_label(&self) -> Option<String> {
        self.history.redo_label().map(str::to_string)
    }

    /// Undo the last edit, returning the restored 0-based page index (or `undefined` if nothing to undo).
    pub fn undo(&mut self, current_page: usize) -> Result<Option<usize>, JsValue> {
        let Some(entry) = self.history.undo(self.doc.raw_bytes.clone(), current_page) else {
            return Ok(None);
        };
        let mut restored = PdfDocument::from_bytes((*entry.pdf_bytes).clone()).map_err(js_err)?;
        restored.dirty = restored.raw_bytes.as_slice() != self.original_bytes.as_slice();
        self.current_page = entry.page_index;
        self.doc = restored;
        Ok(Some(entry.page_index))
    }

    /// Redo the last undone edit, returning the restored 0-based page index (or `undefined` if nothing to redo).
    pub fn redo(&mut self, current_page: usize) -> Result<Option<usize>, JsValue> {
        let Some(entry) = self.history.redo(self.doc.raw_bytes.clone(), current_page) else {
            return Ok(None);
        };
        let mut restored = PdfDocument::from_bytes((*entry.pdf_bytes).clone()).map_err(js_err)?;
        restored.dirty = restored.raw_bytes.as_slice() != self.original_bytes.as_slice();
        self.current_page = entry.page_index;
        self.doc = restored;
        Ok(Some(entry.page_index))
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
        let page = self.current_page;
        let report = self.with_undo("Strip locks", page, None, |doc| {
            doc.strip_all_restrictions().map_err(js_err)
        })?;
        serde_json::to_string(&report).map_err(js_err)
    }

    /// Apply a document lock (sets ReadOnly on form fields and attaches a `/Perms /DocMDP` lock).
    /// Returns the number of form fields locked.
    pub fn lock_document(&mut self) -> Result<usize, JsValue> {
        let page = self.current_page;
        self.with_undo("Lock PDF", page, None, |doc| {
            let locked = pdf_engine::security::apply_pdf_lock(&mut doc.doc).map_err(js_err)?;
            doc.dirty = true;
            doc.sync_bytes().map_err(js_err)?;
            Ok(locked)
        })
    }

    /// Return editable text lines on `page_index` as a JSON array of `{ text, rect, font_size }`.
    pub fn page_text_lines_json(&self, page_index: usize) -> Result<String, JsValue> {
        #[derive(Serialize)]
        struct TextLineOut {
            text: String,
            rect: pdf_engine::PdfRect,
            font_size: f32,
        }

        let pt = pdf_engine::textsel::PageText::build(&self.doc.doc, page_index);
        let mut lines: Vec<TextLineOut> = Vec::new();
        let mut i = 0;
        while i < pt.chars.len() {
            let line_id = pt.chars[i].line;
            let mut text = String::new();
            let mut x1 = f32::INFINITY;
            let mut y1 = f32::INFINITY;
            let mut x2 = f32::NEG_INFINITY;
            let mut y2 = f32::NEG_INFINITY;
            let mut max_h = 0.0_f32;
            while i < pt.chars.len() && pt.chars[i].line == line_id {
                let c = &pt.chars[i];
                text.push_str(&c.text);
                if c.rect.width() > 0.0 || c.rect.height() > 0.0 {
                    x1 = x1.min(c.rect.x1);
                    y1 = y1.min(c.rect.y1);
                    x2 = x2.max(c.rect.x2);
                    y2 = y2.max(c.rect.y2);
                    max_h = max_h.max(c.rect.height());
                }
                i += 1;
            }
            let trimmed = text.trim();
            if !trimmed.is_empty() && x1.is_finite() && x2 > x1 && y2 > y1 {
                let candidate = pdf_engine::PdfRect::new(x1, y1, x2, y2);
                // If an earlier line is heavily overlapped by this later (topmost) line, replace it
                // so re-editing a previously edited line shows the latest replacement text.
                lines.retain(|prev| {
                    let ix1 = prev.rect.x1.max(candidate.x1);
                    let iy1 = prev.rect.y1.max(candidate.y1);
                    let ix2 = prev.rect.x2.min(candidate.x2);
                    let iy2 = prev.rect.y2.min(candidate.y2);
                    if ix2 <= ix1 || iy2 <= iy1 {
                        return true;
                    }
                    let inter = (ix2 - ix1) * (iy2 - iy1);
                    let prev_area = (prev.rect.width() * prev.rect.height()).max(1.0);
                    (inter / prev_area) < 0.55
                });
                lines.push(TextLineOut {
                    text: trimmed.to_string(),
                    rect: candidate,
                    font_size: (max_h * 0.85).clamp(7.0, 48.0),
                });
            }
        }
        serde_json::to_string(&lines).map_err(js_err)
    }

    /// Cover a text region on `page_index` with white and draw replacement Helvetica text.
    pub fn replace_text_region(
        &mut self,
        page_index: usize,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        new_text: &str,
        font_size: f32,
    ) -> Result<(), JsValue> {
        let rect = pdf_engine::PdfRect::new(x1, y1, x2, y2);
        self.with_undo("Edit text", page_index, None, |doc| {
            pdf_engine::pages::replace_text_region(&mut doc.doc, page_index, rect, new_text, font_size)
                .map_err(js_err)?;
            doc.dirty = true;
            doc.sync_bytes().map_err(js_err)?;
            Ok(())
        })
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
        self.history.push("Nuke PDF", self.doc.raw_bytes.clone(), self.current_page);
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
        self.history.push("Convert XFA", self.doc.raw_bytes.clone(), self.current_page);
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
        self.history.push("Flatten portfolio", self.doc.raw_bytes.clone(), self.current_page);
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
            self.history.push("Auto De-Adobe", self.doc.raw_bytes.clone(), self.current_page);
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
        self.with_undo("Rotate page", page_index, None, |doc| {
            pdf_engine::pages::rotate_page(&mut doc.doc, page_index, delta_deg).map_err(js_err)?;
            doc.dirty = true;
            doc.sync_bytes().map_err(js_err)?;
            Ok(())
        })
    }

    /// Delete a 0-based page (refuses to delete the last remaining page).
    pub fn delete_page(&mut self, page_index: usize) -> Result<(), JsValue> {
        self.with_undo("Delete page", page_index, None, |doc| {
            pdf_engine::pages::delete_pages(&mut doc.doc, &[page_index]).map_err(js_err)?;
            doc.dirty = true;
            doc.sync_bytes().map_err(js_err)?;
            Ok(())
        })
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
        self.with_undo("Reorder pages", from_index, None, |doc| {
            pdf_engine::pages::reorder_pages(&mut doc.doc, &order).map_err(js_err)?;
            doc.dirty = true;
            doc.sync_bytes().map_err(js_err)?;
            Ok(())
        })
    }

    /// Insert a blank page at `at_index` with given point dimensions (Letter = 612x792).
    pub fn insert_blank_page(
        &mut self,
        at_index: usize,
        width_pt: f32,
        height_pt: f32,
    ) -> Result<(), JsValue> {
        self.with_undo("Insert blank page", at_index, None, |doc| {
            pdf_engine::pages::insert_blank_page(&mut doc.doc, at_index, width_pt, height_pt)
                .map_err(js_err)?;
            doc.dirty = true;
            doc.sync_bytes().map_err(js_err)?;
            Ok(())
        })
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
        let page = self.current_page;
        self.with_undo("Watermark", page, None, |doc| {
            pdf_engine::pages::add_watermark(&mut doc.doc, &opts).map_err(js_err)?;
            doc.dirty = true;
            doc.sync_bytes().map_err(js_err)?;
            Ok(())
        })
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
        let page = self.current_page;
        self.with_undo("Bates numbering", page, None, |doc| {
            pdf_engine::pages::add_bates_numbers(&mut doc.doc, &opts).map_err(js_err)?;
            doc.dirty = true;
            doc.sync_bytes().map_err(js_err)?;
            Ok(())
        })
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

    /// Set a text / dropdown / listbox form field value (coalesces rapid typing into one undo step).
    pub fn set_field_value(&mut self, field_name: &str, value: &str) -> Result<(), JsValue> {
        let page = self.current_page;
        let key = format!("field:{field_name}");
        self.with_undo("Edit field", page, Some(&key), |doc| {
            pdf_engine::forms::set_field_value(&mut doc.doc, field_name, value).map_err(js_err)?;
            doc.dirty = true;
            doc.sync_bytes().map_err(js_err)?;
            Ok(())
        })
    }

    /// Set a checkbox form field checked state.
    pub fn set_checkbox(&mut self, field_name: &str, checked: bool) -> Result<(), JsValue> {
        let page = self.current_page;
        self.with_undo("Toggle checkbox", page, None, |doc| {
            pdf_engine::forms::set_checkbox(&mut doc.doc, field_name, checked).map_err(js_err)?;
            doc.dirty = true;
            doc.sync_bytes().map_err(js_err)?;
            Ok(())
        })
    }

    /// Set a radio button group selection.
    pub fn set_radio(
        &mut self,
        field_name: &str,
        export_value: Option<String>,
    ) -> Result<(), JsValue> {
        let page = self.current_page;
        self.with_undo("Select radio", page, None, |doc| {
            pdf_engine::forms::set_radio(&mut doc.doc, field_name, export_value.as_deref())
                .map_err(js_err)?;
            doc.dirty = true;
            doc.sync_bytes().map_err(js_err)?;
            Ok(())
        })
    }

    /// Add an annotation serialized as `AnnotationInfo` JSON.
    pub fn add_annotation_json(&mut self, annot_json: &str) -> Result<(), JsValue> {
        let annot: AnnotationInfo = serde_json::from_str(annot_json).map_err(js_err)?;
        let page = annot.page_index;
        self.with_undo("Add annotation", page, None, |doc| {
            pdf_engine::annotations::add_annotation(&mut doc.doc, &annot).map_err(js_err)?;
            doc.dirty = true;
            doc.sync_bytes().map_err(js_err)?;
            Ok(())
        })
    }

    /// Update the text contents of an existing annotation (coalesces rapid typing into one undo step).
    pub fn set_annotation_contents(
        &mut self,
        page_index: usize,
        annot_id: &str,
        contents: &str,
    ) -> Result<bool, JsValue> {
        let key = format!("annot:{page_index}:{annot_id}");
        let prev_len = self.history.undo_len();
        let updated = self.with_undo("Edit annotation", page_index, Some(&key), |doc| {
            let updated = pdf_engine::annotations::set_annotation_contents(
                &mut doc.doc,
                page_index,
                annot_id,
                contents,
            )
            .map_err(js_err)?;
            if updated {
                doc.dirty = true;
                doc.sync_bytes().map_err(js_err)?;
            }
            Ok(updated)
        })?;
        if !updated && self.history.undo_len() > prev_len {
            self.history.pop_last();
        }
        Ok(updated)
    }

    /// Remove an annotation by page index and ID.
    pub fn remove_annotation(&mut self, page_index: usize, annot_id: &str) -> Result<bool, JsValue> {
        let removed = self.with_undo("Delete annotation", page_index, None, |doc| {
            let removed =
                pdf_engine::annotations::remove_annotation(&mut doc.doc, page_index, annot_id)
                    .map_err(js_err)?;
            if removed {
                doc.dirty = true;
                doc.sync_bytes().map_err(js_err)?;
            }
            Ok(removed)
        })?;
        if !removed {
            self.history.pop_last();
        }
        Ok(removed)
    }

    /// Permanently burn in any Redact annotations.
    pub fn apply_redactions(&mut self) -> Result<usize, JsValue> {
        let page = self.current_page;
        let count = self.with_undo("Apply redactions", page, None, |doc| {
            let count = pdf_engine::annotations::apply_redactions(&mut doc.doc).map_err(js_err)?;
            if count > 0 {
                doc.dirty = true;
                doc.sync_bytes().map_err(js_err)?;
            }
            Ok(count)
        })?;
        if count == 0 {
            self.history.pop_last();
        }
        Ok(count)
    }

    /// Update document metadata from JSON `DocumentMetadata`.
    pub fn set_metadata_json(&mut self, meta_json: &str) -> Result<(), JsValue> {
        let meta: DocumentMetadata = serde_json::from_str(meta_json).map_err(js_err)?;
        let page = self.current_page;
        self.with_undo("Edit metadata", page, None, |doc| {
            pdf_engine::pages::set_metadata(&mut doc.doc, &meta).map_err(js_err)?;
            doc.dirty = true;
            doc.sync_bytes().map_err(js_err)?;
            Ok(())
        })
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
