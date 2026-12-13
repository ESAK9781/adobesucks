//! Canvas-area behavior of the root view: background page rendering, zoom (anchored, wheel,
//! pinch, fit modes), panning, keyboard scrolling, drag-to-draw annotations, inline editing of
//! form fields / notes, radio groups, links, and undo/redo bookkeeping.

use crate::UnbindPdfApp;
use crate::canvas::{self, MAX_ZOOM, MIN_ZOOM, PAGE_GAP_PX, THUMB_WIDTH_PX, zoom_bucket};
use crate::overlays::{self, PageGeom};
use crate::state::{DocumentTab, DragPreview, FitMode, ToastKind, ToolMode, UiAction, ViewMode};
use gpui::{
    Context, MouseDownEvent, MouseMoveEvent, PinchEvent, Pixels, Point,
    ScrollEvent, Window, point, px,
};
use pdf_engine::{AnnotationInfo, AnnotationKind, FormFieldKind, PdfRect};
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// Max simultaneous background page / thumbnail renders.
const MAX_INFLIGHT_PAGES: usize = 3;
const MAX_INFLIGHT_THUMBS: usize = 2;
/// Upper bound on rendered pixels per page bitmap (keeps memory sane at high zoom).
const MAX_PAGE_PIXELS: f32 = 28_000_000.0;
/// Cached full-page bitmaps kept around (current + neighbours + fallbacks).
const MAX_CACHED_PAGES: usize = 14;
/// New zoom levels settle this long before new bitmaps are rendered (pinch / wheel zoom).
const ZOOM_SETTLE: Duration = Duration::from_millis(140);
/// Distance below which a press/release is a click rather than a drag.
const CLICK_SLOP_PX: f32 = 4.0;
/// Arrow-key scroll step.
const ARROW_SCROLL_PX: f32 = 60.0;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum RenderJob {
    Page { tab: String, page: usize, bucket: u32, ver: u64 },
    Thumb { tab: String, page: usize, ver: u64 },
}

enum Drag {
    Pan { start_mouse: (f32, f32), start_offset: (f32, f32) },
    Draw { page: usize, tool: ToolMode, geom: PageGeom, origin: (f32, f32), start: (f32, f32), cur: (f32, f32), pts: Vec<(f32, f32)> },
}

/// Runtime (non-document) state owned by the canvas.
#[derive(Default)]
pub(crate) struct CanvasRuntime {
    inflight: HashSet<RenderJob>,
    last_zoom_change: Option<Instant>,
    settle_scheduled: bool,
    drag: Option<Drag>,
    last_fit_size: (f32, f32),
    /// Scroll position of the dropdown option popup.
    pub(crate) popup_scroll: gpui::ScrollHandle,
    /// Space is physically held (temporary pan); `space_panned` records whether a drag happened.
    space_down: bool,
    space_panned: bool,
    /// Jobs that failed for the current document version (not retried until it changes).
    failed: HashSet<RenderJob>,
    /// Canvas width the last render laid pages out for.
    layout_w: f32,
}

const FF_COMBO_EDIT: u32 = 1 << 18;
const FF_MULTI_SELECT: u32 = 1 << 21;

fn rect_corners(a: (f32, f32), b: (f32, f32)) -> (f32, f32, f32, f32) {
    (a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())
}

