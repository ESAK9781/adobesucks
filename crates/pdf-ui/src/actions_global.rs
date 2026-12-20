//! App-level plumbing: native menu bar, key bindings, drag & drop, tab-close / quit guards and
//! debounced search. Every shortcut shown anywhere in the UI comes from [`SHORTCUTS`].

use crate::AdobeSucksApp;
use crate::state::{ModalKind, ToastKind, UiAction};
use gpui::{
    App, Context, ExternalPaths, KeyBinding, Menu, MenuItem, PromptButton, PromptLevel, Window,
    actions,
};
use gpui::{Div, InteractiveElement, Stateful, SystemMenuType};
use pdf_engine::PdfRect;
use std::path::PathBuf;
use std::time::Duration;

actions!(
    adobesucks,
    [
        AboutApp,
        QuitApp,
        HideApp,
        OpenFile,
        CombinePdfs,
        SaveDoc,
        SaveDocAs,
        ExportImages,
        CloseTab,
        UndoEdit,
        RedoEdit,
        FindInDoc,
        FindNext,
        FindPrev,
        ZoomInView,
        ZoomOutView,
        ActualSize,
        FitWidthView,
        ToggleSidebar,
        ToggleInspector,
        ShowCommands,
        ShowShortcuts,
        StripSecurity,
        NukeDoc,
        ConvertXfa,
        FlattenPortfolio,
        SignDoc,
        WatermarkDoc,
        BatesDoc,
        SplitDoc,
        ApplyRedactions,
        MinimizeWindow,
        NextTab,
        PrevTab,
        GoTab1,
        GoTab2,
        GoTab3,
        GoTab4,
        GoTab5,
        GoTab6,
        GoTab7,
        GoTab8,
        GoTab9,
    ]
);

/// `(command id, gpui keystroke, display label)`. Command ids match `palette::COMMANDS`.
/// Aliases (second binding for the same command) repeat the id; the first row is the one shown.
macro_rules! shortcut_table {
    ( $( $id:literal, $keys:literal, $label:literal, $act:expr; )* ) => {
        pub const SHORTCUTS: &[(&str, &str, &str)] = &[ $( ($id, $keys, $label) ),* ];
        fn bindings() -> Vec<KeyBinding> {
            vec![ $( KeyBinding::new($keys, $act, None) ),* ]
        }
    };
}

shortcut_table! {
    "app.quit", "cmd-q", "⌘Q", QuitApp;
    "app.hide", "cmd-h", "⌘H", HideApp;
    "file.open", "cmd-o", "⌘O", OpenFile;
    "power.merge", "cmd-shift-m", "⇧⌘M", CombinePdfs;
    "file.save", "cmd-s", "⌘S", SaveDoc;
    "file.save_as", "cmd-shift-s", "⇧⌘S", SaveDocAs;
    "file.close_tab", "cmd-w", "⌘W", CloseTab;
    "edit.undo", "cmd-z", "⌘Z", UndoEdit;
    "edit.redo", "cmd-shift-z", "⇧⌘Z", RedoEdit;
    "edit.redo", "cmd-y", "⌘Y", RedoEdit;
    "edit.find", "cmd-f", "⌘F", FindInDoc;
    "edit.find_next", "cmd-g", "⌘G", FindNext;
    "edit.find_prev", "cmd-shift-g", "⇧⌘G", FindPrev;
    "view.zoom_in", "cmd-=", "⌘+", ZoomInView;
    "view.zoom_in", "cmd-+", "⌘+", ZoomInView;
    "view.zoom_out", "cmd--", "⌘-", ZoomOutView;
    "view.actual_size", "cmd-0", "⌘0", ActualSize;
    "view.fit_width", "cmd-alt-0", "⌥⌘0", FitWidthView;
    "view.toggle_sidebar", "cmd-b", "⌘B", ToggleSidebar;
    "view.toggle_inspector", "cmd-shift-i", "⇧⌘I", ToggleInspector;
    "view.palette", "cmd-k", "⌘K", ShowCommands;
    "view.palette", "cmd-shift-p", "⇧⌘P", ShowCommands;
    "tab.next", "ctrl-tab", "⌃Tab", NextTab;
    "tab.prev", "ctrl-shift-tab", "⌃⇧Tab", PrevTab;
    "tab.1", "cmd-1", "⌘1", GoTab1;
    "tab.2", "cmd-2", "⌘2", GoTab2;
    "tab.3", "cmd-3", "⌘3", GoTab3;
    "tab.4", "cmd-4", "⌘4", GoTab4;
    "tab.5", "cmd-5", "⌘5", GoTab5;
    "tab.6", "cmd-6", "⌘6", GoTab6;
    "tab.7", "cmd-7", "⌘7", GoTab7;
    "tab.8", "cmd-8", "⌘8", GoTab8;
    "tab.9", "cmd-9", "⌘9", GoTab9;
    "window.minimize", "cmd-m", "⌘M", MinimizeWindow;
}

