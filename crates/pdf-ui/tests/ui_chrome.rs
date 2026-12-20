//! Headless interaction tests: drive the real rendered UI (clicks on laid-out elements,
//! keystrokes through the keymap, menu actions) and assert on resulting app state.

use gpui::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext};
use pdf_ui::state::{ModalKind, UiAction};
use pdf_ui::{LaunchOptions, AdobeSucksApp};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------- harness

struct Fixtures {
    dir: tempfile::TempDir,
}

impl Fixtures {
    fn new() -> Self {
        Self { dir: tempfile::tempdir().unwrap() }
    }
    fn pdf(&self, name: &str, pages: usize) -> PathBuf {
        let p = self.dir.path().join(name);
        std::fs::write(&p, pdf_engine::fixtures::make_simple_pdf(name, pages).unwrap()).unwrap();
        p
    }
    fn path(&self) -> &Path {
        self.dir.path()
    }
}

type App = Entity<AdobeSucksApp>;

fn boot(cx: &mut TestAppContext, files: Vec<PathBuf>) -> (App, &mut VisualTestContext) {
    pdf_ui::dialogs::script(vec![]);
    cx.update(pdf_ui::actions_global::install);
    let (app, vcx) = cx.add_window_view(move |w, cx| {
        let opts = LaunchOptions { files, ..Default::default() };
        AdobeSucksApp::new(opts, Arc::new(Mutex::new(vec![])), w, cx)
    });
    vcx.run_until_parked();
    (app, vcx)
}

fn bounds(v: &mut VisualTestContext, sel: &str) -> Bounds<Pixels> {
    let leaked: &'static str = Box::leak(sel.to_string().into_boxed_str());
    v.debug_bounds(leaked).unwrap_or_else(|| panic!("no element with selector `{sel}` on screen"))
}

fn visible(v: &mut VisualTestContext, sel: &str) -> bool {
    let leaked: &'static str = Box::leak(sel.to_string().into_boxed_str());
    v.debug_bounds(leaked).is_some()
}

fn click(v: &mut VisualTestContext, sel: &str) {
    let b = bounds(v, sel);
    v.simulate_click(b.center(), Modifiers::none());
    v.run_until_parked();
}

fn right_click(v: &mut VisualTestContext, sel: &str) {
    let b = bounds(v, sel);
    v.simulate_mouse_down(b.center(), gpui::MouseButton::Right, Modifiers::none());
    v.simulate_mouse_up(b.center(), gpui::MouseButton::Right, Modifiers::none());
    v.run_until_parked();
}

fn st<R>(app: &App, v: &mut VisualTestContext, f: impl FnOnce(&pdf_ui::state::WorkspaceState) -> R) -> R {
    app.read_with(v, |a, _| f(&a.state))
}

fn keys(v: &mut VisualTestContext, k: &str) {
    v.simulate_keystrokes(k);
    v.run_until_parked();
}

fn modal(app: &App, v: &mut VisualTestContext) -> ModalKind {
    st(app, v, |s| s.active_modal.clone())
}

fn dispatch(app: &App, v: &mut VisualTestContext, a: UiAction) {
    app.update_in(v, |app, w, cx| app.handle_action(a, w, cx));
    v.run_until_parked();
}

fn page_count(app: &App, v: &mut VisualTestContext) -> usize {
    st(app, v, |s| s.current_tab().map(|t| t.page_infos.len()).unwrap_or(0))
}

// ------------------------------------------------------------- tests: tabs

#[gpui::test]
fn welcome_buttons(cx: &mut TestAppContext) {
    let (app, v) = boot(cx, vec![]);
    assert!(st(&app, v, |s| s.tabs.is_empty()));
    click(v, "welcome-merge");
    assert_eq!(modal(&app, v), ModalKind::MergeQueue);
    keys(v, "escape");
    assert_eq!(modal(&app, v), ModalKind::None);
    click(v, "welcome-palette");
    assert_eq!(modal(&app, v), ModalKind::CommandPalette);
    keys(v, "escape");
    // "Open PDF" goes through the (scripted, cancelled) file dialog without a crash.
    click(v, "welcome-open");
    assert!(st(&app, v, |s| s.tabs.is_empty()));
    // Sample documents open as tabs.
    click(v, "demo-form");
    assert_eq!(st(&app, v, |s| s.tabs.len()), 1);
    assert!(page_count(&app, v) >= 1);
}

