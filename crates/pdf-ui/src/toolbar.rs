use crate::actions_global::{shortcut, tip};
use crate::state::{ActionDispatcher, ModalKind, ToolMode, UiAction, WorkspaceState};
use crate::theme::Theme;
use gpui::{
    AnyElement, AppContext, Context, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use pdf_engine::PdfRect;

/// Every tool in ribbon order, grouped (hairlines separate groups).
const TOOL_GROUPS: &[&[ToolMode]] = &[
    &[ToolMode::Select, ToolMode::Hand],
    &[ToolMode::Highlight, ToolMode::Underline, ToolMode::StrikeOut],
    &[ToolMode::TextBox, ToolMode::StickyNote, ToolMode::Ink, ToolMode::Rectangle],
    &[ToolMode::Redact, ToolMode::SignPlace, ToolMode::FormEdit],
];

/// Window width below which the ribbon starts moving tools into the "More" menu.
/// Horizontal button padding (px); tightened on narrow windows.
static BTN_PAD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(7);
const WIDTH_FULL: f32 = 1160.0;
const WIDTH_MEDIUM: f32 = 1000.0;

fn ribbon_tool_label(tool: ToolMode) -> &'static str {
    match tool {
        ToolMode::StrikeOut => "Strike",
        ToolMode::SignPlace => "Signature",
        _ => tool.label(),
    }
}

fn tool_tip(tool: ToolMode) -> String {
    format!("{}  {}", ribbon_tool_label(tool), tool.shortcut())
}

/// Whether `tool` is shown inline in the ribbon at this window width (else in "More").
fn tool_inline(tool: ToolMode, width: f32) -> bool {
    if width >= WIDTH_FULL {
        return true;
    }
    let medium = matches!(
        tool,
        ToolMode::Select
            | ToolMode::Hand
            | ToolMode::Highlight
            | ToolMode::Underline
            | ToolMode::StrikeOut
            | ToolMode::TextBox
            | ToolMode::StickyNote
            | ToolMode::Redact
    );
    if width >= WIDTH_MEDIUM {
        return medium;
    }
    matches!(
        tool,
        ToolMode::Select | ToolMode::Hand | ToolMode::Highlight | ToolMode::TextBox
    )
}

/// Thin 1px vertical hairline used to separate toolbar clusters.
fn hairline(theme: &Theme) -> AnyElement {
    div()
        .flex_shrink_0()
        .w(px(1.))
        .h(px(14.))
        .mx(px(4.))
        .bg(theme.border_subtle)
        .into_any_element()
}

/// Visual treatment for a ghost button.
#[derive(Clone, Copy)]
struct GhostStyle {
    theme: Theme,
    bg: Hsla,
    hover_bg: Hsla,
    text: Hsla,
    hover_text: Hsla,
    weight: FontWeight,
}

impl GhostStyle {
    /// Fully transparent until hovered.
    fn plain(theme: &Theme, text: Hsla) -> Self {
        Self {
            theme: *theme,
            bg: gpui::transparent_black(),
            hover_bg: theme.bg_hover,
            text,
            hover_text: theme.text_primary,
            weight: FontWeight::NORMAL,
        }
    }

    /// Neutral pressed state (used for the active tool and toggles that are "on").
    fn active(theme: &Theme) -> Self {
        Self {
            theme: *theme,
            bg: theme.bg_active,
            hover_bg: theme.bg_active,
            text: theme.text_primary,
            hover_text: theme.text_primary,
            weight: FontWeight::MEDIUM,
        }
    }

    /// Plain ghost when `active` is false, neutral pressed fill when true.
    fn toggle(theme: &Theme, active: bool) -> Self {
        if active { Self::active(theme) } else { Self::plain(theme, theme.text_secondary) }
    }
}

/// Small tooltip bubble.
struct TextTip {
    text: SharedString,
    theme: Theme,
    /// Optional muted second line (e.g. the containing folder).
    detail: Option<SharedString>,
}

