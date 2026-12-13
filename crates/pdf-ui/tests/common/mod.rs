#![allow(dead_code, clippy::needless_lifetimes)]
use gpui::{Entity, TestAppContext, VisualTestContext};
use pdf_ui::{LaunchOptions, UnbindPdfApp};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Generate the sample fixtures into a per-test temp dir.
pub fn fixture(name: &str) -> PathBuf {
    // Generated once per test process: parallel tests must not rewrite files being read.
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let dir = DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("fuckadobe_ui_tests_{}", std::process::id()));
        pdf_engine::fixtures::write_all_fixtures(&dir).expect("fixtures");
        dir
    });
    dir.join(name)
}

/// Open the app with `file` loaded, in a window of `size` logical px.
pub fn open_app<'a>(
    cx: &'a mut TestAppContext,
    file: &str,
    size: Option<(f32, f32)>,
) -> (Entity<UnbindPdfApp>, &'a mut VisualTestContext) {
    open_app_path(cx, fixture(file), size)
}

pub fn open_app_path<'a>(
    cx: &'a mut TestAppContext,
    path: PathBuf,
    size: Option<(f32, f32)>,
) -> (Entity<UnbindPdfApp>, &'a mut VisualTestContext) {
    let opts = LaunchOptions { files: vec![path], ..Default::default() };
    let (app, vcx) = cx.add_window_view(move |window, cx| {
        UnbindPdfApp::new(opts, Arc::new(Mutex::new(Vec::new())), window, cx)
    });
    if let Some((w, h)) = size {
        vcx.simulate_resize(gpui::size(gpui::px(w), gpui::px(h)));
    }
    vcx.run_until_parked();
    (app, vcx)
}
