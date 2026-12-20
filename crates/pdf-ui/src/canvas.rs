//! Main document canvas: high-DPI page rendering, page caches, the scrollable viewport
//! (continuous / single / facing), reading-mode tinting, and the welcome screen.

use crate::state::{
    ActionDispatcher, DocumentTab, FitMode, ModalKind, ReadingMode, ToolMode, UiAction, ViewMode,
    WorkspaceState,
};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{
    AnyElement, BoxShadow, ClickEvent, CursorStyle, FontWeight, Hsla, ObjectFit, RenderImage, ScrollHandle,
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
    info.display_size()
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

/// Like [`pages_to_render`], but in the continuous layout only pages in (or one beyond) the
/// scrolled viewport, given as the first and last visible scroll items.
pub fn pages_to_render_visible(tab: &DocumentTab, visible: Option<(usize, usize)>) -> Vec<usize> {
    let count = tab.page_infos.len();
    match (tab.view_mode, visible) {
        (ViewMode::Continuous, Some((first, last))) if count > 0 => {
            let cur = tab.current_page.min(count - 1);
            let lo = first.min(last).saturating_sub(1);
            let hi = (first.max(last) + 1).min(count - 1);
            let mut pages: Vec<usize> = (lo..=hi).collect();
            if !pages.contains(&cur) && cur.abs_diff(lo) <= 2 {
                pages.push(cur);
            }
            pages.sort_by_key(|p| p.abs_diff(cur));
            pages
        }
        _ => pages_to_render(tab),
    }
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
    tab.page_ver.retain(|(_, b), _| *b == bucket);

    let mut pending = false;
    let mut rendered = 0usize;
    let render_scale = (tab.zoom * scale_factor).clamp(0.1, 12.0);
    for page in pages_to_render(tab) {
        if tab.page_cache.contains_key(&(page, bucket))
            && tab.page_ver.get(&(page, bucket)).copied() == Some(tab.doc_version)
        {
            continue;
        }
        if rendered >= MAX_PAGE_RENDERS_PER_PASS {
            pending = true;
            break;
        }
        match tab.doc.render_page(page, render_scale) {
            Ok(r) => {
                tab.page_cache.insert((page, bucket), rendered_page_to_render_image(r));
                tab.page_ver.insert((page, bucket), tab.doc_version);
            }
            // Failures are never cached as blank bitmaps (they would look like a finished render).
            Err(e) => log::warn!("failed to render page {page}: {e}"),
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
        if tab.thumb_cache.contains_key(&page) && tab.thumb_ver.get(&page).copied() == Some(tab.doc_version) {
            continue;
        }
        if thumbs >= MAX_THUMB_RENDERS_PER_PASS {
            pending = true;
            break;
        }
        match tab.doc.render_thumbnail(page, thumb_px) {
            Ok(r) => {
                tab.thumb_cache.insert(page, rendered_page_to_render_image(r));
                tab.thumb_ver.insert(page, tab.doc_version);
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

/// Best available bitmap for `page`: the exact render for the current zoom/version when
/// present, otherwise the nearest stale bitmap (so zooming or editing never flashes a
/// blurry thumbnail), otherwise the thumbnail.
fn page_image(tab: &DocumentTab, page: usize) -> Option<Arc<RenderImage>> {
    let bucket = zoom_bucket(tab.zoom);
    if let Some(img) = tab.page_cache.get(&(page, bucket))
        && tab.page_ver.get(&(page, bucket)).copied().unwrap_or(0) == tab.doc_version
    {
        return Some(img.clone());
    }
    let nearest = tab
        .page_cache
        .iter()
        .filter(|((p, _), _)| *p == page)
        .min_by_key(|((_, b), _)| {
            let exact_bucket = *b == bucket;
            (!exact_bucket, (*b as i64 - bucket as i64).unsigned_abs())
        })
        .map(|(_, img)| img.clone());
    nearest.or_else(|| tab.thumb_cache.get(&page).cloned())
}

fn render_document(
    state: &WorkspaceState,
    tab: &DocumentTab,
    dispatch: ActionDispatcher,
    scroll: Option<&ScrollHandle>,
) -> AnyElement {
    let theme = state.theme;
    let count = tab.page_infos.len();

    // Pages are children of the scroll container itself (the scroll handle indexes them).
    // Each uses auto side margins: centered when narrower than the viewport, left-aligned
    // (and fully scrollable) when wider.
    // Viewport width (0 before first layout): used to centre rows explicitly, because auto
    // margins would also centre (and so clip on the left) rows wider than the viewport.
    let avail_w = scroll.map(|h| f32::from(h.bounds().size.width)).unwrap_or(0.0);
    let mut stack = div()
        .id(SharedString::from(format!("canvas-scroll-{}", tab.id)))
        .debug_selector(move || format!("canvas-scroll-{}", tab.id))
        .size_full()
        .overflow_y_scroll()
        .overflow_x_scroll()
        .bg(theme.bg_canvas)
        .flex()
        .flex_col()
        .gap(px(PAGE_GAP_PX))
        .p(px(CANVAS_PADDING_PX))
        .pb(px(HUD_SCROLL_CLEARANCE_PX));
    if let Some(handle) = scroll {
        stack = stack.track_scroll(handle);
    }
    if state.tool == ToolMode::Hand {
        stack = stack.cursor(if state.panning { CursorStyle::ClosedHand } else { CursorStyle::OpenHand });
    }

    if count == 0 {
        stack = stack.child(
            div()
                .mt(px(80.0))
                .mx_auto()
                .text_color(theme.text_muted)
                .child("This document has no pages."),
        );
    } else {
        match tab.view_mode {
            ViewMode::Continuous => {
                for page in 0..count {
                    stack = stack.child(render_page(state, tab, page, dispatch.clone(), avail_w));
                }
            }
            ViewMode::SinglePage => {
                let page = tab.current_page.min(count - 1);
                stack = stack.child(render_page(state, tab, page, dispatch.clone(), avail_w));
            }
            ViewMode::FacingTwoUp => {
                let mut page = 0;
                while page < count {
                    let mut row_w = display_page_size_pt(&tab.page_infos[page]).0 * tab.zoom;
                    let mut row = div().flex().flex_none().flex_row().items_start().gap(px(PAGE_GAP_PX));
                    row = row.child(render_page(state, tab, page, dispatch.clone(), 0.0));
                    if page + 1 < count {
                        row_w += PAGE_GAP_PX + display_page_size_pt(&tab.page_infos[page + 1]).0 * tab.zoom;
                        row = row.child(render_page(state, tab, page + 1, dispatch.clone(), 0.0));
                    }
                    row = center_row(row, row_w, avail_w);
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
        .children(space_pan_layer(state))
        .children(reading_mode_frame(state.reading_mode))
        .child(render_status_pill(
            state,
            tab,
            dispatch,
            scroll.map(|h| f32::from(h.bounds().size.width)).unwrap_or(0.0),
        ))
        .into_any_element()
}

/// While Space is held, a transparent layer over the pages shows the hand cursor (the root
/// canvas host captures the press so page overlays never take it, and a drag always pans).
fn space_pan_layer(state: &WorkspaceState) -> Option<AnyElement> {
    state.space_pan.then(|| {
        div()
            .absolute()
            .inset_0()
            .cursor(if state.panning { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
            .into_any_element()
    })
}

/// Subtle full-viewport framing for dim mode (pages themselves are tinted per page).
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
        // Dim the bright white page for low-light reading.
        ReadingMode::NightInvert => Some(rgba(0x0E0E109E).into()),
    }
}

/// Centre a row of `row_w` px in a viewport of `avail_w` px; rows wider than the viewport
/// start at the left padding and scroll.
fn center_row(row: gpui::Div, row_w: f32, avail_w: f32) -> gpui::Div {
    if avail_w <= 0.0 {
        return row.mx_auto();
    }
    let free = avail_w - 2.0 * CANVAS_PADDING_PX - row_w;
    row.ml(px((free / 2.0).max(0.0)))
}

/// `avail_w == 0.0` means the page is laid out inside a row that centres itself.
fn render_page(
    state: &WorkspaceState,
    tab: &DocumentTab,
    page: usize,
    dispatch: ActionDispatcher,
    avail_w: f32,
) -> AnyElement {
    let theme = state.theme;
    let info = &tab.page_infos[page];
    let (w_pt, h_pt) = display_page_size_pt(info);
    let display_w = (w_pt * tab.zoom).max(1.0);
    let display_h = (h_pt * tab.zoom).max(1.0);
    let is_current = page == tab.current_page;

    let image: AnyElement = match page_image(tab, page) {
        Some(render) => img(render)
            .w(px(display_w))
            .h(px(display_h))
            .object_fit(ObjectFit::Fill)
            .into_any_element(),
        None => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgba(0x8A8A92FF))
            .text_sm()
            .child(if state.render_failed.contains(&(tab.id.clone(), page)) {
                "Couldn't render this page"
            } else {
                "Rendering…"
            })
            .into_any_element(),
    };

    // Quiet, tight shadow like a sheet of paper on a desk.
    let shadow = vec![
        BoxShadow {
            color: rgba(0x00000026).into(),
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(3.0),
            spread_radius: px(0.0),
            inset: false,
        },
        BoxShadow {
            color: rgba(0x00000014).into(),
            offset: point(px(0.0), px(4.0)),
            blur_radius: px(12.0),
            spread_radius: px(-2.0),
            inset: false,
        },
    ];

    let mut sheet = div()
        .id(SharedString::from(format!("page-{}-{page}", tab.id)))
        .debug_selector(move || format!("page-{}-{page}", tab.id))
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
    sheet = sheet.child(
        div()
            .absolute()
            .inset_0()
            .child(crate::overlays::render_page_overlays(
                state, tab, page, display_w, display_h, dispatch,
            )),
    );

    // Explicit width: a stretched wrapper narrower than the sheet would centre it off-screen.
    let wrapper = div().flex().flex_none().flex_col().items_center().w(px(display_w)).gap(px(6.0));
    let wrapper = if avail_w > 0.0 { center_row(wrapper, display_w, avail_w) } else { wrapper };
    wrapper
        .child(sheet)
        .child(
            div()
                .text_xs()
                .text_color(if is_current { theme.text_secondary } else { theme.text_muted })
                .child(format!("{}", page + 1)),
        )
        .into_any_element()
}

/// Height of the floating bottom HUD.
const HUD_HEIGHT_PX: f32 = 28.0;
/// Bottom padding under the page stack so the floating HUD never covers page content.
const HUD_SCROLL_CLEARANCE_PX: f32 = 64.0;

fn hud_divider(theme: &Theme) -> gpui::Div {
    div().flex_none().w(px(1.0)).h(px(14.0)).mx(px(4.0)).bg(theme.border)
}

fn hud_button(
    theme: &Theme,
    id: &'static str,
    label: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let hover_bg = theme.bg_hover;
    let mut b = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex_none()
        .w(px(22.0))
        .h(px(22.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.0))
        .text_sm()
        .text_color(if enabled { theme.text_secondary } else { theme.text_muted.opacity(0.4) })
        .child(label);
    if enabled {
        b = b.cursor_pointer().hover(move |s| s.bg(hover_bg)).on_click(on_click);
    }
    b.into_any_element()
}

/// A compact segment; the active one gets a soft background.
fn hud_segment(
    theme: &Theme,
    id: &'static str,
    label: &'static str,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let hover_bg = theme.bg_hover;
    let mut seg = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex_none()
        .h(px(22.0))
        .px(px(7.0))
        .flex()
        .items_center()
        .rounded(px(5.0))
        .text_xs()
        .cursor_pointer()
        .on_click(on_click);
    if active {
        seg = seg.bg(theme.bg_active).text_color(theme.text_primary);
    } else {
        seg = seg.text_color(theme.text_secondary).hover(move |s| s.bg(hover_bg));
    }
    seg.child(label).into_any_element()
}

fn render_status_pill(
    state: &WorkspaceState,
    tab: &DocumentTab,
    dispatch: ActionDispatcher,
    canvas_width: f32,
) -> AnyElement {
    // Drop lower-priority groups when the canvas is too narrow for the full HUD
    // (0 = not measured yet: show everything).
    let show_reading = canvas_width == 0.0 || canvas_width >= 720.0;
    let show_view = canvas_width == 0.0 || canvas_width >= 540.0;
    let theme = &state.theme;
    let count = tab.page_infos.len();
    let cur = if count == 0 { 0 } else { tab.current_page.min(count - 1) + 1 };
    let hover_bg = theme.bg_hover;
    let d = &dispatch;

    let view_modes = [
        ("hud-view-scroll", "Scroll", ViewMode::Continuous),
        ("hud-view-page", "Single", ViewMode::SinglePage),
        ("hud-view-2up", "2-Up", ViewMode::FacingTwoUp),
    ];
    let reading_modes = [
        ("hud-read-day", "Day", ReadingMode::Normal),
        ("hud-read-sepia", "Sepia", ReadingMode::Sepia),
        ("hud-read-night", "Dim", ReadingMode::NightInvert),
    ];

    div()
        .absolute()
        .bottom(px(14.0))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            div()
                .id("canvas-hud")
                .debug_selector(|| "canvas-hud".to_string())
                .flex()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(px(1.0))
                .h(px(HUD_HEIGHT_PX))
                .px(px(3.0))
                .rounded(px(8.0))
                .bg(theme.bg_surface_elevated.opacity(0.96))
                .border_1()
                .border_color(theme.border)
                .shadow_sm()
                // Pointer events on the HUD must not reach the page underneath.
                .occlude()
                // Page stepper
                .child(hud_button(theme, "hud-prev", "‹", cur > 1, on_click_dispatch(d, UiAction::PrevPage)))
                .child(
                    div()
                        .flex_none()
                        .min_w(px(44.0))
                        .flex()
                        .justify_center()
                        .text_xs()
                        .text_color(theme.text_primary)
                        .child(format!("{cur} / {count}")),
                )
                .child(hud_button(theme, "hud-next", "›", cur < count, on_click_dispatch(d, UiAction::NextPage)))
                .child(hud_divider(theme))
                // Zoom
                .child(hud_button(theme, "hud-zoom-out", "−", tab.zoom > MIN_ZOOM, on_click_dispatch(d, UiAction::ZoomOut)))
                .child(
                    div()
                        .id("hud-zoom-reset")
                        .debug_selector(|| "hud-zoom-reset".to_string())
                        .flex_none()
                        .min_w(px(40.0))
                        .h(px(22.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.0))
                        .cursor_pointer()
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(on_click_dispatch(d, UiAction::ZoomReset))
                        .child(format!("{}%", zoom_bucket(tab.zoom))),
                )
                .child(hud_button(theme, "hud-zoom-in", "+", tab.zoom < MAX_ZOOM, on_click_dispatch(d, UiAction::ZoomIn)))
                .child(hud_segment(theme, "hud-fit-width", "Fit Width", state.fit_mode == FitMode::Width, on_click_dispatch(d, UiAction::ZoomFitWidth)))
                .child(hud_segment(theme, "hud-fit-page", "Fit Page", state.fit_mode == FitMode::Page, on_click_dispatch(d, UiAction::ZoomFitPage)))
                // View mode
                .children(show_view.then(|| hud_divider(theme)))
                .children(view_modes.into_iter().filter(|_| show_view).map(|(id, label, mode)| {
                    hud_segment(theme, id, label, tab.view_mode == mode, on_click_dispatch(d, UiAction::SetViewMode(mode)))
                }))
                // Reading mode
                .children(show_reading.then(|| hud_divider(theme)))
                .children(reading_modes.into_iter().filter(|_| show_reading).map(|(id, label, mode)| {
                    hud_segment(theme, id, label, state.reading_mode == mode, on_click_dispatch(d, UiAction::SetReadingMode(mode)))
                })),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Welcome / empty state
// ---------------------------------------------------------------------------

/// Quiet hairline-bordered button used on the welcome screen.
fn welcome_button(
    theme: &Theme,
    id: &'static str,
    label: &'static str,
    shortcut: Option<&'static str>,
    on_click: impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let hover_bg = theme.bg_hover;
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .px_3()
        .py_1p5()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.bg_surface)
        .text_sm()
        .text_color(theme.text_primary)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(on_click)
        .child(label)
        .children(shortcut.map(|s| div().text_xs().text_color(theme.text_muted).child(s)))
        .into_any_element()
}

/// Sample fixtures offered on the welcome screen: (kind, label).
const SAMPLE_DOCS: [(&str, &str); 5] = [
    ("form", "Form"),
    ("locked", "Locked"),
    ("xfa", "XFA"),
    ("portfolio", "Portfolio"),
    ("simple", "Multi-page"),
];

fn sample_link(theme: &Theme, dispatch: &ActionDispatcher, kind: &'static str, label: &'static str) -> AnyElement {
    let hover_text = theme.text_primary;
    div()
        .id(SharedString::from(format!("demo-{kind}")))
        .debug_selector(move || format!("demo-{kind}"))
        .text_color(theme.text_muted)
        .cursor_pointer()
        .hover(move |s| s.text_color(hover_text))
        .on_click(on_click_dispatch(dispatch, UiAction::NewSampleDocument(kind.to_string())))
        .child(label)
        .into_any_element()
}

fn render_welcome(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = &state.theme;
    let separator = || div().text_color(theme.text_muted.opacity(0.5)).child("·");

    let mut samples = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .justify_center()
        .items_center()
        .gap(px(8.0))
        .text_xs()
        .child(div().mr(px(4.0)).text_color(theme.text_muted).child("Samples:"));
    for (i, (kind, label)) in SAMPLE_DOCS.into_iter().enumerate() {
        if i > 0 {
            samples = samples.child(separator());
        }
        samples = samples.child(sample_link(theme, &dispatch, kind, label));
    }

    div()
        .id("welcome-scroll")
        .debug_selector(|| "welcome-scroll".to_string())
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
                .gap(px(20.0))
                .py(px(40.0))
                .px(px(24.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(10.0))
                        .child(img(crate::brand::logo_image()).w(px(48.0)).h(px(48.0)).rounded_xl())
                        .child(
                            div()
                                .text_lg()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(crate::brand::APP_NAME),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .justify_center()
                        .gap(px(8.0))
                        .child(welcome_button(
                            theme,
                            "welcome-open",
                            "Open PDF…",
                            Some("⌘O"),
                            on_click_dispatch(&dispatch, UiAction::OpenFileDialog),
                        ))
                        .child(welcome_button(
                            theme,
                            "welcome-merge",
                            "Merge PDFs…",
                            None,
                            on_click_dispatch(&dispatch, UiAction::OpenModal(ModalKind::MergeQueue)),
                        ))
                        .child(welcome_button(
                            theme,
                            "welcome-palette",
                            "Commands…",
                            Some("⌘K"),
                            on_click_dispatch(&dispatch, UiAction::OpenModal(ModalKind::CommandPalette)),
                        )),
                )
                .child(samples)
                .child(
                    div()
                        .mt(px(12.0))
                        .text_xs()
                        .text_color(theme.text_muted.opacity(0.8))
                        .child("⌘O Open  ·  ⌘K Commands  ·  ? Shortcuts"),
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
        let info = PageInfo { index: 0, width_pt: 612.0, height_pt: 792.0, rotation: 90, origin_x: 0.0, origin_y: 0.0 };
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