impl Render for TextTip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(5.))
            .bg(self.theme.bg_surface_elevated)
            .border_1()
            .border_color(self.theme.border)
            .shadow_md()
            .text_xs()
            .text_color(self.theme.text_primary)
            .child(self.text.clone())
            .children(
                self.detail
                    .clone()
                    .map(|d| div().text_color(self.theme.text_muted).child(d)),
            )
    }
}

/// Borderless ghost button: transparent -> hover fill, rounded, compact. Disabled buttons are
/// dimmed and inert (no hover, no pointer, no action).
fn button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    style: GhostStyle,
    enabled: bool,
    tooltip: Option<String>,
    action: UiAction,
    dispatch: ActionDispatcher,
) -> gpui::Stateful<gpui::Div> {
    let id: gpui::ElementId = id.into();
    let sel = id.to_string();
    let mut el = div()
        .id(id)
        .debug_selector(move || sel)
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .gap(px(4.))
        .px(px(BTN_PAD.load(std::sync::atomic::Ordering::Relaxed) as f32))
        .h(px(24.))
        .rounded(px(5.))
        .bg(style.bg)
        .text_xs()
        .whitespace_nowrap()
        .font_weight(style.weight)
        .text_color(style.text);
    if enabled {
        el = el
            .cursor_pointer()
            .hover(move |s| s.bg(style.hover_bg).text_color(style.hover_text))
            .on_click(move |_ev, window, cx| dispatch(action.clone(), window, cx));
    } else {
        el = el.opacity(0.4);
    }
    if let Some(text) = tooltip {
        let theme = style.theme;
        el = el.tooltip(move |_, cx| {
            let text = SharedString::from(text.clone());
            cx.new(|_| TextTip { text, theme, detail: None }).into()
        });
    }
    el.child(label.into())
}

/// Small status dot.
fn dot(color: Hsla, size: f32) -> AnyElement {
    div().flex_shrink_0().w(px(size)).h(px(size)).rounded_full().bg(color).into_any_element()
}

/// Render the tab bar, the tool ribbon, and the optional inline search bar.
pub fn render_toolbar(state: &WorkspaceState, dispatch: ActionDispatcher, width: f32) -> AnyElement {
    let theme = state.theme;
    BTN_PAD.store(if width < WIDTH_MEDIUM { 4 } else { 7 }, std::sync::atomic::Ordering::Relaxed);

    let mut container = div()
        .w_full()
        .flex()
        .flex_col()
        .child(render_tab_bar(state, &dispatch, width))
        .child(render_ribbon(state, &dispatch, width));

    if state.modal_form.search_bar_open {
        container = container.child(render_search_bar(state, &theme, &dispatch));
    }

    container.into_any_element()
}

// -----------------------------------------------------------------------------
// Row 1: brand & tab bar
// -----------------------------------------------------------------------------

fn render_brand_mark(theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap(px(6.))
        .pl(px(2.))
        .child(gpui::img(crate::brand::logo_image()).w(px(18.)).h(px(18.)).rounded(px(4.)))
        .child(
            div()
                .text_sm()
                .whitespace_nowrap()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(crate::brand::APP_NAME),
        )
        .into_any_element()
}

