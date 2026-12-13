mod common;
use gpui::TestAppContext;

fn non_blank(img: &gpui::RenderImage) -> bool {
    let size = img.size(0);
    size.width.0 > 8 && size.height.0 > 8
}

fn run_pipeline(cx: &mut TestAppContext, file: &str, size: Option<(f32, f32)>) {
    let (app, vcx) = common::open_app(cx, file, size);
    for _ in 0..20 {
        vcx.run_until_parked();
        vcx.executor().advance_clock(std::time::Duration::from_millis(200));
        vcx.update(|w, _| w.refresh());
    }
    app.read_with(vcx, |app, _| {
        let tab = app.state.tabs.first().expect("tab open");
        assert!(!tab.page_cache.is_empty(), "{file}: page cache empty");
        assert!(!tab.thumb_cache.is_empty(), "{file}: thumb cache empty");
        for (k, img) in &tab.page_cache {
            assert!(non_blank(img), "{file}: page {k:?} is a blank placeholder");
            assert_eq!(tab.page_ver.get(k), Some(&tab.doc_version));
        }
        for (k, img) in &tab.thumb_cache {
            assert!(non_blank(img), "{file}: thumb {k} is a blank placeholder");
        }
    });
}

#[gpui::test]
fn locked_pdf_small_window_renders(cx: &mut TestAppContext) {
    run_pipeline(cx, "sample_locked.pdf", Some((960.0, 720.0)));
}

#[gpui::test]
fn form_pdf_default_window_renders(cx: &mut TestAppContext) {
    run_pipeline(cx, "sample_form.pdf", None);
}

#[gpui::test]
fn wide_page_is_not_clipped_on_the_left(cx: &mut TestAppContext) {
    let (_app, vcx) = common::open_app(cx, "sample_locked.pdf", Some((960.0, 720.0)));
    for _ in 0..4 {
        vcx.run_until_parked();
        vcx.update(|w, _| w.refresh());
    }
    let (x, _) = pdf_ui::overlays::last_page_origin(0).expect("page painted");
    // Left sidebar is 220px wide; a page wider than the canvas must start at the canvas edge
    // (plus padding), never left of it.
    assert!(x >= 220.0, "page origin x = {x}");
}
