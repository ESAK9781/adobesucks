mod common;
use gpui::{Entity, Modifiers, MouseButton, MouseDownEvent, TestAppContext, VisualTestContext, point, px};
use pdf_engine::PdfRect;
use pdf_engine::textsel::{PageText, quad_bounds};
use pdf_ui::AdobeSucksApp;
use pdf_ui::overlays::last_page_origin;
use pdf_ui::state::{ToolMode, UiAction};

const WIN: Option<(f32, f32)> = Some((2000.0, 1250.0));
const LINES: [&str; 3] = ["The quick brown fox jumps", "over the lazy dog again", "pack my box with five dozen jugs"];

fn settle(vcx: &mut VisualTestContext) {
    for _ in 0..6 {
        vcx.run_until_parked();
        vcx.executor().advance_clock(std::time::Duration::from_millis(200));
        vcx.update(|w, _| w.refresh());
    }
    vcx.run_until_parked();
}

fn setup<'a>(cx: &'a mut TestAppContext, name: &str, rotate: i64, zoom: f32, tool: ToolMode) -> (Entity<AdobeSucksApp>, &'a mut VisualTestContext) {
    let (app, vcx) = common::open_app_path(cx, common::text_pdf(name, rotate, &LINES), WIN);
    app.update_in(vcx, |a, w, cx| {
        a.state.current_tab_mut().unwrap().zoom = zoom;
        a.handle_action(UiAction::SetTool(tool), w, cx);
    });
    settle(vcx);
    (app, vcx)
}

fn text(app: &Entity<AdobeSucksApp>, vcx: &mut VisualTestContext) -> PageText {
    app.read_with(vcx, |a, _| PageText::build(&a.state.current_tab().unwrap().doc.doc, 0))
}

/// Char range of `needle` within the page's concatenated glyph text.
fn span(t: &PageText, needle: &str) -> (usize, usize) {
    let all: String = t.chars.iter().map(|c| c.text.as_str()).collect();
    let b = all.find(needle).unwrap_or_else(|| panic!("{needle:?} not in {all:?}"));
    let s = all[..b].chars().count();
    (s, s + needle.chars().count())
}

/// Window position of a PDF point.
fn win_pt(app: &Entity<AdobeSucksApp>, vcx: &mut VisualTestContext, x: f32, y: f32) -> gpui::Point<gpui::Pixels> {
    app.read_with(vcx, |a, _| {
        let g = a.page_geom_for_test(0).unwrap();
        let o = last_page_origin(0).expect("painted");
        let (dx, dy) = g.point(x, y);
        point(px(o.0 + dx), px(o.1 + dy))
    })
}

/// Left-half point of char `i` / right-half point of char `i` (caret before / after it).
fn char_pt(app: &Entity<AdobeSucksApp>, vcx: &mut VisualTestContext, t: &PageText, i: usize, frac: f32) -> gpui::Point<gpui::Pixels> {
    let c = &t.chars[i];
    let x = c.rect.x1 + c.rect.width() * frac;
    let y = (c.rect.y1 + c.rect.y2) / 2.0;
    win_pt(app, vcx, x, y)
}