fn render_tab_bar(state: &WorkspaceState, dispatch: &ActionDispatcher, width: f32) -> AnyElement {
    let theme = state.theme;

    // Tabs shrink (down to a minimum) and truncate their titles; the + button lives outside
    // the strip so it can never be pushed out of view.
    let mut tab_strip = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.))
        .min_w(px(0.))
        .overflow_hidden();

    for (idx, tab) in state.tabs.iter().enumerate() {
        let is_active = idx == state.active_tab;
        let is_dirty = tab.doc.dirty;
        let group: SharedString = format!("doc-tab-grp-{idx}").into();

        let select_dispatch = dispatch.clone();
        let close_dispatch = dispatch.clone();
        let muted = theme.text_muted;

        // Close slot: "x" (hover) / unsaved dot (when dirty and not hovered).
        let mut close = div()
            .id(("doc-tab-close", idx))
            .debug_selector(move || format!("doc-tab-close-{idx}"))
            .relative()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .w(px(16.))
            .h(px(16.))
            .rounded(px(4.))
            .text_xs()
            .text_color(if is_active && !is_dirty { muted } else { gpui::transparent_black() })
            .group_hover(group.clone(), move |s| s.text_color(muted))
            .hover(move |s| s.bg(theme.bg_active).text_color(theme.text_primary))
            .on_click(move |_ev, window, cx| {
                cx.stop_propagation();
                close_dispatch(UiAction::CloseTab(idx), window, cx);
            })
            .child("×");
        if is_dirty {
            close = close.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .group_hover(group.clone(), |s| s.opacity(0.))
                    .child(dot(theme.text_secondary, 6.)),
            );
        }

        // Hover tooltip: full file name, plus the folder it lives in.
        let tip_name: SharedString = tab
            .path
            .as_deref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| tab.title.to_string())
            .into();
        let tip_dir: Option<SharedString> = tab
            .path
            .as_deref()
            .and_then(|p| p.parent())
            .map(|d| {
                let d = d.display().to_string();
                match std::env::var("HOME") {
                    Ok(h) if !h.is_empty() && d.starts_with(&h) => format!("~{}", &d[h.len()..]),
                    _ => d,
                }
                .into()
            });

        let tab_el = div()
            .id(("doc-tab", idx))
            .tooltip(move |_, cx| {
                let (text, detail) = (tip_name.clone(), tip_dir.clone());
                cx.new(|_| TextTip { text, theme, detail }).into()
            })
            .debug_selector(move || format!("doc-tab-{idx}"))
            .group(group)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .w(px(176.))
            .min_w(px(88.))
            .max_w(px(220.))
            .h(px(26.))
            .pl(px(10.))
            .pr(px(4.))
            .rounded(px(6.))
            .overflow_hidden()
            .bg(if is_active { theme.bg_surface } else { gpui::transparent_black() })
            .border_1()
            .border_color(if is_active { theme.border_subtle } else { gpui::transparent_black() })
            .text_xs()
            .font_weight(if is_active { FontWeight::MEDIUM } else { FontWeight::NORMAL })
            .text_color(if is_active { theme.text_primary } else { theme.text_muted })
            .cursor_pointer()
            .hover(move |s| {
                if is_active { s } else { s.bg(theme.bg_hover).text_color(theme.text_secondary) }
            })
            .on_click(move |_ev, window, cx| select_dispatch(UiAction::SelectTab(idx), window, cx))
            .child(div().flex_1().min_w(px(0.)).truncate().child(tab.title.clone()))
            .child(close);

        tab_strip = tab_strip.child(tab_el);
    }

    let open_btn = button(
        "tab-bar-open-btn",
        "+",
        GhostStyle::plain(&theme, theme.text_muted),
        true,
        Some(tip("Open", "file.open")),
        UiAction::OpenFileDialog,
        dispatch.clone(),
    )
    .w(px(24.))
    .px(px(0.))
    .text_sm();

    // Right side: command palette trigger, appearance, shortcuts.
    let palette_dispatch = dispatch.clone();
    let palette_label = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .child("Commands")
        .child(div().text_color(theme.text_muted).child(shortcut("view.palette")));
    let mut right = div().flex().flex_row().items_center().flex_shrink_0().gap(px(2.)).child(
        div()
            .id("cmd-palette-trigger")
            .debug_selector(|| "cmd-palette-trigger".to_string())
            .flex()
            .flex_row()
            .items_center()
            .h(px(22.))
            .w(px(if width < 1000.0 { 108. } else { 132. }))
            .px(px(8.))
            .mr(px(4.))
            .rounded(px(5.))
            .bg(theme.bg_surface)
            .border_1()
            .border_color(theme.border_subtle)
            .text_xs()
            .text_color(theme.text_secondary)
            .cursor_pointer()
            .hover(move |s| s.border_color(theme.border).text_color(theme.text_primary))
            .tooltip(move |_, cx| {
                let text = SharedString::from("Command palette: run any command by name");
                cx.new(|_| TextTip { text, theme, detail: None }).into()
            })
            .on_click(move |_ev, window, cx| {
                palette_dispatch(UiAction::OpenModal(ModalKind::CommandPalette), window, cx);
            })
            .child(palette_label),
    );
    right = right
        .child(button(
            "theme-toggle-btn",
            if theme.is_dark { "Light" } else { "Dark" },
            GhostStyle::plain(&theme, theme.text_muted),
            true,
            Some(format!("Switch to {} appearance", if theme.is_dark { "light" } else { "dark" })),
            UiAction::ToggleTheme,
            dispatch.clone(),
        ))
        .child(button(
            "shortcuts-help-btn",
            "?",
            GhostStyle::plain(&theme, theme.text_muted),
            true,
            Some("Keyboard shortcuts  ?".to_string()),
            UiAction::OpenModal(ModalKind::ShortcutsHelp),
            dispatch.clone(),
        ));

    div()
        .h(px(32.))
        .w_full()
        .px(px(8.))
        .bg(theme.bg_app)
        .border_b_1()
        .border_color(theme.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .child(render_brand_mark(&theme))
        .child(div().flex_shrink_0().w(px(1.)).h(px(14.)).mx(px(6.)).bg(theme.border_subtle))
        .child(tab_strip)
        .child(open_btn)
        .child(div().flex_1())
        .child(right)
        .into_any_element()
}