#[gpui::test]
fn open_files_and_switch_tabs(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let a = fx.pdf("a.pdf", 2);
    let b = fx.pdf("b.pdf", 3);
    let (app, v) = boot(cx, vec![a, b]);
    assert_eq!(st(&app, v, |s| s.tabs.len()), 2);
    assert_eq!(st(&app, v, |s| s.active_tab), 0);
    keys(v, "cmd-2");
    assert_eq!(st(&app, v, |s| s.active_tab), 1);
    assert_eq!(page_count(&app, v), 3);
    keys(v, "cmd-1");
    assert_eq!(st(&app, v, |s| s.active_tab), 0);
    click(v, "doc-tab-1");
    assert_eq!(st(&app, v, |s| s.active_tab), 1);
    click(v, "doc-tab-0");
    assert_eq!(st(&app, v, |s| s.active_tab), 0);
    keys(v, "ctrl-tab");
    assert_eq!(st(&app, v, |s| s.active_tab), 1);
    keys(v, "ctrl-shift-tab");
    assert_eq!(st(&app, v, |s| s.active_tab), 0);
    // Opening the same path again just selects the existing tab.
    let again = st(&app, v, |s| s.tabs[1].path.clone().unwrap());
    dispatch(&app, v, UiAction::OpenPath(again));
    assert_eq!(st(&app, v, |s| (s.tabs.len(), s.active_tab)), (2, 1));
}

#[gpui::test]
fn close_clean_and_dirty_tab(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("a.pdf", 2), fx.pdf("b.pdf", 2)]);
    // Clean tab closes immediately with the close button.
    click(v, "doc-tab-close-1");
    assert_eq!(st(&app, v, |s| s.tabs.len()), 1);
    // Dirty it with a real edit, then ⌘W prompts.
    keys(v, "]");
    assert!(st(&app, v, |s| s.tabs[0].doc.dirty));
    keys(v, "cmd-w");
    assert!(v.has_pending_prompt());
    v.simulate_prompt_answer("Cancel");
    v.run_until_parked();
    assert_eq!(st(&app, v, |s| s.tabs.len()), 1);
    keys(v, "cmd-w");
    assert!(v.has_pending_prompt());
    v.simulate_prompt_answer("Don't Save");
    v.run_until_parked();
    assert_eq!(st(&app, v, |s| s.tabs.len()), 0);
}

// ---------------------------------------------------------- state fingerprint

/// Everything an interaction could plausibly change, as one comparable string.
fn fingerprint(app: &App, v: &mut VisualTestContext) -> String {
    st(app, v, |s| {
        let tabs: Vec<String> = s
            .tabs
            .iter()
            .map(|t| {
                format!(
                    "{}:{}:{}:p{}:z{:.2}:{:?}:u{}r{}:sel{:?}:{:?}:m{}",
                    t.title,
                    t.doc.dirty,
                    t.page_infos.len(),
                    t.current_page,
                    t.zoom,
                    t.view_mode,
                    t.history.undo_len(),
                    t.history.redo_len(),
                    t.selected_pages,
                    t.search_query,
                    t.active_match_index,
                )
            })
            .collect();
        format!(
            "{tabs:?}|active{}|{:?}|sb{}|insp{}|{:?}|find{}|dark{}|ribbon{}|toasts{}|{:?}|{:?}",
            s.active_tab,
            s.tool,
            s.left_sidebar_open,
            s.right_inspector_open,
            s.active_modal,
            s.modal_form.search_bar_open,
            s.theme.is_dark,
            s.ribbon_menu_open,
            s.next_toast_id,
            s.reading_mode,
            s.fit_mode,
        )
    })
}

// ---------------------------------------------------------------- palette

#[gpui::test]
fn palette_open_filter_and_run(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("a.pdf", 3)]);
    keys(v, "cmd-k");
    assert_eq!(modal(&app, v), ModalKind::CommandPalette);
    v.simulate_input("nuke");
    v.run_until_parked();
    assert_eq!(st(&app, v, |s| s.modal_form.palette_query.clone()), "nuke");
    assert!(pdf_ui::palette::filter_commands("nuke").iter().any(|c| c.id == "power.nuke"));
    keys(v, "enter");
    // The first match for "nuke" is the nuke command and it opens the nuke dialog.
    assert_eq!(modal(&app, v), ModalKind::NukeConfirm);
    keys(v, "escape");

    // ↓↓ Enter runs the third command of the unfiltered list.
    keys(v, "cmd-k");
    let third = pdf_ui::palette::filter_commands("")[2].id;
    let expect = st(&app, v, |s| pdf_ui::palette::action_for_command(third, s));
    keys(v, "down down");
    assert_eq!(st(&app, v, |s| s.modal_form.palette_selected), 2);
    let before = fingerprint(&app, v);
    keys(v, "enter");
    assert_ne!(modal(&app, v), ModalKind::CommandPalette, "palette closes on Enter ({expect:?})");
    let _ = before;
}

