pub mod actions_global;
pub mod brand;
pub mod canvas;
pub mod inspector;
pub mod modals;
pub mod overlays;
pub mod palette;
pub mod platform;
pub mod sidebar;
pub mod state;
pub mod theme;
pub mod toolbar;
pub mod widgets;

use crate::state::{
    ActionDispatcher, DocumentTab, ModalKind, TextTarget, ToastKind, ToolMode, UiAction, ViewMode,
    WorkspaceState,
};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, FocusHandle, Focusable, KeyDownEvent, ScrollHandle, TitlebarOptions,
    Window, WindowBounds, WindowOptions, div, px, size,
};
use pdf_engine::{FormFieldKind, PdfDocument, PdfRect};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct LaunchOptions {
    pub files: Vec<PathBuf>,
    /// Launch in background without stealing focus (macOS Accessory/orderBack).
    pub background: bool,
    /// If set, capture a screenshot of the window after render and exit cleanly.
    pub screenshot_path: Option<PathBuf>,
    /// Delay in milliseconds before capturing the screenshot (default: 900ms).
    pub screenshot_delay_ms: u64,
    /// Optional window width for launch/screenshot.
    pub window_width: Option<f32>,
    /// Optional window height for launch/screenshot.
    pub window_height: Option<f32>,
}

const DEFAULT_WINDOW_WIDTH: f32 = 1440.0;
const DEFAULT_WINDOW_HEIGHT: f32 = 900.0;
/// Approximate widths of the side panels, used for fit-to-width/page zoom.
const SIDEBAR_WIDTH_ESTIMATE: f32 = 260.0;
const INSPECTOR_WIDTH_ESTIMATE: f32 = 320.0;
const CHROME_HEIGHT_ESTIMATE: f32 = 96.0;
const TOAST_LIFETIME: Duration = Duration::from_millis(4500);
const ZOOM_STEPS: &[f32] = &[
    0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0,
];

/// Decode a macOS `file://...` URL (including percent-encoded bytes like `%20`) into a `PathBuf`.
fn parse_file_url(url: &str) -> Option<PathBuf> {
    let raw = if let Some(rest) = url.strip_prefix("file://localhost") {
        rest
    } else if let Some(rest) = url.strip_prefix("file://") {
        rest
    } else if url.starts_with('/') {
        url
    } else {
        return None;
    };
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            decoded.push(((hi << 4) | lo) as u8);
            i += 3;
            continue;
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    let path_str = String::from_utf8(decoded).ok()?;
    Some(PathBuf::from(path_str))
}

/// Launch the fuckadobe desktop app. Blocks until the app quits.
pub fn run_app(opts: LaunchOptions) -> anyhow::Result<()> {
    let app = gpui_platform::application();
    // On macOS GPUI applies its own activation policy before the run loop and again in
    // `applicationDidFinishLaunching`; asking for "headless" windowing makes that policy
    // `Accessory` from the very first moment (no Dock icon, never activated). Windows still
    // draw normally on macOS. Not used elsewhere, where headless means "draw nothing".
    #[cfg(target_os = "macos")]
    let app = if opts.background { app.with_windowing(gpui::WindowingRequest::Headless) } else { app };

    // Capture macOS Finder "Open With -> fuckadobe" / double-click file URLs both on cold
    // launch and while the app is already running.
    let pending_urls: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    {
        let pending_urls = pending_urls.clone();
        app.on_open_urls(move |urls| {
            if let Ok(mut queue) = pending_urls.lock() {
                for url in urls {
                    if let Some(path) = parse_file_url(&url) {
                        queue.push(path);
                    }
                }
            }
        });
    }

    app.run(move |cx: &mut App| {
        actions_global::install(cx);
        if opts.background {
            cx.set_activation_policy(gpui::ActivationPolicy::Accessory);
            platform::configure_background_app();
        }

        let width = opts.window_width.unwrap_or(DEFAULT_WINDOW_WIDTH).max(480.0);
        let height = opts.window_height.unwrap_or(DEFAULT_WINDOW_HEIGHT).max(360.0);
        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        let window_opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(crate::brand::APP_NAME.into()),
                ..Default::default()
            }),
            focus: !opts.background,
            show: true,
            ..Default::default()
        };
        let background = opts.background;
        let launch = opts.clone();
        let pending_urls = pending_urls.clone();
        cx.open_window(window_opts, move |window, cx| {
            if background {
                platform::order_windows_background();
            }
            cx.new(|cx| UnbindPdfApp::new(launch, pending_urls, window, cx))
        })
        .detach_and_log_err(cx);

        if background {
            platform::order_windows_background();
        } else {
            cx.activate(true);
        }
    });
    Ok(())
}

/// Root GPUI view: owns the workspace state and routes every `UiAction`.
pub struct UnbindPdfApp {
    pub state: WorkspaceState,
    focus_handle: FocusHandle,
    launch_opts: LaunchOptions,
    canvas_scroll: ScrollHandle,
    /// Last known window scale factor (for page rasterization outside of `render`).
    scale_factor: f32,
    /// Last known viewport size in logical px.
    viewport: (f32, f32),
    /// True while page renders are still pending for the active tab.
    render_pending: bool,
    /// Scroll position of the command palette list (kept in view by arrow keys).
    palette_scroll: ScrollHandle,
    /// Bumped on every find-bar edit; stale debounced searches are dropped.
    search_gen: u64,
    /// The user already agreed to discard unsaved changes on quit.
    discard_confirmed: bool,
}

impl Focusable for UnbindPdfApp {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl UnbindPdfApp {
    pub fn new(
        launch_opts: LaunchOptions,
        pending_urls: Arc<Mutex<Vec<PathBuf>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let viewport = window.viewport_size();
        let mut this = Self {
            state: WorkspaceState::default(),
            focus_handle,
            launch_opts,
            canvas_scroll: ScrollHandle::new(),
            scale_factor: window.scale_factor(),
            viewport: (f32::from(viewport.width), f32::from(viewport.height)),
            render_pending: false,
            palette_scroll: ScrollHandle::new(),
            search_gen: 0,
            discard_confirmed: false,
        };
        this.install_close_guard(window, cx);

        // Open CLI files + any Finder "Open With" URLs delivered before window creation.
        let mut files = this.launch_opts.files.clone();
        if let Ok(mut queue) = pending_urls.lock() {
            files.extend(queue.drain(..));
        }
        for path in files {
            this.open_path(&path, cx);
        }
        if this.state.tabs.len() > 1 {
            this.state.active_tab = 0;
        }
        this.prerender_active(8);

        // Watch for subsequent Finder "Open With -> fuckadobe" events while running.
        if !this.launch_opts.background {
            let pending = pending_urls.clone();
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_millis(200)).await;
                    let incoming: Vec<PathBuf> = pending
                        .lock()
                        .map(|mut q| q.drain(..).collect())
                        .unwrap_or_default();
                    if incoming.is_empty() {
                        continue;
                    }
                    let alive = this.update(cx, |app, cx| {
                        for path in incoming {
                            app.open_path(&path, cx);
                        }
                        app.prerender_active(8);
                        cx.activate(true);
                        cx.notify();
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }

        if let Some(path) = this.launch_opts.screenshot_path.clone() {
            this.schedule_screenshot(path, window, cx);
        }
        this
    }

    /// Build the shared action dispatcher handed to every UI component.
    pub fn dispatcher(cx: &mut Context<Self>) -> ActionDispatcher {
        let weak = cx.entity().downgrade();
        Arc::new(move |action: UiAction, window: &mut Window, cx: &mut App| {
            if let Err(e) = weak.update(cx, |this, cx| this.handle_action(action, window, cx)) {
                log::warn!("dropped UI action: {e}");
            }
        })
    }

    // -----------------------------------------------------------------------
    // Screenshot / visual verification
    // -----------------------------------------------------------------------

    fn schedule_screenshot(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let delay = Duration::from_millis(if self.launch_opts.screenshot_delay_ms == 0 {
            900
        } else {
            self.launch_opts.screenshot_delay_ms
        });
        let background = self.launch_opts.background;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            // Make sure every visible page is rasterized and painted before capturing.
            for _ in 0..60 {
                let pending = this
                    .update(cx, |this, cx| {
                        this.prerender_active(usize::MAX);
                        cx.notify();
                        this.render_pending
                    })
                    .unwrap_or(false);
                if !pending {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
            let _ = cx.update(|window, _| window.refresh());
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let _ = cx.update(|_, cx| {
                if background {
                    platform::order_windows_background();
                }
                match platform::capture_app_window_screenshot(&path) {
                    Ok(()) => {
                        log::info!("screenshot saved to {}", path.display());
                        println!("Screenshot saved to {}", path.display());
                    }
                    Err(e) => {
                        log::error!("screenshot capture failed: {e:#}");
                        eprintln!("Screenshot capture failed: {e:#}");
                    }
                }
                cx.quit();
            });
        })
        .detach();
    }

    /// Rasterize pending pages for the active tab (bounded number of passes).
    fn prerender_active(&mut self, max_passes: usize) {
        let scale = self.scale_factor;
        let mut pending = false;
        if let Some(tab) = self.state.current_tab_mut() {
            let mut passes = 0;
            loop {
                pending = canvas::ensure_pages_rendered(tab, scale);
                passes += 1;
                if !pending || passes >= max_passes {
                    break;
                }
            }
        }
        self.render_pending = pending;
    }

    // -----------------------------------------------------------------------
    // Helpers
    // -----------------------------------------------------------------------

    fn toast(
        &mut self,
        kind: ToastKind,
        title: impl Into<String>,
        detail: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.state.push_toast(kind, title, detail);
        let id = self.state.next_toast_id - 1;
        let lifetime = if kind == ToastKind::Error { TOAST_LIFETIME * 2 } else { TOAST_LIFETIME };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(lifetime).await;
            let _ = this.update(cx, |this, cx| {
                this.state.toasts.retain(|t| t.id != id);
                cx.notify();
            });
        })
        .detach();
    }

