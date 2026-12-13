//! Interactive overlay layer drawn on top of each rendered PDF page image.
//!
//! Layers, bottom to top:
//! 1. Search match highlights
//! 2. Annotations (highlight, underline, notes, redactions, stamps, ink, ...)
//! 3. AcroForm fields (signature blocks, checkboxes, text fields, dropdowns)
//! 4. Placement hint pill (when a creation tool is active)
//!
//! The root container receives mouse-down events for click-to-place tools. Child
//! elements that handle their own clicks stop propagation so the root never
//! double-handles a click.

use crate::state::{
    ActionDispatcher, DocumentTab, DragPreview, ModalKind, ToolMode, UiAction, WorkspaceState,
};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Div, Hsla, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, PathBuilder, Pixels, Rgba, SharedString, Styled, Window, canvas,
    div, point, px, rgb, rgba,
};
use pdf_engine::{
    AnnotationInfo, AnnotationKind, FormFieldInfo, FormFieldKind, PageInfo, PdfRect,
};
use std::cell::Cell;
use std::rc::Rc;

thread_local! {
    /// Window-space top-left of each painted page (for interaction tests).
    static PAGE_ORIGINS: std::cell::RefCell<std::collections::HashMap<usize, (f32, f32)>> = Default::default();
}

/// Window-space top-left of `page` as of the last paint.
#[doc(hidden)]
pub fn last_page_origin(page: usize) -> Option<(f32, f32)> {
    PAGE_ORIGINS.with(|m| m.borrow().get(&page).copied())
}

// ---------------------------------------------------------------------------
// Coordinate conversion
// ---------------------------------------------------------------------------

/// Convert a PDF-space rectangle (origin bottom-left, points) into display pixels
/// relative to the page's top-left corner. Returns `(left, top, width, height)`.
///
/// Degenerate page sizes yield an all-zero rectangle.
pub fn pdf_rect_to_display(
    rect: PdfRect,
    page_w_pt: f32,
    page_h_pt: f32,
    display_w_px: f32,
    display_h_px: f32,
) -> (f32, f32, f32, f32) {
    if page_w_pt <= 0.0 || page_h_pt <= 0.0 || display_w_px <= 0.0 || display_h_px <= 0.0 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let sx = display_w_px / page_w_pt;
    let sy = display_h_px / page_h_pt;
    let x1 = rect.x1.min(rect.x2);
    let x2 = rect.x1.max(rect.x2);
    let y1 = rect.y1.min(rect.y2);
    let y2 = rect.y1.max(rect.y2);
    let left = x1 * sx;
    let top = (page_h_pt - y2) * sy;
    let width = (x2 - x1) * sx;
    let height = (y2 - y1) * sy;
    (left, top, width, height)
}

/// Convert a display-pixel point (relative to the page's top-left) into PDF user space
/// (origin bottom-left, points). The result is clamped to the page bounds.
pub fn display_point_to_pdf(
    x_px: f32,
    y_px: f32,
    page_w_pt: f32,
    page_h_pt: f32,
    display_w_px: f32,
    display_h_px: f32,
) -> (f32, f32) {
    if page_w_pt <= 0.0 || page_h_pt <= 0.0 || display_w_px <= 0.0 || display_h_px <= 0.0 {
        return (0.0, 0.0);
    }
    let x = (x_px / display_w_px * page_w_pt).clamp(0.0, page_w_pt);
    let y = (page_h_pt - y_px / display_h_px * page_h_pt).clamp(0.0, page_h_pt);
    (x, y)
}

/// Convert a single PDF-space point to display pixels relative to the page top-left
/// (page without rotation / crop offset; the live overlay uses [`PageGeom`]).
#[cfg(test)]
fn pdf_point_to_display(
    x: f32,
    y: f32,
    page_w_pt: f32,
    page_h_pt: f32,
    display_w_px: f32,
    display_h_px: f32,
) -> (f32, f32) {
    if page_w_pt <= 0.0 || page_h_pt <= 0.0 {
        return (0.0, 0.0);
    }
    (x / page_w_pt * display_w_px, (page_h_pt - y) / page_h_pt * display_h_px)
}

/// Shift (and if necessary shrink) a rectangle so it lies entirely within the page.
pub fn clamp_rect_to_page(rect: PdfRect, page_w_pt: f32, page_h_pt: f32) -> PdfRect {
    clamp_rect_to(rect, PdfRect::new(0.0, 0.0, page_w_pt, page_h_pt))
}

/// [`clamp_rect_to_page`] for an arbitrary bounding rectangle (e.g. a crop box with an origin).
pub fn clamp_rect_to(rect: PdfRect, bounds: PdfRect) -> PdfRect {
    let w = rect.width().min(bounds.width().max(0.0));
    let h = rect.height().min(bounds.height().max(0.0));
    let x1 = rect.x1.min(rect.x2).clamp(bounds.x1, (bounds.x2 - w).max(bounds.x1));
    let y1 = rect.y1.min(rect.y2).clamp(bounds.y1, (bounds.y2 - h).max(bounds.y1));
    PdfRect::new(x1, y1, x1 + w, y1 + h)
}

/// Highlight opacity. The appearance stream uses `/BM /Multiply` at this alpha, which on a
/// white page is identical to the plain alpha blend used for the live preview.
pub const HIGHLIGHT_OPACITY: f32 = 0.5;

/// Default visible signature size in points.
pub const DEFAULT_SIG_W_PT: f32 = 180.0;
pub const DEFAULT_SIG_H_PT: f32 = 54.0;

/// A default-sized signature rectangle centered on `(pdf_x, pdf_y)`. Not clamped;
/// use [`default_sig_rect_on_page`] to keep it inside the page.
pub fn default_sig_rect_at(pdf_x: f32, pdf_y: f32) -> PdfRect {
    PdfRect::new(
        pdf_x - DEFAULT_SIG_W_PT / 2.0,
        pdf_y - DEFAULT_SIG_H_PT / 2.0,
        pdf_x + DEFAULT_SIG_W_PT / 2.0,
        pdf_y + DEFAULT_SIG_H_PT / 2.0,
    )
}

/// [`default_sig_rect_at`] clamped inside the page bounds.
pub fn default_sig_rect_on_page(pdf_x: f32, pdf_y: f32, page_w_pt: f32, page_h_pt: f32) -> PdfRect {
    clamp_rect_to_page(default_sig_rect_at(pdf_x, pdf_y), page_w_pt, page_h_pt)
}

// ---------------------------------------------------------------------------
// Color helpers
// ---------------------------------------------------------------------------

/// Convert an annotation `[r, g, b]` (0..=1) color plus alpha into a gpui `Rgba`,
/// clamping every channel and treating NaN as 0.
pub fn annot_color_to_rgba(color: [f32; 3], alpha: f32) -> Rgba {
    let c = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    Rgba {
        r: c(color[0]),
        g: c(color[1]),
        b: c(color[2]),
        a: c(alpha),
    }
}

fn hsla(color: [f32; 3], alpha: f32) -> Hsla {
    annot_color_to_rgba(color, alpha).into()
}

// ---------------------------------------------------------------------------
// Tool helpers
// ---------------------------------------------------------------------------

