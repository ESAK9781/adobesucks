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

use crate::state::{ActionDispatcher, DocumentTab, ModalKind, ToolMode, UiAction, WorkspaceState};
use crate::theme::Theme;
use gpui::{
    AnyElement, App, Bounds, Div, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ParentElement, PathBuilder, Pixels, Rgba, Styled, Window,
    canvas, div, point, px, rgb, rgba,
};
use pdf_engine::{AnnotationInfo, AnnotationKind, FormFieldInfo, FormFieldKind, PdfRect};
use std::cell::Cell;
use std::rc::Rc;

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

/// Convert a single PDF-space point to display pixels relative to the page top-left.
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
    (
        x / page_w_pt * display_w_px,
        (page_h_pt - y) / page_h_pt * display_h_px,
    )
}

/// Shift (and if necessary shrink) a rectangle so it lies entirely within the page.
pub fn clamp_rect_to_page(rect: PdfRect, page_w_pt: f32, page_h_pt: f32) -> PdfRect {
    let w = rect.width().min(page_w_pt.max(0.0));
    let h = rect.height().min(page_h_pt.max(0.0));
    let x1 = rect.x1.min(rect.x2).clamp(0.0, (page_w_pt - w).max(0.0));
    let y1 = rect.y1.min(rect.y2).clamp(0.0, (page_h_pt - h).max(0.0));
    PdfRect::new(x1, y1, x1 + w, y1 + h)
}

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

fn hex(v: u32) -> Hsla {
    rgb(v).into()
}

fn hexa(v: u32) -> Hsla {
    rgba(v).into()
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
        ToolMode::Highlight => "Click on page to place a Highlight (Esc to cancel)",
        ToolMode::Underline => "Click on page to place an Underline (Esc to cancel)",
        ToolMode::StrikeOut => "Click on page to place a Strikeout (Esc to cancel)",
        ToolMode::TextBox => "Click on page to place a Text box (Esc to cancel)",
        ToolMode::StickyNote => "Click on page to place a Sticky note (Esc to cancel)",
        ToolMode::Rectangle => "Click on page to place a Box (Esc to cancel)",
        ToolMode::Redact => "Click on page to place Redaction box (Esc to cancel)",
        ToolMode::SignPlace => "Click on page to place your Signature (Esc to cancel)",
        ToolMode::Ink => "Click on page to place an Ink drawing (Esc to cancel)",
        _ => return None,
    })
}

/// Next dropdown option after `current` (wrapping). `None` if there are no options.
pub fn next_option(options: &[String], current: Option<&str>) -> Option<String> {
    if options.is_empty() {
        return None;
    }
    let idx = current
        .and_then(|cur| options.iter().position(|o| o == cur))
        .map(|i| (i + 1) % options.len())
        .unwrap_or(0);
    Some(options[idx].clone())
}

