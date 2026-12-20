mod common;
use gpui::{Modifiers, TestAppContext, VisualTestContext, point, px};
use pdf_engine::FormFieldKind;
use pdf_ui::overlays::{PageGeom, last_page_origin};
use pdf_ui::AdobeSucksApp;
use gpui::Entity;

fn space_down(vcx: &mut VisualTestContext) {
    let mut ks = gpui::Keystroke::parse("space").unwrap();
    ks.key_char = Some(" ".into());
    vcx.simulate_event(gpui::KeyDownEvent { keystroke: ks, is_held: false, prefer_character_input: false });
}

fn space_up(vcx: &mut VisualTestContext) {
    vcx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("space").unwrap() });
}

const BIG: Option<(f32, f32)> = Some((1500.0, 1000.0));

fn settle(vcx: &mut VisualTestContext) {
    for _ in 0..6 {
        vcx.run_until_parked();
        vcx.executor().advance_clock(std::time::Duration::from_millis(200));
        vcx.update(|w, _| w.refresh());
    }
    vcx.run_until_parked();
}

/// Window-space centre of the named form field.
fn field_center(app: &Entity<AdobeSucksApp>, vcx: &mut VisualTestContext, name: &str) -> gpui::Point<gpui::Pixels> {
    app.read_with(vcx, |app, _| {
        let tab = app.state.current_tab().unwrap();
        let f = tab.form_fields.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no field {name}"));
        let info = tab.page_infos[f.page_index].clone();
        let (w, h) = info.display_size();
        let g = PageGeom { info, disp_w: w * tab.zoom, disp_h: h * tab.zoom };
        let r = g.rect(f.rect);
        let o = last_page_origin(f.page_index).expect("page painted");
        point(px(o.0 + r.0 + r.2 / 2.0), px(o.1 + r.1 + r.3 / 2.0))
    })
}

fn field_value(app: &Entity<AdobeSucksApp>, vcx: &mut VisualTestContext, name: &str) -> Option<String> {
    app.read_with(vcx, |app, _| {
        app.state.current_tab().unwrap().form_fields.iter().find(|f| f.name == name).and_then(|f| f.value.clone())
    })
}

#[gpui::test]
fn text_field_click_type_commit(cx: &mut TestAppContext) {
    let (app, vcx) = common::open_app(cx, "sample_form.pdf", BIG);
    settle(vcx);
    let p = field_center(&app, vcx, "FullName");
    vcx.simulate_click(p, Modifiers::none());
    settle(vcx);
    assert!(app.read_with(vcx, |a, _| a.state.current_tab().unwrap().editing_field_name.is_some()));
    vcx.simulate_keystrokes("x y z");
    settle(vcx);
    // Click elsewhere (empty canvas area to the left of the page).
    vcx.simulate_click(point(px(300.0), px(900.0)), Modifiers::none());
    settle(vcx);
    let v = field_value(&app, vcx, "FullName").unwrap_or_default();
    assert!(v.ends_with("xyz"), "value was {v:?}");
}

#[gpui::test]
fn checkbox_toggles(cx: &mut TestAppContext) {
    let (app, vcx) = common::open_app(cx, "sample_form.pdf", BIG);
    settle(vcx);
    let name = app.read_with(vcx, |a, _| {
        a.state.current_tab().unwrap().form_fields.iter().find(|f| f.kind == FormFieldKind::Checkbox).unwrap().name.clone()
    });
    let before = app.read_with(vcx, |a, _| a.state.current_tab().unwrap().form_fields.iter().find(|f| f.name == name).unwrap().is_checked);
    let p = field_center(&app, vcx, &name);
    vcx.simulate_click(p, Modifiers::none());
    settle(vcx);
    let after = app.read_with(vcx, |a, _| a.state.current_tab().unwrap().form_fields.iter().find(|f| f.name == name).unwrap().is_checked);
    assert_ne!(before, after);
}