/// Whether a tool creates something on click.
pub fn is_placement_tool(tool: ToolMode) -> bool {
    matches!(
        tool,
        ToolMode::Highlight
            | ToolMode::Underline
            | ToolMode::StrikeOut
            | ToolMode::TextBox
            | ToolMode::StickyNote
            | ToolMode::Rectangle
            | ToolMode::Redact
            | ToolMode::SignPlace
            | ToolMode::Ink
    )
}

/// Floating hint text shown while a placement tool is active.
pub fn placement_hint(tool: ToolMode) -> Option<&'static str> {
    Some(match tool {
        ToolMode::Highlight => "Drag over text to highlight",
        ToolMode::Underline => "Drag over text to underline",
        ToolMode::StrikeOut => "Drag over text to strike out",
        ToolMode::TextBox => "Click or drag to add a text box",
        ToolMode::StickyNote => "Click to add a note",
        ToolMode::Rectangle => "Drag to draw a box",
        ToolMode::Redact => "Drag to mark a redaction",
        ToolMode::SignPlace => "Click to place a signature",
        ToolMode::Ink => "Drag to draw",
        _ => return None,
    })
}

/// Build a new, well-sized annotation for `tool` anchored at `(pdf_x, pdf_y)`
/// (the click point becomes the top-left corner, except for notes which are centered).
/// Returns `None` for tools that do not create annotations from a bare click (including Ink).
pub fn new_annotation_for_tool(
    tool: ToolMode,
    page_index: usize,
    pdf_x: f32,
    pdf_y: f32,
    page_w_pt: f32,
    page_h_pt: f32,
    color: [f32; 3],
) -> Option<AnnotationInfo> {
    new_annotation_in_bounds(
        tool,
        page_index,
        pdf_x,
        pdf_y,
        PdfRect::new(0.0, 0.0, page_w_pt, page_h_pt),
        color,
    )
}

/// [`new_annotation_for_tool`] clamped to an arbitrary page bounds rectangle.
pub fn new_annotation_in_bounds(
    tool: ToolMode,
    page_index: usize,
    pdf_x: f32,
    pdf_y: f32,
    bounds: PdfRect,
    color: [f32; 3],
) -> Option<AnnotationInfo> {
    let (kind, w, h, opacity, contents, centered): (AnnotationKind, f32, f32, f32, Option<&str>, bool) =
        match tool {
            ToolMode::Highlight => (AnnotationKind::Highlight, 160.0, 14.0, HIGHLIGHT_OPACITY, None, false),
            ToolMode::Underline => (AnnotationKind::Underline, 160.0, 14.0, 1.0, None, false),
            ToolMode::StrikeOut => (AnnotationKind::StrikeOut, 160.0, 14.0, 1.0, None, false),
            ToolMode::TextBox => (AnnotationKind::FreeText, 180.0, 40.0, 1.0, Some(""), false),
            ToolMode::StickyNote => (AnnotationKind::TextNote, 22.0, 22.0, 1.0, Some(""), true),
            ToolMode::Rectangle => (AnnotationKind::Square, 120.0, 80.0, 1.0, None, false),
            ToolMode::Redact => (AnnotationKind::Redact, 140.0, 24.0, 1.0, None, false),
            _ => return None,
        };
    let raw = if centered {
        PdfRect::new(pdf_x - w / 2.0, pdf_y - h / 2.0, pdf_x + w / 2.0, pdf_y + h / 2.0)
    } else {
        PdfRect::new(pdf_x, pdf_y - h, pdf_x + w, pdf_y)
    };
    Some(make_annotation(
        kind,
        page_index,
        clamp_rect_to(raw, bounds),
        opacity,
        contents.map(str::to_string),
        Vec::new(),
        color,
    ))
}

fn make_annotation(
    kind: AnnotationKind,
    page_index: usize,
    rect: PdfRect,
    opacity: f32,
    contents: Option<String>,
    ink_paths: Vec<Vec<(f32, f32)>>,
    color: [f32; 3],
) -> AnnotationInfo {
    AnnotationInfo {
        id: uuid::Uuid::new_v4().to_string(),
        page_index,
        kind,
        rect,
        contents,
        author: std::env::var("USER").ok().filter(|s| !s.is_empty()),
        color,
        opacity,
        ink_paths,
    }
}