fn drag(vcx: &mut VisualTestContext, a: gpui::Point<gpui::Pixels>, b: gpui::Point<gpui::Pixels>) {
    vcx.simulate_mouse_down(a, MouseButton::Left, Modifiers::none());
    let mid = point((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    vcx.simulate_mouse_move(mid, MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_move(b, MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_up(b, MouseButton::Left, Modifiers::none());
    settle(vcx);
}

fn created(app: &Entity<AdobeSucksApp>, vcx: &mut VisualTestContext) -> (pdf_engine::AnnotationKind, Vec<[f32; 8]>, usize) {
    app.read_with(vcx, |a, _| {
        let tab = a.state.current_tab().unwrap();
        let id = tab.selected_annotation_id.clone().expect("annotation selected");
        let an = tab.annotations.iter().find(|x| x.id == id).expect("annotation listed");
        (an.kind.clone(), pdf_engine::annotations::annotation_quads(&tab.doc.doc, 0, &id), tab.annotations.len())
    })
}

fn close(a: PdfRect, b: PdfRect) -> bool {
    (a.x1 - b.x1).abs() < 1.0 && (a.x2 - b.x2).abs() < 1.0 && (a.y1 - b.y1).abs() < 1.0 && (a.y2 - b.y2).abs() < 1.0
}

fn assert_quads_match(got: &[[f32; 8]], expected: &[[f32; 8]], what: &str) {
    assert_eq!(got.len(), expected.len(), "{what}: quad count {got:?} vs {expected:?}");
    for (g, e) in got.iter().zip(expected) {
        assert!(close(quad_bounds(g), quad_bounds(e)), "{what}: {:?} vs {:?}", quad_bounds(g), quad_bounds(e));
    }
}

/// Drag from the start of `from` to the end of `to`; the annotation must cover exactly the
/// characters in between (one quad per line).
fn drag_case(cx: &mut TestAppContext, name: &str, rotate: i64, zoom: f32) {
    let (app, vcx) = setup(cx, name, rotate, zoom, ToolMode::Highlight);
    let t = text(&app, vcx);
    let s = span(&t, "brown fox jumpsover the lazy");
    let a = char_pt(&app, vcx, &t, s.0, 0.25);
    let b = char_pt(&app, vcx, &t, s.1 - 1, 0.75);
    drag(vcx, a, b);
    let (kind, quads, _) = created(&app, vcx);
    assert_eq!(kind, pdf_engine::AnnotationKind::Highlight);
    let expected = t.quads(s.0, s.1);
    assert_eq!(expected.len(), 2);
    assert_quads_match(&quads, &expected, name);
    // Analytic sanity on line 2: 'over the lazy' starts at x=72 and spans ascent/descent of 14pt Helvetica.
    let l2 = quad_bounds(&quads[1]);
    assert!((l2.x1 - 72.0).abs() < 0.5 && (l2.y1 - (660.0 - 2.8)).abs() < 0.5 && (l2.y2 - (660.0 + 11.2)).abs() < 0.5, "{l2:?}");
}

#[gpui::test]
fn drag_selects_exact_words_upright(cx: &mut TestAppContext) {
    drag_case(cx, "hl_up", 0, 1.0);
}

#[gpui::test]
fn drag_selects_exact_words_at_200_percent(cx: &mut TestAppContext) {
    drag_case(cx, "hl_zoom", 0, 2.0);
}

#[gpui::test]
fn drag_selects_exact_words_on_rotated_page(cx: &mut TestAppContext) {
    drag_case(cx, "hl_rot90", 90, 1.0);
    // Reverse direction too (270) -- handled by a fresh app below.
}

#[gpui::test]
fn drag_selects_exact_words_rotated_270_zoomed(cx: &mut TestAppContext) {
    drag_case(cx, "hl_rot270", 270, 1.5);
}

#[gpui::test]
fn backwards_drag_selects_same_text(cx: &mut TestAppContext) {
    let (app, vcx) = setup(cx, "hl_back", 0, 1.0, ToolMode::Underline);
    let t = text(&app, vcx);
    let s = span(&t, "quick brown");
    let a = char_pt(&app, vcx, &t, s.1 - 1, 0.75);
    let b = char_pt(&app, vcx, &t, s.0, 0.25);
    drag(vcx, a, b);
    let (kind, quads, _) = created(&app, vcx);
    assert_eq!(kind, pdf_engine::AnnotationKind::Underline);
    assert_quads_match(&quads, &t.quads(s.0, s.1), "backwards");
}

fn click_n(vcx: &mut VisualTestContext, p: gpui::Point<gpui::Pixels>, n: usize) {
    for k in 1..=n {
        vcx.simulate_event(MouseDownEvent { button: MouseButton::Left, position: p, modifiers: Modifiers::none(), click_count: k, first_mouse: false });
        vcx.simulate_mouse_up(p, MouseButton::Left, Modifiers::none());
    }
    settle(vcx);
}

#[gpui::test]
fn double_click_selects_word_triple_selects_line(cx: &mut TestAppContext) {
    let (app, vcx) = setup(cx, "hl_dbl", 0, 1.0, ToolMode::Highlight);
    let t = text(&app, vcx);
    let s = span(&t, "lazy");
    let p = char_pt(&app, vcx, &t, s.0 + 1, 0.5);
    click_n(vcx, p, 2);
    let (_, quads, n) = created(&app, vcx);
    assert_quads_match(&quads, &t.quads(s.0, s.1), "word");
    assert_eq!(n, 1);
    // Triple click on another line selects it entirely.
    let l = span(&t, "pack my box with five dozen jugs");
    let p = char_pt(&app, vcx, &t, l.0 + 3, 0.5);
    click_n(vcx, p, 3);
    let (_, quads, n) = created(&app, vcx);
    assert_quads_match(&quads, &t.quads(l.0, l.1), "line");
    assert_eq!(n, 3, "word click made 1; triple click makes the double-click word + line");
}

#[gpui::test]
fn single_click_on_text_creates_nothing(cx: &mut TestAppContext) {
    let (app, vcx) = setup(cx, "hl_click", 0, 1.0, ToolMode::Highlight);
    let t = text(&app, vcx);
    let p = char_pt(&app, vcx, &t, 5, 0.5);
    vcx.simulate_click(p, Modifiers::none());
    settle(vcx);
    assert_eq!(app.read_with(vcx, |a, _| a.state.current_tab().unwrap().annotations.len()), 0);
}

#[gpui::test]
fn ibeam_over_text_only(cx: &mut TestAppContext) {
    let (app, vcx) = setup(cx, "hl_hover", 0, 1.0, ToolMode::Highlight);
    let t = text(&app, vcx);
    let on = char_pt(&app, vcx, &t, 5, 0.5);
    vcx.simulate_mouse_move(on, None, Modifiers::none());
    settle(vcx);
    assert!(app.read_with(vcx, |a, _| a.state.text_hover));
    let off = win_pt(&app, vcx, 300.0, 100.0);
    vcx.simulate_mouse_move(off, None, Modifiers::none());
    settle(vcx);
    assert!(!app.read_with(vcx, |a, _| a.state.text_hover));
}

#[gpui::test]
fn preview_shows_selected_spans_while_dragging(cx: &mut TestAppContext) {
    let (app, vcx) = setup(cx, "hl_prev", 0, 1.0, ToolMode::Highlight);
    let t = text(&app, vcx);
    let s = span(&t, "quick brown fox");
    let a = char_pt(&app, vcx, &t, s.0, 0.25);
    let b = char_pt(&app, vcx, &t, s.1 - 1, 0.75);
    vcx.simulate_mouse_down(a, MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_move(b, MouseButton::Left, Modifiers::none());
    let n = app.read_with(vcx, |a, _| a.state.drag_preview.as_ref().map(|p| p.text_quads.len()));
    assert_eq!(n, Some(1));
    vcx.simulate_mouse_up(b, MouseButton::Left, Modifiers::none());
    settle(vcx);
    assert!(app.read_with(vcx, |a, _| a.state.drag_preview.is_none()));
}

#[gpui::test]
fn press_in_blank_space_falls_back_to_area_selection(cx: &mut TestAppContext) {
    let (app, vcx) = setup(cx, "hl_area", 0, 1.0, ToolMode::Highlight);
    let t = text(&app, vcx);
    // Start in the empty area far below all text, drag over nothing: plain rectangle.
    let a = win_pt(&app, vcx, 300.0, 120.0);
    let b = win_pt(&app, vcx, 400.0, 90.0);
    drag(vcx, a, b);
    let (_, quads, _) = created(&app, vcx);
    assert_eq!(quads.len(), 1);
    // Start above the text (blank), drag across the first line's "quick brown": area select.
    let s = span(&t, "quick brown");
    let first = &t.chars[s.0];
    let last = &t.chars[s.1 - 1];
    let a = win_pt(&app, vcx, first.rect.x1 - 2.0, 790.0);
    let b = win_pt(&app, vcx, last.rect.x2 + 1.0, 695.0);
    // The line's glyph centres (y ~ 704) are inside the box only if it reaches below them.
    let _ = (a, b);
    let b = win_pt(&app, vcx, last.rect.x2 + 1.0, 690.0);
    drag(vcx, a, b);
    let (_, quads, _) = created(&app, vcx);
    assert_eq!(quads.len(), 1);
    let r = quad_bounds(&quads[0]);
    assert!(r.x1 >= first.rect.x1 - 5.0 && r.x2 <= last.rect.x2 + 1.0 && r.x2 > last.rect.x2 - 1.0, "{r:?}");
}

#[gpui::test]
fn select_mode_click_selects_existing_highlight(cx: &mut TestAppContext) {
    let (app, vcx) = setup(cx, "hl_sel", 0, 1.0, ToolMode::Highlight);
    let t = text(&app, vcx);
    let s = span(&t, "lazy dog");
    let a = char_pt(&app, vcx, &t, s.0, 0.25);
    let b = char_pt(&app, vcx, &t, s.1 - 1, 0.75);
    drag(vcx, a, b);
    let (_, _, n) = created(&app, vcx);
    assert_eq!(n, 1);
    app.update_in(vcx, |a, w, cx| {
        a.handle_action(UiAction::SelectAnnotation(None), w, cx);
        a.handle_action(UiAction::SetTool(ToolMode::Select), w, cx);
    });
    settle(vcx);
    assert!(app.read_with(vcx, |a, _| a.state.current_tab().unwrap().selected_annotation_id.is_none()));
    let p = char_pt(&app, vcx, &t, s.0 + 2, 0.5);
    vcx.simulate_click(p, Modifiers::none());
    settle(vcx);
    let (_, _, n) = created(&app, vcx);
    assert_eq!(n, 1, "clicking must select, not create");
}
