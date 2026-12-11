//! Main document canvas: high-DPI page rendering, page caches, the scrollable viewport
//! (continuous / single / facing), reading-mode tinting, and the welcome screen.

use crate::state::{
    ActionDispatcher, DocumentTab, ModalKind, ReadingMode, UiAction, ViewMode, WorkspaceState,
};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{
    AnyElement, BoxShadow, ClickEvent, FontWeight, Hsla, ObjectFit, RenderImage, ScrollHandle,
    SharedString, div, img, point, px, rgba,
};
use pdf_engine::{PageInfo, RenderedPage};
use std::sync::Arc;

/// Thumbnail width in logical pixels (rendered at `scale_factor`x for crispness).
pub const THUMB_WIDTH_PX: f32 = 140.0;
/// Vertical gap between pages in the continuous layout.
pub const PAGE_GAP_PX: f32 = 28.0;
/// Padding around the page stack inside the viewport.
pub const CANVAS_PADDING_PX: f32 = 32.0;
/// Max number of full pages rasterized per `ensure_pages_rendered` call (keeps frames responsive).
const MAX_PAGE_RENDERS_PER_PASS: usize = 3;
/// Max number of thumbnails rasterized per pass.
const MAX_THUMB_RENDERS_PER_PASS: usize = 8;
/// Documents at or below this page count are rendered fully; larger ones use a window.
const FULL_RENDER_PAGE_LIMIT: usize = 12;

pub const MIN_ZOOM: f32 = 0.25;
pub const MAX_ZOOM: f32 = 6.0;

/// Cache bucket for a zoom level (percent, rounded).
pub fn zoom_bucket(zoom: f32) -> u32 {
    (zoom * 100.0).round().max(1.0) as u32
}

/// Displayed page size in points, with `/Rotate` applied.
pub fn display_page_size_pt(info: &PageInfo) -> (f32, f32) {
    if info.rotation.rem_euclid(180) == 90 {
        (info.height_pt, info.width_pt)
    } else {
        (info.width_pt, info.height_pt)
    }
}

/// Convert a straight RGBA8 buffer into the BGRA8 layout GPUI's `RenderImage` expects.
pub fn rgba_to_bgra_in_place(pixels: &mut [u8]) {
    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
}

/// Convert a rendered PDF page (RGBA8) into a GPUI `RenderImage`.
///
/// GPUI's `RenderImage` stores frames in **BGRA8** order (see `gpui::assets::RenderImage`:
/// "A cached and processed image, in BGRA format"), so the red and blue channels are swapped.
pub fn rendered_page_to_render_image(rendered: RenderedPage) -> Arc<RenderImage> {
    let RenderedPage { width, height, mut rgba, .. } = rendered;
    let expected = width as usize * height as usize * 4;
    if rgba.len() != expected {
        rgba.resize(expected, 255);
    }
    rgba_to_bgra_in_place(&mut rgba);
    let buffer = image::RgbaImage::from_raw(width.max(1), height.max(1), rgba)
        .unwrap_or_else(|| image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 255, 255, 255])));
    Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
}