/// Build an annotation from a finished drag. `rect` is the dragged box in PDF space;
/// `ink` holds the freehand points (PDF space) for the Ink tool.
pub fn new_annotation_from_drag(
    tool: ToolMode,
    page_index: usize,
    rect: PdfRect,
    ink: &[(f32, f32)],
    bounds: PdfRect,
    color: [f32; 3],
) -> Option<AnnotationInfo> {
    let rect = clamp_rect_to(rect, bounds);
    let (kind, opacity, contents) = match tool {
        ToolMode::Highlight => (AnnotationKind::Highlight, HIGHLIGHT_OPACITY, None),
        ToolMode::Underline => (AnnotationKind::Underline, 1.0, None),
        ToolMode::StrikeOut => (AnnotationKind::StrikeOut, 1.0, None),
        ToolMode::TextBox => (AnnotationKind::FreeText, 1.0, Some(String::new())),
        ToolMode::Rectangle => (AnnotationKind::Square, 1.0, None),
        ToolMode::Redact => (AnnotationKind::Redact, 1.0, None),
        ToolMode::Ink => {
            if ink.len() < 2 {
                return None;
            }
            let (mut x1, mut y1, mut x2, mut y2) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for &(x, y) in ink {
                x1 = x1.min(x);
                y1 = y1.min(y);
                x2 = x2.max(x);
                y2 = y2.max(y);
            }
            let r = PdfRect::new(x1 - 2.0, y1 - 2.0, x2 + 2.0, y2 + 2.0);
            return Some(make_annotation(AnnotationKind::Ink, page_index, r, 1.0, None, vec![ink.to_vec()], color));
        }
        _ => return None,
    };
    if rect.width() < 1.0 || rect.height() < 1.0 {
        return None;
    }
    Some(make_annotation(kind, page_index, rect, opacity, contents, Vec::new(), color))
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------
//
// The PDF bitmap already contains every annotation and widget appearance stream, so the
// overlay draws interaction chrome only: hit areas, hover/selection rings, the delete
// button, note bubbles, inline editors and drag previews.

/// Geometry context for one page: maps PDF space to/from display pixels, honouring the
/// crop-box origin and `/Rotate`.
#[derive(Clone)]
pub struct PageGeom {
    pub info: PageInfo,
    pub disp_w: f32,
    pub disp_h: f32,
}

impl PageGeom {
    /// Display pixels per displayed point.
    pub fn scale(&self) -> f32 {
        let (w, _) = self.info.display_size();
        if w > 0.0 { self.disp_w / w } else { 1.0 }
    }

    /// PDF rect -> `(left, top, width, height)` in display pixels.
    pub fn rect(&self, r: PdfRect) -> (f32, f32, f32, f32) {
        let s = self.scale();
        let (l, t, w, h) = self.info.pdf_rect_to_display(r);
        (l * s, t * s, w * s, h * s)
    }

    /// PDF point -> display pixels relative to the page top-left.
    pub fn point(&self, x: f32, y: f32) -> (f32, f32) {
        let s = self.scale();
        let (dx, dy) = self.info.pdf_to_display(x, y);
        (dx * s, dy * s)
    }

    /// Display pixel position (relative to the page top-left) -> PDF user space, clamped to the crop box.
    pub fn to_pdf(&self, x_px: f32, y_px: f32) -> (f32, f32) {
        let s = self.scale().max(1e-6);
        let (x, y) = self.info.display_to_pdf(x_px / s, y_px / s);
        let b = self.crop_bounds();
        (x.clamp(b.x1, b.x2), y.clamp(b.y1, b.y2))
    }

    /// Display-pixel rect -> PDF rect.
    pub fn rect_to_pdf(&self, l: f32, t: f32, w: f32, h: f32) -> PdfRect {
        let s = self.scale().max(1e-6);
        self.info.display_rect_to_pdf(l / s, t / s, w / s, h / s)
    }

    /// The page's crop box in PDF space.
    pub fn crop_bounds(&self) -> PdfRect {
        PdfRect::new(
            self.info.origin_x,
            self.info.origin_y,
            self.info.origin_x + self.info.width_pt,
            self.info.origin_y + self.info.height_pt,
        )
    }
}

fn placed(r: (f32, f32, f32, f32)) -> Div {
    div()
        .absolute()
        .left(px(r.0))
        .top(px(r.1))
        .w(px(r.2.max(1.0)))
        .h(px(r.3.max(1.0)))
}

/// Tools under which existing annotations / fields can be clicked.
fn is_interactive_tool(tool: ToolMode) -> bool {
    matches!(tool, ToolMode::Select | ToolMode::FormEdit)
}

/// Render the full interactive overlay for `page_index` of `tab`.
pub fn render_page_overlays(
    state: &WorkspaceState,
    tab: &DocumentTab,
    page_index: usize,
    display_width_px: f32,
    display_height_px: f32,
    dispatch: ActionDispatcher,
) -> AnyElement {
    let info = tab.page_infos.get(page_index).cloned().unwrap_or(PageInfo {
        index: page_index,
        width_pt: 612.0,
        height_pt: 792.0,
        rotation: 0,
        origin_x: 0.0,
        origin_y: 0.0,
    });
    let geom = PageGeom { info, disp_w: display_width_px, disp_h: display_height_px };
    let theme = state.theme;
    let tool = state.tool;
    let placing = is_placement_tool(tool);
    let interactive = is_interactive_tool(tool);

    let mut children: Vec<AnyElement> = Vec::new();

    // Bounds capture: lets the root mouse-down handler convert window coords to page coords.
    let bounds_cell: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::new(Cell::new(None));
    {
        let cell = bounds_cell.clone();
        children.push(
            canvas(
                move |bounds, _, _| {
                    cell.set(Some(bounds));
                    PAGE_ORIGINS.with(|m| {
                        m.borrow_mut().insert(page_index, (f32::from(bounds.origin.x), f32::from(bounds.origin.y)));
                    });
                },
                |_, _, _, _| {},
            )
                .absolute()
                .size_full()
                .into_any_element(),
        );
    }

    // (a) Search highlights (standard subtle yellow; the active hit is stronger).
    for (i, m) in tab.search_matches.iter().enumerate() {
        if m.page_index != page_index {
            continue;
        }
        let Some(rect) = m.rect else { continue };
        let r = geom.rect(rect);
        let el = if i == tab.active_match_index {
            placed((r.0 - 1.0, r.1 - 1.0, r.2 + 2.0, r.3 + 2.0))
                .rounded(px(2.0))
                .bg(rgba(0xFFD60A66))
                .border_1()
                .border_color(rgba(0xE0B800CC))
        } else {
            placed(r).rounded(px(2.0)).bg(rgba(0xFFD60A38))
        };
        children.push(el.into_any_element());
    }

    // (b) Annotation chrome
    for annot in tab.annotations.iter().filter(|a| a.page_index == page_index) {
        let selected = tab.selected_annotation_id.as_deref() == Some(annot.id.as_str());
        let hovered = state.hover_annotation_id.as_deref() == Some(annot.id.as_str());
        let editing = (tab.editing_annotation_id.as_deref() == Some(annot.id.as_str()))
            .then_some(tab.editing_annotation_buffer.as_str());
        children.push(render_annotation(
            annot, &geom, &theme, AnnotState { selected, hovered, editing, interactive }, &dispatch,
        ));
    }

    // (c) Form field chrome
    for field in tab.form_fields.iter().filter(|f| f.page_index == page_index) {
        children.push(render_field(state, tab, field, page_index, &geom, &theme, &dispatch, &bounds_cell));
    }

    // (d) Drag preview
    if let Some(p) = state.drag_preview.as_ref().filter(|p| p.page == page_index) {
        children.push(render_drag_preview(p, state.active_color, &theme, geom.scale()));
    }

    // (e) Placement hint, once (on the current page only).
    if page_index == tab.current_page
        && let Some(hint) = placement_hint(tool)
    {
        children.push(
            div()
                .absolute()
                .top(px(8.0))
                .left(px(8.0))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .bg(theme.bg_surface_elevated.opacity(0.95))
                .border_1()
                .border_color(theme.border)
                .text_size(px(11.0))
                .text_color(theme.text_secondary)
                .child(hint)
                .into_any_element(),
        );
    }

    let mut root = div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .overflow_hidden()
        .children(children);

    if tool == ToolMode::Hand {
        root = root.cursor(gpui::CursorStyle::OpenHand);
    } else if placing {
        let markup = crate::actions_text::is_markup_tool(tool);
        root = if markup && state.text_hover { root.cursor(gpui::CursorStyle::IBeam) } else { root.cursor_crosshair() };
        if markup {
            let d = dispatch.clone();
            let cell = bounds_cell.clone();
            root = root.on_mouse_move(move |ev: &gpui::MouseMoveEvent, window: &mut Window, cx: &mut App| {
                if ev.pressed_button.is_some() {
                    return;
                }
                let Some(bounds) = cell.get() else { return };
                d(
                    UiAction::TextHover {
                        page: page_index,
                        win: (f32::from(ev.position.x), f32::from(ev.position.y)),
                        page_origin: (f32::from(bounds.origin.x), f32::from(bounds.origin.y)),
                    },
                    window,
                    cx,
                );
            });
        }
        let dispatch = dispatch.clone();
        let g = geom.clone();
        root = root.on_mouse_down(
            MouseButton::Left,
            move |ev: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                let Some(bounds) = bounds_cell.get() else { return };
                cx.stop_propagation();
                if tool == ToolMode::SignPlace {
                    let lx = f32::from(ev.position.x - bounds.origin.x);
                    let ly = f32::from(ev.position.y - bounds.origin.y);
                    let (x, y) = g.to_pdf(lx, ly);
                    let b = g.crop_bounds();
                    let rect = clamp_rect_to(default_sig_rect_at(x, y), b);
                    dispatch(
                        UiAction::OpenModal(ModalKind::SignDocument {
                            target_field: None,
                            target_page: page_index,
                            target_rect: rect,
                        }),
                        window,
                        cx,
                    );
                } else {
                    dispatch(
                        UiAction::CanvasPress {
                            page: page_index,
                            win: (f32::from(ev.position.x), f32::from(ev.position.y)),
                            page_origin: (f32::from(bounds.origin.x), f32::from(bounds.origin.y)),
                            clicks: ev.click_count,
                        },
                        window,
                        cx,
                    );
                }
            },
        );
    } else if interactive {
        // Clicking empty page area commits any pending edit and clears the selection.
        // Interactive children stop propagation, so this only fires for empty space.
        let dispatch = dispatch.clone();
        root = root.on_mouse_down(
            MouseButton::Left,
            move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                dispatch(UiAction::SelectField(None), window, cx);
                dispatch(UiAction::SelectAnnotation(None), window, cx);
            },
        );
    }

    root.into_any_element()
}