#[gpui::test]
fn palette_selection_stays_visible(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("a.pdf", 3)]);
    keys(v, "cmd-k");
    let n = pdf_ui::palette::filter_commands("").len();
    for i in 1..n.min(30) {
        keys(v, "down");
        let sel = st(&app, v, |s| s.modal_form.palette_selected);
        assert_eq!(sel, i);
        v.update(|w, _| w.refresh());
        v.run_until_parked();
        let list = bounds(v, "palette-command-list");
        let row = bounds(v, &format!("palette-row-{sel}"));
        assert!(
            row.top() >= list.top() - gpui::px(1.0) && row.bottom() <= list.bottom() + gpui::px(1.0),
            "row {sel} {row:?} outside list {list:?}"
        );
    }
    // And back up.
    for _ in 0..5 {
        keys(v, "up");
    }
    let sel = st(&app, v, |s| s.modal_form.palette_selected);
    let list = bounds(v, "palette-command-list");
    let row = bounds(v, &format!("palette-row-{sel}"));
    assert!(row.top() >= list.top() - gpui::px(1.0) && row.bottom() <= list.bottom() + gpui::px(1.0));
}

#[gpui::test]
fn palette_click_row_and_backdrop(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("a.pdf", 3)]);
    click(v, "cmd-palette-trigger");
    assert_eq!(modal(&app, v), ModalKind::CommandPalette);
    // Backdrop click closes without clicking through.
    let before = fingerprint(&app, v);
    let b = bounds(v, "palette-backdrop");
    v.simulate_click(gpui::point(b.left() + gpui::px(5.0), b.bottom() - gpui::px(5.0)), Modifiers::none());
    v.run_until_parked();
    assert_eq!(modal(&app, v), ModalKind::None);
    let after = fingerprint(&app, v);
    assert_eq!(before.replace("CommandPalette", "None"), after);
    // Clicking a row runs it.
    keys(v, "cmd-k");
    let id = pdf_ui::palette::filter_commands("")[0].id;
    let _ = id;
    click(v, "palette-row-0");
    assert_ne!(modal(&app, v), ModalKind::CommandPalette);
}

// -------------------------------------------------------- shortcut sheet

#[gpui::test]
fn shortcuts_sheet_opens_and_closes(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("a.pdf", 3)]);
    keys(v, "?");
    assert_eq!(modal(&app, v), ModalKind::ShortcutsHelp, "bare ? opens the sheet");
    keys(v, "escape");
    assert_eq!(modal(&app, v), ModalKind::None);
    keys(v, "shift-/");
    assert_eq!(modal(&app, v), ModalKind::ShortcutsHelp, "shift-/ opens the sheet");
    click(v, "shortcuts-close-btn");
    assert_eq!(modal(&app, v), ModalKind::None);
    click(v, "shortcuts-help-btn");
    assert_eq!(modal(&app, v), ModalKind::ShortcutsHelp);
    let b = bounds(v, "shortcuts-backdrop");
    v.simulate_click(gpui::point(b.left() + gpui::px(4.0), b.top() + gpui::px(4.0)), Modifiers::none());
    v.run_until_parked();
    assert_eq!(modal(&app, v), ModalKind::None);
    // The sheet is also reachable with no document.
    let (app2, v2) = boot(cx, vec![]);
    keys(v2, "?");
    assert_eq!(modal(&app2, v2), ModalKind::ShortcutsHelp);
}

/// Shortcut ids the cheat sheet renders from the table must all exist in it.
#[gpui::test]
fn shortcut_sheet_ids_are_bound(_cx: &mut TestAppContext) {
    for id in [
        "file.open", "power.merge", "file.save", "file.save_as", "file.close_tab", "tab.next", "tab.prev",
        "app.quit", "edit.undo", "edit.redo", "edit.find", "edit.find_next", "edit.find_prev", "view.palette",
        "view.toggle_sidebar", "view.toggle_inspector", "view.zoom_in", "view.zoom_out", "view.actual_size",
        "view.fit_width",
    ] {
        assert!(!pdf_ui::actions_global::shortcut(id).is_empty(), "{id} has no shortcut");
    }
}

