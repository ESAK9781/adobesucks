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

use std::path::PathBuf;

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

pub fn run_app(_opts: LaunchOptions) -> anyhow::Result<()> {
    println!("UnbindPDF UI stub — Batch 2 will implement the full GPUI desktop app.");
    Ok(())
}