/// A copy of sample_form.pdf with a two-option radio group added.
fn radio_pdf() -> std::path::PathBuf {
    let src = common::fixture("sample_form.pdf");
    let mut doc = pdf_engine::PdfDocument::open(&src).unwrap();
    for (i, export) in ["Red", "Green"].into_iter().enumerate() {
        let x = 100.0 + 60.0 * i as f32;
        let f = pdf_engine::FormFieldInfo {
            name: "Color".into(),
            kind: FormFieldKind::Radio,
            page_index: 0,
            rect: pdf_engine::PdfRect::new(x, 60.0, x + 16.0, 76.0),
            value: None,
            default_value: None,
            options: vec![],
            export_value: Some(export.into()),
            is_checked: false,
            is_readonly: false,
            is_required: false,
            is_multiline: false,
            is_signed: false,
            flags: 0,
            tooltip: None,
            default_appearance: None,
            alignment: None,
        };
        pdf_engine::forms::add_form_field(&mut doc.doc, &f).unwrap();
    }
    let out = std::env::temp_dir().join(format!("adobesucks_radio_{}.pdf", std::process::id()));
    let mut bytes = Vec::new();
    doc.doc.save_to(&mut bytes).unwrap();
    std::fs::write(&out, bytes).unwrap();
    out
}

#[gpui::test]
fn radio_selects(cx: &mut TestAppContext) {
    let (app, vcx) = common::open_app_path(cx, radio_pdf(), BIG);
    settle(vcx);
    let radios = |app: &Entity<AdobeSucksApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |a, _| {
            a.state.current_tab().unwrap().form_fields.iter()
                .filter(|f| f.kind == FormFieldKind::Radio)
                .map(|f| (f.export_value.clone().unwrap_or_default(), f.is_checked, f.rect))
                .collect::<Vec<_>>()
        })
    };
    let all = radios(&app, vcx);
    assert_eq!(all.len(), 2, "{all:?}");
    let target = all.iter().find(|r| !r.1).unwrap().clone();
    let p = app.read_with(vcx, |a, _| {
        let tab = a.state.current_tab().unwrap();
        let info = tab.page_infos[0].clone();
        let (w, h) = info.display_size();
        let g = PageGeom { info, disp_w: w * tab.zoom, disp_h: h * tab.zoom };
        let r = g.rect(target.2);
        let o = last_page_origin(0).unwrap();
        point(px(o.0 + r.0 + r.2 / 2.0), px(o.1 + r.1 + r.3 / 2.0))
    });
    vcx.simulate_click(p, Modifiers::none());
    settle(vcx);
    let now = radios(&app, vcx);
    let checked: Vec<_> = now.iter().filter(|r| r.1).collect();
    assert_eq!(checked.len(), 1, "{now:?}");
    assert_eq!(checked[0].0, target.0);
}

#[gpui::test]
fn dropdown_popup_choose(cx: &mut TestAppContext) {
    let (app, vcx) = common::open_app(cx, "sample_form.pdf", BIG);
    settle(vcx);
    let (name, opts) = app.read_with(vcx, |a, _| {
        let f = a.state.current_tab().unwrap().form_fields.iter().find(|f| f.kind == FormFieldKind::Dropdown).unwrap().clone();
        (f.name, f.options)
    });
    assert!(opts.len() >= 2);
    let p = field_center(&app, vcx, &name);
    vcx.simulate_click(p, Modifiers::none());
    settle(vcx);
    let open = app.read_with(vcx, |a, _| a.state.choice_popup.is_some());
    assert!(open, "popup should open");
    // Keyboard: Down then Enter picks the next option.
    let cur = app.read_with(vcx, |a, _| a.state.choice_popup.as_ref().unwrap().highlight);
    vcx.simulate_keystrokes("down enter");
    settle(vcx);
    assert!(app.read_with(vcx, |a, _| a.state.choice_popup.is_none()));
    let want = &opts[(cur + 1).min(opts.len() - 1)];
    assert_eq!(field_value(&app, vcx, &name).as_ref(), Some(want));
    // Escape closes without change.
    vcx.simulate_click(p, Modifiers::none());
    settle(vcx);
    vcx.simulate_keystrokes("escape");
    settle(vcx);
    assert!(app.read_with(vcx, |a, _| a.state.choice_popup.is_none()));
    assert_eq!(field_value(&app, vcx, &name).as_ref(), Some(want));
}

