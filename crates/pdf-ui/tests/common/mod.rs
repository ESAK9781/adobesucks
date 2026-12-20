#![allow(dead_code, clippy::needless_lifetimes)]
use gpui::{Entity, TestAppContext, VisualTestContext};
use pdf_ui::{LaunchOptions, AdobeSucksApp};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Generate the sample fixtures into a per-test temp dir.
pub fn fixture(name: &str) -> PathBuf {
    // Generated once per test process: parallel tests must not rewrite files being read.
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let dir = DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("adobesucks_ui_tests_{}", std::process::id()));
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
) -> (Entity<AdobeSucksApp>, &'a mut VisualTestContext) {
    open_app_path(cx, fixture(file), size)
}

pub fn open_app_path<'a>(
    cx: &'a mut TestAppContext,
    path: PathBuf,
    size: Option<(f32, f32)>,
) -> (Entity<AdobeSucksApp>, &'a mut VisualTestContext) {
    let opts = LaunchOptions { files: vec![path], ..Default::default() };
    let (app, vcx) = cx.add_window_view(move |window, cx| {
        AdobeSucksApp::new(opts, Arc::new(Mutex::new(Vec::new())), window, cx)
    });
    if let Some((w, h)) = size {
        vcx.simulate_resize(gpui::size(gpui::px(w), gpui::px(h)));
    }
    vcx.run_until_parked();
    (app, vcx)
}

/// One-page Helvetica 14pt PDF (612x792, optional /Rotate) with `lines` at x=72, baselines
/// 700, 660, ...
pub fn text_pdf(name: &str, rotate: i64, lines: &[&str]) -> PathBuf {
    use lopdf::{dictionary, Dictionary, Document, Object, Stream};
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding"
    });
    let mut content = String::from("BT /F1 14 Tf\n");
    for (i, l) in lines.iter().enumerate() {
        content.push_str(&format!("1 0 0 1 72 {} Tm ({}) Tj\n", 700 - 40 * i as i32, l));
    }
    content.push_str("ET\n");
    let cid = doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
    let mut page = dictionary! {
        "Type" => "Page", "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
        "Contents" => cid,
    };
    if rotate != 0 {
        page.set("Rotate", rotate);
    }
    let pid = doc.add_object(page);
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![pid.into()], "Count" => 1 }),
    );
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", cat);
    let path = std::env::temp_dir().join(format!("adobesucks_{}_{}.pdf", name, std::process::id()));
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    std::fs::write(&path, bytes).unwrap();
    path
}