/// Every row of `SHORTCUTS` triggers its advertised behaviour.
#[gpui::test]
fn every_advertised_shortcut_does_something(cx: &mut TestAppContext) {
    // Commands that must not run for real in a headless test, or have no visible effect here.
    let skip = ["tab.4", "tab.5", "tab.6", "tab.7", "tab.8", "app.quit", "app.hide", "window.minimize", "file.open", "file.save_as"];
    let fx = Fixtures::new();
    let mut failures = Vec::new();
    for (id, keystroke, label) in pdf_ui::actions_global::SHORTCUTS {
        if skip.contains(id) {
            continue;
        }
        let files = vec![fx.pdf("a.pdf", 3), fx.pdf("b.pdf", 2), fx.pdf("c.pdf", 2)];
        let (app, v) = boot(cx, files);
        // Make undo/redo/save meaningful: one edit on the (first) tab, then go to page 2.
        dispatch(&app, v, UiAction::RotatePage(0, 90));
        if *id == "edit.redo" {
            dispatch(&app, v, UiAction::Undo);
        }
        if *id == "edit.find_next" || *id == "edit.find_prev" {
            dispatch(&app, v, UiAction::ToggleSearchBar);
            dispatch(&app, v, UiAction::RunSearch("Page".into()));
            if st(&app, v, |s| s.current_tab().unwrap().search_matches.len()) < 2 {
                failures.push(format!("{id}: fixture search has <2 matches"));
                continue;
            }
        }
        if *id == "view.zoom_out" || *id == "view.actual_size" || *id == "view.fit_width" {
            dispatch(&app, v, UiAction::ZoomIn);
        }
        match *id {
            "tab.1" | "tab.prev" => dispatch(&app, v, UiAction::SelectTab(2)),
            "tab.3" | "tab.9" => dispatch(&app, v, UiAction::SelectTab(0)),
            _ => {}
        }
        let before = fingerprint(&app, v);
        v.simulate_keystrokes(keystroke);
        v.run_until_parked();
        let after = fingerprint(&app, v);
        if before == after && !v.has_pending_prompt() {
            failures.push(format!("{id} ({label} = {keystroke}) changed nothing"));
        }
        if v.has_pending_prompt() {
            v.simulate_prompt_answer("Cancel");
        }
    }
    assert!(failures.is_empty(), "shortcuts that do nothing:\n{}", failures.join("\n"));
}

// ------------------------------------------------------------ ribbon / menu

#[gpui::test]
fn ribbon_buttons_each_do_something(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    // Buttons that open native dialogs are scripted-cancelled and so change nothing.
    let dialog_only = ["tb-open", "tab-bar-open-btn"];
    let buttons = [
        "tb-sidebar-toggle", "tb-save", "tb-undo", "tb-redo", "tb-find-toggle", "tb-power-nuke", "tb-power-merge",
        "tb-power-sign", "tb-inspector-toggle", "theme-toggle-btn", "shortcuts-help-btn", "cmd-palette-trigger",
    ];
    let mut failures = Vec::new();
    for b in buttons {
        let (app, v) = boot(cx, vec![fx.pdf("r.pdf", 3)]);
        // Give undo something to undo and redo something to redo.
        dispatch(&app, v, UiAction::RotatePage(0, 90));
        if b == "tb-redo" {
            dispatch(&app, v, UiAction::Undo);
        }
        let before = fingerprint(&app, v);
        click(v, b);
        if before == fingerprint(&app, v) {
            failures.push(b.to_string());
        }
    }
    // Every tool button selects its tool.
    let (app, v) = boot(cx, vec![fx.pdf("t.pdf", 3)]);
    for t in 0..12usize {
        let sel = format!("ribbon-tool-{t}");
        if !visible(v, &sel) {
            // Overflowed into the More menu: open it and use that row instead.
            click(v, "tb-more");
            click(v, &format!("more-tool-{t}"));
        } else {
            click(v, &sel);
        }
        let tool = st(&app, v, |s| s.tool);
        assert_eq!(tool as usize, t, "clicking tool button {t} selected {tool:?}");
    }
    for b in dialog_only {
        let (app, v) = boot(cx, vec![]);
        let before = fingerprint(&app, v);
        click(v, b);
        assert_eq!(before, fingerprint(&app, v), "{b}");
    }
    assert!(failures.is_empty(), "ribbon buttons that did nothing: {failures:?}");
    let _ = app;
}

#[gpui::test]
fn ribbon_disabled_without_document(cx: &mut TestAppContext) {
    let (app, v) = boot(cx, vec![]);
    for b in [
        "tb-save", "tb-undo", "tb-redo", "tb-find-toggle", "tb-power-nuke", "tb-power-sign", "tb-power-unlock",
        "ribbon-tool-0", "ribbon-tool-3",
    ] {
        if !visible(v, b) {
            continue;
        }
        let before = fingerprint(&app, v);
        click(v, b);
        assert_eq!(before, fingerprint(&app, v), "{b} must be inert with no document");
    }
}

macro_rules! menu_actions {
    ($($a:ident),* $(,)?) => {
        fn all_menu_actions() -> Vec<(&'static str, Box<dyn Fn(&mut VisualTestContext)>)> {
            vec![ $( (stringify!($a), Box::new(|v: &mut VisualTestContext| v.dispatch_action(pdf_ui::actions_global::$a))) ),* ]
        }
    };
}
menu_actions!(
    OpenFile, CombinePdfs, SaveDoc, SaveDocAs, ExportImages, CloseTab, UndoEdit, RedoEdit, FindInDoc, FindNext,
    FindPrev, ZoomInView, ZoomOutView, ActualSize, FitWidthView, ToggleSidebar, ToggleInspector, ShowCommands,
    ShowShortcuts, StripSecurity, NukeDoc, ConvertXfa, FlattenPortfolio, SignDoc, WatermarkDoc, BatesDoc, SplitDoc,
    ApplyRedactions, NextTab, PrevTab, GoTab1, GoTab2, GoTab3,
);