fn render_drag_preview(p: &DragPreview, color: [f32; 3], theme: &Theme, scale: f32) -> AnyElement {
    if !p.text_quads.is_empty() {
        return render_text_preview(p, color, theme, scale);
    }
    if crate::actions_text::is_markup_tool(p.tool) && !p.area {
        // Text selection with nothing selected yet.
        return div().into_any_element();
    }
    if p.tool == ToolMode::Ink {
        let pts = p.ink.clone();
        let stroke = hsla(color, 0.9);
        return canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                if pts.len() < 2 {
                    return;
                }
                let mut b = PathBuilder::stroke(px(2.0));
                b.move_to(point(bounds.origin.x + px(pts[0].0), bounds.origin.y + px(pts[0].1)));
                for &(x, y) in &pts[1..] {
                    b.line_to(point(bounds.origin.x + px(x), bounds.origin.y + px(y)));
                }
                if let Ok(path) = b.build() {
                    window.paint_path(path, stroke);
                }
            },
        )
        .absolute()
        .size_full()
        .into_any_element();
    }
    let el = placed(p.rect);
    match p.tool {
        ToolMode::Highlight => el.bg(hsla(color, HIGHLIGHT_OPACITY)),
        ToolMode::Underline => el.border_b_2().border_color(hsla(color, 0.9)),
        ToolMode::StrikeOut => el.flex().items_center().child(div().w_full().h(px(2.0)).bg(hsla(color, 0.9))),
        ToolMode::Redact => el.bg(rgba(0x00000066)).border_1().border_color(theme.danger),
        _ => el.border_1().border_color(theme.accent).bg(theme.accent_soft),
    }
    .into_any_element()
}

/// Live selection preview: the exact selected glyph spans (one polygon per line), styled like
/// the annotation that will be created.
fn render_text_preview(p: &DragPreview, color: [f32; 3], theme: &Theme, scale: f32) -> AnyElement {
    let polys = p.text_quads.clone();
    let tool = p.tool;
    let fill = hsla(color, HIGHLIGHT_OPACITY);
    let stroke = hsla(color, 0.9);
    let outline = p.area.then_some((p.rect, theme.accent));
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let at = |q: (f32, f32)| point(bounds.origin.x + px(q.0), bounds.origin.y + px(q.1));
            for q in &polys {
                // q: TL, TR, BR, BL
                match tool {
                    ToolMode::Highlight => {
                        let mut b = PathBuilder::fill();
                        b.move_to(at(q[0]));
                        b.line_to(at(q[1]));
                        b.line_to(at(q[2]));
                        b.line_to(at(q[3]));
                        b.close();
                        if let Ok(path) = b.build() {
                            window.paint_path(path, fill);
                        }
                    }
                    _ => {
                        let (a, z) = if tool == ToolMode::Underline {
                            let (vx, vy) = (q[0].0 - q[3].0, q[0].1 - q[3].1);
                            let l = vx.hypot(vy).max(1e-3);
                            let off = (1.2 * scale).min(l * 0.25) / l;
                            ((q[3].0 + vx * off, q[3].1 + vy * off), (q[2].0 + vx * off, q[2].1 + vy * off))
                        } else {
                            (((q[0].0 + q[3].0) / 2.0, (q[0].1 + q[3].1) / 2.0), ((q[1].0 + q[2].0) / 2.0, (q[1].1 + q[2].1) / 2.0))
                        };
                        let mut b = PathBuilder::stroke(px((1.0 * scale).max(1.0)));
                        b.move_to(at(a));
                        b.line_to(at(z));
                        if let Ok(path) = b.build() {
                            window.paint_path(path, stroke);
                        }
                    }
                }
            }
            if let Some((r, c)) = outline {
                let mut b = PathBuilder::stroke(px(1.0));
                b.move_to(at((r.0, r.1)));
                b.line_to(at((r.0 + r.2, r.1)));
                b.line_to(at((r.0 + r.2, r.1 + r.3)));
                b.line_to(at((r.0, r.1 + r.3)));
                b.close();
                if let Ok(path) = b.build() {
                    window.paint_path(path, c);
                }
            }
        },
    )
    .absolute()
    .size_full()
    .into_any_element()
}

#[derive(Clone, Copy)]
struct AnnotState<'a> {
    selected: bool,
    hovered: bool,
    /// Live text while the annotation is being edited inline.
    editing: Option<&'a str>,
    interactive: bool,
}

/// Blinking-free caret bar.
fn caret(color: Hsla, height: f32) -> Div {
    div().flex_none().w(px(1.5)).h(px(height)).bg(color)
}