/// Primary shortcut label for a command id (`""` if it has none).
pub fn shortcut(id: &str) -> &'static str {
    SHORTCUTS.iter().find(|(i, _, _)| *i == id).map(|(_, _, l)| *l).unwrap_or("")
}

/// All distinct shortcut labels for a command id, joined (e.g. `⌘K  or  ⇧⌘P`).
pub fn shortcuts_all(id: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for (i, _, l) in SHORTCUTS {
        if *i == id && !out.contains(l) {
            out.push(l);
        }
    }
    out.join("  or  ")
}

/// Tooltip text: `"Save  ⌘S"`, or just the name when the command has no shortcut.
pub fn tip(name: &str, id: &str) -> String {
    match shortcut(id) {
        "" => name.to_string(),
        s => format!("{name}  {s}"),
    }
}

fn item(name: &str, action: impl gpui::Action) -> MenuItem {
    MenuItem::action(name.to_string(), action)
}

/// Install key bindings, the native menu bar, and the quit-on-last-window-close policy.
pub fn install(cx: &mut App) {
    cx.bind_keys(bindings());
    cx.on_action(|_: &AboutApp, _| crate::platform::show_about_panel());
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();

    cx.set_menus(vec![
        Menu::new(crate::brand::APP_NAME).items(vec![
            item(&format!("About {}", crate::brand::APP_NAME), AboutApp),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            item(&format!("Hide {}", crate::brand::APP_NAME), HideApp),
            MenuItem::separator(),
            item(&format!("Quit {}", crate::brand::APP_NAME), QuitApp),
        ]),
        Menu::new("File").items(vec![
            item("Open…", OpenFile),
            item("Combine PDFs…", CombinePdfs),
            MenuItem::separator(),
            item("Save", SaveDoc),
            item("Save As…", SaveDocAs),
            item("Export Pages as Images…", ExportImages),
            MenuItem::separator(),
            item("Close Tab", CloseTab),
        ]),
        Menu::new("Edit").items(vec![
            item("Undo", UndoEdit),
            item("Redo", RedoEdit),
            MenuItem::separator(),
            item("Find…", FindInDoc),
            item("Find Next", FindNext),
            item("Find Previous", FindPrev),
        ]),
        Menu::new("View").items(vec![
            item("Zoom In", ZoomInView),
            item("Zoom Out", ZoomOutView),
            item("Actual Size", ActualSize),
            item("Fit Width", FitWidthView),
            MenuItem::separator(),
            item("Toggle Sidebar", ToggleSidebar),
            item("Toggle Inspector", ToggleInspector),
            MenuItem::separator(),
            item("Commands…", ShowCommands),
        ]),
        Menu::new("Tools").items(vec![
            item("Strip Security", StripSecurity),
            item("Nuke…", NukeDoc),
            item("Convert XFA", ConvertXfa),
            item("Flatten Portfolio", FlattenPortfolio),
            MenuItem::separator(),
            item("Sign…", SignDoc),
            item("Watermark…", WatermarkDoc),
            item("Bates Numbering…", BatesDoc),
            item("Split…", SplitDoc),
            item("Apply Redactions", ApplyRedactions),
        ]),
        Menu::new("Window").items(vec![
            item("Minimize", MinimizeWindow),
            MenuItem::separator(),
            item("Next Tab", NextTab),
            item("Previous Tab", PrevTab),
        ]),
        Menu::new("Help").items(vec![item("Keyboard Shortcuts", ShowShortcuts)]),
    ]);
}