/// Page indices that should have full-resolution renders for the current view.
pub fn pages_to_render(tab: &DocumentTab) -> Vec<usize> {
    let count = tab.page_infos.len();
    if count == 0 {
        return Vec::new();
    }
    let cur = tab.current_page.min(count - 1);
    let mut order: Vec<usize> = Vec::new();
    match tab.view_mode {
        ViewMode::SinglePage => order.push(cur),
        ViewMode::FacingTwoUp => {
            let row_start = cur - cur % 2;
            order.push(row_start);
            if row_start + 1 < count {
                order.push(row_start + 1);
            }
            for p in row_start.saturating_sub(2)..(row_start + 4).min(count) {
                order.push(p);
            }
        }
        ViewMode::Continuous => {
            if count <= FULL_RENDER_PAGE_LIMIT {
                // Current page first, then outward.
                order.push(cur);
                for d in 1..count {
                    if cur + d < count {
                        order.push(cur + d);
                    }
                    if d <= cur {
                        order.push(cur - d);
                    }
                }
            } else {
                order.push(cur);
                for d in 1..=4 {
                    if cur + d < count {
                        order.push(cur + d);
                    }
                    if d <= 2 && d <= cur {
                        order.push(cur - d);
                    }
                }
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    order.retain(|p| seen.insert(*p));
    order
}

/// Render visible pages + nearby thumbnails into the tab caches.
///
/// Returns `true` when more work is pending (call again on the next frame).
pub fn ensure_pages_rendered(tab: &mut DocumentTab, scale_factor: f32) -> bool {
    let count = tab.page_infos.len();
    if count == 0 {
        return false;
    }
    let scale_factor = if scale_factor.is_finite() && scale_factor > 0.0 { scale_factor } else { 2.0 };
    let bucket = zoom_bucket(tab.zoom);

    // Drop renders from other zoom levels so memory doesn't balloon while zooming.
    tab.page_cache.retain(|(_, b), _| *b == bucket);

    let mut pending = false;
    let mut rendered = 0usize;
    let render_scale = (tab.zoom * scale_factor).clamp(0.1, 12.0);
    for page in pages_to_render(tab) {
        if tab.page_cache.contains_key(&(page, bucket)) {
            continue;
        }
        if rendered >= MAX_PAGE_RENDERS_PER_PASS {
            pending = true;
            break;
        }
        match tab.doc.render_page(page, render_scale) {
            Ok(r) => {
                tab.page_cache.insert((page, bucket), rendered_page_to_render_image(r));
            }
            Err(e) => {
                log::warn!("failed to render page {page}: {e}");
                // Insert a blank so we don't retry every frame.
                let (w, h) = display_page_size_pt(&tab.page_infos[page]);
                let blank = RenderedPage {
                    page_index: page,
                    width: (w * render_scale).max(1.0) as u32,
                    height: (h * render_scale).max(1.0) as u32,
                    rgba: vec![255; ((w * render_scale).max(1.0) as usize) * ((h * render_scale).max(1.0) as usize) * 4],
                    scale: render_scale,
                    page_width_pt: w,
                    page_height_pt: h,
                };
                tab.page_cache.insert((page, bucket), rendered_page_to_render_image(blank));
            }
        }
        rendered += 1;
    }

    // Thumbnails: everything for small docs, otherwise a window around the current page.
    let thumb_px = (THUMB_WIDTH_PX * scale_factor).round().max(32.0) as u32;
    let (lo, hi) = if count <= 60 {
        (0, count)
    } else {
        let cur = tab.current_page.min(count - 1);
        (cur.saturating_sub(12), (cur + 20).min(count))
    };
    let mut thumbs = 0usize;
    for page in lo..hi {
        if tab.thumb_cache.contains_key(&page) {
            continue;
        }
        if thumbs >= MAX_THUMB_RENDERS_PER_PASS {
            pending = true;
            break;
        }
        match tab.doc.render_thumbnail(page, thumb_px) {
            Ok(r) => {
                tab.thumb_cache.insert(page, rendered_page_to_render_image(r));
            }
            Err(e) => log::warn!("failed to render thumbnail {page}: {e}"),
        }
        thumbs += 1;
    }
    pending
}

/// Fit-width zoom for the given available canvas width (logical px).
pub fn fit_width_zoom(tab: &DocumentTab, available_width: f32) -> f32 {
    let widest = match tab.view_mode {
        ViewMode::FacingTwoUp => {
            let w = tab
                .page_infos
                .iter()
                .map(|p| display_page_size_pt(p).0)
                .fold(0.0f32, f32::max);
            w * 2.0 + PAGE_GAP_PX
        }
        _ => tab.page_infos.iter().map(|p| display_page_size_pt(p).0).fold(0.0f32, f32::max),
    };
    if widest <= 0.0 {
        return 1.0;
    }
    ((available_width - CANVAS_PADDING_PX * 2.0) / widest).clamp(MIN_ZOOM, MAX_ZOOM)
}

/// Fit-page zoom (whole current page visible) for the given canvas size.
pub fn fit_page_zoom(tab: &DocumentTab, available_width: f32, available_height: f32) -> f32 {
    let Some(info) = tab.page_infos.get(tab.current_page) else {
        return 1.0;
    };
    let (w, h) = display_page_size_pt(info);
    let w = if tab.view_mode == ViewMode::FacingTwoUp { w * 2.0 + PAGE_GAP_PX } else { w };
    if w <= 0.0 || h <= 0.0 {
        return 1.0;
    }
    let zx = (available_width - CANVAS_PADDING_PX * 2.0) / w;
    let zy = (available_height - CANVAS_PADDING_PX * 2.0) / h;
    zx.min(zy).clamp(MIN_ZOOM, MAX_ZOOM)
}

/// Index of the scroll-container child that holds `page` for the tab's view mode.
pub fn scroll_item_for_page(tab: &DocumentTab, page: usize) -> usize {
    match tab.view_mode {
        ViewMode::Continuous => page,
        ViewMode::FacingTwoUp => page / 2,
        ViewMode::SinglePage => 0,
    }
}

/// Inverse of [`scroll_item_for_page`].
pub fn page_for_scroll_item(tab: &DocumentTab, item: usize) -> usize {
    let count = tab.page_infos.len().max(1);
    let page = match tab.view_mode {
        ViewMode::Continuous => item,
        ViewMode::FacingTwoUp => item * 2,
        ViewMode::SinglePage => tab.current_page,
    };
    page.min(count - 1)
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

/// Render the center canvas (or the welcome screen when no document is open).
pub fn render_canvas(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    render_canvas_with_scroll(state, dispatch, None)
}

/// Same as [`render_canvas`], tracking the page stack with `scroll` so the root view can
/// scroll to pages programmatically and follow the visible page.
pub fn render_canvas_with_scroll(
    state: &WorkspaceState,
    dispatch: ActionDispatcher,
    scroll: Option<&ScrollHandle>,
) -> AnyElement {
    match state.current_tab() {
        None => render_welcome(state, dispatch),
        Some(tab) => render_document(state, tab, dispatch, scroll),
    }
}

fn on_click_dispatch(
    dispatch: &ActionDispatcher,
    action: UiAction,
) -> impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    let dispatch = dispatch.clone();
    move |_, window, cx| dispatch(action.clone(), window, cx)
}

fn render_document(
    state: &WorkspaceState,
    tab: &DocumentTab,
    dispatch: ActionDispatcher,
    scroll: Option<&ScrollHandle>,
) -> AnyElement {
    let theme = state.theme;
    let count = tab.page_infos.len();

    let mut stack = div()
        .id(SharedString::from(format!("canvas-scroll-{}", tab.id)))
        .size_full()
        .overflow_y_scroll()
        .overflow_x_scroll()
        .bg(theme.bg_canvas)
        .flex()
        .flex_col()
        .items_center()
        .gap(px(PAGE_GAP_PX))
        .p(px(CANVAS_PADDING_PX))
        .pb(px(CANVAS_PADDING_PX + 56.0));
    if let Some(handle) = scroll {
        stack = stack.track_scroll(handle);
    }

    if count == 0 {
        stack = stack.child(
            div()
                .mt(px(80.0))
                .text_color(theme.text_muted)
                .child("This document has no pages."),
        );
    } else {
        match tab.view_mode {
            ViewMode::Continuous => {
                for page in 0..count {
                    stack = stack.child(render_page(state, tab, page, dispatch.clone()));
                }
            }
            ViewMode::SinglePage => {
                let page = tab.current_page.min(count - 1);
                stack = stack.child(render_page(state, tab, page, dispatch.clone()));
            }
            ViewMode::FacingTwoUp => {
                let mut page = 0;
                while page < count {
                    let mut row = div().flex().flex_row().items_start().gap(px(PAGE_GAP_PX));
                    row = row.child(render_page(state, tab, page, dispatch.clone()));
                    if page + 1 < count {
                        row = row.child(render_page(state, tab, page + 1, dispatch.clone()));
                    }
                    stack = stack.child(row);
                    page += 2;
                }
            }
        }
    }

    div()
        .relative()
        .flex_1()
        .size_full()
        .min_w_0()
        .overflow_hidden()
        .bg(theme.bg_canvas)
        .child(stack)
        .children(reading_mode_frame(state.reading_mode))
        .child(render_status_pill(state, tab, dispatch))
        .into_any_element()
}

/// Subtle full-viewport framing for night mode (pages themselves are tinted per page).
fn reading_mode_frame(mode: ReadingMode) -> Option<AnyElement> {
    match mode {
        ReadingMode::NightInvert => Some(
            div()
                .absolute()
                .inset_0()
                .border_4()
                .border_color(Hsla::from(rgba(0x00000066)))
                .into_any_element(),
        ),
        _ => None,
    }
}

fn page_tint(mode: ReadingMode) -> Option<Hsla> {
    match mode {
        ReadingMode::Normal => None,
        // Warm paper tone multiplied over the page.
        ReadingMode::Sepia => Some(rgba(0xC08A3A40).into()),
        // Dim the bright white page for night reading.
        ReadingMode::NightInvert => Some(rgba(0x0B0F1A9E).into()),
    }
}

fn render_page(
    state: &WorkspaceState,
    tab: &DocumentTab,
    page: usize,
    dispatch: ActionDispatcher,
) -> AnyElement {
    let theme = state.theme;
    let info = &tab.page_infos[page];
    let (w_pt, h_pt) = display_page_size_pt(info);
    let display_w = (w_pt * tab.zoom).max(1.0);
    let display_h = (h_pt * tab.zoom).max(1.0);
    let is_current = page == tab.current_page;

    let image: AnyElement = match tab.page_cache.get(&(page, zoom_bucket(tab.zoom))) {
        Some(render) => img(render.clone())
            .w(px(display_w))
            .h(px(display_h))
            .object_fit(ObjectFit::Fill)
            .into_any_element(),
        None => {
            // Fall back to an upscaled thumbnail while the full render is pending.
            match tab.thumb_cache.get(&page) {
                Some(thumb) => img(thumb.clone())
                    .w(px(display_w))
                    .h(px(display_h))
                    .object_fit(ObjectFit::Fill)
                    .into_any_element(),
                None => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgba(0x94A3B8FF))
                    .text_sm()
                    .child("Rendering…")
                    .into_any_element(),
            }
        }
    };

    let shadow = vec![
        BoxShadow {
            color: rgba(0x00000040).into(),
            offset: point(px(0.0), px(2.0)),
            blur_radius: px(6.0),
            spread_radius: px(0.0),
            inset: false,
        },
        BoxShadow {
            color: rgba(0x00000030).into(),
            offset: point(px(0.0), px(12.0)),
            blur_radius: px(28.0),
            spread_radius: px(-4.0),
            inset: false,
        },
    ];

    let mut sheet = div()
        .id(SharedString::from(format!("page-{}-{page}", tab.id)))
        .relative()
        .flex_none()
        .w(px(display_w))
        .h(px(display_h))
        .bg(gpui::white())
        .shadow(shadow)
        .overflow_hidden()
        .child(image);
    if let Some(tint) = page_tint(state.reading_mode) {
        sheet = sheet.child(div().absolute().inset_0().bg(tint));
    }
    if is_current && tab.page_infos.len() > 1 && tab.view_mode != ViewMode::SinglePage {
        sheet = sheet.border_1().border_color(theme.accent_soft);
    }
    sheet = sheet.child(
        div()
            .absolute()
            .inset_0()
            .child(crate::overlays::render_page_overlays(
                state, tab, page, display_w, display_h, dispatch,
            )),
    );

    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.0))
        .child(sheet)
        .child(
            div()
                .px(px(10.0))
                .py(px(2.0))
                .rounded_full()
                .text_xs()
                .bg(if is_current { theme.accent_soft } else { theme.badge_bg })
                .text_color(if is_current { theme.accent } else { theme.text_muted })
                .child(format!("{}", page + 1)),
        )
        .into_any_element()
}