    fn error(&mut self, title: impl Into<String>, err: impl std::fmt::Display, cx: &mut Context<Self>) {
        let title = title.into();
        log::error!("{title}: {err}");
        self.toast(ToastKind::Error, title, Some(err.to_string()), cx);
    }

    fn open_document(&mut self, doc: PdfDocument, title: Option<String>) -> usize {
        let mut tab = DocumentTab::from_document(doc);
        if let Some(t) = title {
            tab.title = t;
        }
        canvas::ensure_pages_rendered(&mut tab, self.scale_factor);
        self.state.tabs.push(tab);
        self.state.active_tab = self.state.tabs.len() - 1;
        self.state.active_modal = ModalKind::None;
        self.canvas_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
        self.state.active_tab
    }

    fn open_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(i) = self.state.tabs.iter().position(|t| t.path.as_deref() == Some(path)) {
            self.state.active_tab = i;
            return;
        }
        match PdfDocument::open(path) {
            Ok(doc) => {
                self.open_document(doc, None);
                self.state.recent_files.retain(|p| p != path);
                self.state.recent_files.insert(0, path.to_path_buf());
                self.state.recent_files.truncate(12);
            }
            Err(e) => self.error(format!("Couldn't open {}", file_name(path)), e, cx),
        }
    }

    fn open_bytes_as_tab(&mut self, bytes: Vec<u8>, title: String, path: Option<PathBuf>) -> anyhow::Result<()> {
        let mut doc = PdfDocument::from_bytes(bytes)?;
        doc.source_path = path;
        let title = doc.source_path.as_deref().map(file_name).unwrap_or(title);
        self.open_document(doc, Some(title));
        Ok(())
    }

    /// Apply an edit to the active document with undo, byte sync, and derived-state refresh.
    fn edit_tab<T>(
        &mut self,
        label: &str,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut PdfDocument) -> pdf_engine::PdfResult<T>,
    ) -> Option<T> {
        let tab = self.state.current_tab_mut()?;
        tab.push_undo(label);
        match f(&mut tab.doc).and_then(|v| tab.doc.sync_bytes().map(|_| v)) {
            Ok(v) => {
                tab.doc.dirty = true;
                tab.refresh_derived();
                Some(v)
            }
            Err(e) => {
                // Roll back to the snapshot we just pushed.
                if let Some(entry) = tab.undo_stack.pop() {
                    restore_bytes(tab, entry.pdf_bytes.as_ref().clone());
                }
                self.error(format!("{label} failed"), e, cx);
                None
            }
        }
    }

    fn go_to_page(&mut self, page: usize) {
        let Some(tab) = self.state.current_tab_mut() else { return };
        if tab.page_infos.is_empty() {
            return;
        }
        let page = page.min(tab.page_infos.len() - 1);
        tab.current_page = page;
        let item = canvas::scroll_item_for_page(tab, page);
        if tab.view_mode != ViewMode::SinglePage {
            self.canvas_scroll.scroll_to_top_of_item(item);
        } else {
            self.canvas_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
        }
    }

    /// After the user scrolls the continuous/facing view, follow the visible page.
    fn sync_page_from_scroll(&mut self) {
        let item = self.canvas_scroll.top_item();
        if let Some(tab) = self.state.current_tab_mut()
            && tab.view_mode != ViewMode::SinglePage
        {
            tab.current_page = canvas::page_for_scroll_item(tab, item);
        }
    }

    fn set_zoom(&mut self, zoom: f32) {
        if let Some(tab) = self.state.current_tab_mut() {
            tab.zoom = zoom.clamp(canvas::MIN_ZOOM, canvas::MAX_ZOOM);
        }
        let page = self.state.current_tab().map(|t| t.current_page).unwrap_or(0);
        self.go_to_page(page);
    }

    fn available_canvas_size(&self) -> (f32, f32) {
        let mut w = self.viewport.0;
        if self.state.left_sidebar_open {
            w -= SIDEBAR_WIDTH_ESTIMATE;
        }
        if self.state.right_inspector_open {
            w -= INSPECTOR_WIDTH_ESTIMATE;
        }
        (w.max(200.0), (self.viewport.1 - CHROME_HEIGHT_ESTIMATE).max(200.0))
    }

    // -----------------------------------------------------------------------
    // Action handling
    // -----------------------------------------------------------------------

    // `window` is threaded through for re-dispatch and future window-scoped actions.
    #[allow(clippy::only_used_in_recursion)]
    pub fn handle_action(&mut self, action: UiAction, window: &mut Window, cx: &mut Context<Self>) {
        log::debug!("action: {action:?}");
        if !matches!(action, UiAction::SetRibbonMenu(_)) {
            self.state.ribbon_menu_open = false;
        }
        match action {
            // ---- Files & tabs ------------------------------------------------
            UiAction::OpenFileDialog => {
                if let Some(paths) = rfd::FileDialog::new()
                    .set_title("Open PDF")
                    .add_filter("PDF", &["pdf"])
                    .pick_files()
                {
                    for p in paths {
                        self.open_path(&p, cx);
                    }
                }
            }
            UiAction::OpenPath(path) => self.open_path(&path, cx),
            UiAction::SaveDocument => {
                let Some(tab) = self.state.current_tab_mut() else { return };
                if tab.path.is_none() {
                    return self.handle_action(UiAction::SaveDocumentAs, window, cx);
                }
                match tab.doc.save(None) {
                    Ok(p) => {
                        tab.path = Some(p.clone());
                        self.toast(ToastKind::Success, "Saved", Some(p.display().to_string()), cx);
                    }
                    Err(e) => self.error("Save failed", e, cx),
                }
            }
            UiAction::SaveDocumentAs => {
                let Some(tab) = self.state.current_tab() else { return };
                let mut dialog = rfd::FileDialog::new()
                    .set_title("Save PDF As")
                    .add_filter("PDF", &["pdf"])
                    .set_file_name(ensure_pdf_ext(&tab.title));
                if let Some(dir) = tab.path.as_deref().and_then(Path::parent) {
                    dialog = dialog.set_directory(dir);
                }
                let Some(target) = dialog.save_file() else { return };
                let tab = self.state.current_tab_mut().expect("tab checked above");
                match tab.doc.save(Some(&target)) {
                    Ok(p) => {
                        tab.path = Some(p.clone());
                        tab.title = file_name(&p);
                        self.toast(ToastKind::Success, "Saved", Some(p.display().to_string()), cx);
                    }
                    Err(e) => self.error("Save failed", e, cx),
                }
            }
            UiAction::CloseTab(i) => self.request_close_tab(i, window, cx),
            UiAction::SelectTab(i) => {
                if i < self.state.tabs.len() {
                    self.state.active_tab = i;
                    let page = self.state.tabs[i].current_page;
                    self.go_to_page(page);
                }
            }
            UiAction::NewSampleDocument(kind) => {
                use pdf_engine::fixtures;
                let (bytes, title) = match kind.as_str() {
                    "form" => (fixtures::make_form_pdf(), "Sample – Fillable Form.pdf"),
                    "locked" => (fixtures::make_locked_pdf(), "Sample – Locked.pdf"),
                    "xfa" => (fixtures::make_xfa_pdf(), "Sample – XFA Form.pdf"),
                    "portfolio" => (fixtures::make_portfolio_pdf(), "Sample – Portfolio.pdf"),
                    _ => (fixtures::make_simple_pdf("fuckadobe Sample", 4), "Sample – Document.pdf"),
                };
                match bytes.map_err(anyhow::Error::from).and_then(|b| self.open_bytes_as_tab(b, title.into(), None)) {
                    Ok(()) => self.toast(ToastKind::Info, format!("Opened {title}"), None, cx),
                    Err(e) => self.error("Couldn't create sample", e, cx),
                }
            }

            // ---- Tools & layout ----------------------------------------------
            UiAction::SetTool(tool) => self.state.tool = tool,
            UiAction::SetViewMode(mode) => {
                if let Some(tab) = self.state.current_tab_mut() {
                    tab.view_mode = mode;
                }
                let page = self.state.current_tab().map(|t| t.current_page).unwrap_or(0);
                self.go_to_page(page);
            }
            UiAction::SetReadingMode(mode) => self.state.reading_mode = mode,
            UiAction::ToggleTheme => {
                self.state.theme = if self.state.theme.is_dark { Theme::light() } else { Theme::dark() };
            }
            UiAction::ToggleLeftSidebar => self.state.left_sidebar_open = !self.state.left_sidebar_open,
            UiAction::ToggleRightInspector => {
                self.state.right_inspector_open = !self.state.right_inspector_open
            }
            UiAction::SetSidebarTab(t) => {
                self.state.sidebar_tab = t;
                self.state.left_sidebar_open = true;
            }
            UiAction::SetInspectorTab(t) => {
                self.state.inspector_tab = t;
                self.state.right_inspector_open = true;
            }

            // ---- Navigation & zoom -------------------------------------------
            UiAction::GoToPage(p) => self.go_to_page(p),
            UiAction::NextPage | UiAction::PrevPage => {
                let Some(tab) = self.state.current_tab() else { return };
                let step = if tab.view_mode == ViewMode::FacingTwoUp { 2 } else { 1 };
                let cur = tab.current_page;
                let target = if matches!(action, UiAction::NextPage) {
                    cur + step
                } else {
                    cur.saturating_sub(step)
                };
                self.go_to_page(target.min(tab.page_infos.len().saturating_sub(1)));
            }
            UiAction::ZoomIn => {
                let z = self.state.current_tab().map(|t| t.zoom).unwrap_or(1.0);
                let next = ZOOM_STEPS.iter().copied().find(|s| *s > z + 0.005).unwrap_or(canvas::MAX_ZOOM);
                self.set_zoom(next);
            }
            UiAction::ZoomOut => {
                let z = self.state.current_tab().map(|t| t.zoom).unwrap_or(1.0);
                let next = ZOOM_STEPS.iter().rev().copied().find(|s| *s < z - 0.005).unwrap_or(canvas::MIN_ZOOM);
                self.set_zoom(next);
            }
            UiAction::ZoomReset => self.set_zoom(1.0),
            UiAction::ZoomFitWidth => {
                let (w, _) = self.available_canvas_size();
                if let Some(z) = self.state.current_tab().map(|t| canvas::fit_width_zoom(t, w)) {
                    self.set_zoom(z);
                }
            }
            UiAction::ZoomFitPage => {
                let (w, h) = self.available_canvas_size();
                if let Some(z) = self.state.current_tab().map(|t| canvas::fit_page_zoom(t, w, h)) {
                    self.set_zoom(z);
                }
            }

            // ---- Page organization -------------------------------------------
            UiAction::RotateCurrentPage(delta) => {
                if let Some(page) = self.state.current_tab().map(|t| t.current_page) {
                    self.handle_action(UiAction::RotatePage(page, delta), window, cx);
                }
            }
            UiAction::RotatePage(page, delta) => {
                self.edit_tab("Rotate page", cx, |doc| pdf_engine::pages::rotate_page(&mut doc.doc, page, delta));
            }
            UiAction::DeletePage(page) => {
                if self.state.current_tab().map(|t| t.page_infos.len()).unwrap_or(0) <= 1 {
                    self.toast(ToastKind::Warning, "Can't delete the only page", None, cx);
                } else if self
                    .edit_tab("Delete page", cx, |doc| pdf_engine::pages::delete_pages(&mut doc.doc, &[page]))
                    .is_some()
                {
                    self.toast(ToastKind::Success, format!("Deleted page {}", page + 1), None, cx);
                }
            }
            UiAction::MovePage { from, to } => {
                let Some(count) = self.state.current_tab().map(|t| t.page_infos.len()) else { return };
                if from >= count || to >= count || from == to {
                    return;
                }
                let mut order: Vec<usize> = (0..count).collect();
                let moved = order.remove(from);
                order.insert(to, moved);
                if self
                    .edit_tab("Move page", cx, |doc| pdf_engine::pages::reorder_pages(&mut doc.doc, &order))
                    .is_some()
                {
                    self.go_to_page(to);
                }
            }
            UiAction::InsertBlankPage(at) => {
                let (w, h) = self
                    .state
                    .current_tab()
                    .and_then(|t| t.page_infos.get(t.current_page))
                    .map(|i| (i.width_pt, i.height_pt))
                    .unwrap_or((612.0, 792.0));
                if self
                    .edit_tab("Insert page", cx, |doc| pdf_engine::pages::insert_blank_page(&mut doc.doc, at, w, h))
                    .is_some()
                {
                    self.go_to_page(at);
                }
            }

            // ---- Power tools ---------------------------------------------------
            UiAction::StripAllLocks => {
                let Some(tab) = self.state.current_tab_mut() else { return };
                tab.push_undo("Strip all locks");
                match tab.doc.strip_all_restrictions() {
                    Ok(r) => {
                        tab.refresh_derived();
                        tab.dismissed_lock_banner = true;
                        let mut parts = Vec::new();
                        if r.removed_encryption {
                            parts.push("encryption".to_string());
                        }
                        if r.removed_perms_dict {
                            parts.push("permissions".to_string());
                        }
                        if r.removed_doc_mdp {
                            parts.push("DocMDP".to_string());
                        }
                        if r.removed_usage_rights {
                            parts.push("UR3 usage rights".to_string());
                        }
                        if r.removed_lock_dicts > 0 {
                            parts.push(format!("{} lock dicts", r.removed_lock_dicts));
                        }
                        if r.removed_field_mdp > 0 {
                            parts.push(format!("{} FieldMDP", r.removed_field_mdp));
                        }
                        if r.unlocked_readonly_fields > 0 {
                            parts.push(format!("{} read-only fields unlocked", r.unlocked_readonly_fields));
                        }
                        let detail = if parts.is_empty() {
                            "No restrictions were present.".to_string()
                        } else {
                            format!("Removed {}. Save to keep the changes.", parts.join(", "))
                        };
                        self.toast(ToastKind::Success, "All locks stripped", Some(detail), cx);
                    }
                    Err(e) => {
                        if let Some(entry) = tab.undo_stack.pop() {
                            restore_bytes(tab, entry.pdf_bytes.as_ref().clone());
                        }
                        self.error("Strip locks failed", e, cx);
                    }
                }
            }
            UiAction::ExecuteNuke => self.execute_nuke(cx),
            UiAction::ExecuteXfaConvert => {
                let Some(tab) = self.state.current_tab() else { return };
                let stem = tab_stem(tab);
                match pdf_engine::xfa::convert_xfa_to_standard_pdf(&tab.doc.doc) {
                    Ok((bytes, report)) => {
                        let title = format!("{stem}_standard.pdf");
                        if let Err(e) = self.open_bytes_as_tab(bytes, title, None) {
                            return self.error("XFA conversion produced an unreadable PDF", e, cx);
                        }
                        self.toast(
                            ToastKind::Success,
                            "XFA converted to standard PDF",
                            Some(format!(
                                "{} pages · {} fields created · {} values bound",
                                report.pages_generated, report.form_fields_created, report.data_values_bound
                            )),
                            cx,
                        );
                    }
                    Err(e) => self.error("XFA conversion failed", e, cx),
                }
            }
            UiAction::ExecuteFlattenPortfolio => {
                let Some(tab) = self.state.current_tab() else { return };
                let stem = tab_stem(tab);
                let opts = pdf_engine::PortfolioFlattenOptions::default();
                match pdf_engine::portfolio::flatten_portfolio(&tab.doc.doc, &opts) {
                    Ok((bytes, report)) => {
                        if let Err(e) = self.open_bytes_as_tab(bytes, format!("{stem}_flattened.pdf"), None) {
                            return self.error("Flattened portfolio is unreadable", e, cx);
                        }
                        let mut detail = format!(
                            "{} files · {} pages · {} bookmarks",
                            report.files_flattened, report.total_pages, report.bookmarks_created
                        );
                        if !report.skipped_files.is_empty() {
                            detail.push_str(&format!(" · {} skipped", report.skipped_files.len()));
                        }
                        self.toast(ToastKind::Success, "Portfolio flattened", Some(detail), cx);
                    }
                    Err(e) => self.error("Portfolio flatten failed", e, cx),
                }
            }
            UiAction::ExecuteMerge => self.execute_merge(cx),
            UiAction::ExecuteSplit => self.execute_split(cx),
            UiAction::ExecuteWatermark => {
                let f = &self.state.modal_form;
                let opts = pdf_engine::WatermarkOptions {
                    text: f.watermark_text.clone(),
                    opacity: f.watermark_opacity.clamp(0.02, 1.0),
                    font_size: f.watermark_font_size.clamp(6.0, 400.0),
                    ..Default::default()
                };
                if self
                    .edit_tab("Watermark", cx, |doc| pdf_engine::pages::add_watermark(&mut doc.doc, &opts))
                    .is_some()
                {
                    self.state.active_modal = ModalKind::None;
                    self.toast(ToastKind::Success, "Watermark added", Some(opts.text), cx);
                }
            }
            UiAction::ExecuteBates => {
                let f = &self.state.modal_form;
                let opts = pdf_engine::BatesOptions {
                    prefix: f.bates_prefix.clone(),
                    start_number: f.bates_start,
                    ..Default::default()
                };
                let count = self.state.current_tab().map(|t| t.page_infos.len()).unwrap_or(0) as u64;
                if self
                    .edit_tab("Bates numbering", cx, |doc| pdf_engine::pages::add_bates_numbers(&mut doc.doc, &opts))
                    .is_some()
                {
                    self.state.active_modal = ModalKind::None;
                    let first = pdf_engine::pages::bates_label(&opts, 0);
                    let last = pdf_engine::pages::bates_label(&opts, count.saturating_sub(1));
                    self.toast(ToastKind::Success, "Bates numbers applied", Some(format!("{first} – {last}")), cx);
                }
            }
            UiAction::ExecuteApplyRedactions => {
                if let Some(n) =
                    self.edit_tab("Apply redactions", cx, |doc| pdf_engine::annotations::apply_redactions(&mut doc.doc))
                {
                    if n == 0 {
                        self.toast(ToastKind::Info, "No redaction marks to apply", Some("Mark areas with the Redact tool (R) first.".into()), cx);
                    } else {
                        self.toast(ToastKind::Success, format!("Applied {n} redaction(s)"), Some("Content under the marks was permanently removed.".into()), cx);
                    }
                }
            }
            UiAction::ExecuteSign => self.execute_sign(cx),
            UiAction::RefreshCertificates => self.refresh_certificates(cx),

            // ---- Forms, annotations, metadata --------------------------------
            UiAction::UpdateFormField { name, value } => {
                self.edit_tab("Edit field", cx, |doc| pdf_engine::forms::set_field_value(&mut doc.doc, &name, &value));
                if let Some(tab) = self.state.current_tab_mut()
                    && tab.editing_field_name.as_deref() == Some(name.as_str())
                {
                    tab.editing_field_name = None;
                    tab.editing_field_buffer.clear();
                }
            }
            UiAction::ToggleCheckbox { name, checked } => {
                self.edit_tab("Toggle checkbox", cx, |doc| pdf_engine::forms::set_checkbox(&mut doc.doc, &name, checked));
            }
            UiAction::AddAnnotation(annot) => {
                let page = annot.page_index;
                if self
                    .edit_tab("Add annotation", cx, |doc| pdf_engine::annotations::add_annotation(&mut doc.doc, &annot))
                    .is_some()
                    && let Some(tab) = self.state.current_tab_mut()
                {
                    tab.current_page = page;
                }
            }
            UiAction::RemoveAnnotation { page_index, id } => {
                if let Some(false) = self.edit_tab("Remove annotation", cx, |doc| {
                    pdf_engine::annotations::remove_annotation(&mut doc.doc, page_index, &id)
                }) {
                    self.toast(ToastKind::Warning, "Annotation not found", None, cx);
                }
                if let Some(tab) = self.state.current_tab_mut()
                    && tab.selected_annotation_id.as_deref() == Some(id.as_str())
                {
                    tab.selected_annotation_id = None;
                }
            }
            UiAction::SelectAnnotation(id) => {
                if let Some(tab) = self.state.current_tab_mut() {
                    tab.selected_annotation_id = id;
                }
            }
            UiAction::SelectField(name) => {
                if let Some(tab) = self.state.current_tab_mut() {
                    tab.selected_field_name = name.clone();
                    tab.editing_field_name = None;
                    tab.editing_field_buffer.clear();
                    if let Some(field) = name.and_then(|n| tab.form_fields.iter().find(|f| f.name == n))
                        && field.kind == FormFieldKind::Text
                        && !field.is_readonly
                    {
                        tab.editing_field_name = Some(field.name.clone());
                        tab.editing_field_buffer = field.value.clone().unwrap_or_default();
                    }
                }
            }
            UiAction::UpdateMetadata(meta) => {
                if self
                    .edit_tab("Edit metadata", cx, |doc| pdf_engine::pages::set_metadata(&mut doc.doc, &meta))
                    .is_some()
                {
                    self.toast(ToastKind::Success, "Metadata updated", None, cx);
                }
            }

            // ---- Search --------------------------------------------------------
            UiAction::ToggleSearchBar => {
                let open = !self.state.modal_form.search_bar_open;
                self.state.modal_form.search_bar_open = open;
                if open {
                    if let Some(q) = self.state.current_tab().map(|t| t.search_query.clone()) {
                        self.state.modal_form.search_input = q;
                    }
                } else if let Some(tab) = self.state.current_tab_mut() {
                    tab.search_matches.clear();
                }
            }
            UiAction::RunSearch(query) => {
                let Some(tab) = self.state.current_tab_mut() else { return };
                tab.search_query = query.clone();
                tab.active_match_index = 0;
                tab.search_matches = if query.trim().is_empty() {
                    Vec::new()
                } else {
                    tab.doc.search_text(&query, false)
                };
                let n = tab.search_matches.len();
                let first = tab.search_matches.first().map(|m| m.page_index);
                self.state.modal_form.search_input = query.clone();
                match first {
                    Some(p) => self.go_to_page(p),
                    None => {}
                }
                log::debug!("search '{query}': {n} matches");
            }
            UiAction::NextSearchMatch | UiAction::PrevSearchMatch => {
                let Some(tab) = self.state.current_tab_mut() else { return };
                let n = tab.search_matches.len();
                if n == 0 {
                    return;
                }
                tab.active_match_index = if matches!(action, UiAction::NextSearchMatch) {
                    (tab.active_match_index + 1) % n
                } else {
                    (tab.active_match_index + n - 1) % n
                };
                let page = tab.search_matches[tab.active_match_index].page_index;
                self.go_to_page(page);
            }

            // ---- History & chrome ---------------------------------------------
            UiAction::Undo => {
                let Some(tab) = self.state.current_tab_mut() else { return };
                if let Some(entry) = tab.undo_stack.pop() {
                    tab.redo_stack.push(state::UndoEntry {
                        label: entry.label.clone(),
                        pdf_bytes: tab.doc.raw_bytes.clone(),
                    });
                    restore_bytes(tab, entry.pdf_bytes.as_ref().clone());
                    self.toast(ToastKind::Info, format!("Undo: {}", entry.label), None, cx);
                }
            }
            UiAction::Redo => {
                let Some(tab) = self.state.current_tab_mut() else { return };
                if let Some(entry) = tab.redo_stack.pop() {
                    tab.undo_stack.push(state::UndoEntry {
                        label: entry.label.clone(),
                        pdf_bytes: tab.doc.raw_bytes.clone(),
                    });
                    restore_bytes(tab, entry.pdf_bytes.as_ref().clone());
                    self.toast(ToastKind::Info, format!("Redo: {}", entry.label), None, cx);
                }
            }
            UiAction::DismissBanner(kind) => {
                if let Some(tab) = self.state.current_tab_mut() {
                    match kind.as_str() {
                        "lock" | "locks" | "security" => tab.dismissed_lock_banner = true,
                        "xfa" => tab.dismissed_xfa_banner = true,
                        "portfolio" => tab.dismissed_portfolio_banner = true,
                        _ => {
                            tab.dismissed_lock_banner = true;
                            tab.dismissed_xfa_banner = true;
                            tab.dismissed_portfolio_banner = true;
                        }
                    }
                }
            }
            UiAction::DismissToast(id) => self.state.toasts.retain(|t| t.id != id),
            UiAction::FocusText(target) => self.state.text_focus = target,
            UiAction::SubmitText(target) => {
                let submit = match target {
                    TextTarget::SplitRanges => Some(UiAction::ExecuteSplit),
                    TextTarget::WatermarkText => Some(UiAction::ExecuteWatermark),
                    TextTarget::BatesPrefix => Some(UiAction::ExecuteBates),
                };
                if let Some(a) = submit {
                    self.handle_action(a, window, cx);
                }
            }
            UiAction::ShowToast(kind, title, detail) => self.toast(kind, title, detail, cx),
            UiAction::PaletteSelect(i) => self.state.modal_form.palette_selected = i,
            UiAction::SetRibbonMenu(open) => self.state.ribbon_menu_open = open,
            UiAction::OpenModal(kind) => {
                if kind == ModalKind::CommandPalette {
                    self.state.modal_form.palette_query.clear();
                    self.state.modal_form.palette_selected = 0;
                }
                self.state.active_modal = kind.clone();
                // Focus the modal's primary text input so typing works immediately.
                self.state.text_focus = match kind {
                    ModalKind::SplitPages => Some(TextTarget::SplitRanges),
                    ModalKind::Watermark => Some(TextTarget::WatermarkText),
                    ModalKind::BatesNumbering => Some(TextTarget::BatesPrefix),
                    _ => None,
                };
            }
            UiAction::CloseModal => {
                self.state.active_modal = ModalKind::None;
                self.state.text_focus = None;
            }
        }
        // Keep the visible pages rasterized for whatever changed.
        self.prerender_active(1);
        cx.notify();
    }

    fn execute_nuke(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.state.current_tab() else { return };
        let opts = self.state.modal_form.nuke_opts.clone();
        let source = tab.path.clone();
        let stem = tab_stem(tab);
        let (mut new_doc, mut report) = match pdf_engine::nuke::nuke_document(&tab.doc, &opts) {
            Ok(r) => r,
            Err(e) => return self.error("Nuke failed", e, cx),
        };
        // Save `<stem>_nuked.pdf` next to the source (or the explicit output path).
        let out_path = opts.output_path.clone().or_else(|| {
            source.as_deref().map(|p| {
                p.parent().unwrap_or_else(|| Path::new(".")).join(format!("{stem}_nuked.pdf"))
            })
        });
        if let Some(out) = &out_path {
            // Write the pipeline's bytes verbatim (no lopdf re-serialization).
            match std::fs::write(out, new_doc.raw_bytes.as_slice()) {
                Ok(()) => {
                    new_doc.source_path = Some(out.clone());
                    report.output_path = Some(out.clone());
                }
                Err(e) => self.error(format!("Couldn't write {}", out.display()), e, cx),
            }
        }
        let title = new_doc
            .source_path
            .as_deref()
            .map(file_name)
            .unwrap_or_else(|| format!("{stem}_nuked.pdf"));
        self.open_document(new_doc, Some(title));
        let mut detail = format!(
            "{} pages rebuilt · {} fields ({} values) restored · {} unsigned + {} signed signatures kept",
            report.pages_nuked,
            report.form_fields_restored,
            report.field_values_restored,
            report.unsigned_signatures_restored,
            report.signed_signatures_preserved
        );
        if let Some(p) = &report.output_path {
            detail.push_str(&format!("\nSaved to {}", p.display()));
        }
        if !report.warnings.is_empty() {
            detail.push_str(&format!("\n{} warning(s): {}", report.warnings.len(), report.warnings.join("; ")));
        }
        self.toast(ToastKind::Success, "Nuked: clean, unrestricted PDF", Some(detail), cx);
    }

    fn execute_merge(&mut self, cx: &mut Context<Self>) {
        let files = self.state.modal_form.merge_files.clone();
        let mut docs = Vec::new();
        let mut names = Vec::new();
        if files.len() < 2
            && let Some(tab) = self.state.current_tab()
            && !files.iter().any(|f| Some(f.as_path()) == tab.path.as_deref())
        {
            docs.push(tab.doc.doc.clone());
            names.push(tab.title.clone());
        }
        for f in &files {
            match PdfDocument::open(f) {
                Ok(d) => {
                    docs.push(d.doc);
                    names.push(file_name(f));
                }
                Err(e) => return self.error(format!("Couldn't open {}", file_name(f)), e, cx),
            }
        }
        if docs.len() < 2 {
            self.toast(ToastKind::Warning, "Add at least two PDFs to merge", None, cx);
            return;
        }
        let result = pdf_engine::pages::merge_documents(&docs).and_then(|mut merged| {
            let mut buf = Vec::new();
            merged.save_to(&mut buf)?;
            Ok(buf)
        });
        match result {
            Ok(bytes) => {
                if let Err(e) = self.open_bytes_as_tab(bytes, "Merged.pdf".into(), None) {
                    return self.error("Merged PDF is unreadable", e, cx);
                }
                self.state.modal_form.merge_files.clear();
                let pages = self.state.current_tab().map(|t| t.page_infos.len()).unwrap_or(0);
                self.toast(
                    ToastKind::Success,
                    format!("Merged {} documents", names.len()),
                    Some(format!("{pages} pages · {}", names.join(" + "))),
                    cx,
                );
            }
            Err(e) => self.error("Merge failed", e, cx),
        }
    }

    fn execute_split(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.state.current_tab() else { return };
        let count = tab.page_infos.len();
        let ranges = match parse_page_ranges(&self.state.modal_form.split_ranges, count) {
            Ok(r) => r,
            Err(e) => return self.error("Invalid page ranges", e, cx),
        };
        let stem = tab_stem(tab);
        let dir = match tab.path.as_deref().and_then(Path::parent) {
            Some(d) => d.to_path_buf(),
            None => match rfd::FileDialog::new().set_title("Choose a folder for split parts").pick_folder() {
                Some(d) => d,
                None => return,
            },
        };
        let parts = match pdf_engine::pages::split_document(&tab.doc.doc, &ranges) {
            Ok(p) => p,
            Err(e) => return self.error("Split failed", e, cx),
        };
        let mut written = Vec::new();
        for (i, mut part) in parts.into_iter().enumerate() {
            let (a, b) = ranges[i];
            let path = dir.join(format!("{stem}_p{}-{}.pdf", a + 1, b + 1));
            if let Err(e) = part.save(&path) {
                return self.error(format!("Couldn't write {}", path.display()), e, cx);
            }
            written.push(path);
        }
        self.state.active_modal = ModalKind::None;
        for p in written.iter().take(4) {
            self.open_path(p, cx);
        }
        self.toast(
            ToastKind::Success,
            format!("Split into {} file(s)", written.len()),
            Some(format!("Saved in {}", dir.display())),
            cx,
        );
    }

    fn execute_sign(&mut self, cx: &mut Context<Self>) {
        let form = self.state.modal_form.clone();
        let modal = self.state.active_modal.clone();
        let Some(tab) = self.state.current_tab_mut() else { return };
        let (field_name, page_index, rect) = match modal {
            ModalKind::SignDocument { target_field, target_page, target_rect } => {
                (target_field, target_page, target_rect)
            }
            _ => (None, tab.current_page, PdfRect::new(360.0, 60.0, 560.0, 120.0)),
        };

        let signer: Result<Box<dyn pdf_sign::PdfSigner>, String> = if !form.sign_p12_path.trim().is_empty() {
            pdf_sign::Pkcs12Signer::from_file(Path::new(form.sign_p12_path.trim()), &form.sign_password)
                .map(|s| Box::new(s) as Box<dyn pdf_sign::PdfSigner>)
                .map_err(|e| e.to_string())
        } else if let Some(cert) = form.selected_cert_index.and_then(|i| form.discovered_certs.get(i)) {
            match &cert.source {
                pdf_sign::CertificateSource::Pkcs11 { module_path, slot_id, key_id_hex, .. } => {
                    pdf_sign::Pkcs11Signer::from_token(module_path.clone(), *slot_id, key_id_hex, form.sign_password.clone())
                        .map(|s| Box::new(s) as Box<dyn pdf_sign::PdfSigner>)
                        .map_err(|e| e.to_string())
                }
                pdf_sign::CertificateSource::Pkcs12 { path } => {
                    pdf_sign::Pkcs12Signer::from_file(Path::new(path), &form.sign_password)
                        .map(|s| Box::new(s) as Box<dyn pdf_sign::PdfSigner>)
                        .map_err(|e| e.to_string())
                }
                pdf_sign::CertificateSource::MacKeychain { .. } => Err(
                    "Keychain identities can't sign directly yet — use the token via PKCS#11 or export a .p12".into(),
                ),
            }
        } else {
            Err("Choose a certificate or a .p12 file first".into())
        };
        let signer = match signer {
            Ok(s) => s,
            Err(e) => return self.error("Can't sign", e, cx),
        };

        let appearance = pdf_sign::SignatureAppearance {
            page_index,
            rect: rect.to_array(),
            visible: form.sign_visible,
            reason: Some(form.sign_reason.clone()).filter(|s| !s.trim().is_empty()),
            location: Some(form.sign_location.clone()).filter(|s| !s.trim().is_empty()),
            contact_info: None,
            field_name,
        };
        if let Err(e) = tab.doc.sync_bytes() {
            return self.error("Can't sign", e, cx);
        }
        let signed = match pdf_sign::sign_pdf_bytes(&tab.doc.raw_bytes, signer.as_ref(), &appearance) {
            Ok(b) => b,
            Err(e) => return self.error("Signing failed", e, cx),
        };

        // Signed bytes must be written verbatim: re-serializing would break the ByteRange.
        let stem = tab_stem(tab);
        let target = match tab.path.as_deref().and_then(Path::parent) {
            Some(dir) => Some(dir.join(format!("{stem}_signed.pdf"))),
            None => rfd::FileDialog::new()
                .set_title("Save signed PDF")
                .add_filter("PDF", &["pdf"])
                .set_file_name(format!("{stem}_signed.pdf"))
                .save_file(),
        };
        let Some(target) = target else {
            self.toast(ToastKind::Warning, "Signing cancelled", Some("A signed PDF must be saved to keep its signature valid.".into()), cx);
            return;
        };
        if let Err(e) = std::fs::write(&target, &signed) {
            return self.error(format!("Couldn't write {}", target.display()), e, cx);
        }
        let signer_name = signer.subject_cn();
        self.state.active_modal = ModalKind::None;
        self.state.modal_form.sign_password.clear();
        self.open_path(&target, cx);
        self.toast(
            ToastKind::Success,
            format!("Signed by {signer_name}"),
            Some(format!("Saved to {}", target.display())),
            cx,
        );
    }

    fn refresh_certificates(&mut self, cx: &mut Context<Self>) {
        let mut certs = Vec::new();
        let mut errors = Vec::new();
        for module in pdf_sign::pkcs11::discover_pkcs11_modules() {
            match pdf_sign::pkcs11::list_pkcs11_certificates(&module) {
                Ok(c) => certs.extend(c),
                Err(e) => errors.push(format!("{module}: {e}")),
            }
        }
        match pdf_sign::keychain::list_keychain_identities() {
            Ok(c) => certs.extend(c),
            Err(e) => errors.push(format!("Keychain: {e}")),
        }
        let n = certs.len();
        let cards = certs.iter().filter(|c| c.is_cac_or_smartcard).count();
        self.state.modal_form.discovered_certs = certs;
        self.state.modal_form.selected_cert_index = if n > 0 { Some(0) } else { None };
        let detail = if errors.is_empty() { None } else { Some(errors.join("\n")) };
        if n == 0 {
            self.toast(ToastKind::Warning, "No signing certificates found", detail, cx);
        } else {
            self.toast(ToastKind::Success, format!("Found {n} certificate(s) ({cards} smartcard)"), detail, cx);
        }
    }

    // -----------------------------------------------------------------------
    // Keyboard
    // -----------------------------------------------------------------------

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let m = ks.modifiers;
        let key = ks.key.as_str();
        let typed = ks.key_char.clone().filter(|c| !c.is_empty() && !c.chars().any(char::is_control));
        let clipboard_text = if (m.platform || m.control) && key == "v" { cx.read_from_clipboard() } else { None };
        macro_rules! dispatch {
            ($this:expr, $a:expr) => {
                $this.handle_action($a, window, cx)
            };
        }

        // Focused text input captures typing (incl. ⌘V paste, ⌘A+⌫ via ⌘⌫ clear).
        if let Some(target) = self.state.text_focus {
            let cmd = m.platform || m.control;
            let mut handled = true;
            match key {
                "escape" => self.state.text_focus = None,
                "enter" => dispatch!(self, UiAction::SubmitText(target)),
                "tab" => self.state.text_focus = None,
                "backspace" if cmd => {
                    if let Some(b) = self.state.text_buffer_mut(target) {
                        b.clear();
                    }
                }
                "backspace" => {
                    if let Some(b) = self.state.text_buffer_mut(target) {
                        b.pop();
                    }
                }
                "v" if cmd => {
                    let pasted = clipboard_text
                        .and_then(|c| c.text())
                        .map(|t| t.replace(['\n', '\r'], " "));
                    if let (Some(t), Some(b)) = (pasted, self.state.text_buffer_mut(target)) {
                        b.push_str(&t);
                    }
                }
                "a" if cmd => {
                    // No selection model: ⌘A selects-all by clearing on next keystroke would be
                    // surprising, so ⌘A is a no-op; ⌘⌫ clears the field.
                }
                _ if cmd => handled = false,
                _ => match typed.clone() {
                    Some(c) => {
                        if let Some(b) = self.state.text_buffer_mut(target) {
                            b.push_str(&c);
                        }
                    }
                    None => handled = false,
                },
            }
            if handled {
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }

        // ⌘-/ctrl- chords are real gpui key bindings + menu actions (see actions_global.rs);
        // anything unbound is swallowed so it never triggers single-key tools.
        if m.platform || m.control {
            return;
        }

        // Escape closes the innermost transient UI.
        if key == "escape" {
            if self.state.active_modal != ModalKind::None {
                dispatch!(self, UiAction::CloseModal);
            } else if self.state.current_tab().is_some_and(|t| t.editing_field_name.is_some()) {
                if let Some(tab) = self.state.current_tab_mut() {
                    tab.editing_field_name = None;
                    tab.editing_field_buffer.clear();
                }
                cx.notify();
            } else if self.state.modal_form.search_bar_open {
                dispatch!(self, UiAction::ToggleSearchBar);
            } else if self.state.current_tab().is_some_and(|t| t.selected_annotation_id.is_some() || t.selected_field_name.is_some()) {
                dispatch!(self, UiAction::SelectAnnotation(None));
                dispatch!(self, UiAction::SelectField(None));
            } else if self.state.tool != ToolMode::Select {
                dispatch!(self, UiAction::SetTool(ToolMode::Select));
            } else if let Some(id) = self.state.toasts.last().map(|t| t.id) {
                dispatch!(self, UiAction::DismissToast(id));
            }
            cx.stop_propagation();
            return;
        }

        // Command palette captures typing.
        if self.state.active_modal == ModalKind::CommandPalette {
            let f = &mut self.state.modal_form;
            match key {
                "backspace" => {
                    f.palette_query.pop();
                    f.palette_selected = 0;
                    self.palette_scroll.scroll_to_item(0);
                }
                "up" => {
                    let n = palette::filter_commands(&f.palette_query).len();
                    f.palette_selected = f.palette_selected.min(n.saturating_sub(1)).saturating_sub(1);
                    self.palette_scroll.scroll_to_item(f.palette_selected);
                }
                "down" => {
                    let n = palette::filter_commands(&f.palette_query).len();
                    f.palette_selected = (f.palette_selected + 1).min(n.saturating_sub(1));
                    self.palette_scroll.scroll_to_item(f.palette_selected);
                }
                "enter" => {
                    let matches = palette::filter_commands(&f.palette_query);
                    // Same clamping as `palette::render_command_palette`, so Enter always runs
                    // exactly the highlighted row.
                    let sel = f.palette_selected.min(matches.len().saturating_sub(1));
                    if let Some(item) = matches.get(sel) {
                        let action = palette::action_for_command(item.id, &self.state);
                        dispatch!(self, UiAction::CloseModal);
                        dispatch!(self, action);
                    }
                }
                _ => {
                    if let Some(c) = typed {
                        f.palette_query.push_str(&c);
                        f.palette_selected = 0;
                        self.palette_scroll.scroll_to_item(0);
                    }
                }
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // Enter submits the active modal when no text input is focused.
        if key == "enter" {
            let submit = match self.state.active_modal {
                ModalKind::Watermark => Some(UiAction::ExecuteWatermark),
                ModalKind::SplitPages => Some(UiAction::ExecuteSplit),
                ModalKind::BatesNumbering => Some(UiAction::ExecuteBates),
                _ => None,
            };
            if let Some(a) = submit {
                dispatch!(self, a);
                cx.stop_propagation();
                return;
            }
        }

        // Any other modal owns the keyboard (its own controls handle input).
        if self.state.active_modal != ModalKind::None {
            return;
        }

        // Inline form-field editing.
        if let Some(tab) = self.state.current_tab_mut()
            && let Some(name) = tab.editing_field_name.clone()
        {
            match key {
                "backspace" => {
                    tab.editing_field_buffer.pop();
                }
                "enter" if !m.shift => {
                    let value = tab.editing_field_buffer.clone();
                    dispatch!(self, UiAction::UpdateFormField { name, value });
                }
                "enter" => tab.editing_field_buffer.push('\n'),
                "tab" => {
                    let value = tab.editing_field_buffer.clone();
                    let next = next_text_field(tab, &name, m.shift);
                    dispatch!(self, UiAction::UpdateFormField { name, value });
                    if let Some(next) = next {
                        dispatch!(self, UiAction::SelectField(Some(next)));
                    }
                }
                _ => {
                    if let Some(c) = typed {
                        tab.editing_field_buffer.push_str(&c);
                    }
                }
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // Search bar input.
        if self.state.modal_form.search_bar_open {
            let mut edited = false;
            let handled = match key {
                "backspace" => {
                    self.state.modal_form.search_input.pop();
                    edited = true;
                    true
                }
                "enter" => {
                    let q = self.state.modal_form.search_input.clone();
                    let same = self.state.current_tab().is_some_and(|t| t.search_query == q && !t.search_matches.is_empty());
                    if same {
                        dispatch!(self, if m.shift { UiAction::PrevSearchMatch } else { UiAction::NextSearchMatch });
                    } else {
                        dispatch!(self, UiAction::RunSearch(q));
                    }
                    true
                }
                _ => match typed {
                    Some(c) => {
                        self.state.modal_form.search_input.push_str(&c);
                        edited = true;
                        true
                    }
                    None => false,
                },
            };
            if edited {
                self.schedule_search(window, cx);
            }
            if handled {
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }

        // Single-key tools & navigation.
        let action = match key {
            "v" => Some(UiAction::SetTool(ToolMode::Select)),
            "p" => Some(UiAction::SetTool(ToolMode::Hand)),
            "h" => Some(UiAction::SetTool(ToolMode::Highlight)),
            "u" => Some(UiAction::SetTool(ToolMode::Underline)),
            "k" => Some(UiAction::SetTool(ToolMode::StrikeOut)),
            "t" => Some(UiAction::SetTool(ToolMode::TextBox)),
            "n" => Some(UiAction::SetTool(ToolMode::StickyNote)),
            "i" => Some(UiAction::SetTool(ToolMode::Ink)),
            "b" => Some(UiAction::SetTool(ToolMode::Rectangle)),
            "r" => Some(UiAction::SetTool(ToolMode::Redact)),
            "s" => Some(UiAction::SetTool(ToolMode::SignPlace)),
            "f" => Some(UiAction::SetTool(ToolMode::FormEdit)),
            "?" | "/" if key == "?" || m.shift => Some(UiAction::OpenModal(ModalKind::ShortcutsHelp)),
            "right" | "pagedown" | "down" if key != "down" || m.alt => Some(UiAction::NextPage),
            "left" | "pageup" | "up" if key != "up" || m.alt => Some(UiAction::PrevPage),
            "home" => Some(UiAction::GoToPage(0)),
            "end" => Some(UiAction::GoToPage(usize::MAX)),
            "[" => Some(UiAction::RotateCurrentPage(-90)),
            "]" => Some(UiAction::RotateCurrentPage(90)),
            "delete" | "backspace" => self
                .state
                .current_tab()
                .and_then(|t| t.selected_annotation_id.clone().map(|id| (t, id)))
                .and_then(|(t, id)| {
                    t.annotations
                        .iter()
                        .find(|a| a.id == id)
                        .map(|a| UiAction::RemoveAnnotation { page_index: a.page_index, id })
                }),
            _ => None,
        };
        if let Some(a) = action {
            dispatch!(self, a);
            cx.stop_propagation();
        }
    }
}

impl Render for UnbindPdfApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scale_factor = window.scale_factor();
        let vp = window.viewport_size();
        self.viewport = (f32::from(vp.width), f32::from(vp.height));

        // Rasterize visible pages; keep going on subsequent frames if work remains.
        self.prerender_active(1);
        if self.render_pending {
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }

        let dispatch = Self::dispatcher(cx);
        let theme = self.state.theme;

        let mut body = div().flex().flex_row().flex_1().min_h_0().w_full().overflow_hidden();
        if self.state.left_sidebar_open {
            body = body.child(sidebar::render_sidebar(&self.state, dispatch.clone()));
        }
        body = body.child(
            div()
                .id("canvas-host")
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden()
                .on_scroll(cx.listener(|this, _, _, cx| {
                    this.sync_page_from_scroll();
                    cx.notify();
                }))
                .child(canvas::render_canvas_with_scroll(
                    &self.state,
                    dispatch.clone(),
                    Some(&self.canvas_scroll),
                )),
        );
        if self.state.right_inspector_open {
            body = body.child(inspector::render_inspector(&self.state, dispatch.clone()));
        }

        let accent = theme.accent;
        let mut root = div()
            .id("unbindpdf-root")
            .key_context("UnbindPdf")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            // Keep the root focused so menu / key-binding actions always reach it.
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, window, cx| window.focus(&this.focus_handle, cx)),
            )
            .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, _, cx| {
                this.on_external_drop(paths, cx)
            }))
            .drag_over::<gpui::ExternalPaths>(move |s, _, _, _| s.border_2().border_color(accent))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.bg_app)
            .text_color(theme.text_primary)
            .text_sm()
            .child(toolbar::render_toolbar(&self.state, dispatch.clone(), self.viewport.0))
            .child(toolbar::render_smart_banners(&self.state, dispatch.clone()))
            .child(body);

        root = actions_global::attach(root, cx);
        if let Some(menu) = toolbar::render_ribbon_menu(&self.state, dispatch.clone(), self.viewport.0) {
            root = root.child(menu);
        }

        match self.state.active_modal {
            ModalKind::CommandPalette => {
                root = root.child(palette::render_command_palette(&self.state, dispatch.clone(), &self.palette_scroll));
            }
            ModalKind::ShortcutsHelp => {
                root = root.child(palette::render_shortcuts_help(&self.state, dispatch.clone()));
            }
            ModalKind::None => {}
            _ => root = root.child(modals::render_active_modal(&self.state, dispatch.clone())),
        }
        root.child(modals::render_toasts(&self.state, dispatch))
    }
}