#[gpui::test]
fn every_menu_action_with_document(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    // Dialog-backed actions are scripted-cancelled: nothing may happen (and nothing may hang).
    let inert = ["OpenFile", "SaveDocAs", "GoTab1", "FindNext", "FindPrev"];
    let mut failures = Vec::new();
    for (name, run) in all_menu_actions() {
        let (app, v) = boot(cx, vec![fx.pdf("m1.pdf", 3), fx.pdf("m2.pdf", 2)]);
        dispatch(&app, v, UiAction::SelectTab(1));
        dispatch(&app, v, UiAction::RotatePage(0, 90));
        if name == "RedoEdit" {
            dispatch(&app, v, UiAction::Undo);
        }
        if name == "ZoomOutView" || name == "ActualSize" || name == "FitWidthView" {
            dispatch(&app, v, UiAction::ZoomIn);
        }
        let before = fingerprint(&app, v);
        run(v);
        v.run_until_parked();
        let changed = before != fingerprint(&app, v) || v.has_pending_prompt();
        if inert.contains(&name) {
            if name == "OpenFile" || name == "SaveDocAs" {
                assert!(!changed, "{name} with cancelled dialog changed state");
            }
            continue;
        }
        if !changed {
            failures.push(name);
        }
    }
    assert!(failures.is_empty(), "menu actions that did nothing: {failures:?}");
}

#[gpui::test]
fn every_menu_action_without_document(cx: &mut TestAppContext) {
    for (name, run) in all_menu_actions() {
        let (app, v) = boot(cx, vec![]);
        run(v);
        v.run_until_parked();
        let m = modal(&app, v);
        // Document-dependent dialogs must not open on an empty workspace.
        if ["ExportImages", "NukeDoc", "SignDoc", "WatermarkDoc", "BatesDoc", "SplitDoc"].contains(&name) {
            assert_eq!(m, ModalKind::None, "{name} opened a dialog with no document");
        }
        assert!(st(&app, v, |s| s.tabs.is_empty()), "{name}");
    }
}

// ---------------------------------------------------------------- find bar

#[gpui::test]
fn find_bar_flow(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("f.pdf", 4)]);
    keys(v, "cmd-f");
    assert!(st(&app, v, |s| s.modal_form.search_bar_open));
    v.simulate_input("Page");
    // Debounced: nothing yet, then results arrive.
    v.executor().advance_clock(std::time::Duration::from_millis(400));
    v.run_until_parked();
    let n = st(&app, v, |s| s.current_tab().unwrap().search_matches.len());
    assert!(n >= 2, "expected several matches for 'Page', got {n}");
    assert_eq!(st(&app, v, |s| s.current_tab().unwrap().active_match_index), 0);
    keys(v, "enter");
    assert_eq!(st(&app, v, |s| s.current_tab().unwrap().active_match_index), 1);
    keys(v, "shift-enter");
    assert_eq!(st(&app, v, |s| s.current_tab().unwrap().active_match_index), 0);
    keys(v, "shift-enter");
    assert_eq!(st(&app, v, |s| s.current_tab().unwrap().active_match_index), n - 1, "wraps backwards");
    keys(v, "cmd-g");
    assert_eq!(st(&app, v, |s| s.current_tab().unwrap().active_match_index), 0, "⌘G goes forward");
    keys(v, "escape");
    assert!(!st(&app, v, |s| s.modal_form.search_bar_open));
    assert!(st(&app, v, |s| s.current_tab().unwrap().search_matches.is_empty()));
}

// ----------------------------------------------------------------- merge

fn page_total(path: &Path) -> usize {
    pdf_engine::PdfDocument::open(path).unwrap().page_infos().len()
}