fn pill_button(
    theme: &Theme,
    id: &'static str,
    label: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let hover_bg = theme.bg_hover;
    let mut b = div()
        .id(id)
        .px(px(8.0))
        .py(px(3.0))
        .rounded_md()
        .text_sm()
        .text_color(if enabled { theme.text_primary } else { theme.text_muted })
        .child(label);
    if enabled {
        b = b.cursor_pointer().hover(move |s| s.bg(hover_bg)).on_click(on_click);
    }
    b.into_any_element()
}

fn render_status_pill(state: &WorkspaceState, tab: &DocumentTab, dispatch: ActionDispatcher) -> AnyElement {
    let theme = &state.theme;
    let count = tab.page_infos.len();
    let cur = if count == 0 { 0 } else { tab.current_page.min(count - 1) + 1 };
    let divider = || div().w(px(1.0)).h(px(16.0)).bg(theme.border);

    div()
        .absolute()
        .bottom(px(18.0))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .px(px(8.0))
                .py(px(5.0))
                .rounded_full()
                .bg(theme.bg_surface_elevated)
                .border_1()
                .border_color(theme.border)
                .shadow_lg()
                .child(pill_button(theme, "pill-prev", "‹", cur > 1, on_click_dispatch(&dispatch, UiAction::PrevPage)))
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.text_primary)
                        .font_weight(FontWeight::MEDIUM)
                        .child(format!("{cur} / {count}")),
                )
                .child(pill_button(theme, "pill-next", "›", cur < count, on_click_dispatch(&dispatch, UiAction::NextPage)))
                .child(divider())
                .child(pill_button(theme, "pill-zoom-out", "−", tab.zoom > MIN_ZOOM, on_click_dispatch(&dispatch, UiAction::ZoomOut)))
                .child(
                    div()
                        .id("pill-zoom-reset")
                        .cursor_pointer()
                        .text_sm()
                        .text_color(theme.text_secondary)
                        .min_w(px(44.0))
                        .flex()
                        .justify_center()
                        .on_click(on_click_dispatch(&dispatch, UiAction::ZoomReset))
                        .child(format!("{}%", zoom_bucket(tab.zoom))),
                )
                .child(pill_button(theme, "pill-zoom-in", "+", tab.zoom < MAX_ZOOM, on_click_dispatch(&dispatch, UiAction::ZoomIn)))
                .child(divider())
                .child(
                    div()
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded_full()
                        .bg(theme.accent_soft)
                        .text_xs()
                        .text_color(theme.accent)
                        .child(format!("{} · {}", state.tool.label(), state.tool.shortcut())),
                ),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Welcome / empty state
