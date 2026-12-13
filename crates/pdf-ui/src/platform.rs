//! Platform helpers for non-focus-stealing background launches and window screenshots.
//!
//! Visual verification runs (`--background`, `--screenshot`) must NEVER activate the app,
//! steal key focus, or pop a window over whatever the user is working in. On macOS this is
//! done by running as an `Accessory` app (no Dock icon / menu bar, never auto-activated)
//! and ordering every window to the back of the window stack. Screenshots capture only our
//! own window by `CGWindowID`, so nothing has to be brought to the front.

use std::path::Path;

/// Configure the process so windows open in the background without stealing focus (macOS).
///
/// Must be called on the main thread. Safe to call more than once (GPUI re-applies its own
/// activation policy in `applicationDidFinishLaunching`, so `run_app` calls this again
/// after launch).
pub fn configure_background_app() {
    #[cfg(target_os = "macos")]
    macos::configure_background_app();
}

/// Show the standard macOS About panel (no-op elsewhere).
pub fn show_about_panel() {
    #[cfg(target_os = "macos")]
    macos::show_about_panel();
}

/// Send every app window behind all other applications' windows without activating (macOS).
pub fn order_windows_background() {
    #[cfg(target_os = "macos")]
    macos::order_windows_background();
}

/// Capture the application's window to a PNG file without activating or bringing it to front.
pub fn capture_app_window_screenshot(output_path: &Path) -> anyhow::Result<()> {
    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    #[cfg(target_os = "macos")]
    {
        macos::capture_app_window_screenshot(output_path)
    }
    #[cfg(not(target_os = "macos"))]
    {
        anyhow::bail!(
            "window screenshot capture is only implemented on macOS (requested {})",
            output_path.display()
        )
    }
}

/// Convert a raw 32-bit pixel buffer (possibly row-padded, BGRA or RGBA) into a tightly packed
/// straight-alpha `RgbaImage`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn pixels_to_rgba_image(
    data: &[u8],
    width: usize,
    height: usize,
    bytes_per_row: usize,
    is_bgra: bool,
    premultiplied: bool,
) -> Option<image::RgbaImage> {
    if width == 0 || height == 0 || bytes_per_row < width * 4 || data.len() < bytes_per_row * (height - 1) + width * 4 {
        return None;
    }
    let mut out = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        let row = &data[y * bytes_per_row..y * bytes_per_row + width * 4];
        for px in row.chunks_exact(4) {
            let (mut r, g0, mut b, a) = if is_bgra {
                (px[2], px[1], px[0], px[3])
            } else {
                (px[0], px[1], px[2], px[3])
            };
            let mut g = g0;
            if premultiplied && a != 0 && a != 255 {
                let un = |c: u8| ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
                r = un(r);
                g = un(g);
                b = un(b);
            }
            out.extend_from_slice(&[r, g, b, a]);
        }
    }
    image::RgbaImage::from_raw(width as u32, height as u32, out)
}

#[cfg(target_os = "macos")]
mod macos {
    use anyhow::Context as _;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    use objc2_core_graphics::{
        CGBitmapInfo, CGDataProvider, CGImage, CGImageAlphaInfo, CGRectNull, CGWindowImageOption,
        CGWindowListOption,
    };
    use std::path::Path;
    use std::process::Command;