// -----------------------------------------------------------------------------
// Row 2: tool ribbon
// -----------------------------------------------------------------------------

fn render_ribbon(state: &WorkspaceState, dispatch: &ActionDispatcher, width: f32) -> AnyElement {
    let theme = state.theme;
    let active_tab = state.current_tab();

    let has_doc = active_tab.is_some();
    let can_undo = active_tab.is_some_and(|t| !t.undo_stack.is_empty());
    let can_redo = active_tab.is_some_and(|t| !t.redo_stack.is_empty());
    let is_dirty = active_tab.is_some_and(|t| t.doc.dirty);
    let is_locked = active_tab.is_some_and(|t| t.security.has_any_restrictions());
    let sign_page = active_tab.map(|t| t.current_page).unwrap_or(0);

    let plain = GhostStyle::plain(&theme, theme.text_secondary);

    let mut save_btn = button(
        "tb-save",
        "Save",
        plain,
        has_doc,
        Some(tip("Save", "file.save")),
        UiAction::SaveDocument,
        dispatch.clone(),
    );
    if is_dirty {
        save_btn = save_btn.child(dot(theme.text_secondary, 5.));
    }

    let left_cluster = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap(px(1.))
        .child(button(
            "tb-sidebar-toggle",
            "Sidebar",
            GhostStyle::toggle(&theme, state.left_sidebar_open),
            true,
            Some(tip("Toggle sidebar", "view.toggle_sidebar")),
            UiAction::ToggleLeftSidebar,
            dispatch.clone(),
        ))
        .child(hairline(&theme))
        .child(button(
            "tb-open",
            "Open",
            plain,
            true,
            Some(tip("Open", "file.open")),
            UiAction::OpenFileDialog,
            dispatch.clone(),
        ))
        .child(save_btn)
        .child(hairline(&theme))
        .child(button(
            "tb-undo",
            "Undo",
            plain,
            can_undo,
            Some(tip("Undo", "edit.undo")),
            UiAction::Undo,
            dispatch.clone(),
        ))
        .child(button(
            "tb-redo",
            "Redo",
            plain,
            can_redo,
            Some(tip("Redo", "edit.redo")),
            UiAction::Redo,
            dispatch.clone(),
        ));

    // Center: annotation / editing tools. Tools that don't fit move to the "More" menu.
    let mut tool_strip = div().flex().flex_row().items_center().flex_shrink_0().gap(px(1.));
    let mut first_group = true;
    let mut overflowed: Vec<ToolMode> = Vec::new();
    for group in TOOL_GROUPS {
        let inline: Vec<ToolMode> = group.iter().copied().filter(|t| tool_inline(*t, width)).collect();
        overflowed.extend(group.iter().copied().filter(|t| !tool_inline(*t, width)));
        if inline.is_empty() {
            continue;
        }
        if !first_group {
            tool_strip = tool_strip.child(hairline(&theme));
        }
        first_group = false;
        for tool in inline {
            tool_strip = tool_strip.child(button(
                ("ribbon-tool", tool as usize),
                ribbon_tool_label(tool),
                GhostStyle::toggle(&theme, state.tool == tool),
                has_doc,
                Some(tool_tip(tool)),
                UiAction::SetTool(tool),
                dispatch.clone(),
            ));
        }
    }

    // Right: Find | Unlock, Nuke, Combine, Sign | More | inspector toggle.
    let unlock_style = GhostStyle::plain(&theme, if is_locked { theme.warning } else { theme.text_secondary });
    let nuke_style = GhostStyle { hover_text: theme.danger, ..plain };

    let mut power_cluster = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap(px(1.))
        .child(button(
            "tb-find-toggle",
            "Find",
            GhostStyle::toggle(&theme, state.modal_form.search_bar_open),
            has_doc,
            Some(tip("Find in document", "edit.find")),
            UiAction::ToggleSearchBar,
            dispatch.clone(),
        ))
        .child(hairline(&theme))
        .child(button(
            "tb-power-unlock",
            "Unlock",
            unlock_style,
            is_locked,
            Some(if is_locked {
                "Strip security restrictions".to_string()
            } else {
                "No restrictions to remove".to_string()
            }),
            UiAction::StripAllLocks,
            dispatch.clone(),
        ))
        .child(button(
            "tb-power-nuke",
            "Nuke",
            nuke_style,
            has_doc,
            Some("Rebuild as a clean PDF".to_string()),
            UiAction::OpenModal(ModalKind::NukeConfirm),
            dispatch.clone(),
        ))
        .child(button(
            "tb-power-merge",
            "Combine",
            plain,
            true,
            Some(tip("Combine PDFs", "power.merge")),
            UiAction::OpenModal(ModalKind::MergeQueue),
            dispatch.clone(),
        ))
        .child(button(
            "tb-power-sign",
            "Sign",
            plain,
            has_doc,
            Some("Digitally sign with a certificate".to_string()),
            UiAction::OpenModal(ModalKind::SignDocument {
                target_field: None,
                target_page: sign_page,
                target_rect: PdfRect::new(72.0, 72.0, 290.0, 132.0),
            }),
            dispatch.clone(),
        ));

    if !overflowed.is_empty() {
        let active_hidden = overflowed.contains(&state.tool);
        power_cluster = power_cluster.child(hairline(&theme)).child(button(
            "tb-more",
            "More",
            GhostStyle::toggle(&theme, state.ribbon_menu_open || active_hidden),
            true,
            Some("More tools".to_string()),
            UiAction::SetRibbonMenu(!state.ribbon_menu_open),
            dispatch.clone(),
        ));
    }
    power_cluster = power_cluster.child(hairline(&theme)).child(button(
        "tb-inspector-toggle",
        "Inspector",
        GhostStyle::toggle(&theme, state.right_inspector_open),
        true,
        Some(tip("Toggle inspector", "view.toggle_inspector")),
        UiAction::ToggleRightInspector,
        dispatch.clone(),
    ));

    div()
        .h(px(34.))
        .w_full()
        .px(px(8.))
        .bg(theme.bg_surface)
        .border_b_1()
        .border_color(theme.border)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.))
        .overflow_hidden()
        .child(left_cluster)
        .child(tool_strip)
        .child(power_cluster)
        .into_any_element()
}