#[gpui::test]
fn hand_tool_drag_pans(cx: &mut TestAppContext) {
    let (app, vcx) = common::open_app(cx, "sample_document.pdf", Some((1200.0, 800.0)));
    settle(vcx);
    app.update_in(vcx, |a, w, cx| a.handle_action(pdf_ui::state::UiAction::SetTool(pdf_ui::state::ToolMode::Hand), w, cx));
    settle(vcx);
    let before = app.read_with(vcx, |a, _| a.debug_scroll_offset());
    let start = point(px(600.0), px(500.0));
    vcx.simulate_mouse_down(start, gpui::MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_move(point(px(600.0), px(400.0)), gpui::MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_up(point(px(600.0), px(400.0)), gpui::MouseButton::Left, Modifiers::none());
    settle(vcx);
    let after = app.read_with(vcx, |a, _| a.debug_scroll_offset());
    assert!(after.1 < before.1, "offset {before:?} -> {after:?}");
}

#[gpui::test]
fn space_hold_pans(cx: &mut TestAppContext) {
    let (app, vcx) = common::open_app(cx, "sample_document.pdf", Some((1200.0, 800.0)));
    settle(vcx);
    let before = app.read_with(vcx, |a, _| a.debug_scroll_offset());
    space_down(vcx);
    settle(vcx);
    assert!(app.read_with(vcx, |a, _| a.state.space_pan));
    vcx.simulate_mouse_down(point(px(600.0), px(500.0)), gpui::MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_move(point(px(600.0), px(420.0)), gpui::MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_up(point(px(600.0), px(420.0)), gpui::MouseButton::Left, Modifiers::none());
    settle(vcx);
    let after = app.read_with(vcx, |a, _| a.debug_scroll_offset());
    assert!(after.1 < before.1, "offset {before:?} -> {after:?}");
    // Releasing after a drag must not also page down.
    space_up(vcx);
    settle(vcx);
    assert!(!app.read_with(vcx, |a, _| a.state.space_pan));
    assert_eq!(app.read_with(vcx, |a, _| a.debug_scroll_offset()), after);
}

#[gpui::test]
fn space_tap_pages_down(cx: &mut TestAppContext) {
    let (app, vcx) = common::open_app(cx, "sample_document.pdf", Some((1200.0, 800.0)));
    settle(vcx);
    let before = app.read_with(vcx, |a, _| a.debug_scroll_offset());
    space_down(vcx);
    space_up(vcx);
    settle(vcx);
    let after = app.read_with(vcx, |a, _| a.debug_scroll_offset());
    assert!(after.1 < before.1, "offset {before:?} -> {after:?}");
}

#[gpui::test]
fn cmd_scroll_zooms(cx: &mut TestAppContext) {
    let (app, vcx) = common::open_app(cx, "sample_document.pdf", Some((1200.0, 800.0)));
    settle(vcx);
    let z0 = app.read_with(vcx, |a, _| a.state.current_tab().unwrap().zoom);
    vcx.simulate_event(gpui::ScrollEvent {
        position: point(px(600.0), px(450.0)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-60.0))),
        modifiers: Modifiers { platform: true, ..Default::default() },
        ..Default::default()
    });
    settle(vcx);
    let z1 = app.read_with(vcx, |a, _| a.state.current_tab().unwrap().zoom);
    assert!(z1 != z0, "zoom {z0} -> {z1}");
}