/// Build a new, well-sized annotation for `tool` anchored at `(pdf_x, pdf_y)`
/// (the click point becomes the top-left corner, except for notes which are centered).
/// Returns `None` for tools that do not create annotations.
pub fn new_annotation_for_tool(
    tool: ToolMode,
    page_index: usize,
    pdf_x: f32,
    pdf_y: f32,
    page_w_pt: f32,
    page_h_pt: f32,
    color: [f32; 3],
) -> Option<AnnotationInfo> {
    let (kind, w, h, opacity, contents, centered): (AnnotationKind, f32, f32, f32, Option<&str>, bool) =
        match tool {
            ToolMode::Highlight => (AnnotationKind::Highlight, 160.0, 14.0, 0.4, None, false),
            ToolMode::Underline => (AnnotationKind::Underline, 160.0, 14.0, 1.0, None, false),
            ToolMode::StrikeOut => (AnnotationKind::StrikeOut, 160.0, 14.0, 1.0, None, false),
            ToolMode::TextBox => (AnnotationKind::FreeText, 180.0, 40.0, 1.0, Some("Text"), false),
            ToolMode::StickyNote => (AnnotationKind::TextNote, 22.0, 22.0, 1.0, Some("Note"), true),
            ToolMode::Rectangle => (AnnotationKind::Square, 120.0, 80.0, 1.0, None, false),
            ToolMode::Redact => (AnnotationKind::Redact, 140.0, 24.0, 1.0, None, false),
            ToolMode::Ink => (AnnotationKind::Ink, 80.0, 40.0, 1.0, None, false),
            _ => return None,
        };
    let raw = if centered {
        PdfRect::new(pdf_x - w / 2.0, pdf_y - h / 2.0, pdf_x + w / 2.0, pdf_y + h / 2.0)
    } else {
        PdfRect::new(pdf_x, pdf_y - h, pdf_x + w, pdf_y)
    };
    let rect = clamp_rect_to_page(raw, page_w_pt, page_h_pt);
    let ink_paths = if kind == AnnotationKind::Ink {
        // A gentle default squiggle spanning the box.
        let steps = 12;
        vec![
            (0..=steps)
                .map(|i| {
                    let t = i as f32 / steps as f32;
                    let x = rect.x1 + t * rect.width();
                    let y = rect.y1
                        + rect.height() * (0.5 + 0.35 * (t * std::f32::consts::TAU).sin());
                    (x, y)
                })
                .collect(),
        ]
    } else {
        Vec::new()
    };
    Some(AnnotationInfo {
        id: uuid::Uuid::new_v4().to_string(),
        page_index,
        kind,
        rect,
        contents: contents.map(str::to_string),
        author: std::env::var("USER").ok().filter(|s| !s.is_empty()),
        color,
        opacity,
        ink_paths,
    })
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

/// Geometry context for one page.
#[derive(Clone, Copy)]
struct PageGeom {
    page_w: f32,
    page_h: f32,
    disp_w: f32,
    disp_h: f32,
}

impl PageGeom {
    fn rect(&self, r: PdfRect) -> (f32, f32, f32, f32) {
        pdf_rect_to_display(r, self.page_w, self.page_h, self.disp_w, self.disp_h)
    }

    /// Display pixels per PDF point (horizontal).
    fn scale(&self) -> f32 {
        if self.page_w > 0.0 { self.disp_w / self.page_w } else { 1.0 }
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

fn pill(text: impl Into<String>, bg: Hsla, fg: Hsla) -> Div {
    div()
        .px(px(5.0))
        .py(px(1.0))
        .rounded(px(6.0))
        .bg(bg)
        .text_color(fg)
        .text_size(px(9.0))
        .line_height(px(12.0))
        .font_weight(FontWeight::BOLD)
        .whitespace_nowrap()
        .child(text.into())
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
    let (page_w, page_h) = tab
        .page_infos
        .get(page_index)
        .map(|p| (p.width_pt, p.height_pt))
        .unwrap_or((612.0, 792.0));
    let geom = PageGeom {
        page_w,
        page_h,
        disp_w: display_width_px,
        disp_h: display_height_px,
    };
    let theme = state.theme;
    let tool = state.tool;
    let placing = is_placement_tool(tool);

    let mut children: Vec<AnyElement> = Vec::new();

    // Bounds capture: lets the root mouse-down handler convert window coords to page coords.
    let bounds_cell: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::new(Cell::new(None));
    {
        let cell = bounds_cell.clone();
        children.push(
            canvas(move |bounds, _, _| cell.set(Some(bounds)), |_, _, _, _| {})
                .absolute()
                .size_full()
                .into_any_element(),
        );
    }

    // (a) Search highlights
    for (i, m) in tab.search_matches.iter().enumerate() {
        if m.page_index != page_index {
            continue;
        }
        let Some(rect) = m.rect else { continue };
        let r = geom.rect(rect);
        let active = i == tab.active_match_index;
        let el = if active {
            placed((r.0 - 2.0, r.1 - 2.0, r.2 + 4.0, r.3 + 4.0))
                .rounded(px(3.0))
                .bg(hexa(0xF9731633))
                .border_2()
                .border_color(hex(0xF97316))
        } else {
            placed(r).rounded(px(2.0)).bg(hexa(0xF59E0B55))
        };
        children.push(el.into_any_element());
    }

    // (b) Annotations
    for annot in tab.annotations.iter().filter(|a| a.page_index == page_index) {
        let selected = tab.selected_annotation_id.as_deref() == Some(annot.id.as_str());
        children.push(render_annotation(annot, geom, &theme, selected, placing, &dispatch));
    }

    // (c) Form fields
    for field in tab.form_fields.iter().filter(|f| f.page_index == page_index) {
        children.push(render_field(state, tab, field, page_index, geom, &theme, &dispatch));
    }

    // (d) Placement hint pill
    if let Some(hint) = placement_hint(tool) {
        children.push(
            div()
                .absolute()
                .top(px(8.0))
                .left(px(8.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(999.0))
                .bg(theme.bg_surface_elevated.opacity(0.92))
                .border_1()
                .border_color(theme.accent)
                .shadow_md()
                .text_size(px(11.0))
                .text_color(theme.text_primary)
                .child(div().size(px(6.0)).rounded_full().bg(theme.accent))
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

    if placing {
        root = root.cursor_crosshair();
        let color = state.active_color;
        let dispatch = dispatch.clone();
        root = root.on_mouse_down(
            MouseButton::Left,
            move |ev: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                let Some(bounds) = bounds_cell.get() else { return };
                let lx = f32::from(ev.position.x - bounds.origin.x);
                let ly = f32::from(ev.position.y - bounds.origin.y);
                let (x, y) = display_point_to_pdf(
                    lx,
                    ly,
                    geom.page_w,
                    geom.page_h,
                    geom.disp_w,
                    geom.disp_h,
                );
                cx.stop_propagation();
                if tool == ToolMode::SignPlace {
                    dispatch(
                        UiAction::OpenModal(ModalKind::SignDocument {
                            target_field: None,
                            target_page: page_index,
                            target_rect: default_sig_rect_on_page(x, y, geom.page_w, geom.page_h),
                        }),
                        window,
                        cx,
                    );
                } else if let Some(annot) =
                    new_annotation_for_tool(tool, page_index, x, y, geom.page_w, geom.page_h, color)
                {
                    dispatch(UiAction::AddAnnotation(annot), window, cx);
                }
            },
        );
    }

    root.into_any_element()
}

fn render_annotation(
    annot: &AnnotationInfo,
    geom: PageGeom,
    theme: &Theme,
    selected: bool,
    placing: bool,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let r = geom.rect(annot.rect);
    let scale = geom.scale();
    let color = annot.color;
    let opacity = if annot.opacity > 0.0 { annot.opacity } else { 1.0 };
    let solid = hsla(color, 1.0);
    let line_w = (1.5 * scale).clamp(1.0, 4.0);

    let mut body = match &annot.kind {
        AnnotationKind::Highlight => placed(r).bg(hsla(color, opacity.min(0.6))).rounded(px(1.0)),
        AnnotationKind::Underline => placed(r).child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(px(line_w))
                .bg(hsla(color, opacity)),
        ),
        AnnotationKind::StrikeOut => placed(r).flex().items_center().child(
            div().w_full().h(px(line_w)).bg(hsla(color, opacity)),
        ),
        AnnotationKind::Square | AnnotationKind::Line => placed(r)
            .border(px(line_w))
            .border_color(hsla(color, opacity)),
        AnnotationKind::Circle => placed(r)
            .rounded_full()
            .border(px(line_w))
            .border_color(hsla(color, opacity)),
        AnnotationKind::TextNote => {
            let size = (r.2.max(r.3)).clamp(18.0, 28.0);
            let mut note = div()
                .absolute()
                .left(px(r.0))
                .top(px(r.1))
                .size(px(size))
                .group("sticky-note")
                .child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.0))
                        .bg(hex(0xF59E0B))
                        .border_1()
                        .border_color(hex(0xB45309))
                        .shadow_md()
                        .text_size(px(size * 0.55))
                        .text_color(hex(0x451A03))
                        .child("✎"),
                );
            let mut bubble = div()
                .absolute()
                .left(px(size + 6.0))
                .top_0()
                .w(px(200.0))
                .p(px(8.0))
                .rounded(px(6.0))
                .bg(hex(0xFEF3C7))
                .border_1()
                .border_color(hex(0xF59E0B))
                .shadow_lg()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .text_size(px(10.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(hex(0x92400E))
                        .child(annot.author.clone().unwrap_or_else(|| "Note".into())),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(hex(0x1C1917))
                        .child(annot.contents.clone().unwrap_or_default()),
                );
            if !selected {
                bubble = bubble
                    .opacity(0.0)
                    .group_hover("sticky-note", |s| s.opacity(1.0));
            }
            note = note.child(bubble);
            note
        }
        AnnotationKind::FreeText => {
            let fs = (11.0 * scale).clamp(8.0, 28.0);
            placed(r)
                .p(px(3.0))
                .border_1()
                .border_color(hsla(color, 0.9))
                .bg(hexa(0xFFFFFFCC))
                .overflow_hidden()
                .text_size(px(fs))
                .line_height(px(fs * 1.25))
                .text_color(hex(0x111317))
                .child(annot.contents.clone().unwrap_or_default())
        }
        AnnotationKind::Redact => placed(r)
            .bg(hexa(0x111317DD))
            .border_2()
            .border_dashed()
            .border_color(hex(0xDC2626))
            .child(
                div()
                    .absolute()
                    .top(px(-14.0))
                    .left(px(-2.0))
                    .child(pill("REDACT", hex(0xDC2626), hex(0xFFFFFF))),
            ),
        AnnotationKind::Stamp => {
            let fs = (14.0 * scale).clamp(9.0, 36.0);
            placed(r)
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .border_3()
                .border_color(hsla(color, opacity.max(0.7)))
                .bg(hsla(color, 0.08))
                .overflow_hidden()
                .child(
                    div()
                        .px(px(4.0))
                        .border_1()
                        .border_color(hsla(color, opacity.max(0.7)))
                        .rounded(px(3.0))
                        .text_size(px(fs))
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .text_color(solid)
                        .whitespace_nowrap()
                        .child(
                            annot
                                .contents
                                .clone()
                                .unwrap_or_else(|| "APPROVED".into())
                                .to_uppercase(),
                        ),
                )
        }
        AnnotationKind::Ink => {
            let paths: Vec<Vec<(f32, f32)>> = annot
                .ink_paths
                .iter()
                .map(|p| {
                    p.iter()
                        .map(|&(x, y)| {
                            let (dx, dy) = pdf_point_to_display(
                                x, y, geom.page_w, geom.page_h, geom.disp_w, geom.disp_h,
                            );
                            (dx - r.0, dy - r.1)
                        })
                        .collect()
                })
                .collect();
            let stroke_color = hsla(color, opacity);
            let width = line_w;
            let mut el = placed(r).border_1().border_dashed().border_color(hsla(color, 0.35));
            if paths.iter().all(|p| p.len() < 2) {
                el = el.child(
                    div()
                        .absolute()
                        .bottom(px(1.0))
                        .right(px(2.0))
                        .text_size(px(9.0))
                        .text_color(solid)
                        .child("✎ ink"),
                );
            } else {
                el = el.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            for p in &paths {
                                if p.len() < 2 {
                                    continue;
                                }
                                let mut b = PathBuilder::stroke(px(width));
                                b.move_to(point(
                                    bounds.origin.x + px(p[0].0),
                                    bounds.origin.y + px(p[0].1),
                                ));
                                for &(x, y) in &p[1..] {
                                    b.line_to(point(
                                        bounds.origin.x + px(x),
                                        bounds.origin.y + px(y),
                                    ));
                                }
                                if let Ok(path) = b.build() {
                                    window.paint_path(path, stroke_color);
                                }
                            }
                        },
                    )
                    .absolute()
                    .size_full(),
                );
            }
            el
        }
        AnnotationKind::Link => placed(r)
            .border_b_1()
            .border_color(hexa(0x3B82F666)),
        AnnotationKind::Other(_) => placed(r)
            .border_1()
            .border_dashed()
            .border_color(theme.text_muted.opacity(0.6)),
    };

    if !placing {
        let id = annot.id.clone();
        let d = dispatch.clone();
        body = body.cursor_pointer().on_mouse_down(
            MouseButton::Left,
            move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                cx.stop_propagation();
                d(UiAction::SelectAnnotation(Some(id.clone())), window, cx);
            },
        );
    }

    if !selected {
        return body.into_any_element();
    }

    // Selected: cobalt ring + delete pill, wrapped in a container sized to the annotation.
    let (l, t, w, h) = if annot.kind == AnnotationKind::TextNote {
        let size = (r.2.max(r.3)).clamp(18.0, 28.0);
        (r.0, r.1, size, size)
    } else {
        (r.0, r.1, r.2.max(1.0), r.3.max(1.0))
    };
    let ring = div()
        .absolute()
        .left(px(l - 3.0))
        .top(px(t - 3.0))
        .w(px(w + 6.0))
        .h(px(h + 6.0))
        .rounded(px(3.0))
        .border_2()
        .border_color(theme.accent);
    let page_index = annot.page_index;
    let id = annot.id.clone();
    let d = dispatch.clone();
    let delete = div()
        .absolute()
        .left(px(l + w - 6.0))
        .top(px(t - 12.0))
        .size(px(18.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(theme.danger)
        .border_1()
        .border_color(hex(0xFFFFFF))
        .shadow_md()
        .text_color(hex(0xFFFFFF))
        .text_size(px(12.0))
        .font_weight(FontWeight::BOLD)
        .cursor_pointer()
        .hover(|s| s.bg(hex(0xB91C1C)))
        .child("×")
        .on_mouse_down(
            MouseButton::Left,
            move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                cx.stop_propagation();
                d(
                    UiAction::RemoveAnnotation {
                        page_index,
                        id: id.clone(),
                    },
                    window,
                    cx,
                );
            },
        );

    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(body)
        .child(ring)
        .child(delete)
        .into_any_element()
}