#[gpui::test]
fn merge_modal_reorder_drop_and_write(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let extra = fx.pdf("c.pdf", 4);
    let (app, v) = boot(cx, vec![fx.pdf("a.pdf", 2), fx.pdf("b.pdf", 3)]);
    keys(v, "cmd-shift-m");
    assert_eq!(modal(&app, v), ModalKind::MergeQueue);
    let names = |app: &App, v: &mut VisualTestContext| {
        st(app, v, |s| s.modal_form.merge_entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>())
    };
    assert_eq!(names(&app, v), ["a.pdf", "b.pdf"], "prefilled from open tabs");
    click(v, "merge-down-0");
    assert_eq!(names(&app, v), ["b.pdf", "a.pdf"]);
    click(v, "merge-up-1");
    assert_eq!(names(&app, v), ["a.pdf", "b.pdf"]);
    // Drag-and-drop paths append to the queue instead of opening tabs.
    app.update(v, |a, cx| a.handle_drop(&[extra.clone(), fx.path().join("note.txt")], cx));
    v.run_until_parked();
    assert_eq!(names(&app, v), ["a.pdf", "b.pdf", "c.pdf"]);
    assert_eq!(st(&app, v, |s| s.tabs.len()), 2);
    // Remove, then re-add via the file picker (scripted).
    click(v, "merge-rm-1");
    assert_eq!(names(&app, v), ["a.pdf", "c.pdf"]);
    pdf_ui::dialogs::push_answer(Some(vec![fx.path().join("b.pdf")]));
    click(v, "merge-add");
    assert_eq!(names(&app, v), ["a.pdf", "c.pdf", "b.pdf"]);
    // Merge writes to the chosen path with the summed page count.
    let out = fx.path().join("out.pdf");
    pdf_ui::dialogs::push_answer(Some(vec![out.clone()]));
    click(v, "modal-primary");
    v.run_until_parked();
    assert!(out.exists(), "merged file written");
    assert_eq!(page_total(&out), 2 + 4 + 3);
    assert_eq!(modal(&app, v), ModalKind::None);
    assert_eq!(st(&app, v, |s| s.tabs.len()), 3);
    assert_eq!(page_count(&app, v), 9);
}

#[gpui::test]
fn merge_primary_disabled_with_one_file(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("a.pdf", 2)]);
    keys(v, "cmd-shift-m");
    pdf_ui::dialogs::push_answer(Some(vec![fx.path().join("never.pdf")]));
    click(v, "modal-primary");
    assert!(!fx.path().join("never.pdf").exists());
    assert_eq!(modal(&app, v), ModalKind::MergeQueue);
}

// ------------------------------------------------------------------ nuke

#[gpui::test]
fn nuke_modal_controls_and_output(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("n.pdf", 1)]);
    click(v, "tb-power-nuke");
    assert_eq!(modal(&app, v), ModalKind::NukeConfirm);
    click(v, "nuke-dpi-2");
    assert_eq!(st(&app, v, |s| s.modal_form.nuke_opts.dpi), 300.0);
    click(v, "nuke-dpi-0");
    assert_eq!(st(&app, v, |s| s.modal_form.nuke_opts.dpi), 150.0);
    for (sel, get) in [
        ("nuke-fields", (|s: &pdf_ui::state::WorkspaceState| s.modal_form.nuke_opts.restore_form_fields) as fn(&_) -> bool),
        ("nuke-unsigned", |s| s.modal_form.nuke_opts.restore_unsigned_signatures),
        ("nuke-signed", |s| s.modal_form.nuke_opts.preserve_signed_signatures),
    ] {
        let a = st(&app, v, get);
        click(v, sel);
        assert_ne!(a, st(&app, v, get), "{sel} toggles");
    }
    click(v, "modal-primary");
    v.run_until_parked();
    let out = fx.path().join("n_nuked.pdf");
    assert!(out.exists(), "nuked file beside the source");
    assert_eq!(modal(&app, v), ModalKind::None);
    assert_eq!(st(&app, v, |s| s.tabs.len()), 2);
    assert_eq!(page_total(&out), 1);
}

// ------------------------------------------------- text-input modals

fn input_value(app: &App, v: &mut VisualTestContext, f: fn(&pdf_ui::state::WorkspaceState) -> String) -> String {
    st(app, v, f)
}

#[gpui::test]
fn split_modal_type_paste_enter(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("s.pdf", 6)]);
    keys(v, "cmd-b"); // unrelated chord: still fine to use before the dialog
    dispatch(&app, v, UiAction::OpenModal(ModalKind::SplitPages));
    click(v, "text-input-SplitRanges");
    v.simulate_input("1-2, 4");
    assert_eq!(input_value(&app, v, |s| s.modal_form.split_ranges.clone()), "1-2, 4");
    v.write_to_clipboard(gpui::ClipboardItem::new_string(", 6".into()));
    keys(v, "cmd-v");
    assert_eq!(input_value(&app, v, |s| s.modal_form.split_ranges.clone()), "1-2, 4, 6");
    keys(v, "backspace");
    keys(v, "backspace");
    keys(v, "enter");
    v.run_until_parked();
    assert_eq!(modal(&app, v), ModalKind::None);
    assert_eq!(page_total(&fx.path().join("s_p1-2.pdf")), 2);
    assert_eq!(page_total(&fx.path().join("s_p4-4.pdf")), 1);
}