/// Attach every menu / key-binding action handler to the root element.
pub(crate) fn attach(mut root: Stateful<Div>, cx: &mut Context<AdobeSucksApp>) -> Stateful<Div> {
    macro_rules! wire {
        ( $( $act:ty => |$this:ident, $window:ident, $cx:ident| $body:expr ),* $(,)? ) => {
            $( root = root.on_action(cx.listener(
                |$this, _: &$act, $window: &mut Window, $cx: &mut Context<AdobeSucksApp>| {
                    // A dialog owns the keyboard: menu/shortcut actions must not act on the
                    // document behind it (Quit / Minimize still work).
                    let name = std::any::type_name::<$act>();
                    let modal_open = !matches!(
                        $this.state.active_modal,
                        ModalKind::None | ModalKind::CommandPalette
                    );
                    if modal_open && !(name.ends_with("QuitApp") || name.ends_with("MinimizeWindow")) {
                        return;
                    }
                    $body
                },
            )); )*
        };
    }
    wire! {
        QuitApp => |this, window, cx| this.quit_guarded(window, cx),
        OpenFile => |this, w, cx| this.handle_action(UiAction::OpenFileDialog, w, cx),
        CombinePdfs => |this, w, cx| this.handle_action(UiAction::OpenModal(ModalKind::MergeQueue), w, cx),
        SaveDoc => |this, w, cx| this.handle_action(UiAction::SaveDocument, w, cx),
        SaveDocAs => |this, w, cx| this.handle_action(UiAction::SaveDocumentAs, w, cx),
        ExportImages => |this, w, cx| this.handle_action(UiAction::OpenModal(ModalKind::ExportImages), w, cx),
        CloseTab => |this, w, cx| {
            let i = this.state.active_tab;
            this.handle_action(UiAction::CloseTab(i), w, cx)
        },
        UndoEdit => |this, w, cx| this.handle_action(UiAction::Undo, w, cx),
        RedoEdit => |this, w, cx| this.handle_action(UiAction::Redo, w, cx),
        FindInDoc => |this, w, cx| {
            if !this.state.modal_form.search_bar_open {
                this.handle_action(UiAction::ToggleSearchBar, w, cx)
            }
        },
        FindNext => |this, w, cx| this.handle_action(UiAction::NextSearchMatch, w, cx),
        FindPrev => |this, w, cx| this.handle_action(UiAction::PrevSearchMatch, w, cx),
        ZoomInView => |this, w, cx| this.handle_action(UiAction::ZoomIn, w, cx),
        ZoomOutView => |this, w, cx| this.handle_action(UiAction::ZoomOut, w, cx),
        ActualSize => |this, w, cx| this.handle_action(UiAction::ZoomReset, w, cx),
        FitWidthView => |this, w, cx| this.handle_action(UiAction::ZoomFitWidth, w, cx),
        ToggleSidebar => |this, w, cx| this.handle_action(UiAction::ToggleLeftSidebar, w, cx),
        ToggleInspector => |this, w, cx| this.handle_action(UiAction::ToggleRightInspector, w, cx),
        ShowCommands => |this, w, cx| this.handle_action(UiAction::OpenModal(ModalKind::CommandPalette), w, cx),
        ShowShortcuts => |this, w, cx| this.handle_action(UiAction::OpenModal(ModalKind::ShortcutsHelp), w, cx),
        StripSecurity => |this, w, cx| this.handle_action(UiAction::StripAllLocks, w, cx),
        NukeDoc => |this, w, cx| this.handle_action(UiAction::OpenModal(ModalKind::NukeConfirm), w, cx),
        ConvertXfa => |this, w, cx| this.handle_action(UiAction::ExecuteXfaConvert, w, cx),
        FlattenPortfolio => |this, w, cx| this.handle_action(UiAction::ExecuteFlattenPortfolio, w, cx),
        SignDoc => |this, w, cx| {
            let page = this.state.current_tab().map(|t| t.current_page).unwrap_or(0);
            this.handle_action(
                UiAction::OpenModal(ModalKind::SignDocument {
                    target_field: None,
                    target_page: page,
                    target_rect: PdfRect::new(72.0, 72.0, 290.0, 132.0),
                }),
                w,
                cx,
            )
        },
        WatermarkDoc => |this, w, cx| this.handle_action(UiAction::OpenModal(ModalKind::Watermark), w, cx),
        BatesDoc => |this, w, cx| this.handle_action(UiAction::OpenModal(ModalKind::BatesNumbering), w, cx),
        SplitDoc => |this, w, cx| this.handle_action(UiAction::OpenModal(ModalKind::SplitPages), w, cx),
        ApplyRedactions => |this, w, cx| this.handle_action(UiAction::ExecuteApplyRedactions, w, cx),
        MinimizeWindow => |_this, window, _cx| window.minimize_window(),
        NextTab => |this, w, cx| this.cycle_tab(1, w, cx),
        PrevTab => |this, w, cx| this.cycle_tab(-1, w, cx),
        GoTab1 => |this, w, cx| this.go_tab(0, w, cx),
        GoTab2 => |this, w, cx| this.go_tab(1, w, cx),
        GoTab3 => |this, w, cx| this.go_tab(2, w, cx),
        GoTab4 => |this, w, cx| this.go_tab(3, w, cx),
        GoTab5 => |this, w, cx| this.go_tab(4, w, cx),
        GoTab6 => |this, w, cx| this.go_tab(5, w, cx),
        GoTab7 => |this, w, cx| this.go_tab(6, w, cx),
        GoTab8 => |this, w, cx| this.go_tab(7, w, cx),
        GoTab9 => |this, w, cx| this.go_tab(usize::MAX, w, cx),
    }
    root
}