// ---------------------------------------------------------------------------

fn action_card(
    theme: &Theme,
    id: &'static str,
    icon: &'static str,
    title: &'static str,
    subtitle: &'static str,
    shortcut: Option<&'static str>,
    primary: bool,
    on_click: impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let hover_border = theme.accent;
    let hover_bg = theme.bg_hover;
    div()
        .id(id)
        .w(px(220.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .p(px(18.0))
        .rounded_xl()
        .border_1()
        .border_color(if primary { theme.accent } else { theme.border })
        .bg(if primary { theme.accent_soft } else { theme.bg_surface })
        .cursor_pointer()
        .hover(move |s| s.border_color(hover_border).bg(hover_bg))
        .on_click(on_click)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .size(px(34.0))
                        .rounded_lg()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(if primary { theme.accent } else { theme.bg_surface_elevated })
                        .text_color(if primary { gpui::white() } else { theme.text_primary })
                        .text_lg()
                        .child(icon),
                )
                .children(shortcut.map(|s| {
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded_md()
                        .bg(theme.badge_bg)
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(s)
                })),
        )
        .child(
            div()
                .text_color(theme.text_primary)
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(div().text_sm().text_color(theme.text_muted).child(subtitle))
        .into_any_element()
}

fn demo_button(
    theme: &Theme,
    dispatch: &ActionDispatcher,
    kind: &'static str,
    label: &'static str,
    hint: &'static str,
) -> AnyElement {
    let hover_bg = theme.bg_hover;
    let hover_border = theme.accent;
    div()
        .id(SharedString::from(format!("demo-{kind}")))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .px(px(14.0))
        .py(px(10.0))
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.bg_surface)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).border_color(hover_border))
        .on_click(on_click_dispatch(dispatch, UiAction::NewSampleDocument(kind.to_string())))
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_primary)
                .child(label),
        )
        .child(div().text_xs().text_color(theme.text_muted).child(hint))
        .into_any_element()
}