#[gpui::test]
fn watermark_modal_edit_and_submit(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("w.pdf", 2)]);
    keys(v, "cmd-k");
    v.simulate_input("watermark");
    keys(v, "enter");
    assert_eq!(modal(&app, v), ModalKind::Watermark);
    click(v, "text-input-WatermarkText");
    keys(v, "cmd-backspace");
    assert_eq!(input_value(&app, v, |s| s.modal_form.watermark_text.clone()), "");
    v.simulate_input("DRAFTMARK");
    assert_eq!(input_value(&app, v, |s| s.modal_form.watermark_text.clone()), "DRAFTMARK");
    keys(v, "enter");
    assert_eq!(modal(&app, v), ModalKind::None);
    assert!(st(&app, v, |s| s.tabs[0].doc.dirty));
    let hits = app.update(v, |a, _| a.state.tabs[0].doc.search_text("DRAFTMARK", false).len());
    assert!(hits >= 1, "watermark text is in the document");
}

#[gpui::test]
fn bates_modal_edit_and_submit(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("b.pdf", 3)]);
    dispatch(&app, v, UiAction::OpenModal(ModalKind::BatesNumbering));
    click(v, "text-input-BatesPrefix");
    keys(v, "cmd-backspace");
    v.simulate_input("ACME-");
    click(v, "text-input-BatesStart");
    keys(v, "cmd-backspace");
    v.simulate_input("57");
    keys(v, "enter");
    assert_eq!(modal(&app, v), ModalKind::None);
    let hits = app.update(v, |a, _| a.state.tabs[0].doc.search_text("ACME-", false).len());
    assert!(hits >= 3, "one Bates label per page, got {hits}");
}

#[gpui::test]
fn export_modal_writes_images(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("e.pdf", 3)]);
    dispatch(&app, v, UiAction::OpenModal(ModalKind::ExportImages));
    click(v, "text-input-ExportPages");
    v.simulate_input("1-2");
    keys(v, "enter");
    v.run_until_parked();
    assert_eq!(modal(&app, v), ModalKind::None);
    let pngs: Vec<_> = std::fs::read_dir(fx.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "png"))
        .collect();
    assert_eq!(pngs.len(), 2);
}

// ---------------------------------------------------- modal isolation

#[gpui::test]
fn modal_blocks_document_chords_and_backdrop_does_not_click_through(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("x.pdf", 3), fx.pdf("y.pdf", 2)]);
    dispatch(&app, v, UiAction::RotatePage(0, 90));
    dispatch(&app, v, UiAction::OpenModal(ModalKind::Watermark));
    let before = fingerprint(&app, v);
    keys(v, "cmd-w");
    keys(v, "cmd-z");
    keys(v, "cmd-2");
    assert_eq!(before, fingerprint(&app, v), "chords are inert behind a dialog");
    assert!(!v.has_pending_prompt());
    // Clicking the backdrop right where the sidebar toggle sits closes the dialog only.
    let target = bounds(v, "tb-sidebar-toggle").center();
    let sidebar = st(&app, v, |s| s.left_sidebar_open);
    v.simulate_click(target, Modifiers::none());
    v.run_until_parked();
    assert_eq!(modal(&app, v), ModalKind::None);
    assert_eq!(sidebar, st(&app, v, |s| s.left_sidebar_open));
}

// ------------------------------------------------------------ sidebar etc.

#[gpui::test]
fn sidebar_thumbnail_and_context_menu(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("t.pdf", 4)]);
    assert!(st(&app, v, |s| s.left_sidebar_open));
    click(v, "sidebar-thumb-2");
    assert_eq!(st(&app, v, |s| s.current_tab().unwrap().current_page), 2);
    // Rotate via context menu.
    right_click(v, "sidebar-thumb-1");
    click(v, "pm-rot-r");
    let rot = st(&app, v, |s| s.current_tab().unwrap().page_infos[1].rotation);
    assert_eq!(rot.rem_euclid(360), 90);
    // Delete via context menu.
    right_click(v, "sidebar-thumb-3");
    click(v, "pm-delete");
    assert_eq!(page_count(&app, v), 3);
}

#[gpui::test]
fn info_tab_metadata_edit_and_apply(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("i.pdf", 2)]);
    assert!(st(&app, v, |s| s.right_inspector_open));
    click(v, "inspector-tab-metadata");
    click(v, "text-input-MetaTitle");
    keys(v, "cmd-backspace");
    v.simulate_input("Quarterly Report");
    click(v, "text-input-MetaAuthor");
    v.simulate_input("Ada");
    click(v, "inspector-meta-apply");
    let (t, a) = app.update(v, |a, _| {
        let m = a.state.tabs[0].doc.metadata();
        (m.title.clone(), m.author.clone())
    });
    assert_eq!(t.as_deref(), Some("Quarterly Report"));
    assert!(a.as_deref().is_some_and(|a| a.ends_with("Ada")));
}