fn render_annotation(
    annot: &AnnotationInfo,
    geom: &PageGeom,
    theme: &Theme,
    st: AnnotState,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let r = geom.rect(annot.rect);
    let is_note = annot.kind == AnnotationKind::TextNote;
    // Sticky notes keep a minimum comfortable hit size.
    let (l, t, w, h) = if is_note {
        let size = r.2.max(r.3).clamp(18.0, 28.0);
        (r.0, r.1, size, size)
    } else {
        (r.0, r.1, r.2.max(4.0), r.3.max(4.0))
    };

    let mut hit = placed((l, t, w, h))
        .id(SharedString::from(format!("annot-{}", annot.id)));
    if st.hovered && !st.selected && st.interactive {
        hit = hit.border_1().border_color(theme.accent.opacity(0.55)).rounded(px(1.0));
    }
    if st.interactive {
        let id = annot.id.clone();
        let d = dispatch.clone();
        let kind = annot.kind.clone();
        let page_index = annot.page_index;
        let editable = matches!(kind, AnnotationKind::TextNote | AnnotationKind::FreeText);
        hit = hit.cursor_pointer().on_mouse_down(
            MouseButton::Left,
            move |ev: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                cx.stop_propagation();
                if kind == AnnotationKind::Link {
                    d(UiAction::FollowLink { page_index, id: id.clone() }, window, cx);
                } else if editable && ev.click_count >= 2 {
                    d(UiAction::BeginAnnotationEdit(id.clone()), window, cx);
                } else {
                    d(UiAction::SelectField(None), window, cx);
                    d(UiAction::SelectAnnotation(Some(id.clone())), window, cx);
                }
            },
        );
        let id = annot.id.clone();
        let d = dispatch.clone();
        hit = hit.on_hover(move |hovered: &bool, window: &mut Window, cx: &mut App| {
            d(UiAction::HoverAnnotation(hovered.then(|| id.clone())), window, cx);
        });
    }

    let mut layer = div().absolute().top_0().left_0().size_full().child(hit);

    // Note bubble: only on hover / selection (never as an invisible clickable box).
    if is_note && (st.hovered || st.selected) && st.editing.is_none() {
        let text = annot.contents.clone().unwrap_or_default();
        layer = layer.child(
            div()
                .absolute()
                .left(px(l + w + 6.0))
                .top(px(t))
                .w(px(200.0))
                .p(px(8.0))
                .rounded(px(6.0))
                .bg(theme.bg_surface_elevated)
                .border_1()
                .border_color(theme.border)
                .shadow_sm()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .when_some(annot.author.clone(), |d, a| {
                    d.child(div().text_size(px(10.0)).text_color(theme.text_muted).child(a))
                })
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(theme.text_primary)
                        .child(if text.is_empty() { "Empty note".to_string() } else { text }),
                ),
        );
    }

    // Inline editor.
    if let Some(buf) = st.editing {
        let fs = (11.0 * geom.scale()).clamp(9.0, 28.0);
        let (el, w_box) = if is_note {
            (placed((l + w + 6.0, t, 200.0, 64.0)), 200.0)
        } else {
            (placed((l, t, w.max(40.0), h.max(fs * 1.6))), w)
        };
        let overflows = buf.chars().count() as f32 * fs * 0.5 > w_box * (h / fs).max(1.0);
        let mut col = div().flex().flex_col().size_full().overflow_hidden();
        if overflows {
            col = col.justify_end();
        }
        layer = layer.child(
            el.p(px(4.0))
                .rounded(px(3.0))
                .bg(gpui::white())
                .border_1()
                .border_color(theme.accent)
                .shadow_sm()
                .text_size(px(fs))
                .line_height(px(fs * 1.3))
                .text_color(rgb(0x111317))
                .child(
                    col.child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_end()
                            .child(div().child(buf.to_string()))
                            .child(caret(theme.accent, fs * 1.1)),
                    ),
                ),
        );
    }

    if st.selected && st.interactive {
        let ring = div()
            .absolute()
            .left(px(l - 3.0))
            .top(px(t - 3.0))
            .w(px(w + 6.0))
            .h(px(h + 6.0))
            .rounded(px(3.0))
            .border_1()
            .border_color(theme.accent);
        // Keep the delete button fully inside the page so the overlay never clips it.
        let btn = 18.0;
        let bx = (l + w - 6.0).clamp(2.0, (geom.disp_w - btn - 2.0).max(2.0));
        let by = (t - 12.0).clamp(2.0, (geom.disp_h - btn - 2.0).max(2.0));
        let page_index = annot.page_index;
        let id = annot.id.clone();
        let d = dispatch.clone();
        let danger = theme.danger;
        let hover_bg = theme.bg_hover;
        let delete = div()
            .id(SharedString::from(format!("annot-del-{}", annot.id)))
            .absolute()
            .left(px(bx))
            .top(px(by))
            .size(px(btn))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(theme.bg_surface_elevated)
            .border_1()
            .border_color(theme.border)
            .shadow_sm()
            .text_color(theme.text_secondary)
            .text_size(px(12.0))
            .cursor_pointer()
            .hover(move |s| s.bg(danger).text_color(gpui::white()).border_color(hover_bg))
            .child("×")
            .on_mouse_down(
                MouseButton::Left,
                move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                    cx.stop_propagation();
                    d(UiAction::RemoveAnnotation { page_index, id: id.clone() }, window, cx);
                },
            );
        layer = layer.child(ring).child(delete);
    }
    layer.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_field(
    state: &WorkspaceState,
    tab: &DocumentTab,
    field: &FormFieldInfo,
    page_index: usize,
    geom: &PageGeom,
    theme: &Theme,
    dispatch: &ActionDispatcher,
    page_bounds: &Rc<Cell<Option<Bounds<Pixels>>>>,
) -> AnyElement {
    let r = geom.rect(field.rect);
    let tool = state.tool;
    let interactive = is_interactive_tool(tool);
    let selected = tab.selected_field_name.as_deref() == Some(field.name.as_str());
    let form_edit = tool == ToolMode::FormEdit;
    let accent = theme.accent;
    let hairline = theme.accent.opacity(0.4);
    let rest = gpui::transparent_black();
    let tint = theme.accent_soft;
    // In Forms mode fields are outlined so they can be found.
    let idle_border = if form_edit { hairline } else { rest };
    let name = field.name.clone();
    let d = dispatch.clone();
    let signature_target_ok = interactive || tool == ToolMode::SignPlace;

    let mut el = placed(r).id(SharedString::from(format!("field-{page_index}-{}-{}", field.name, r.0 as i32 * 7 + r.1 as i32)));

    match &field.kind {
        FormFieldKind::Signature if field.is_signed => {
            if interactive {
                el = el.cursor_pointer().on_mouse_down(
                    MouseButton::Left,
                    move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                        cx.stop_propagation();
                        d(UiAction::SelectField(Some(name.clone())), window, cx);
                    },
                );
            }
        }
        FormFieldKind::Signature => {
            let rect = field.rect;
            el = el
                .rounded(px(3.0))
                .border_1()
                .border_dashed()
                .border_color(if selected || form_edit { hairline } else { rest })
                .hover(move |s| s.bg(tint).border_color(hairline));
            // Signature fields stay clickable with the Sign tool: targeting a real field beats free placement.
            if signature_target_ok {
                el = el.cursor_pointer().on_mouse_down(
                    MouseButton::Left,
                    move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                        cx.stop_propagation();
                        d(
                            UiAction::OpenModal(ModalKind::SignDocument {
                                target_field: Some(name.clone()),
                                target_page: page_index,
                                target_rect: rect,
                            }),
                            window,
                            cx,
                        );
                    },
                );
            }
        }
        FormFieldKind::Checkbox | FormFieldKind::Radio => {
            let is_radio = matches!(field.kind, FormFieldKind::Radio);
            el = el
                .border_1()
                .border_color(if selected { accent } else { idle_border })
                .rounded(px(if is_radio { 999.0 } else { 2.0 }));
            if !field.is_readonly && interactive {
                el = el.hover(move |s| s.bg(tint).border_color(hairline));
                let checked = field.is_checked;
                let export = field.export_value.clone().unwrap_or_else(|| "Yes".to_string());
                el = el.cursor_pointer().on_mouse_down(
                    MouseButton::Left,
                    move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                        cx.stop_propagation();
                        d(UiAction::SelectField(None), window, cx);
                        if is_radio {
                            // Clicking the selected option keeps it selected.
                            if !checked {
                                d(UiAction::SetRadio { name: name.clone(), export_value: export.clone() }, window, cx);
                            }
                        } else {
                            d(UiAction::ToggleCheckbox { name: name.clone(), checked: !checked }, window, cx);
                        }
                    },
                );
            }
        }
        FormFieldKind::Text => {
            let editing = tab.editing_field_name.as_deref() == Some(field.name.as_str());
            let fs = (r.3 * 0.62).clamp(8.0, 16.0);
            if editing {
                // Opaque paper fill so the live buffer fully covers the PDF's rendered value.
                let buf = tab.editing_field_buffer.as_str();
                let multiline = field.is_multiline;
                let est = buf.chars().count() as f32 * fs * 0.52;
                let overflows = if multiline { est > (r.2 - 6.0) * ((r.3 / (fs * 1.3)).floor().max(1.0)) } else { est > r.2 - 8.0 };
                let mut inner = div().size_full().overflow_hidden().flex().text_size(px(fs)).line_height(px(fs * 1.3));
                if multiline {
                    inner = inner.flex_col();
                    if overflows {
                        inner = inner.justify_end();
                    }
                } else {
                    inner = inner.flex_row().items_center();
                    if overflows {
                        inner = inner.justify_end();
                    }
                }
                let text = div().flex_none().child(buf.to_string()).when(!multiline, |d| d.whitespace_nowrap());
                el = el
                    .px(px(3.0))
                    .py(px(1.0))
                    .bg(gpui::white())
                    .text_color(rgb(0x111317))
                    .border_1()
                    .border_color(accent)
                    .rounded(px(2.0))
                    .child(
                        inner
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .flex_row()
                                    .items_end()
                                    .child(text)
                                    .child(caret(accent, fs * 1.1)),
                            ),
                    );
            } else {
                el = el
                    .border_1()
                    .rounded(px(2.0))
                    .border_color(if selected { accent } else { idle_border })
                    .bg(if selected { tint } else { rest });
                if !field.is_readonly && interactive {
                    el = el.hover(move |s| s.bg(tint).border_color(hairline));
                }
            }
            if !field.is_readonly && interactive {
                let already = editing;
                el = el.cursor_text().on_mouse_down(
                    MouseButton::Left,
                    move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                        cx.stop_propagation();
                        // Re-clicking the field being edited is a no-op.
                        if !already {
                            d(UiAction::SelectAnnotation(None), window, cx);
                            d(UiAction::SelectField(Some(name.clone())), window, cx);
                        }
                    },
                );
            }
        }
        FormFieldKind::Dropdown | FormFieldKind::ListBox => {
            // The PDF already renders the field's value; draw only a hit area.
            el = el
                .rounded(px(2.0))
                .border_1()
                .border_color(if selected { accent } else { idle_border })
                .bg(if selected { tint } else { rest });
            if !field.is_readonly && interactive {
                el = el.hover(move |s| s.bg(tint).border_color(hairline));
                let page_bounds = page_bounds.clone();
                el = el.cursor_pointer().on_mouse_down(
                    MouseButton::Left,
                    move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                        cx.stop_propagation();
                        let Some(b) = page_bounds.get() else { return };
                        let anchor = (
                            f32::from(b.origin.x) + r.0,
                            f32::from(b.origin.y) + r.1,
                            r.2,
                            r.3,
                        );
                        d(UiAction::SelectAnnotation(None), window, cx);
                        d(UiAction::OpenChoicePopup { name: name.clone(), anchor }, window, cx);
                    },
                );
            }
        }
        FormFieldKind::Button | FormFieldKind::Unknown(_) => {
            if form_edit || selected {
                el = el
                    .border_1()
                    .border_dashed()
                    .border_color(if selected { accent } else { theme.text_muted });
            }
            if interactive {
                el = el.on_mouse_down(
                    MouseButton::Left,
                    move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                        cx.stop_propagation();
                        d(UiAction::SelectField(Some(name.clone())), window, cx);
                    },
                );
            }
        }
    }

    el.into_any_element()
}