fn render_welcome(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = &state.theme;
    let kbd = |key: &'static str, what: &'static str| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .px(px(6.0))
                    .py(px(1.0))
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.bg_surface_elevated)
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child(key),
            )
            .child(div().text_xs().text_color(theme.text_muted).child(what))
    };

    div()
        .id("welcome-scroll")
        .flex_1()
        .size_full()
        .overflow_y_scroll()
        .bg(theme.bg_canvas)
        .child(
            div()
                .w_full()
                .min_h_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(28.0))
                .py(px(48.0))
                .px(px(24.0))
                // Brand
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            div()
                                .size(px(72.0))
                                .rounded(px(20.0))
                                .bg(theme.accent)
                                .flex()
                                .items_center()
                                .justify_center()
                                .shadow_lg()
                                .child(
                                    div()
                                        .text_size(px(30.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(gpui::white())
                                        .child("U"),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(32.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.text_primary)
                                .child("UnbindPDF"),
                        )
                        .child(
                            div()
                                .text_color(theme.text_muted)
                                .child("Fast Native PDF Editor & Adobe-Restriction Destroyer"),
                        ),
                )
                // Primary actions
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .justify_center()
                        .gap(px(14.0))
                        .child(action_card(
                            theme,
                            "welcome-open",
                            "↥",
                            "Open PDF",
                            "Browse for one or more PDF files",
                            Some("⌘O"),
                            true,
                            on_click_dispatch(&dispatch, UiAction::OpenFileDialog),
                        ))
                        .child(action_card(
                            theme,
                            "welcome-merge",
                            "⊕",
                            "Merge PDFs",
                            "Combine several documents into one",
                            None,
                            false,
                            on_click_dispatch(&dispatch, UiAction::OpenModal(ModalKind::MergeQueue)),
                        ))
                        .child(action_card(
                            theme,
                            "welcome-palette",
                            "⌘",
                            "Command Palette",
                            "Search every tool and action",
                            Some("⌘K"),
                            false,
                            on_click_dispatch(&dispatch, UiAction::OpenModal(ModalKind::CommandPalette)),
                        )),
                )
                // Demo documents
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_muted)
                                .child("TRY A DEMO DOCUMENT"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .justify_center()
                                .gap(px(10.0))
                                .child(demo_button(theme, &dispatch, "form", "Fillable form", "AcroForm fields + signature"))
                                .child(demo_button(theme, &dispatch, "locked", "Locked PDF", "Encryption & DocMDP locks"))
                                .child(demo_button(theme, &dispatch, "xfa", "XFA form", "Convert to standard PDF"))
                                .child(demo_button(theme, &dispatch, "portfolio", "Portfolio", "Flatten embedded PDFs"))
                                .child(demo_button(theme, &dispatch, "simple", "Simple doc", "Multi-page reading test")),
                        ),
                )
                // Shortcut teaser
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .justify_center()
                        .gap(px(16.0))
                        .px(px(16.0))
                        .py(px(10.0))
                        .rounded_lg()
                        .bg(theme.bg_surface)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .child(kbd("⌘O", "Open"))
                        .child(kbd("⌘K", "Commands"))
                        .child(kbd("⌘F", "Find"))
                        .child(kbd("V H T", "Tools"))
                        .child(kbd("[ ]", "Rotate"))
                        .child(kbd("?", "All shortcuts")),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swaps_rgba_to_bgra() {
        let mut px = vec![1, 2, 3, 4, 10, 20, 30, 40];
        rgba_to_bgra_in_place(&mut px);
        assert_eq!(px, vec![3, 2, 1, 4, 30, 20, 10, 40]);
    }

    #[test]
    fn converts_rendered_page() {
        let page = RenderedPage {
            page_index: 0,
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
            scale: 1.0,
            page_width_pt: 2.0,
            page_height_pt: 1.0,
        };
        let img = rendered_page_to_render_image(page);
        let bytes = img.as_bytes(0).unwrap();
        // Red pixel becomes B=0,G=0,R=255 in BGRA.
        assert_eq!(&bytes[0..4], &[0, 0, 255, 255]);
        assert_eq!(&bytes[4..8], &[255, 0, 0, 255]);
    }

    #[test]
    fn rotated_page_swaps_dimensions() {
        let info = PageInfo { index: 0, width_pt: 612.0, height_pt: 792.0, rotation: 90 };
        assert_eq!(display_page_size_pt(&info), (792.0, 612.0));
        let info = PageInfo { rotation: -180, ..info };
        assert_eq!(display_page_size_pt(&info), (612.0, 792.0));
    }

    #[test]
    fn renders_sample_pages_into_cache() {
        let bytes = pdf_engine::fixtures::make_simple_pdf("Canvas", 3).unwrap();
        let doc = pdf_engine::PdfDocument::from_bytes(bytes).unwrap();
        let mut tab = DocumentTab::from_document(doc);
        let mut guard = 0;
        while ensure_pages_rendered(&mut tab, 1.0) {
            guard += 1;
            assert!(guard < 10);
        }
        assert_eq!(tab.page_cache.len(), 3);
        assert_eq!(tab.thumb_cache.len(), 3);
        assert!(tab.page_cache.contains_key(&(0, 100)));
    }
}