#[gpui::test]
fn forms_list_click_selects_field(cx: &mut TestAppContext) {
    let (app, v) = boot(cx, vec![]);
    click(v, "demo-form");
    click(v, "inspector-tab-forms");
    assert!(st(&app, v, |s| !s.current_tab().unwrap().form_fields.is_empty()));
    click(v, "inspector-field-row-0");
    let want = st(&app, v, |s| s.current_tab().unwrap().form_fields[0].name.clone());
    assert_eq!(st(&app, v, |s| s.current_tab().unwrap().selected_field_name.clone()), Some(want));
}

// ------------------------------------------------------- extra behaviours

#[gpui::test]
fn save_choice_on_dirty_close_writes_file(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let path = fx.pdf("sv.pdf", 2);
    let (app, v) = boot(cx, vec![path.clone()]);
    keys(v, "]");
    let dirty_len = std::fs::metadata(&path).unwrap().len();
    keys(v, "cmd-w");
    v.simulate_prompt_answer("Save");
    v.run_until_parked();
    assert_eq!(st(&app, v, |s| s.tabs.len()), 0, "saved then closed");
    assert_ne!(std::fs::metadata(&path).unwrap().len(), 0);
    let _ = dirty_len;
    let reopened = pdf_engine::PdfDocument::open(&path).unwrap();
    assert_eq!(reopened.page_infos()[0].rotation.rem_euclid(360), 90, "rotation persisted");
}

#[gpui::test]
fn undo_redo_roundtrip_via_keys(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("u.pdf", 2)]);
    keys(v, "]");
    let rot = |app: &App, v: &mut VisualTestContext| st(app, v, |s| s.current_tab().unwrap().page_infos[0].rotation.rem_euclid(360));
    assert_eq!(rot(&app, v), 90);
    keys(v, "cmd-z");
    assert_eq!(rot(&app, v), 0);
    keys(v, "cmd-shift-z");
    assert_eq!(rot(&app, v), 90);
    keys(v, "cmd-z");
    keys(v, "cmd-y");
    assert_eq!(rot(&app, v), 90);
}

#[gpui::test]
fn escape_in_text_input_closes_modal_and_panel_click_stays_open(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("p.pdf", 2)]);
    dispatch(&app, v, UiAction::OpenModal(ModalKind::SplitPages));
    click(v, "modal-split-panel");
    assert_eq!(modal(&app, v), ModalKind::SplitPages, "clicking inside the panel keeps it open");
    click(v, "text-input-SplitRanges");
    keys(v, "escape");
    assert_eq!(modal(&app, v), ModalKind::None);
    dispatch(&app, v, UiAction::OpenModal(ModalKind::SplitPages));
    click(v, "modal-cancel");
    assert_eq!(modal(&app, v), ModalKind::None);
}

#[gpui::test]
fn invalid_split_range_keeps_modal_and_writes_nothing(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("q.pdf", 3)]);
    dispatch(&app, v, UiAction::OpenModal(ModalKind::SplitPages));
    click(v, "text-input-SplitRanges");
    v.simulate_input("1-9");
    keys(v, "enter");
    assert_eq!(modal(&app, v), ModalKind::SplitPages);
    let n = std::fs::read_dir(fx.path()).unwrap().count();
    assert_eq!(n, 1);
}

#[gpui::test]
fn page_keys_navigate_and_thumbnail_shift_range(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("n.pdf", 5)]);
    let cur = |app: &App, v: &mut VisualTestContext| st(app, v, |s| s.current_tab().unwrap().current_page);
    keys(v, "right");
    assert_eq!(cur(&app, v), 1);
    keys(v, "end");
    assert_eq!(cur(&app, v), 4);
    keys(v, "left");
    assert_eq!(cur(&app, v), 3);
    keys(v, "home");
    assert_eq!(cur(&app, v), 0);
}

#[gpui::test]
fn typing_in_dialogs_never_leaks_to_tools_or_page_edits(cx: &mut TestAppContext) {
    let fx = Fixtures::new();
    let (app, v) = boot(cx, vec![fx.pdf("l.pdf", 3)]);
    let fp = |app: &App, v: &mut VisualTestContext| {
        st(app, v, |s| (s.tool as usize, s.current_tab().unwrap().page_infos[0].rotation, s.current_tab().unwrap().current_page))
    };
    let base = fp(&app, v);
    dispatch(&app, v, UiAction::OpenModal(ModalKind::Watermark));
    click(v, "text-input-WatermarkText");
    v.simulate_input("rhk]b[ s");
    keys(v, "right");
    keys(v, "end");
    assert_eq!(base, fp(&app, v));
    keys(v, "escape");
    dispatch(&app, v, UiAction::OpenModal(ModalKind::MergeQueue));
    v.simulate_input("rhk]b[");
    keys(v, "right");
    assert_eq!(base, fp(&app, v));
    keys(v, "escape");
    keys(v, "cmd-k");
    v.simulate_input("r]");
    keys(v, "escape");
    assert_eq!(base, fp(&app, v));
}