impl AdobeSucksApp {
    /// ⌘1–⌘8 select that tab; ⌘9 (`usize::MAX`) selects the last tab.
    fn go_tab(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.state.tabs.len();
        if n == 0 {
            return;
        }
        self.handle_action(UiAction::SelectTab(i.min(n - 1)), window, cx);
    }

    fn cycle_tab(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.state.tabs.len() as isize;
        if n < 2 {
            return;
        }
        let next = (self.state.active_tab as isize + delta).rem_euclid(n) as usize;
        self.handle_action(UiAction::SelectTab(next), window, cx);
    }

    /// Remove a tab immediately (no prompt) and keep the active index valid.
    pub(crate) fn close_tab_now(&mut self, i: usize) {
        if i >= self.state.tabs.len() {
            return;
        }
        self.state.tabs.remove(i);
        if self.state.active_tab >= self.state.tabs.len() {
            self.state.active_tab = self.state.tabs.len().saturating_sub(1);
        } else if i < self.state.active_tab {
            self.state.active_tab -= 1;
        }
    }

    /// Close a tab, asking Save / Don't Save / Cancel first if it has unsaved changes.
    pub(crate) fn request_close_tab(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.state.tabs.get(i) else { return };
        if !tab.doc.dirty {
            self.close_tab_now(i);
            return;
        }
        let id = tab.id.clone();
        let message = format!("Do you want to save the changes made to “{}”?", tab.title);
        let answers = [
            PromptButton::ok("Save"),
            PromptButton::new("Don't Save"),
            PromptButton::cancel("Cancel"),
        ];
        let rx = window.prompt(
            PromptLevel::Warning,
            &message,
            Some("Your changes will be lost if you don't save them."),
            &answers,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Ok(choice) = rx.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(i) = this.state.tabs.iter().position(|t| t.id == id) else { return };
                match choice {
                    0 => {
                        this.state.active_tab = i;
                        this.handle_action(UiAction::SaveDocument, window, cx);
                        if this.state.tabs.get(i).is_some_and(|t| !t.doc.dirty) {
                            this.close_tab_now(i);
                        }
                    }
                    1 => this.close_tab_now(i),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// True if the app may exit right now; otherwise asks the user and quits on "Discard".
    fn exit_allowed(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let dirty = self.state.tabs.iter().filter(|t| t.doc.dirty).count();
        if dirty == 0 || self.discard_confirmed {
            return true;
        }
        let message = if dirty == 1 {
            "1 document has unsaved changes.".to_string()
        } else {
            format!("{dirty} documents have unsaved changes.")
        };
        let answers = [PromptButton::cancel("Cancel"), PromptButton::new("Discard Changes")];
        let rx = window.prompt(PromptLevel::Warning, &message, Some("Quit anyway and lose those changes?"), &answers, cx);
        cx.spawn_in(window, async move |this, cx| {
            if rx.await == Ok(1) {
                let _ = this.update(cx, |this, _| this.discard_confirmed = true);
                let _ = cx.update(|_, cx| cx.quit());
            }
        })
        .detach();
        false
    }

    /// ⌘Q / app-menu Quit.
    pub(crate) fn quit_guarded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.exit_allowed(window, cx) {
            cx.quit();
        }
    }

    /// Hook the window's close button so unsaved work is never silently lost.
    pub(crate) fn install_close_guard(&self, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| this.exit_allowed(window, cx)).unwrap_or(true)
        });
    }

    /// Files dropped onto the window: queue them in the Combine dialog, else open as tabs.
    #[doc(hidden)]
    pub fn handle_drop(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let (pdfs, others): (Vec<&PathBuf>, Vec<&PathBuf>) = paths.iter().partition(|p| {
            p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        });
        if !others.is_empty() {
            self.toast(ToastKind::Warning, "Only PDF files can be opened", Some(format!("Skipped {} file(s)", others.len())), cx);
        }
        if self.state.active_modal == ModalKind::MergeQueue {
            self.add_merge_paths(pdfs.into_iter().cloned().collect());
        } else {
            for p in pdfs {
                self.open_path(p, cx);
            }
            self.prerender_active(cx);
        }
        cx.notify();
    }

    /// Debounced incremental find: run the search shortly after the last keystroke.
    pub(crate) fn schedule_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_gen += 1;
        let generation = self.search_gen;
        if self.state.modal_form.search_input.trim().is_empty() {
            let q = String::new();
            self.handle_action(UiAction::RunSearch(q), window, cx);
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(160)).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.search_gen == generation && this.state.modal_form.search_bar_open {
                    let q = this.state.modal_form.search_input.clone();
                    this.handle_action(UiAction::RunSearch(q), window, cx);
                }
            });
        })
        .detach();
    }

    /// Wired from the root `on_drop`.
    pub(crate) fn on_external_drop(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        let list: Vec<PathBuf> = paths.paths().to_vec();
        self.handle_drop(&list, cx);
    }
}