/// The ribbon "More" dropdown (rendered at the window root so the ribbon can't clip it).
pub fn render_ribbon_menu(state: &WorkspaceState, dispatch: ActionDispatcher, width: f32) -> Option<AnyElement> {
    if !state.ribbon_menu_open {
        return None;
    }
    let theme = state.theme;
    let has_doc = state.current_tab().is_some();
    let close = dispatch.clone();

    let mut menu = div()
        .id("ribbon-more-menu")
        .absolute()
        .top(px(68.))
        .right(px(40.))
        .w(px(200.))
        .py(px(4.))
        .rounded(px(8.))
        .bg(theme.bg_surface_elevated)
        .border_1()
        .border_color(theme.border)
        .shadow_lg()
        .flex()
        .flex_col()
        .on_click(|_, _, cx| cx.stop_propagation());

    for group in TOOL_GROUPS {
        for &tool in group.iter().filter(|t| !tool_inline(**t, width)) {
            let d = dispatch.clone();
            let active = state.tool == tool;
            let mut row = div()
                .id(("more-tool", tool as usize))
                .debug_selector(move || format!("more-tool-{}", tool as usize))
                .mx(px(4.))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(5.))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .text_xs()
                .text_color(if has_doc { theme.text_primary } else { theme.text_muted })
                .child(
                    div()
                        .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                        .child(ribbon_tool_label(tool)),
                )
                .child(div().text_color(theme.text_muted).child(tool.shortcut()));
            if has_doc {
                row = row
                    .cursor_pointer()
                    .hover(move |s| s.bg(theme.bg_hover))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        d(UiAction::SetTool(tool), window, cx);
                        d(UiAction::SetRibbonMenu(false), window, cx);
                    });
            } else {
                row = row.opacity(0.4);
            }
            menu = menu.child(row);
        }
    }

    Some(
        div()
            .id("ribbon-menu-backdrop")
            .absolute()
            .inset_0()
            .on_click(move |_, window, cx| close(UiAction::SetRibbonMenu(false), window, cx))
            .child(menu)
            .into_any_element(),
    )
}