// ---------------------------------------------------------------------------
// Free helpers
// ---------------------------------------------------------------------------

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("document.pdf")
        .to_string()
}

fn ensure_pdf_ext(title: &str) -> String {
    if title.to_lowercase().ends_with(".pdf") { title.to_string() } else { format!("{title}.pdf") }
}

fn tab_stem(tab: &DocumentTab) -> String {
    tab.path
        .as_deref()
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .map(str::to_string)
        .unwrap_or_else(|| {
            let t = tab.title.trim_end_matches(".pdf").trim_end_matches(".PDF");
            t.chars()
                .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
                .collect::<String>()
                .trim_matches('_')
                .to_string()
        })
}

/// Replace a tab's document with `bytes`, keeping its path, and refresh derived state.
fn restore_bytes(tab: &mut DocumentTab, bytes: Vec<u8>) {
    match PdfDocument::from_bytes(bytes) {
        Ok(mut doc) => {
            doc.source_path = tab.path.clone();
            doc.dirty = true;
            tab.doc = doc;
            tab.refresh_derived();
        }
        Err(e) => log::error!("failed to restore document snapshot: {e}"),
    }
}

fn next_text_field(tab: &DocumentTab, current: &str, backwards: bool) -> Option<String> {
    let fields: Vec<&str> = tab
        .form_fields
        .iter()
        .filter(|f| f.kind == FormFieldKind::Text && !f.is_readonly)
        .map(|f| f.name.as_str())
        .collect();
    let i = fields.iter().position(|n| *n == current)?;
    let n = fields.len();
    let j = if backwards { (i + n - 1) % n } else { (i + 1) % n };
    (j != i).then(|| fields[j].to_string())
}

