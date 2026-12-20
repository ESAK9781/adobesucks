//! Acrobat-style text selection for the Highlight / Underline / StrikeOut tools: press on a
//! character and drag to another to select everything in reading order between them; double
//! click selects a word, triple click a line. Presses far from any text fall back to an area
//! drag (which selects the characters inside the box, or a plain box on scanned pages).

use crate::AdobeSucksApp;
use crate::overlays::{self, PageGeom};
use crate::state::{DragPreview, ToolMode};
use gpui::Context;
use pdf_engine::textsel::{PageText, quad_bounds};
use pdf_engine::{AnnotationInfo, AnnotationKind, PdfRect};
use std::rc::Rc;

pub(crate) fn is_markup_tool(t: ToolMode) -> bool {
    matches!(t, ToolMode::Highlight | ToolMode::Underline | ToolMode::StrikeOut)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelMode {
    Char,
    Word,
    Line,
}

/// An in-progress text selection (character range `[sel.0, sel.1)` in content order).
pub(crate) struct TextSel {
    pub text: Rc<PageText>,
    mode: SelMode,
    anchor_caret: usize,
    anchor_range: (usize, usize),
    pub sel: (usize, usize),
}

impl TextSel {
    /// Start a selection from a press at PDF point `p`; `None` when it is not on text.
    pub fn begin(text: Rc<PageText>, p: (f32, f32), clicks: usize) -> Option<TextSel> {
        let hit = text.press_caret(p.0, p.1)?;
        let mut mode = match clicks {
            0 | 1 => SelMode::Char,
            2 => SelMode::Word,
            _ => SelMode::Line,
        };
        let range = match mode {
            SelMode::Char => None,
            SelMode::Word => text.word_range(hit.index),
            SelMode::Line => text.line_range(hit.index),
        };
        if range.is_none() {
            mode = SelMode::Char;
        }
        let anchor_range = range.unwrap_or((hit.caret, hit.caret));
        Some(TextSel { text, mode, anchor_caret: hit.caret, anchor_range, sel: anchor_range })
    }

    pub fn update(&mut self, p: (f32, f32)) {
        let Some(h) = self.text.caret_at(p.0, p.1) else { return };
        self.sel = match self.mode {
            SelMode::Char => (self.anchor_caret.min(h.caret), self.anchor_caret.max(h.caret)),
            m => {
                let r = if m == SelMode::Word { self.text.word_range(h.index) } else { self.text.line_range(h.index) }
                    .unwrap_or((h.index, h.index + 1));
                (self.anchor_range.0.min(r.0), self.anchor_range.1.max(r.1))
            }
        };
    }

    pub fn quads(&self) -> Vec<[f32; 8]> {
        self.text.quads(self.sel.0, self.sel.1)
    }
}

/// Display-pixel polygons (TL, TR, BR, BL) for PDF-space quads.
pub(crate) fn display_polys(geom: &PageGeom, quads: &[[f32; 8]]) -> Vec<[(f32, f32); 4]> {
    quads
        .iter()
        .map(|q| [geom.point(q[0], q[1]), geom.point(q[2], q[3]), geom.point(q[6], q[7]), geom.point(q[4], q[5])])
        .collect()
}

impl AdobeSucksApp {
    pub(crate) fn page_geom(&self, page: usize) -> Option<PageGeom> {
        let tab = self.state.current_tab()?;
        let info = tab.page_infos.get(page).cloned()?;
        let (w, h) = info.display_size();
        Some(PageGeom { info, disp_w: w * tab.zoom, disp_h: h * tab.zoom })
    }

    /// Glyph layout of `page`, cached per document version.
    pub(crate) fn page_text(&mut self, page: usize) -> Option<Rc<PageText>> {
        let tab = self.state.current_tab()?;
        let key = (tab.id.clone(), page);
        let ver = tab.doc_version;
        if let Some((v, t)) = self.canvas_rt.text_cache.get(&key)
            && *v == ver
        {
            return Some(t.clone());
        }
        let t = Rc::new(PageText::build(&tab.doc.doc, page));
        if self.canvas_rt.text_cache.len() > 24 {
            self.canvas_rt.text_cache.clear();
        }
        self.canvas_rt.text_cache.insert(key, (ver, t.clone()));
        Some(t)
    }

    /// Pointer moved over a page with a text-markup tool: I-beam over text.
    pub(crate) fn text_hover(&mut self, page: usize, win: (f32, f32), origin: (f32, f32), cx: &mut Context<Self>) {
        if !is_markup_tool(self.state.tool) || self.canvas_rt.is_dragging() {
            return;
        }
        let Some(geom) = self.page_geom(page) else { return };
        let Some(text) = self.page_text(page) else { return };
        let p = geom.to_pdf(win.0 - origin.0, win.1 - origin.1);
        let over = text.press_caret(p.0, p.1).is_some();
        if over != self.state.text_hover {
            self.state.text_hover = over;
            cx.notify();
        }
    }

    /// Live preview for a text selection.
    pub(crate) fn text_preview(&self, page: usize, tool: ToolMode, geom: &PageGeom, quads: &[[f32; 8]], rect: (f32, f32, f32, f32), area: bool) -> DragPreview {
        DragPreview { page, tool, rect, ink: Vec::new(), text_quads: display_polys(geom, quads), area }
    }

    /// Create one markup annotation (Highlight / Underline / StrikeOut) covering `quads`.
    pub(crate) fn add_markup(&mut self, tool: ToolMode, page: usize, quads: Vec<[f32; 8]>, cx: &mut Context<Self>) {
        let Some(geom) = self.page_geom(page) else { return };
        let Some(bounds) = quads.iter().map(quad_bounds).reduce(|a, b| PdfRect::new(a.x1.min(b.x1), a.y1.min(b.y1), a.x2.max(b.x2), a.y2.max(b.y2))) else {
            return;
        };
        let color = self.state.active_color;
        let Some(annot) = overlays::new_annotation_from_drag(tool, page, bounds, &[], geom.crop_bounds(), color) else { return };
        let AnnotationInfo { id, kind, .. } = annot.clone();
        debug_assert!(matches!(kind, AnnotationKind::Highlight | AnnotationKind::Underline | AnnotationKind::StrikeOut));
        let ok = self
            .edit_tab("Add annotation", cx, |doc| pdf_engine::annotations::add_markup_annotation(&mut doc.doc, &annot, &quads))
            .is_some();
        if ok && let Some(tab) = self.state.current_tab_mut() {
            tab.current_page = page;
            tab.selected_annotation_id = Some(id);
            tab.selected_field_name = None;
        }
    }
}

impl AdobeSucksApp {
    /// Page geometry for the active tab (interaction tests).
    #[doc(hidden)]
    pub fn page_geom_for_test(&self, page: usize) -> Option<PageGeom> {
        self.page_geom(page)
    }
}
