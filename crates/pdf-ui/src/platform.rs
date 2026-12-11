use std::path::Path;

/// Configure the process so windows open in the background without stealing focus (macOS).
pub fn configure_background_app() {}

/// Send the front/app window behind all other applications without activating (macOS).
pub fn order_windows_background() {}

/// Capture the application's window to a PNG file without activating or bringing it to front.
pub fn capture_app_window_screenshot(_output_path: &Path) -> anyhow::Result<()> {
    Ok(())
}