fn render_field(
    state: &WorkspaceState,
    tab: &DocumentTab,
    field: &FormFieldInfo,
    page_index: usize,
    geom: PageGeom,
    theme: &Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let r = geom.rect(field.rect);
    let tool = state.tool;
    let placing = is_placement_tool(tool);
    let selected = tab.selected_field_name.as_deref() == Some(field.name.as_str());
    let form_edit = tool == ToolMode::FormEdit;
    let cobalt = theme.accent;
    // Ultra-subtle hairline for fields at rest; crisp accent on hover / focus.
    let hairline = hexa(0x3B82F633);
    let name = field.name.clone();
    let d = dispatch.clone();

    let mut el = placed(r);

    match &field.kind {
        FormFieldKind::Signature if field.is_signed => {
            el = el
                .rounded(px(3.0))
                .border_1()
                .border_color(hexa(0x10B98166))
                .bg(hexa(0x10B98114))
                .child(
                    div()
                        .absolute()
                        .top(px(-7.0))
                        .right(px(-3.0))
                        .shadow_sm()
                        .child(pill("✓ Signed", theme.success, hex(0xFFFFFF))),
                );
            if !placing {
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
                .bg(cobalt.opacity(0.06))
                .border_1()
                .border_dashed()
                .border_color(theme.accent)
                .hover(move |s| s.bg(cobalt.opacity(0.14)))
                .cursor_pointer()
                // The badge hangs off the top-right corner so it never collides with any
                // placeholder text ("Sign here", "X ____") printed inside the PDF's own box.
                .child(
                    div()
                        .absolute()
                        .top(px(-7.0))
                        .right(px(-3.0))
                        .shadow_sm()
                        .child(pill("✍ Sign", cobalt, hex(0xFFFFFF))),
                );
            // Signature fields stay clickable with SignPlace: targeting a real field beats free placement.
            if !placing || tool == ToolMode::SignPlace {
                el = el.on_mouse_down(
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
            let mark_size = (r.3.min(r.2) * 0.8).max(8.0);
            el = el
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_color(if form_edit || selected { cobalt } else { hairline })
                .bg(if form_edit { hexa(0x3B82F61A) } else { hexa(0x00000000) })
                .when_radio(is_radio)
                .when_checked(field.is_checked, mark_size, is_radio);
            if field.is_readonly {
                el = el.child(
                    div()
                        .absolute()
                        .top(px(-6.0))
                        .right(px(-6.0))
                        .text_size(px(8.0))
                        .child("🔒"),
                );
            } else {
                el = el.hover(move |s| s.bg(hexa(0x3B82F61A)).border_color(cobalt));
                if !placing {
                    let checked = field.is_checked;
                    el = el.cursor_pointer().on_mouse_down(
                        MouseButton::Left,
                        move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                            cx.stop_propagation();
                            d(
                                UiAction::ToggleCheckbox {
                                    name: name.clone(),
                                    checked: !checked,
                                },
                                window,
                                cx,
                            );
                        },
                    );
                }
            }
        }
        FormFieldKind::Text => {
            let editing = tab.editing_field_name.as_deref() == Some(field.name.as_str());
            let fs = (r.3 * 0.62).clamp(8.0, 16.0);
            el = el
                .flex()
                .items_center()
                .px(px(2.0))
                .overflow_hidden()
                .text_size(px(fs))
                .text_color(hex(0x111317));
            if editing {
                // Opaque paper fill so the live buffer fully covers the PDF's rendered value.
                el = el
                    .bg(hex(0xFFFFFF))
                    .text_color(hex(0x0F172A))
                    .border_2()
                    .border_color(cobalt)
                    .rounded(px(2.0))
                    .child(div().whitespace_nowrap().child(tab.editing_field_buffer.clone()))
                    .child(div().w(px(1.5)).h(px(fs * 1.1)).bg(cobalt));
            } else {
                el = el
                    .border_1()
                    .rounded(px(2.0))
                    .border_color(if selected { cobalt } else { hairline })
                    .bg(if selected || form_edit { hexa(0x3B82F614) } else { hexa(0x00000000) })
                    .hover(move |s| s.bg(hexa(0x3B82F614)).border_color(cobalt));
            }
            if field.is_readonly {
                el = el.child(
                    div()
                        .absolute()
                        .top(px(-6.0))
                        .right(px(-6.0))
                        .text_size(px(8.0))
                        .child("🔒"),
                );
            }
            if !placing {
                el = el.cursor_text().on_mouse_down(
                    MouseButton::Left,
                    move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                        cx.stop_propagation();
                        d(UiAction::SelectField(Some(name.clone())), window, cx);
                    },
                );
            }
        }
        FormFieldKind::Dropdown | FormFieldKind::ListBox => {
            // The PDF already renders the field's value: draw only a transparent hit-area with a
            // border and a small caret badge, never the value text itself (avoids double text).
            let caret_size = (r.3 * 0.55).clamp(7.0, 11.0);
            el = el
                .rounded(px(2.0))
                .border_1()
                .border_color(if selected || form_edit { cobalt } else { hairline })
                .bg(if selected || form_edit { hexa(0x3B82F614) } else { hexa(0x00000000) })
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right(px(2.0))
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .px(px(3.0))
                                .rounded(px(6.0))
                                .bg(hex(0xFFFFFF))
                                .border_1()
                                .border_color(hairline)
                                .text_size(px(caret_size))
                                .line_height(px(caret_size + 2.0))
                                .text_color(cobalt)
                                .child("▾"),
                        ),
                );
            if !field.is_readonly {
                el = el.hover(move |s| s.bg(hexa(0x3B82F614)).border_color(cobalt));
                if !placing {
                    let options = field.options.clone();
                    let value = field.value.clone();
                    el = el.cursor_pointer().on_mouse_down(
                        MouseButton::Left,
                        move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                            cx.stop_propagation();
                            d(UiAction::SelectField(Some(name.clone())), window, cx);
                            if let Some(next) = next_option(&options, value.as_deref()) {
                                d(
                                    UiAction::UpdateFormField {
                                        name: name.clone(),
                                        value: next,
                                    },
                                    window,
                                    cx,
                                );
                            }
                        },
                    );
                }
            }
        }
        FormFieldKind::Button | FormFieldKind::Unknown(_) => {
            if form_edit || selected {
                el = el
                    .border_1()
                    .border_dashed()
                    .border_color(if selected { cobalt } else { theme.text_muted });
            }
            if !placing {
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

/// Small style extensions for checkbox/radio rendering.
trait ToggleStyle: Sized {
    fn when_radio(self, radio: bool) -> Self;
    fn when_checked(self, checked: bool, size: f32, radio: bool) -> Self;
}

impl ToggleStyle for Div {
    fn when_radio(self, radio: bool) -> Self {
        if radio { self.rounded_full() } else { self.rounded(px(2.0)) }
    }

    fn when_checked(self, checked: bool, size: f32, radio: bool) -> Self {
        if !checked {
            return self;
        }
        if radio {
            self.child(div().size(px(size * 0.55)).rounded_full().bg(hex(0x1D4ED8)))
        } else {
            self.child(
                div()
                    .text_size(px(size))
                    .line_height(px(size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(hex(0x1D4ED8))
                    .child("✓"),
            )
        }
    }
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

    #[test]
    fn hex_helpers_match_spec_colors() {
        let amber: Rgba = rgba(0xF59E0B55);
        assert!(approx(amber.r, 0xF5 as f32 / 255.0));
        assert!(approx(amber.a, 0x55 as f32 / 255.0));
        let redact: Rgba = rgba(0x111317DD);
        assert!(approx(redact.a, 0xDD as f32 / 255.0));
    }

    #[test]
    fn next_option_cycles() {
        let opts: Vec<String> = ["A", "B", "C"].iter().map(|s| s.to_string()).collect();
        assert_eq!(next_option(&opts, Some("A")).as_deref(), Some("B"));
        assert_eq!(next_option(&opts, Some("C")).as_deref(), Some("A"));
        assert_eq!(next_option(&opts, None).as_deref(), Some("A"));
        assert_eq!(next_option(&opts, Some("zzz")).as_deref(), Some("A"));
        assert_eq!(next_option(&[], Some("A")), None);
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
        assert!(placement_hint(ToolMode::Redact).unwrap().contains("Redaction"));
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
            (ToolMode::Ink, AnnotationKind::Ink),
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
                if kind == AnnotationKind::Ink {
                    assert!(a.ink_paths.iter().any(|p| p.len() >= 2));
                }
            }
        }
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