// -----------------------------------------------------------------------------
// Row 3: Inline search bar
// -----------------------------------------------------------------------------

fn render_search_bar(
    state: &WorkspaceState,
    theme: &Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let active_tab = state.current_tab();
    let query = &state.modal_form.search_input;
    let pending = active_tab.is_some_and(|t| t.search_query != *query);
    let match_label = match active_tab {
        _ if query.trim().is_empty() => String::new(),
        _ if pending => "Searching…".to_string(),
        Some(tab) if !tab.search_matches.is_empty() => {
            let current = (tab.active_match_index + 1).min(tab.search_matches.len());
            format!("{current} of {}", tab.search_matches.len())
        }
        Some(_) => "No results".to_string(),
        None => String::new(),
    };

    let has_matches = active_tab.is_some_and(|t| !t.search_matches.is_empty());
    let query_field = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .w(px(300.))
        .h(px(22.))
        .px(px(8.))
        .rounded_md()
        .bg(theme.bg_app)
        .border_1()
        .border_color(theme.border)
        .text_xs()
                .child(
            div()
                .flex_1()
                .truncate()
                .text_color(if query.is_empty() {
                    theme.text_muted
                } else {
                    theme.text_primary
                })
                .child(if query.is_empty() {
                    "Find in document".to_string()
                } else {
                    format!("{query}▏")
                }),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_color(theme.text_muted)
                .child(match_label),
        );

    div()
        .h(px(30.))
        .w_full()
        .px(px(10.))
        .bg(theme.bg_surface)
        .border_b_1()
        .border_color(theme.border)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .child(query_field)
        .child(button(
            "search-prev-btn",
            "Previous",
            GhostStyle::plain(theme, theme.text_secondary),
            has_matches,
            Some(tip("Previous match", "edit.find_prev")),
            UiAction::PrevSearchMatch,
            dispatch.clone(),
        ))
        .child(button(
            "search-next-btn",
            "Next",
            GhostStyle::plain(theme, theme.text_secondary),
            has_matches,
            Some(tip("Next match", "edit.find_next")),
            UiAction::NextSearchMatch,
            dispatch.clone(),
        ))
        .child(div().flex_1())
        .child(button(
            "search-close-btn",
            "Done",
            GhostStyle::plain(theme, theme.text_secondary),
            true,
            Some("Close find  Esc".to_string()),
            UiAction::ToggleSearchBar,
            dispatch.clone(),
        ))
        .into_any_element()
}

// -----------------------------------------------------------------------------
// Slim contextual smart banners
// -----------------------------------------------------------------------------

struct BannerSpec {
    id: &'static str,
    message: String,
    action_label: &'static str,
    action: UiAction,
    dismiss_key: &'static str,
    dismiss_id: &'static str,
}