    pub fn configure_background_app() {
        let Some(mtm) = MainThreadMarker::new() else {
            log::warn!("configure_background_app called off the main thread; ignoring");
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        // Accessory: may own windows, but no Dock icon/menu bar and never auto-activated.
        if app.activationPolicy() == NSApplicationActivationPolicy::Accessory {
            return;
        }
        if !app.setActivationPolicy(NSApplicationActivationPolicy::Accessory)
            && app.activationPolicy() != NSApplicationActivationPolicy::Accessory
        {
            log::warn!("Accessory activation policy rejected; falling back to Prohibited");
            app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
        }
    }

    pub fn show_about_panel() {
        let Some(mtm) = MainThreadMarker::new() else { return };
        NSApplication::sharedApplication(mtm).orderFrontStandardAboutPanel(None);
    }

    pub fn order_windows_background() {
        let Some(mtm) = MainThreadMarker::new() else {
            log::warn!("order_windows_background called off the main thread; ignoring");
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        for window in app.windows().iter() {
            // orderBack never makes the window key or activates the app.
            window.orderBack(None);
        }
    }

    /// Our own windows' CGWindowIDs (NSWindow.windowNumber), visible ones first.
    fn own_window_ids() -> Vec<u32> {
        let Some(mtm) = MainThreadMarker::new() else {
            return Vec::new();
        };
        let app = NSApplication::sharedApplication(mtm);
        let mut visible = Vec::new();
        let mut hidden = Vec::new();
        for window in app.windows().iter() {
            let n = window.windowNumber();
            if n <= 0 {
                continue;
            }
            if window.isVisible() {
                visible.push(n as u32);
            } else {
                hidden.push(n as u32);
            }
        }
        visible.extend(hidden);
        visible
    }

    #[allow(deprecated)] // CGWindowListCreateImage: deprecated in favour of ScreenCaptureKit, still functional.
    fn capture_with_cg(window_id: u32) -> anyhow::Result<image::RgbaImage> {
        let rect = unsafe { CGRectNull };
        let image = objc2_core_graphics::CGWindowListCreateImage(
            rect,
            CGWindowListOption::OptionIncludingWindow,
            window_id,
            CGWindowImageOption::BoundsIgnoreFraming | CGWindowImageOption::BestResolution,
        )
        .context("CGWindowListCreateImage returned null (Screen Recording permission?)")?;
        let img = Some(&*image);
        let width = CGImage::width(img);
        let height = CGImage::height(img);
        let bpr = CGImage::bytes_per_row(img);
        let bpp = CGImage::bits_per_pixel(img);
        anyhow::ensure!(width > 0 && height > 0, "captured image is empty");
        anyhow::ensure!(bpp == 32, "unsupported captured pixel format ({bpp} bits per pixel)");
        let provider = CGImage::data_provider(img).context("captured image has no data provider")?;
        let data = CGDataProvider::data(Some(&provider)).context("CGDataProviderCopyData failed")?;
        let bytes = data.to_vec();

        let info = CGImage::bitmap_info(img);
        let alpha = CGImage::alpha_info(img);
        let little = (info.0 & CGBitmapInfo::ByteOrderMask.0) == CGBitmapInfo::ByteOrder32Little.0;
        let alpha_first = matches!(
            alpha,
            CGImageAlphaInfo::PremultipliedFirst | CGImageAlphaInfo::First | CGImageAlphaInfo::NoneSkipFirst
        );
        // 32Little + alpha-first => memory B,G,R,A. Default (big/host) + alpha-last => R,G,B,A.
        let is_bgra = little && alpha_first;
        let premultiplied = matches!(
            alpha,
            CGImageAlphaInfo::PremultipliedFirst | CGImageAlphaInfo::PremultipliedLast
        );
        let mut rgba = super::pixels_to_rgba_image(&bytes, width, height, bpr, is_bgra, premultiplied)
            .context("captured pixel buffer has unexpected size")?;
        if matches!(alpha, CGImageAlphaInfo::NoneSkipFirst | CGImageAlphaInfo::NoneSkipLast | CGImageAlphaInfo::None) {
            for px in rgba.pixels_mut() {
                px.0[3] = 255;
            }
        }
        anyhow::ensure!(
            rgba.pixels().any(|p| p.0[3] != 0),
            "captured window image is fully transparent (window not composited yet?)"
        );
        Ok(rgba)
    }

    fn capture_with_screencapture(window_id: u32, output_path: &Path) -> anyhow::Result<()> {
        // -l <wid>: capture only that window; -x: no sound; -o: no shadow. Never activates the app.
        let status = Command::new("/usr/sbin/screencapture")
            .args(["-x", "-o", "-l", &window_id.to_string()])
            .arg(output_path)
            .status()
            .context("failed to spawn /usr/sbin/screencapture")?;
        anyhow::ensure!(status.success(), "screencapture exited with {status}");
        anyhow::ensure!(
            output_path.metadata().map(|m| m.len() > 0).unwrap_or(false),
            "screencapture produced no output"
        );
        Ok(())
    }

    pub fn capture_app_window_screenshot(output_path: &Path) -> anyhow::Result<()> {
        let ids = own_window_ids();
        let window_id = *ids.first().context("no application window to capture")?;

        match capture_with_cg(window_id) {
            Ok(img) => {
                img.save_with_format(output_path, image::ImageFormat::Png)
                    .with_context(|| format!("failed to write {}", output_path.display()))?;
                log::info!(
                    "captured window {window_id} via CGWindowListCreateImage ({}x{}) -> {}",
                    img.width(),
                    img.height(),
                    output_path.display()
                );
                Ok(())
            }
            Err(cg_err) => {
                log::warn!("CGWindowListCreateImage capture failed: {cg_err:#}; falling back to screencapture -l");
                capture_with_screencapture(window_id, output_path).with_context(|| {
                    format!("all capture methods failed (CoreGraphics: {cg_err:#})")
                })?;
                log::info!("captured window {window_id} via screencapture -> {}", output_path.display());
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_padded_bgra_premultiplied() {
        // 1x2 image, 8 bytes padding per row. Pixel: B=0x10 G=0x20 R=0x40 A=0x80 premultiplied.
        let mut data = vec![0u8; 2 * 12];
        data[0..4].copy_from_slice(&[0x10, 0x20, 0x40, 0x80]);
        data[12..16].copy_from_slice(&[0, 0, 255, 255]);
        let img = pixels_to_rgba_image(&data, 1, 2, 12, true, true).unwrap();
        assert_eq!(img.get_pixel(0, 0).0, [0x80, 0x40, 0x20, 0x80]);
        assert_eq!(img.get_pixel(0, 1).0, [255, 0, 0, 255]);
    }

    #[test]
    fn rejects_short_buffer() {
        assert!(pixels_to_rgba_image(&[0u8; 4], 2, 2, 8, false, false).is_none());
    }
}
