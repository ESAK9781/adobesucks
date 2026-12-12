use gpui::RenderImage;
use image::Frame;
use std::sync::{Arc, OnceLock};

pub const APP_NAME: &str = "fuckadobe";
pub const APP_TAGLINE: &str = "Fast Native PDF Editor. Zero Adobe Bullshit.";

const LOGO_PNG_BYTES: &[u8] = include_bytes!("../../../assets/logo.png");

static LOGO_IMAGE: OnceLock<Arc<RenderImage>> = OnceLock::new();

/// Returns the cached GPUI `RenderImage` for the `fuckadobe` app icon.
pub fn logo_image() -> Arc<RenderImage> {
    LOGO_IMAGE
        .get_or_init(|| {
            let mut rgba = image::load_from_memory(LOGO_PNG_BYTES)
                .expect("embedded logo.png must decode")
                .to_rgba8();
            // GPUI on macOS Metal expects BGRA pixel order inside `image::RgbaImage`.
            for px in rgba.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            Arc::new(RenderImage::new(vec![Frame::new(rgba)]))
        })
        .clone()
}