fn render_banner(spec: BannerSpec, theme: &Theme, dispatch: &ActionDispatcher) -> AnyElement {
    let action_dispatch = dispatch.clone();
    let dismiss_dispatch = dispatch.clone();
    let action = spec.action;
    let hover_bg = theme.bg_hover;
    let dismiss_action = UiAction::DismissBanner(spec.dismiss_key.to_string());

    div()
        .h(px(28.))
        .w_full()
        .px_3()
        .bg(theme.bg_surface)
        .border_b_1()
        .border_color(theme.border)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_xs()
                .text_color(theme.text_secondary)
                .child(spec.message),
        )
        .child(
            div()
                .id(spec.id)
                .flex_shrink_0()
                .px(px(8.))
                .py(px(1.))
                .rounded_md()
                .bg(theme.bg_surface)
                .border_1()
                .border_color(theme.border)
                .text_xs()
                .whitespace_nowrap()
                .text_color(theme.text_primary)
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(move |_ev, window, cx| {
                    action_dispatch(action.clone(), window, cx);
                })
                .child(spec.action_label),
        )
        .child(button(
            spec.dismiss_id,
            "×",
            GhostStyle::plain(theme, theme.text_muted),
            true,
            Some("Dismiss".to_string()),
            dismiss_action,
            dismiss_dispatch,
        ))
        .into_any_element()
}

/// Render dismissible 1-click contextual smart banners for Security Locks, XFA XML, and PDF Portfolios.
pub fn render_smart_banners(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let Some(tab) = state.current_tab() else {
        return div().into_any_element();
    };

    let theme = state.theme;
    let mut specs: Vec<BannerSpec> = Vec::new();

    if tab.security.has_any_restrictions() && !tab.dismissed_lock_banner {
        let mut reasons: Vec<String> = Vec::new();
        if tab.security.is_encrypted || tab.security.has_owner_restrictions {
            reasons.push("owner encryption".to_string());
        }
        if tab.security.has_doc_mdp_lock {
            reasons.push("DocMDP lock".to_string());
        }
        if tab.security.has_usage_rights_drm {
            reasons.push("usage rights".to_string());
        }
        if tab.security.has_field_mdp_locks {
            reasons.push("field locks".to_string());
        }
        if !tab.security.locked_signature_fields.is_empty() {
            reasons.push(format!(
                "{} locked sig field(s)",
                tab.security.locked_signature_fields.len()
            ));
        }
        if tab.security.readonly_form_fields > 0 {
            reasons.push(format!(
                "{} read-only field(s)",
                tab.security.readonly_form_fields
            ));
        }
        let message = if reasons.is_empty() {
            "restrictions active".to_string()
        } else {
            reasons.join(", ")
        };
        let message = format!("This document has restrictions: {message}.");
        specs.push(BannerSpec {
            id: "banner-strip-locks-btn",
            message,
            action_label: "Strip Security",
            action: UiAction::StripAllLocks,
            dismiss_key: "lock",
            dismiss_id: "banner-dismiss-lock",
        });
    }

    if tab.xfa.is_xfa && !tab.dismissed_xfa_banner {
        specs.push(BannerSpec {
            id: "banner-convert-xfa-btn",
            message: format!(
                "This is an XFA form ({} fields) that most viewers can't open.",
                tab.xfa.field_count
            ),
            action_label: "Convert XFA",
            action: UiAction::ExecuteXfaConvert,
            dismiss_key: "xfa",
            dismiss_id: "banner-dismiss-xfa",
        });
    }

    if tab.portfolio.is_portfolio && !tab.dismissed_portfolio_banner {
        specs.push(BannerSpec {
            id: "banner-flatten-portfolio-btn",
            message: format!(
                "This is a PDF Portfolio with {} embedded files.",
                tab.portfolio.embedded_files.len()
            ),
            action_label: "Flatten Portfolio",
            action: UiAction::ExecuteFlattenPortfolio,
            dismiss_key: "portfolio",
            dismiss_id: "banner-dismiss-portfolio",
        });
    }

    if specs.is_empty() {
        return div().into_any_element();
    }

    let mut banners = div().w_full().flex().flex_col();
    for spec in specs {
        banners = banners.child(render_banner(spec, &theme, &dispatch));
    }
    banners.into_any_element()
}