/// Word boxes that intersect `drag`, merged into one rectangle per text line.
pub(crate) fn snap_words(words: &[PdfRect], drag: PdfRect) -> Vec<PdfRect> {
    let mut hit: Vec<PdfRect> = words
        .iter()
        .copied()
        .filter(|w| {
            let ox = w.x2.min(drag.x2) - w.x1.max(drag.x1);
            let oy = w.y2.min(drag.y2) - w.y1.max(drag.y1);
            ox > 0.0 && oy >= 0.4 * w.height().min(drag.height()).max(0.1)
        })
        .collect();
    hit.sort_by(|a, b| {
        let (ya, yb) = ((a.y1 + a.y2) / 2.0, (b.y1 + b.y2) / 2.0);
        yb.partial_cmp(&ya).unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut lines: Vec<PdfRect> = Vec::new();
    for w in hit {
        let cy = (w.y1 + w.y2) / 2.0;
        match lines.iter_mut().find(|l| {
            let lcy = (l.y1 + l.y2) / 2.0;
            (lcy - cy).abs() < 0.5 * l.height().min(w.height()).max(0.1)
        }) {
            Some(l) => {
                *l = PdfRect::new(l.x1.min(w.x1), l.y1.min(w.y1), l.x2.max(w.x2), l.y2.max(w.y2));
            }
            None => lines.push(w),
        }
    }
    lines
}

/// Keep the nearest stale bitmap per page while a fresh one is pending; drop the rest.
fn evict_page_cache(tab: &mut DocumentTab) {
    let bucket = zoom_bucket(tab.zoom);
    let pages: HashSet<usize> = tab.page_cache.keys().map(|(p, _)| *p).collect();
    for page in pages {
        if tab.page_cache.contains_key(&(page, bucket)) {
            tab.page_cache.retain(|(p, b), _| *p != page || *b == bucket);
            tab.page_ver.retain(|(p, b), _| *p != page || *b == bucket);
        } else {
            let keep = tab
                .page_cache
                .keys()
                .filter(|(p, _)| *p == page)
                .min_by_key(|(_, b)| (*b as i64 - bucket as i64).unsigned_abs())
                .copied();
            tab.page_cache.retain(|k, _| k.0 != page || Some(*k) == keep);
            tab.page_ver.retain(|k, _| k.0 != page || Some(*k) == keep);
        }
    }
    let cur = tab.current_page;
    while tab.page_cache.len() > MAX_CACHED_PAGES {
        let Some(far) = tab.page_cache.keys().max_by_key(|(p, _)| p.abs_diff(cur)).copied() else { break };
        tab.page_cache.remove(&far);
        tab.page_ver.remove(&far);
    }
}

impl UnbindPdfApp {
    // -----------------------------------------------------------------------
    // Background rendering
    // -----------------------------------------------------------------------

    /// Start background renders for whatever the active tab still needs (visible pages first,
    /// then thumbnails). Never blocks the UI thread; completed bitmaps arrive via `notify`.
    pub(crate) fn prerender_active(&mut self, cx: &mut Context<Self>) {
        let scale_factor = if self.scale_factor.is_finite() && self.scale_factor > 0.0 { self.scale_factor } else { 2.0 };
        let visible = (self.canvas_scroll.top_item(), self.canvas_scroll.bottom_item());
        let settling = self.canvas_rt.last_zoom_change.is_some_and(|t| t.elapsed() < ZOOM_SETTLE);
        let Some(tab) = self.state.tabs.get_mut(self.state.active_tab) else {
            self.render_pending = false;
            return;
        };
        let bucket = zoom_bucket(tab.zoom);
        let ver = tab.doc_version;
        let tab_id = tab.id.clone();
        let count = tab.page_infos.len();

        let mut jobs: Vec<(RenderJob, f32)> = Vec::new();
        let mut missing = false;
        let mut inflight_pages = self.canvas_rt.inflight.iter().filter(|j| matches!(j, RenderJob::Page { .. })).count();
        let mut inflight_thumbs = self.canvas_rt.inflight.len() - inflight_pages;
        let mut defer_for_settle = false;

        for page in canvas::pages_to_render_visible(tab, Some(visible)) {
            let fresh = tab.page_cache.contains_key(&(page, bucket))
                && tab.page_ver.get(&(page, bucket)).copied() == Some(ver);
            if fresh {
                continue;
            }
            let job = RenderJob::Page { tab: tab_id.clone(), page, bucket, ver };
            if self.canvas_rt.failed.contains(&job) {
                continue;
            }
            missing = true;
            if self.canvas_rt.inflight.contains(&job) || inflight_pages >= MAX_INFLIGHT_PAGES {
                continue;
            }
            let has_fallback = tab.page_cache.keys().any(|(p, _)| *p == page);
            if settling && has_fallback {
                defer_for_settle = true;
                continue;
            }
            let (w_pt, h_pt) = tab.page_infos.get(page).map(|i| i.display_size()).unwrap_or((612.0, 792.0));
            let mut scale = (tab.zoom * scale_factor).clamp(0.1, 12.0);
            let px_budget = (MAX_PAGE_PIXELS / (w_pt * h_pt).max(1.0)).sqrt();
            scale = scale.min(px_budget);
            inflight_pages += 1;
            jobs.push((job, scale));
        }

        // Thumbnails: everything for small docs, otherwise a window around the current page.
        let thumb_px = (THUMB_WIDTH_PX * scale_factor).round().max(32.0) as u32;
        let (lo, hi) = if count <= 60 {
            (0, count)
        } else {
            let cur = tab.current_page.min(count - 1);
            (cur.saturating_sub(12), (cur + 20).min(count))
        };
        for page in lo..hi {
            if tab.thumb_cache.contains_key(&page) && tab.thumb_ver.get(&page).copied() == Some(ver) {
                continue;
            }
            let job = RenderJob::Thumb { tab: tab_id.clone(), page, ver };
            if self.canvas_rt.failed.contains(&job) {
                continue;
            }
            missing = true;
            if self.canvas_rt.inflight.contains(&job) || inflight_thumbs >= MAX_INFLIGHT_THUMBS {
                continue;
            }
            inflight_thumbs += 1;
            jobs.push((job, thumb_px as f32));
        }

        let render_doc = if jobs.is_empty() { None } else { tab.doc.render_doc().ok() };
        self.render_pending = missing || !self.canvas_rt.inflight.is_empty();

        if defer_for_settle && !self.canvas_rt.settle_scheduled {
            self.canvas_rt.settle_scheduled = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(ZOOM_SETTLE + Duration::from_millis(20)).await;
                let _ = this.update(cx, |app, cx| {
                    app.canvas_rt.settle_scheduled = false;
                    cx.notify();
                });
            })
            .detach();
        }

        let Some(render_doc) = render_doc else { return };
        for (job, scale) in jobs {
            self.canvas_rt.inflight.insert(job.clone());
            let doc = render_doc.clone();
            let job_bg = job.clone();
            let task = cx.background_executor().spawn(async move {
                let rendered = match &job_bg {
                    RenderJob::Page { page, .. } => doc.render_page(*page, scale),
                    RenderJob::Thumb { page, .. } => doc.render_thumbnail(*page, scale as u32),
                };
                match rendered {
                    Ok(r) => Some(canvas::rendered_page_to_render_image(r)),
                    Err(e) => {
                        log::warn!("render failed: {e}");
                        None
                    }
                }
            });
            cx.spawn(async move |this, cx| {
                let image = task.await;
                let _ = this.update(cx, |app, cx| {
                    app.canvas_rt.inflight.remove(&job);
                    // Failures are never cached as bitmaps: remember them (so we don't spin
                    // retrying) and let the page show an error instead of a blank sheet.
                    let Some(image) = image else {
                        if let RenderJob::Page { tab, page, .. } = &job {
                            app.state.render_failed.insert((tab.clone(), *page));
                        }
                        app.canvas_rt.failed.insert(job);
                        cx.notify();
                        return;
                    };
                    match &job {
                        RenderJob::Page { tab, page, bucket, ver } => {
                            if let Some(t) = app.state.tabs.iter_mut().find(|t| &t.id == tab) {
                                app.state.render_failed.remove(&(tab.clone(), *page));
                                t.page_cache.insert((*page, *bucket), image);
                                t.page_ver.insert((*page, *bucket), *ver);
                                evict_page_cache(t);
                            }
                        }
                        RenderJob::Thumb { tab, page, ver } => {
                            if let Some(t) = app.state.tabs.iter_mut().find(|t| &t.id == tab) {
                                t.thumb_cache.insert(*page, image);
                                t.thumb_ver.insert(*page, *ver);
                            }
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    // -----------------------------------------------------------------------
    // Zoom
    // -----------------------------------------------------------------------

    /// The page stack centres rows using the measured canvas width, which only exists after
    /// the first layout (and changes on resize / panel toggles): render again when it moved.
    pub(crate) fn relayout_if_canvas_resized(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.current_tab().is_none() {
            return;
        }
        // Pages are laid out for this width; compare with the measured one once the frame is out.
        self.canvas_rt.layout_w = f32::from(self.canvas_scroll.bounds().size.width);
        let this = cx.entity();
        window.on_next_frame(move |_, cx| {
            this.update(cx, |app, cx| {
                let now = f32::from(app.canvas_scroll.bounds().size.width);
                if (now - app.canvas_rt.layout_w).abs() > 0.5 {
                    cx.notify();
                }
            });
        });
    }

    /// Current canvas scroll offset (interaction tests).
    #[doc(hidden)]
    pub fn debug_scroll_offset(&self) -> (f32, f32) {
        let o = self.canvas_scroll.offset();
        (f32::from(o.x), f32::from(o.y))
    }

    /// Measured canvas viewport (logical px); falls back to window-based estimates before first paint.
    pub(crate) fn measured_canvas_size(&self) -> (f32, f32) {
        let b = self.canvas_scroll.bounds();
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        if w > 50.0 && h > 50.0 {
            (w, h)
        } else {
            let mut w = self.viewport.0;
            if self.state.left_sidebar_open {
                w -= 220.0;
            }
            if self.state.right_inspector_open {
                w -= 240.0;
            }
            (w.max(200.0), (self.viewport.1 - 110.0).max(200.0))
        }
    }

    /// Manual zoom: leaves any fit mode.
    pub(crate) fn set_zoom(&mut self, zoom: f32) {
        self.state.fit_mode = FitMode::None;
        self.zoom_to(zoom, None);
    }

    pub(crate) fn set_fit(&mut self, mode: FitMode) {
        self.state.fit_mode = mode;
        self.canvas_rt.last_fit_size = self.measured_canvas_size();
        self.apply_fit();
        let page = self.state.current_tab().map(|t| t.current_page).unwrap_or(0);
        self.go_to_page(page);
    }

    fn apply_fit(&mut self) {
        let (w, h) = self.measured_canvas_size();
        let Some(tab) = self.state.current_tab() else { return };
        let z = match self.state.fit_mode {
            FitMode::Width => canvas::fit_width_zoom(tab, w),
            FitMode::Page => canvas::fit_page_zoom(tab, w, h),
            FitMode::None => return,
        };
        self.zoom_to(z, None);
    }

    /// Re-apply the active fit mode when the canvas was resized (window resize, panel toggles).
    pub(crate) fn refit_on_resize(&mut self) {
        if self.state.fit_mode == FitMode::None {
            return;
        }
        let b = self.canvas_scroll.bounds();
        let size = (f32::from(b.size.width), f32::from(b.size.height));
        if size.0 < 50.0 || size.1 < 50.0 {
            return;
        }
        let last = self.canvas_rt.last_fit_size;
        if (size.0 - last.0).abs() > 1.0 || (size.1 - last.1).abs() > 1.0 {
            self.canvas_rt.last_fit_size = size;
            self.apply_fit();
            let page = self.state.current_tab().map(|t| t.current_page).unwrap_or(0);
            self.go_to_page(page);
        }
    }

    /// Change zoom while keeping the content under `anchor` (window coords; default: viewport
    /// centre) fixed on screen, instead of jumping to the top of a page.
    pub(crate) fn zoom_to(&mut self, new_zoom: f32, anchor: Option<Point<Pixels>>) {
        let new = new_zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let Some(tab) = self.state.current_tab_mut() else { return };
        let old = tab.zoom;
        if (new - old).abs() < 1e-4 {
            return;
        }
        // Row sizes (pt) of the scroll container's children.
        let sizes = |i: &pdf_engine::PageInfo| i.display_size();
        let rows: Vec<(f32, f32)> = match tab.view_mode {
            ViewMode::Continuous => tab.page_infos.iter().map(sizes).collect(),
            ViewMode::SinglePage => tab.page_infos.get(tab.current_page).map(sizes).into_iter().collect(),
            ViewMode::FacingTwoUp => tab
                .page_infos
                .chunks(2)
                .map(|c| {
                    let w: f32 = c.iter().map(|i| sizes(i).0).sum::<f32>() + PAGE_GAP_PX / old * (c.len() as f32 - 1.0);
                    (w, c.iter().map(|i| sizes(i).1).fold(0.0, f32::max))
                })
                .collect(),
        };
        tab.zoom = new;
        self.canvas_rt.last_zoom_change = Some(Instant::now());

        let handle = &self.canvas_scroll;
        let vb = handle.bounds();
        if rows.is_empty() || f32::from(vb.size.width) < 1.0 {
            return;
        }
        let anchor = anchor.unwrap_or_else(|| vb.center());
        let off = handle.offset();
        let (off_x, off_y) = (f32::from(off.x), f32::from(off.y));
        let (ax, ay) = (f32::from(anchor.x), f32::from(anchor.y));

        // Item (page / row) under the anchor: the last one whose top is above it.
        let mut ix = 0;
        for i in 0..rows.len() {
            if let Some(b) = handle.bounds_for_item(i)
                && f32::from(b.top()) + off_y <= ay
            {
                ix = i;
            }
        }
        let Some(b) = handle.bounds_for_item(ix) else { return };
        let r = new / old;
        let stretch = |d: f32, size_old: f32| -> f32 {
            if d <= 0.0 {
                d
            } else if d <= size_old {
                d * r
            } else {
                d + size_old * (r - 1.0)
            }
        };
        // Vertical: keep the same fraction of the page under the cursor.
        let d_y = ay - (f32::from(b.top()) + off_y);
        let d_y2 = stretch(d_y, rows[ix].1 * old);
        let pages_above: f32 = rows[..ix].iter().map(|s| s.1).sum::<f32>() * (new - old);
        let new_off_y = off_y + d_y - d_y2 - pages_above;
        // Horizontal: the item is centred when narrower than the viewport, else left-aligned.
        let pad = canvas::CANVAS_PADDING_PX;
        let d_x = ax - (f32::from(b.left()) + off_x);
        let d_x2 = stretch(d_x, rows[ix].0 * old);
        let inner_w = f32::from(vb.size.width) - 2.0 * pad;
        let left_new = pad + ((inner_w - rows[ix].0 * new) / 2.0).max(0.0);
        let new_off_x = ax - d_x2 - f32::from(vb.left()) - left_new;
        handle.set_offset(point(px(new_off_x.min(0.0)), px(new_off_y.min(0.0))));
        self.sync_page_from_scroll();
    }

    /// Scroll-wheel events on the canvas: ⌘/Ctrl + wheel zooms at the cursor.
    pub(crate) fn canvas_scroll_event(&mut self, ev: &ScrollEvent) {
        if !(ev.modifiers.platform || ev.modifiers.control) {
            self.sync_page_from_scroll();
            return;
        }
        // The scroll container already applied this delta; undo it before zooming.
        let delta = ev.delta.pixel_delta(px(20.0));
        let off = self.canvas_scroll.offset();
        self.canvas_scroll.set_offset(point(off.x - delta.x, off.y - delta.y));
        let factor = (1.0 + f32::from(delta.y) / 250.0).clamp(0.5, 2.0);
        if let Some(z) = self.state.current_tab().map(|t| t.zoom) {
            self.state.fit_mode = FitMode::None;
            self.zoom_to(z * factor, Some(ev.position));
        }
    }

    /// Trackpad pinch: zoom at the pinch centre.
    pub(crate) fn canvas_pinch(&mut self, ev: &PinchEvent) {
        if let Some(z) = self.state.current_tab().map(|t| t.zoom) {
            self.state.fit_mode = FitMode::None;
            self.zoom_to(z * (1.0 + ev.delta).clamp(0.5, 2.0), Some(ev.position));
        }
    }

    // -----------------------------------------------------------------------
    // Keyboard scrolling
    // -----------------------------------------------------------------------

    /// Arrow / Page / Space scrolling. Returns `true` when the key was consumed.
    pub(crate) fn keyboard_scroll(&mut self, key: &str, shift: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(mode) = self.state.current_tab().map(|t| t.view_mode) else { return false };
        let viewport = f32::from(self.canvas_scroll.bounds().size.height);
        let page_key = matches!(key, "pagedown" | "pageup" | "space");
        let forward = match key {
            "pagedown" | "down" => true,
            "space" => !shift,
            _ => false,
        };
        if page_key && mode == ViewMode::SinglePage {
            let a = if forward { UiAction::NextPage } else { UiAction::PrevPage };
            self.handle_action(a, window, cx);
            return true;
        }
        let dy = match key {
            "down" => -ARROW_SCROLL_PX,
            "up" => ARROW_SCROLL_PX,
            _ => {
                let step = (viewport * 0.9).max(100.0);
                if forward { -step } else { step }
            }
        };
        let off = self.canvas_scroll.offset();
        let max = self.canvas_scroll.max_offset();
        let y = (f32::from(off.y) + dy).clamp(-f32::from(max.y), 0.0);
        self.canvas_scroll.set_offset(point(off.x, px(y)));
        self.sync_page_from_scroll();
        cx.notify();
        true
    }

    /// Space pressed (no editor focused): arm the temporary hand. Returns `true` when consumed.
    pub(crate) fn space_key_down(&mut self, is_held: bool, cx: &mut Context<Self>) -> bool {
        if self.state.current_tab().is_none() {
            return false;
        }
        if !is_held && !self.canvas_rt.space_down {
            self.canvas_rt.space_down = true;
            self.canvas_rt.space_panned = false;
            self.state.space_pan = true;
            cx.notify();
        }
        true
    }

    /// Space released: a tap without a drag pages down (up with Shift), like Acrobat.
    pub(crate) fn space_key_up(&mut self, shift: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.canvas_rt.space_down {
            return;
        }
        let panned = self.canvas_rt.space_panned;
        self.canvas_rt.space_down = false;
        self.canvas_rt.space_panned = false;
        self.state.space_pan = false;
        if !panned && self.canvas_rt.drag.is_none() {
            self.keyboard_scroll("space", shift, window, cx);
        }
        cx.notify();
    }

    /// Any other key cancels a pending Space tap (e.g. Space was a modifier for something else).
    pub(crate) fn space_cancel(&mut self) {
        self.canvas_rt.space_down = false;
        self.canvas_rt.space_panned = false;
        self.state.space_pan = false;
    }

    // -----------------------------------------------------------------------
    // Dropdown / list box popup
    // -----------------------------------------------------------------------

    pub(crate) fn open_choice_popup(&mut self, name: String, anchor: (f32, f32, f32, f32), cx: &mut Context<Self>) {
        self.commit_pending_edits(cx);
        self.state.text_focus = None;
        let Some(tab) = self.state.current_tab_mut() else { return };
        let Some(field) = tab.form_fields.iter().find(|f| f.name == name).cloned() else { return };
        tab.selected_field_name = Some(name.clone());
        let multi = field.kind == FormFieldKind::ListBox && field.flags & FF_MULTI_SELECT != 0;
        let editable = field.kind == FormFieldKind::Dropdown && field.flags & FF_COMBO_EDIT != 0;
        let value = field.value.clone().unwrap_or_default();
        let selected: Vec<String> =
            value.split('\n').filter(|s| !s.is_empty()).map(str::to_string).collect();
        let highlight = field.options.iter().position(|o| selected.contains(o)).unwrap_or(0);
        self.canvas_rt.popup_scroll.scroll_to_item(highlight);
        self.state.choice_popup = Some(crate::state::ChoicePopup {
            name,
            anchor,
            options: field.options,
            selected,
            highlight,
            editable,
            multi,
            typed: if multi { String::new() } else { value },
        });
        cx.notify();
    }

    pub(crate) fn choose_popup_option(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(p) = self.state.choice_popup.as_mut() else { return };
        let Some(opt) = p.options.get(index).cloned() else { return };
        let name = p.name.clone();
        if p.multi {
            if let Some(pos) = p.selected.iter().position(|s| *s == opt) {
                p.selected.remove(pos);
            } else {
                p.selected.push(opt);
            }
            p.highlight = index;
            // Keep document order for the stored value.
            let order = p.options.clone();
            p.selected.sort_by_key(|s| order.iter().position(|o| o == s));
            let value = p.selected.join("\n");
            self.update_form_field(name, value, cx);
        } else {
            self.state.choice_popup = None;
            self.update_form_field(name, opt, cx);
        }
        cx.notify();
    }

    /// Keys while the popup is open; it owns the keyboard. Returns `true` when consumed.
    pub(crate) fn popup_key(&mut self, key: &str, cmd: bool, typed: Option<String>, cx: &mut Context<Self>) -> bool {
        let Some(p) = self.state.choice_popup.as_mut() else { return false };
        if cmd {
            return false;
        }
        let n = p.options.len();
        match key {
            "escape" | "tab" => self.state.choice_popup = None,
            "up" | "down" if n > 0 => {
                p.highlight = if key == "up" { p.highlight.saturating_sub(1) } else { (p.highlight + 1).min(n - 1) };
                if p.editable {
                    p.typed = p.options[p.highlight].clone();
                }
                self.canvas_rt.popup_scroll.scroll_to_item(p.highlight);
            }
            "enter" if p.editable && !p.multi => {
                let (name, value) = (p.name.clone(), p.typed.clone());
                self.state.choice_popup = None;
                self.update_form_field(name, value, cx);
            }
            "enter" => {
                let i = p.highlight;
                self.choose_popup_option(i, cx);
            }
            "space" if p.multi => {
                let i = p.highlight;
                self.choose_popup_option(i, cx);
            }
            "backspace" if p.editable => {
                p.typed.pop();
            }
            _ => {
                if let (true, Some(c)) = (p.editable, typed) {
                    p.typed.push_str(&c);
                }
            }
        }
        cx.notify();
        true
    }

    // -----------------------------------------------------------------------
    // Mouse: pan & drag-to-draw
    // -----------------------------------------------------------------------

    /// Mouse down on the canvas host (Hand tool, or Space held, pans anywhere).
    pub(crate) fn canvas_mouse_down(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        let space = self.canvas_rt.space_down;
        if !(self.state.tool == ToolMode::Hand || space) || self.canvas_rt.drag.is_some() {
            // A press that no page element handled (canvas margin / gap between pages):
            // commit any inline edit and clear the selection.
            if matches!(self.state.tool, ToolMode::Select | ToolMode::FormEdit) {
                self.commit_pending_edits(cx);
                if let Some(t) = self.state.current_tab_mut() {
                    t.selected_field_name = None;
                    t.selected_annotation_id = None;
                }
                cx.notify();
            }
            return;
        }
        if space {
            self.canvas_rt.space_panned = true;
        }
        let off = self.canvas_scroll.offset();
        self.canvas_rt.drag = Some(Drag::Pan {
            start_mouse: (f32::from(ev.position.x), f32::from(ev.position.y)),
            start_offset: (f32::from(off.x), f32::from(off.y)),
        });
        self.state.panning = true;
        cx.notify();
    }

    /// Begin a drawing gesture on `page` (dispatched by the page overlay).
    pub(crate) fn canvas_press(&mut self, page: usize, win: (f32, f32), origin: (f32, f32), cx: &mut Context<Self>) {
        self.commit_pending_edits(cx);
        let tool = self.state.tool;
        let Some(tab) = self.state.current_tab() else { return };
        let Some(info) = tab.page_infos.get(page).cloned() else { return };
        let (w, h) = info.display_size();
        let geom = PageGeom { info, disp_w: w * tab.zoom, disp_h: h * tab.zoom };
        let start = (win.0 - origin.0, win.1 - origin.1);
        self.state.drag_preview = Some(DragPreview { page, tool, rect: (start.0, start.1, 0.0, 0.0), ink: vec![start] });
        self.canvas_rt.drag = Some(Drag::Draw { page, tool, geom, origin, start, cur: start, pts: vec![start] });
        cx.notify();
    }

    pub(crate) fn canvas_mouse_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.canvas_rt.drag.as_mut() else { return };
        if ev.pressed_button != Some(gpui::MouseButton::Left) {
            // Button released outside the canvas: finish the gesture.
            self.finish_drag(cx);
            return;
        }
        let (mx, my) = (f32::from(ev.position.x), f32::from(ev.position.y));
        match drag {
            Drag::Pan { start_mouse, start_offset } => {
                let max = self.canvas_scroll.max_offset();
                let x = (start_offset.0 + mx - start_mouse.0).clamp(-f32::from(max.x), 0.0);
                let y = (start_offset.1 + my - start_mouse.1).clamp(-f32::from(max.y), 0.0);
                self.canvas_scroll.set_offset(point(px(x), px(y)));
                self.sync_page_from_scroll();
            }
            Drag::Draw { tool, geom, origin, start, cur, pts, page } => {
                let clamp = |v: f32, hi: f32| v.clamp(0.0, hi);
                *cur = (clamp(mx - origin.0, geom.disp_w), clamp(my - origin.1, geom.disp_h));
                if *tool == ToolMode::Ink && pts.last().is_none_or(|l| (l.0 - cur.0).hypot(l.1 - cur.1) >= 1.5) {
                    pts.push(*cur);
                }
                self.state.drag_preview = Some(DragPreview {
                    page: *page,
                    tool: *tool,
                    rect: rect_corners(*start, *cur),
                    ink: pts.clone(),
                });
            }
        }
        cx.notify();
    }

    /// Abort any in-progress pan / draw (tool changed).
    pub(crate) fn canvas_drop_drag(&mut self) {
        self.canvas_rt.drag = None;
        self.state.panning = false;
    }

    pub(crate) fn canvas_mouse_up(&mut self, cx: &mut Context<Self>) {
        self.finish_drag(cx);
    }

    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        self.state.panning = false;
        let Some(drag) = self.canvas_rt.drag.take() else { return };
        self.state.drag_preview = None;
        if let Drag::Draw { page, tool, geom, start, cur, pts, .. } = drag {
            self.finish_draw(page, tool, geom, start, cur, pts, cx);
        }
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_draw(
        &mut self,
        page: usize,
        tool: ToolMode,
        geom: PageGeom,
        start: (f32, f32),
        cur: (f32, f32),
        pts: Vec<(f32, f32)>,
        cx: &mut Context<Self>,
    ) {
        let color = self.state.active_color;
        let bounds = geom.crop_bounds();
        let moved = (cur.0 - start.0).hypot(cur.1 - start.1) >= CLICK_SLOP_PX;
        let (cx0, cy0) = geom.to_pdf(start.0, start.1);
        let click_default = |t: ToolMode| overlays::new_annotation_in_bounds(t, page, cx0, cy0, bounds, color);
        let drag_rect = {
            let (l, t, w, h) = rect_corners(start, cur);
            geom.rect_to_pdf(l, t, w, h)
        };
        let mut annots: Vec<AnnotationInfo> = Vec::new();
        match tool {
            ToolMode::Ink => {
                let pdf_pts: Vec<(f32, f32)> = pts.iter().map(|p| geom.to_pdf(p.0, p.1)).collect();
                annots.extend(overlays::new_annotation_from_drag(tool, page, drag_rect, &pdf_pts, bounds, color));
            }
            ToolMode::Highlight | ToolMode::Underline | ToolMode::StrikeOut => {
                let words = self
                    .state
                    .current_tab()
                    .map(|t| pdf_engine::text::page_word_rects(&t.doc.doc, page))
                    .unwrap_or_default();
                let probe = if moved {
                    drag_rect
                } else {
                    PdfRect::new(cx0 - 0.5, cy0 - 0.5, cx0 + 0.5, cy0 + 0.5)
                };
                let lines = snap_words(&words, probe);
                if !lines.is_empty() {
                    annots.extend(
                        lines
                            .into_iter()
                            .filter_map(|r| overlays::new_annotation_from_drag(tool, page, r, &[], bounds, color)),
                    );
                } else if moved {
                    annots.extend(overlays::new_annotation_from_drag(tool, page, drag_rect, &[], bounds, color));
                } else {
                    annots.extend(click_default(tool));
                }
            }
            ToolMode::TextBox | ToolMode::Rectangle | ToolMode::Redact => {
                if moved {
                    annots.extend(overlays::new_annotation_from_drag(tool, page, drag_rect, &[], bounds, color));
                } else {
                    annots.extend(click_default(tool));
                }
            }
            _ => annots.extend(click_default(tool)),
        }
        self.add_annotations(annots, cx);
        if matches!(tool, ToolMode::TextBox | ToolMode::StickyNote) {
            self.state.tool = ToolMode::Select;
        }
    }

    // -----------------------------------------------------------------------
    // Annotations
    // -----------------------------------------------------------------------

    /// Add annotations in one undo step; the last one becomes selected (and, for notes and
    /// text boxes, immediately editable).
    pub(crate) fn add_annotations(&mut self, annots: Vec<AnnotationInfo>, cx: &mut Context<Self>) {
        let Some(last) = annots.last() else { return };
        let (last_id, kind, page) = (last.id.clone(), last.kind.clone(), last.page_index);
        let ok = self
            .edit_tab("Add annotation", cx, |doc| {
                for a in &annots {
                    pdf_engine::annotations::add_annotation(&mut doc.doc, a)?;
                }
                Ok(())
            })
            .is_some();
        if !ok {
            return;
        }
        if let Some(tab) = self.state.current_tab_mut() {
            tab.current_page = page;
            tab.selected_annotation_id = Some(last_id.clone());
            tab.selected_field_name = None;
            if matches!(kind, AnnotationKind::FreeText | AnnotationKind::TextNote) {
                tab.editing_annotation_id = Some(last_id);
                tab.editing_annotation_buffer.clear();
            }
        }
    }

    pub(crate) fn begin_annotation_edit(&mut self, id: String, cx: &mut Context<Self>) {
        self.commit_pending_edits(cx);
        if let Some(tab) = self.state.current_tab_mut()
            && let Some(a) = tab.annotations.iter().find(|a| a.id == id)
        {
            let text = a.contents.clone().unwrap_or_default();
            tab.selected_annotation_id = Some(id.clone());
            tab.editing_annotation_buffer = text;
            tab.editing_annotation_id = Some(id);
        }
    }

    pub(crate) fn update_annotation_contents(&mut self, page_index: usize, id: String, contents: String, cx: &mut Context<Self>) {
        let unchanged = self
            .state
            .current_tab()
            .and_then(|t| t.annotations.iter().find(|a| a.id == id))
            .is_some_and(|a| a.contents.as_deref().unwrap_or("") == contents);
        if unchanged {
            return;
        }
        self.edit_tab("Edit annotation text", cx, |doc| {
            pdf_engine::annotations::set_annotation_contents(&mut doc.doc, page_index, &id, &contents)
        });
    }

    pub(crate) fn follow_link(&mut self, page_index: usize, id: &str, cx: &mut Context<Self>) {
        let target = self
            .state
            .current_tab()
            .and_then(|t| pdf_engine::annotations::link_target(&t.doc.doc, page_index, id));
        match target {
            Some(pdf_engine::annotations::LinkTarget::Page(p)) => self.go_to_page(p),
            Some(pdf_engine::annotations::LinkTarget::Uri(u)) => cx.open_url(&u),
            None => {}
        }
    }

    // -----------------------------------------------------------------------
    // Form fields & inline editing
    // -----------------------------------------------------------------------

    /// Commit whatever is being edited inline (form field or annotation text).
    pub(crate) fn commit_pending_edits(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.state.current_tab_mut() else { return };
        let field = tab.editing_field_name.take().map(|n| (n, std::mem::take(&mut tab.editing_field_buffer)));
        let annot = tab
            .editing_annotation_id
            .take()
            .map(|id| (id, std::mem::take(&mut tab.editing_annotation_buffer)));
        if let Some((name, value)) = field {
            self.update_form_field(name, value, cx);
        }
        if let Some((id, text)) = annot
            && let Some(page) = self
                .state
                .current_tab()
                .and_then(|t| t.annotations.iter().find(|a| a.id == id).map(|a| a.page_index))
        {
            self.update_annotation_contents(page, id, text, cx);
        }
    }

    pub(crate) fn update_form_field(&mut self, name: String, value: String, cx: &mut Context<Self>) {
        let current = self
            .state
            .current_tab()
            .and_then(|t| t.form_fields.iter().find(|f| f.name == name))
            .map(|f| f.value.clone().unwrap_or_default());
        if let Some(tab) = self.state.current_tab_mut()
            && tab.editing_field_name.as_deref() == Some(name.as_str())
        {
            tab.editing_field_name = None;
            tab.editing_field_buffer.clear();
        }
        if current.as_deref() == Some(value.as_str()) {
            return;
        }
        self.edit_tab("Edit field", cx, |doc| pdf_engine::forms::set_field_value(&mut doc.doc, &name, &value));
    }

    pub(crate) fn set_radio(&mut self, name: String, export_value: String, cx: &mut Context<Self>) {
        self.edit_tab("Select option", cx, |doc| pdf_engine::forms::set_radio(&mut doc.doc, &name, Some(&export_value)));
    }

    /// Select (and for text fields start editing) a form field; commits any pending edit first.
    pub(crate) fn select_field(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        if name.is_some() && self.state.current_tab().is_some_and(|t| t.editing_field_name == name) {
            return; // re-click on the field being edited
        }
        self.commit_pending_edits(cx);
        let Some(tab) = self.state.current_tab_mut() else { return };
        tab.selected_field_name = name.clone();
        if let Some(field) = name.and_then(|n| tab.form_fields.iter().find(|f| f.name == n))
            && field.kind == FormFieldKind::Text
            && !field.is_readonly
        {
            tab.editing_field_name = Some(field.name.clone());
            tab.editing_field_buffer = field.value.clone().unwrap_or_default();
        }
    }

    pub(crate) fn is_canvas_editing(&self) -> bool {
        self.state.current_tab().is_some_and(|t| t.editing_field_name.is_some() || t.editing_annotation_id.is_some())
    }

    /// Append clipboard text to the active inline editor.
    pub(crate) fn paste_into_edit(&mut self, text: &str) {
        let Some(tab) = self.state.current_tab_mut() else { return };
        let multiline = tab
            .editing_field_name
            .as_ref()
            .and_then(|n| tab.form_fields.iter().find(|f| &f.name == n))
            .is_some_and(|f| f.is_multiline);
        let t = if multiline || tab.editing_annotation_id.is_some() { text.to_string() } else { text.replace(['\n', '\r'], " ") };
        if tab.editing_field_name.is_some() {
            tab.editing_field_buffer.push_str(&t);
        } else if tab.editing_annotation_id.is_some() {
            tab.editing_annotation_buffer.push_str(&t);
        }
    }

    /// Keys while an inline editor (form field or note / text box) is active.
    /// Returns `true` when consumed.
    pub(crate) fn handle_edit_key(
        &mut self,
        key: &str,
        shift: bool,
        typed: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tab) = self.state.current_tab() else { return false };
        let field = tab.editing_field_name.clone().map(|n| {
            let multiline = tab.form_fields.iter().find(|f| f.name == n).is_some_and(|f| f.is_multiline);
            (n, multiline)
        });
        let editing_annot = tab.editing_annotation_id.is_some();
        let _ = window;
        if let Some((name, multiline)) = field {
            match key {
                "backspace" => {
                    if let Some(t) = self.state.current_tab_mut() {
                        t.editing_field_buffer.pop();
                    }
                }
                "enter" if shift && multiline => {
                    if let Some(t) = self.state.current_tab_mut() {
                        t.editing_field_buffer.push('\n');
                    }
                }
                "enter" if shift => {}
                "enter" => self.commit_pending_edits(cx),
                "tab" => {
                    let next = self.state.current_tab().and_then(|t| crate::next_text_field(t, &name, shift));
                    self.commit_pending_edits(cx);
                    if let Some(next) = next {
                        self.select_field(Some(next.clone()), cx);
                        self.reveal_field(&next);
                    }
                }
                _ => {
                    if let (Some(c), Some(t)) = (typed, self.state.current_tab_mut()) {
                        t.editing_field_buffer.push_str(&c);
                    }
                }
            }
            cx.notify();
            return true;
        }
        if editing_annot {
            match key {
                "backspace" => {
                    if let Some(t) = self.state.current_tab_mut() {
                        t.editing_annotation_buffer.pop();
                    }
                }
                "enter" if shift => {
                    if let Some(t) = self.state.current_tab_mut() {
                        t.editing_annotation_buffer.push('\n');
                    }
                }
                "enter" | "tab" => self.commit_pending_edits(cx),
                _ => {
                    if let (Some(c), Some(t)) = (typed, self.state.current_tab_mut()) {
                        t.editing_annotation_buffer.push_str(&c);
                    }
                }
            }
            cx.notify();
            return true;
        }
        false
    }

    /// Scroll so the page holding `field` is visible (Tab into a field on another page).
    fn reveal_field(&mut self, field: &str) {
        let Some(tab) = self.state.current_tab() else { return };
        let Some(page) = tab.form_fields.iter().find(|f| f.name == field).map(|f| f.page_index) else { return };
        let item = canvas::scroll_item_for_page(tab, page);
        let visible = tab.view_mode != ViewMode::SinglePage
            && (self.canvas_scroll.top_item()..=self.canvas_scroll.bottom_item()).contains(&item);
        if tab.current_page != page || !visible {
            self.go_to_page(page);
        }
    }

    /// Escape inside an inline editor: discard the edit.
    pub(crate) fn cancel_inline_edit(&mut self) -> bool {
        let Some(tab) = self.state.current_tab_mut() else { return false };
        let editing = tab.editing_field_name.is_some() || tab.editing_annotation_id.is_some();
        tab.editing_field_name = None;
        tab.editing_field_buffer.clear();
        tab.editing_annotation_id = None;
        tab.editing_annotation_buffer.clear();
        editing
    }

    // -----------------------------------------------------------------------
    // Undo / redo
    // -----------------------------------------------------------------------

    pub(crate) fn undo_redo(&mut self, redo: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.state.current_tab_mut() else { return };
        let entry = if redo { tab.redo_stack.pop() } else { tab.undo_stack.pop() };
        let Some(entry) = entry else { return };
        let snapshot = crate::state::UndoEntry { label: entry.label.clone(), pdf_bytes: tab.doc.raw_bytes.clone() };
        if redo {
            tab.undo_stack.push(snapshot);
        } else {
            tab.redo_stack.push(snapshot);
        }
        crate::restore_bytes(tab, entry.pdf_bytes.as_ref().clone());
        tab.doc.dirty = tab.differs_from_saved();
        // Selection / edit state refers to objects that may no longer exist.
        tab.selected_annotation_id = None;
        tab.selected_field_name = None;
        tab.editing_field_name = None;
        tab.editing_field_buffer.clear();
        tab.editing_annotation_id = None;
        tab.editing_annotation_buffer.clear();
        self.state.hover_annotation_id = None;
        let verb = if redo { "Redo" } else { "Undo" };
        self.toast(ToastKind::Info, format!("{verb}: {}", entry.label), None, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x1: f32, y1: f32, x2: f32, y2: f32) -> PdfRect {
        PdfRect::new(x1, y1, x2, y2)
    }

    #[test]
    fn snaps_to_words_per_line() {
        let words = vec![
            r(10.0, 700.0, 40.0, 712.0),
            r(45.0, 700.0, 80.0, 712.0),
            r(85.0, 700.0, 120.0, 712.0),
            r(10.0, 686.0, 50.0, 698.0),
            r(10.0, 400.0, 50.0, 412.0),
        ];
        // Drag across the first two words of line 1 and the first word of line 2.
        let lines = snap_words(&words, r(30.0, 690.0, 70.0, 710.0));
        assert_eq!(lines.len(), 2);
        assert_eq!((lines[0].x1, lines[0].x2), (10.0, 80.0));
        assert_eq!((lines[1].x1, lines[1].x2), (10.0, 50.0));
        // A click inside one word picks just that word.
        let one = snap_words(&words, r(60.0, 705.5, 61.0, 706.5));
        assert_eq!(one, vec![words[1]]);
        // Empty space picks nothing.
        assert!(snap_words(&words, r(200.0, 100.0, 300.0, 120.0)).is_empty());
    }

    #[test]
    fn rect_corners_normalizes() {
        assert_eq!(rect_corners((10.0, 20.0), (4.0, 30.0)), (4.0, 20.0, 6.0, 10.0));
    }
}