// ---------------------------------------------------------------------------
// Dropdown / list box option popup
// ---------------------------------------------------------------------------

const POPUP_ROW_H: f32 = 24.0;
const POPUP_MAX_H: f32 = 220.0;
const POPUP_MIN_W: f32 = 140.0;

/// Window-level option popup for the open dropdown / list box: an occluding backdrop (click
/// outside closes) plus the list anchored under the field (above it when there is no room).
pub fn render_choice_popup(
    state: &WorkspaceState,
    dispatch: ActionDispatcher,
    scroll: &gpui::ScrollHandle,
    viewport: (f32, f32),
) -> Option<AnyElement> {
    let popup = state.choice_popup.as_ref()?;
    let theme = state.theme;
    let (ax, ay, aw, ah) = popup.anchor;
    let rows = popup.options.len().max(1) as f32;
    let input_h = if popup.editable { 30.0 } else { 0.0 };
    let list_h = (rows * POPUP_ROW_H + 8.0).min(POPUP_MAX_H);
    let total_h = list_h + input_h;
    let width = aw.max(POPUP_MIN_W);
    let below = viewport.1 - (ay + ah) >= total_h + 8.0 || ay < total_h + 8.0;
    let top = if below { ay + ah + 2.0 } else { ay - total_h - 2.0 };
    let left = ax.min((viewport.0 - width - 8.0).max(0.0));

    let mut list = div()
        .id("choice-popup-list")
        .flex()
        .flex_col()
        .py(px(4.0))
        .max_h(px(list_h))
        .overflow_y_scroll()
        .track_scroll(scroll);
    if popup.options.is_empty() {
        list = list.child(
            div().h(px(POPUP_ROW_H)).px(px(10.0)).flex().items_center().text_color(theme.text_muted).child("No options"),
        );
    }
    for (i, opt) in popup.options.iter().enumerate() {
        let selected = popup.selected.iter().any(|s| s == opt);
        let highlighted = i == popup.highlight;
        let d = dispatch.clone();
        let hover = theme.bg_hover;
        list = list.child(
            div()
                .id(SharedString::from(format!("choice-opt-{i}")))
                .flex_none()
                .h(px(POPUP_ROW_H))
                .mx(px(4.0))
                .px(px(6.0))
                .rounded(px(4.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .cursor_pointer()
                .text_size(px(12.5))
                .text_color(theme.text_primary)
                .when(selected, |r| r.bg(theme.accent_soft))
                .when(highlighted && !selected, |r| r.bg(theme.bg_active))
                .hover(move |r| r.bg(hover))
                .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                    cx.stop_propagation();
                    d(UiAction::ChoosePopupOption(i), window, cx);
                })
                .child(
                    div()
                        .flex_none()
                        .w(px(12.0))
                        .text_color(theme.accent)
                        .child(if selected { "\u{2713}" } else { "" }),
                )
                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(opt.clone())),
        );
    }

    let mut panel = div()
        .id("choice-popup")
        .absolute()
        .left(px(left))
        .top(px(top.max(4.0)))
        .w(px(width))
        .flex()
        .flex_col()
        .occlude()
        .bg(theme.bg_surface_elevated)
        .border_1()
        .border_color(theme.border)
        .rounded(px(6.0))
        .shadow(vec![gpui::BoxShadow {
            color: theme.shadow_overlay,
            offset: point(px(0.0), px(6.0)),
            blur_radius: px(18.0),
            spread_radius: px(0.0),
            inset: false,
        }])
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, _: &mut Window, cx: &mut App| cx.stop_propagation());
    if popup.editable {
        let shown: SharedString = popup.typed.clone().into();
        panel = panel.child(
            div()
                .flex_none()
                .h(px(input_h))
                .px(px(6.0))
                .pt(px(6.0))
                .child(
                    div()
                        .h_full()
                        .px(px(6.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .rounded(px(4.0))
                        .bg(theme.bg_app)
                        .border_1()
                        .border_color(theme.text_secondary)
                        .text_size(px(12.5))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(div().child(shown))
                        .child(div().w(px(1.0)).h(px(14.0)).bg(theme.text_primary)),
                ),
        );
    }
    panel = panel.child(list);

    let d = dispatch.clone();
    Some(
        div()
            .id("choice-popup-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(MouseButton::Left, {
                let d = d.clone();
                move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                    cx.stop_propagation();
                    d(UiAction::CloseChoicePopup, window, cx);
                }
            })
            .on_mouse_down(MouseButton::Right, move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                cx.stop_propagation();
                d(UiAction::CloseChoicePopup, window, cx);
            })
            .child(panel)
            .into_any_element(),
    )
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-3;

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < EPS
    }

    #[test]
    fn rect_identity_scale_flips_y() {
        // Letter page displayed 1:1.
        let r = PdfRect::new(72.0, 700.0, 172.0, 720.0);
        let (l, t, w, h) = pdf_rect_to_display(r, 612.0, 792.0, 612.0, 792.0);
        assert!(approx(l, 72.0));
        assert!(approx(t, 72.0)); // 792 - 720
        assert!(approx(w, 100.0));
        assert!(approx(h, 20.0));
    }

    #[test]
    fn rect_scaled_2x() {
        let r = PdfRect::new(0.0, 0.0, 100.0, 50.0);
        let (l, t, w, h) = pdf_rect_to_display(r, 612.0, 792.0, 1224.0, 1584.0);
        assert!(approx(l, 0.0));
        assert!(approx(t, (792.0 - 50.0) * 2.0));
        assert!(approx(w, 200.0));
        assert!(approx(h, 100.0));
    }

    #[test]
    fn rect_non_uniform_scale() {
        let r = PdfRect::new(100.0, 100.0, 200.0, 200.0);
        let (l, t, w, h) = pdf_rect_to_display(r, 400.0, 400.0, 800.0, 200.0);
        assert!(approx(l, 200.0));
        assert!(approx(t, 100.0)); // (400-200) * 0.5
        assert!(approx(w, 200.0));
        assert!(approx(h, 50.0));
    }

    #[test]
    fn rect_unnormalized_input() {
        // Construct an inverted rect directly (bypassing PdfRect::new normalization).
        let r = PdfRect { x1: 200.0, y1: 300.0, x2: 100.0, y2: 250.0 };
        let (l, t, w, h) = pdf_rect_to_display(r, 612.0, 792.0, 612.0, 792.0);
        assert!(approx(l, 100.0));
        assert!(approx(t, 492.0));
        assert!(approx(w, 100.0));
        assert!(approx(h, 50.0));
    }

    #[test]
    fn rect_full_page_maps_to_full_display() {
        let r = PdfRect::new(0.0, 0.0, 612.0, 792.0);
        let (l, t, w, h) = pdf_rect_to_display(r, 612.0, 792.0, 300.0, 388.0);
        assert!(approx(l, 0.0) && approx(t, 0.0));
        assert!(approx(w, 300.0) && approx(h, 388.0));
    }

    #[test]
    fn rect_degenerate_page_is_zero() {
        let r = PdfRect::new(0.0, 0.0, 10.0, 10.0);
        assert_eq!(pdf_rect_to_display(r, 0.0, 792.0, 100.0, 100.0), (0.0, 0.0, 0.0, 0.0));
        assert_eq!(pdf_rect_to_display(r, 612.0, 792.0, 0.0, 100.0), (0.0, 0.0, 0.0, 0.0));
        assert_eq!(display_point_to_pdf(5.0, 5.0, 612.0, 0.0, 100.0, 100.0), (0.0, 0.0));
    }

    #[test]
    fn point_corners() {
        // Top-left of display is (0, page_h) in PDF.
        let (x, y) = display_point_to_pdf(0.0, 0.0, 612.0, 792.0, 306.0, 396.0);
        assert!(approx(x, 0.0) && approx(y, 792.0));
        // Bottom-right of display is (page_w, 0).
        let (x, y) = display_point_to_pdf(306.0, 396.0, 612.0, 792.0, 306.0, 396.0);
        assert!(approx(x, 612.0) && approx(y, 0.0));
        // Center.
        let (x, y) = display_point_to_pdf(153.0, 198.0, 612.0, 792.0, 306.0, 396.0);
        assert!(approx(x, 306.0) && approx(y, 396.0));
    }

    #[test]
    fn point_clamped_to_page() {
        let (x, y) = display_point_to_pdf(-50.0, -50.0, 612.0, 792.0, 612.0, 792.0);
        assert!(approx(x, 0.0) && approx(y, 792.0));
        let (x, y) = display_point_to_pdf(5000.0, 5000.0, 612.0, 792.0, 612.0, 792.0);
        assert!(approx(x, 612.0) && approx(y, 0.0));
    }

    #[test]
    fn y_flip_roundtrip() {
        let (pw, ph, dw, dh) = (595.0, 842.0, 1190.0, 1684.0); // A4 @ 2x
        for &(x, y) in &[(0.0, 0.0), (10.0, 20.0), (297.5, 421.0), (595.0, 842.0), (123.4, 765.4)] {
            let (dx, dy) = pdf_point_to_display(x, y, pw, ph, dw, dh);
            let (rx, ry) = display_point_to_pdf(dx, dy, pw, ph, dw, dh);
            assert!(approx(rx, x), "x {x} -> {rx}");
            assert!(approx(ry, y), "y {y} -> {ry}");
        }
    }

    #[test]
    fn rect_roundtrip_via_corners() {
        let (pw, ph, dw, dh) = (612.0, 792.0, 918.0, 1188.0);
        let r = PdfRect::new(50.0, 60.0, 250.0, 110.0);
        let (l, t, w, h) = pdf_rect_to_display(r, pw, ph, dw, dh);
        let (x1, y2) = display_point_to_pdf(l, t, pw, ph, dw, dh);
        let (x2, y1) = display_point_to_pdf(l + w, t + h, pw, ph, dw, dh);
        assert!(approx(x1, r.x1) && approx(x2, r.x2));
        assert!(approx(y1, r.y1) && approx(y2, r.y2));
    }

    #[test]
    fn clamp_rect_shifts_inside() {
        let r = clamp_rect_to_page(PdfRect::new(580.0, 770.0, 680.0, 820.0), 612.0, 792.0);
        assert!(approx(r.x2, 612.0) && approx(r.width(), 100.0));
        assert!(approx(r.y2, 792.0) && approx(r.height(), 50.0));
        let r = clamp_rect_to_page(PdfRect::new(-30.0, -10.0, 20.0, 15.0), 612.0, 792.0);
        assert!(approx(r.x1, 0.0) && approx(r.y1, 0.0));
        assert!(approx(r.width(), 50.0) && approx(r.height(), 25.0));
    }

    #[test]
    fn clamp_rect_shrinks_oversized() {
        let r = clamp_rect_to_page(PdfRect::new(-100.0, -100.0, 1000.0, 1000.0), 612.0, 792.0);
        assert_eq!(r, PdfRect::new(0.0, 0.0, 612.0, 792.0));
    }

    #[test]
    fn default_sig_rect_centered_and_clamped() {
        let r = default_sig_rect_at(300.0, 400.0);
        assert!(approx(r.width(), DEFAULT_SIG_W_PT) && approx(r.height(), DEFAULT_SIG_H_PT));
        assert!(approx((r.x1 + r.x2) / 2.0, 300.0) && approx((r.y1 + r.y2) / 2.0, 400.0));

        let r = default_sig_rect_on_page(0.0, 0.0, 612.0, 792.0);
        assert!(approx(r.x1, 0.0) && approx(r.y1, 0.0));
        assert!(approx(r.width(), DEFAULT_SIG_W_PT));
        let r = default_sig_rect_on_page(612.0, 792.0, 612.0, 792.0);
        assert!(approx(r.x2, 612.0) && approx(r.y2, 792.0));
    }

    #[test]
    fn color_conversion() {
        let c = annot_color_to_rgba([1.0, 0.5, 0.0], 0.4);
        assert!(approx(c.r, 1.0) && approx(c.g, 0.5) && approx(c.b, 0.0) && approx(c.a, 0.4));
        let c = annot_color_to_rgba([1.5, -0.2, f32::NAN], 2.0);
        assert!(approx(c.r, 1.0) && approx(c.g, 0.0) && approx(c.b, 0.0) && approx(c.a, 1.0));
        // Converting to Hsla preserves alpha.
        let h: Hsla = annot_color_to_rgba([0.0, 0.0, 1.0], 0.25).into();
        assert!(approx(h.a, 0.25));
    }

    fn rotated_info(rotation: i32) -> PageInfo {
        PageInfo { index: 0, width_pt: 200.0, height_pt: 100.0, rotation, origin_x: 10.0, origin_y: 20.0 }
    }

    #[test]
    fn page_geom_roundtrips_with_rotation_and_crop_origin() {
        for rot in [0, 90, 180, 270] {
            let g = PageGeom { info: rotated_info(rot), disp_w: 0.0, disp_h: 0.0 };
            let (dw, dh) = g.info.display_size();
            let g = PageGeom { disp_w: dw * 2.0, disp_h: dh * 2.0, ..g };
            let r = PdfRect::new(40.0, 50.0, 90.0, 70.0);
            let (l, t, w, h) = g.rect(r);
            let back = g.rect_to_pdf(l, t, w, h);
            assert!(approx(back.x1, r.x1) && approx(back.y1, r.y1), "rot {rot}");
            assert!(approx(back.x2, r.x2) && approx(back.y2, r.y2), "rot {rot}");
            // A click at the display centre maps to the crop-box centre.
            let (cx, cy) = g.to_pdf(g.disp_w / 2.0, g.disp_h / 2.0);
            assert!(approx(cx, 110.0) && approx(cy, 70.0), "rot {rot}: {cx},{cy}");
        }
    }

    #[test]
    fn drag_annotations_and_ink() {
        let b = PdfRect::new(0.0, 0.0, 612.0, 792.0);
        let a = new_annotation_from_drag(ToolMode::Rectangle, 1, PdfRect::new(50.0, 60.0, 150.0, 120.0), &[], b, [1.0, 0.0, 0.0])
            .unwrap();
        assert_eq!(a.kind, AnnotationKind::Square);
        assert!(approx(a.rect.width(), 100.0));
        assert!(new_annotation_from_drag(ToolMode::Rectangle, 1, PdfRect::new(5.0, 5.0, 5.2, 5.2), &[], b, [0.0; 3]).is_none());
        let pts = [(10.0, 10.0), (20.0, 30.0), (40.0, 15.0)];
        let ink = new_annotation_from_drag(ToolMode::Ink, 0, PdfRect::new(0.0, 0.0, 0.0, 0.0), &pts, b, [0.0; 3]).unwrap();
        assert_eq!(ink.kind, AnnotationKind::Ink);
        assert_eq!(ink.ink_paths[0].len(), 3);
        assert!(ink.rect.x1 <= 10.0 && ink.rect.y2 >= 30.0);
        assert!(new_annotation_from_drag(ToolMode::Ink, 0, b, &pts[..1], b, [0.0; 3]).is_none());
    }

    #[test]
    fn placement_tools_and_hints() {
        for t in [
            ToolMode::Highlight,
            ToolMode::Underline,
            ToolMode::StrikeOut,
            ToolMode::TextBox,
            ToolMode::StickyNote,
            ToolMode::Rectangle,
            ToolMode::Redact,
            ToolMode::SignPlace,
            ToolMode::Ink,
        ] {
            assert!(is_placement_tool(t));
            assert!(placement_hint(t).is_some());
        }
        for t in [ToolMode::Select, ToolMode::Hand, ToolMode::FormEdit] {
            assert!(!is_placement_tool(t));
            assert!(placement_hint(t).is_none());
        }
        assert!(placement_hint(ToolMode::Redact).unwrap().contains("redaction"));
    }

    #[test]
    fn new_annotations_have_expected_kinds_and_fit_page() {
        let cases = [
            (ToolMode::Highlight, AnnotationKind::Highlight),
            (ToolMode::Underline, AnnotationKind::Underline),
            (ToolMode::StrikeOut, AnnotationKind::StrikeOut),
            (ToolMode::TextBox, AnnotationKind::FreeText),
            (ToolMode::StickyNote, AnnotationKind::TextNote),
            (ToolMode::Rectangle, AnnotationKind::Square),
            (ToolMode::Redact, AnnotationKind::Redact),
        ];
        for (tool, kind) in cases {
            for &(x, y) in &[(0.0, 0.0), (306.0, 396.0), (612.0, 792.0)] {
                let a = new_annotation_for_tool(tool, 3, x, y, 612.0, 792.0, [1.0, 0.0, 0.0])
                    .expect("annotation");
                assert_eq!(a.kind, kind);
                assert_eq!(a.page_index, 3);
                assert_eq!(a.color, [1.0, 0.0, 0.0]);
                assert!(a.rect.x1 >= 0.0 && a.rect.y1 >= 0.0);
                assert!(a.rect.x2 <= 612.0 + EPS && a.rect.y2 <= 792.0 + EPS);
                assert!(a.rect.width() > 0.0 && a.rect.height() > 0.0);
                assert!(!a.id.is_empty());
            }
        }
        assert!(new_annotation_for_tool(ToolMode::Ink, 0, 1.0, 1.0, 612.0, 792.0, [0.0; 3]).is_none());
        assert!(new_annotation_for_tool(ToolMode::SignPlace, 0, 1.0, 1.0, 612.0, 792.0, [0.0; 3]).is_none());
        assert!(new_annotation_for_tool(ToolMode::Select, 0, 1.0, 1.0, 612.0, 792.0, [0.0; 3]).is_none());
    }

    #[test]
    fn new_highlight_anchored_at_click_top_left() {
        let a = new_annotation_for_tool(ToolMode::Highlight, 0, 100.0, 500.0, 612.0, 792.0, [1.0, 1.0, 0.0])
            .unwrap();
        assert!(approx(a.rect.x1, 100.0));
        assert!(approx(a.rect.y2, 500.0));
        assert!(a.opacity < 1.0);
    }
}