/// Parse 1-based page ranges like `"1-3, 5, 7-9"` into inclusive 0-based tuples.
pub fn parse_page_ranges(input: &str, page_count: usize) -> anyhow::Result<Vec<(usize, usize)>> {
    let mut out = Vec::new();
    for part in input.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()) {
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => {
                let a: usize = a.trim().parse()?;
                let b = b.trim();
                let b: usize = if b.is_empty() || b.eq_ignore_ascii_case("end") { page_count } else { b.parse()? };
                (a, b)
            }
            None => {
                let a: usize = part.parse()?;
                (a, a)
            }
        };
        anyhow::ensure!(a >= 1 && b >= a, "invalid range “{part}”");
        anyhow::ensure!(b <= page_count, "range “{part}” exceeds {page_count} pages");
        out.push((a - 1, b - 1));
    }
    anyhow::ensure!(!out.is_empty(), "enter at least one page range, e.g. 1-3, 5");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ranges() {
        assert_eq!(parse_page_ranges("1-3, 5", 10).unwrap(), vec![(0, 2), (4, 4)]);
        assert_eq!(parse_page_ranges("4-", 6).unwrap(), vec![(3, 5)]);
        assert!(parse_page_ranges("0-2", 5).is_err());
        assert!(parse_page_ranges("3-2", 5).is_err());
        assert!(parse_page_ranges("1-9", 5).is_err());
        assert!(parse_page_ranges("", 5).is_err());
    }

    #[test]
    fn stems_are_filesystem_safe() {
        let doc = PdfDocument::from_bytes(pdf_engine::fixtures::make_simple_pdf("T", 1).unwrap()).unwrap();
        let mut tab = DocumentTab::from_document(doc);
        tab.title = "Sample – Locked.pdf".into();
        assert_eq!(tab_stem(&tab), "Sample___Locked");
    }
}
