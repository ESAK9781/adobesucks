use crate::state::{
    ActionDispatcher, ModalKind, ReadingMode, ToolMode, UiAction, ViewMode, WorkspaceState,
};
use gpui::{
    AnyElement, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use pdf_engine::PdfRect;

/// Primary compact tools shown in the Acrobat-familiar center tool strip.
const RIBBON_TOOLS: &[ToolMode] = &[
    ToolMode::Select,
    ToolMode::Hand,
    ToolMode::Highlight,
    ToolMode::TextBox,
    ToolMode::StickyNote,
    ToolMode::Redact,
    ToolMode::SignPlace,
    ToolMode::FormEdit,
];

fn next_view_mode(mode: ViewMode) -> ViewMode {
    match mode {
        ViewMode::Continuous => ViewMode::SinglePage,
        ViewMode::SinglePage => ViewMode::FacingTwoUp,
        ViewMode::FacingTwoUp => ViewMode::Continuous,
    }
}

fn view_mode_label(mode: ViewMode) -> &'static str {
    match mode {
        ViewMode::Continuous => "Scroll",
        ViewMode::SinglePage => "Page",
        ViewMode::FacingTwoUp => "2-Up",
    }
}

fn next_reading_mode(mode: ReadingMode) -> ReadingMode {
    match mode {
        ReadingMode::Normal => ReadingMode::Sepia,
        ReadingMode::Sepia => ReadingMode::NightInvert,
        ReadingMode::NightInvert => ReadingMode::Normal,
    }
}

fn reading_mode_label(mode: ReadingMode) -> &'static str {
    match mode {
        ReadingMode::Normal => "Day",
        ReadingMode::Sepia => "Sepia",
        ReadingMode::NightInvert => "Night",
    }
}

fn compact_tool_label(tool: ToolMode) -> &'static str {
    match tool {
        ToolMode::Select => "Select",
        ToolMode::Hand => "Hand",
        ToolMode::Highlight => "Hi",
        ToolMode::TextBox => "Text",
        ToolMode::StickyNote => "Note",
        ToolMode::Redact => "Redact",
        ToolMode::SignPlace => "Sign",
        ToolMode::FormEdit => "Form",
        _ => tool.label(),
    }
}

fn compact_pill(
    id: impl Into<gpui::ElementId>,
    label: impl Into<String>,
    active: bool,
    bg: Hsla,
    hover_bg: Hsla,
    border: Hsla,
    text: Hsla,
    action: UiAction,
    dispatch: ActionDispatcher,
) -> AnyElement {
    let label_str = label.into();
    div()
        .id(id)
        .px_1p5()
        .py(px(3.))
        .rounded(px(5.))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_xs()
        .whitespace_nowrap()
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(text)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(move |_ev, window, cx| {
            dispatch(action.clone(), window, cx);
        })
        .child(label_str)
        .into_any_element()
}

fn stepper_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<String>,
    hover_bg: Hsla,
    text: Hsla,
    action: UiAction,
    dispatch: ActionDispatcher,
) -> AnyElement {
    let label_str = label.into();
    div()
        .id(id)
        .px_1()
        .py(px(2.))
        .rounded(px(4.))
        .text_xs()
        .whitespace_nowrap()
        .font_weight(FontWeight::MEDIUM)
        .text_color(text)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(move |_ev, window, cx| {
            dispatch(action.clone(), window, cx);
        })
        .child(label_str)
        .into_any_element()
}

fn pill_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<String>,
    active: bool,
    bg: Hsla,
    hover_bg: Hsla,
    border: Hsla,
    text: Hsla,
    action: UiAction,
    dispatch: ActionDispatcher,
) -> AnyElement {
    let label_str = label.into();
    div()
        .id(id)
        .px(px(8.))
        .py(px(4.))
        .rounded(px(6.))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_xs()
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(text)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(move |_ev, window, cx| {
            dispatch(action.clone(), window, cx);
        })
        .child(label_str)
        .into_any_element()
}

/// Render the multi-tab bar, compact Acrobat-familiar tool ribbon, and optional inline search bar.
pub fn render_toolbar(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let active_tab = state.current_tab();

    // -------------------------------------------------------------------------
    // Row 1: Document Tab Bar
    // -------------------------------------------------------------------------
    let mut tab_strip = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .flex_1()
        .overflow_hidden();

    // App wordmark pill
    tab_strip = tab_strip.child(
        div()
            .px(px(9.))
            .py(px(3.))
            .mr(px(4.))
            .rounded(px(6.))
            .bg(theme.accent_soft)
            .border_1()
            .border_color(theme.accent)
            .text_xs()
            .font_weight(FontWeight::BOLD)
            .text_color(theme.accent)
            .child("UnbindPDF"),
    );

    // Open document tabs
    for (idx, tab) in state.tabs.iter().enumerate() {
        let is_active = idx == state.active_tab;
        let has_lock = tab.security.has_any_restrictions();
        let has_xfa_or_portfolio = tab.xfa.is_xfa || tab.portfolio.is_portfolio;
        let is_dirty = tab.doc.dirty;

        let select_dispatch = dispatch.clone();
        let close_dispatch = dispatch.clone();

        let mut tab_el = div()
            .id(("doc-tab", idx))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .h(px(26.))
            .px(px(9.))
            .rounded(px(6.))
            .border_1()
            .border_color(if is_active {
                theme.border
            } else {
                theme.border_subtle
            })
            .bg(if is_active {
                theme.bg_surface
            } else {
                theme.bg_app
            })
            .text_xs()
            .font_weight(if is_active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
            .text_color(if is_active {
                theme.text_primary
            } else {
                theme.text_secondary
            })
            .cursor_pointer()
            .hover(move |s| {
                s.bg(if is_active {
                    theme.bg_surface
                } else {
                    theme.bg_hover
                })
            })
            .on_click(move |_ev, window, cx| {
                select_dispatch(UiAction::SelectTab(idx), window, cx);
            });

        // Status dot: red if locked, amber if XFA/portfolio
        if has_lock {
            tab_el = tab_el.child(div().w(px(6.)).h(px(6.)).rounded_full().bg(theme.danger));
        } else if has_xfa_or_portfolio {
            tab_el = tab_el.child(div().w(px(6.)).h(px(6.)).rounded_full().bg(theme.warning));
        }

        // Filename
        tab_el = tab_el.child(div().max_w(px(160.)).truncate().child(tab.title.clone()));

        // Dirty indicator dot
        if is_dirty {
            tab_el = tab_el.child(
                div()
                    .text_color(theme.accent)
                    .font_weight(FontWeight::BOLD)
                    .child("•"),
            );
        }

        // Close × button
        tab_el = tab_el.child(
            div()
                .id(("doc-tab-close", idx))
                .px(px(3.))
                .rounded(px(4.))
                .text_xs()
                .text_color(theme.text_muted)
                .hover(move |s| s.bg(theme.bg_active).text_color(theme.text_primary))
                .on_click(move |_ev, window, cx| {
                    cx.stop_propagation();
                    close_dispatch(UiAction::CloseTab(idx), window, cx);
                })
                .child("×"),
        );

        tab_strip = tab_strip.child(tab_el);
    }

    // '+' Open button
    let open_tab_dispatch = dispatch.clone();
    tab_strip = tab_strip.child(
        div()
            .id("tab-bar-open-btn")
            .w(px(24.))
            .h(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .bg(theme.bg_surface)
            .border_1()
            .border_color(theme.border_subtle)
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.text_secondary)
            .cursor_pointer()
            .hover(move |s| s.bg(theme.bg_hover).text_color(theme.text_primary))
            .on_click(move |_ev, window, cx| {
                open_tab_dispatch(UiAction::OpenFileDialog, window, cx);
            })
            .child("+"),
    );

    // Right side of Row 1: Command Palette trigger, Theme toggle, Shortcuts '?'
    let palette_dispatch = dispatch.clone();
    let theme_dispatch = dispatch.clone();
    let help_dispatch = dispatch.clone();

    let tab_bar_right = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .id("cmd-palette-trigger")
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .h(px(24.))
                .px(px(10.))
                .rounded(px(6.))
                .bg(theme.bg_surface)
                .border_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(theme.text_muted)
                .cursor_pointer()
                .hover(move |s| s.bg(theme.bg_hover).text_color(theme.text_primary))
                .on_click(move |_ev, window, cx| {
                    palette_dispatch(UiAction::OpenModal(ModalKind::CommandPalette), window, cx);
                })
                .child(
                    div()
                        .px(px(4.))
                        .py(px(1.))
                        .rounded(px(3.))
                        .bg(theme.badge_bg)
                        .text_color(theme.text_secondary)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("⌘K"),
                )
                .child("Search commands..."),
        )
        .child(pill_button(
            "theme-toggle-btn",
            if theme.is_dark { "Light" } else { "Dark" },
            false,
            theme.bg_surface,
            theme.bg_hover,
            theme.border_subtle,
            theme.text_secondary,
            UiAction::ToggleTheme,
            theme_dispatch,
        ))
        .child(
            div()
                .id("shortcuts-help-btn")
                .w(px(24.))
                .h(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .bg(theme.bg_surface)
                .border_1()
                .border_color(theme.border_subtle)
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .text_color(theme.text_secondary)
                .cursor_pointer()
                .hover(move |s| s.bg(theme.bg_hover).text_color(theme.text_primary))
                .on_click(move |_ev, window, cx| {
                    help_dispatch(UiAction::OpenModal(ModalKind::ShortcutsHelp), window, cx);
                })
                .child("?"),
        );

    let row1 = div()
        .h(px(34.))
        .w_full()
        .px(px(8.))
        .bg(theme.bg_app)
        .border_b_1()
        .border_color(theme.border)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(tab_strip)
        .child(tab_bar_right);

    // -------------------------------------------------------------------------
    // Row 2: Compact Action & Tool Ribbon
    // -------------------------------------------------------------------------
    let can_undo = active_tab
        .map(|t| !t.undo_stack.is_empty())
        .unwrap_or(false);
    let can_redo = active_tab
        .map(|t| !t.redo_stack.is_empty())
        .unwrap_or(false);
    let is_dirty = active_tab.map(|t| t.doc.dirty).unwrap_or(false);
    let is_locked = active_tab
        .map(|t| t.security.has_any_restrictions())
        .unwrap_or(false);

    // Left cluster: Sidebar toggle, Open, Save, Undo/Redo
    let left_cluster = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap_1()
        .child(compact_pill(
            "tb-sidebar-toggle",
            "◧",
            state.left_sidebar_open,
            if state.left_sidebar_open {
                theme.accent_soft
            } else {
                theme.bg_surface_elevated
            },
            theme.bg_hover,
            if state.left_sidebar_open {
                theme.accent
            } else {
                theme.border_subtle
            },
            if state.left_sidebar_open {
                theme.accent
            } else {
                theme.text_secondary
            },
            UiAction::ToggleLeftSidebar,
            dispatch.clone(),
        ))
        .child(compact_pill(
            "tb-open",
            "Open",
            false,
            theme.bg_surface_elevated,
            theme.bg_hover,
            theme.border_subtle,
            theme.text_primary,
            UiAction::OpenFileDialog,
            dispatch.clone(),
        ))
        .child(compact_pill(
            "tb-save",
            "Save",
            is_dirty,
            if is_dirty {
                theme.accent_soft
            } else {
                theme.bg_surface_elevated
            },
            theme.bg_hover,
            if is_dirty {
                theme.accent
            } else {
                theme.border_subtle
            },
            if is_dirty {
                theme.accent
            } else {
                theme.text_primary
            },
            UiAction::SaveDocument,
            dispatch.clone(),
        ))
        .child(compact_pill(
            "tb-undo",
            "↶",
            false,
            theme.bg_surface_elevated,
            theme.bg_hover,
            theme.border_subtle,
            if can_undo {
                theme.text_primary
            } else {
                theme.text_muted
            },
            UiAction::Undo,
            dispatch.clone(),
        ))
        .child(compact_pill(
            "tb-redo",
            "↷",
            false,
            theme.bg_surface_elevated,
            theme.bg_hover,
            theme.border_subtle,
            if can_redo {
                theme.text_primary
            } else {
                theme.text_muted
            },
            UiAction::Redo,
            dispatch.clone(),
        ));

    // Center Tool Strip: Select (V), Hand (P), Hi (H), Text (T), Note (N), Redact (R), Sign (S), Form (F)
    let mut tool_strip = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap_0p5()
        .px_1()
        .py(px(2.))
        .rounded(px(7.))
        .bg(theme.bg_app)
        .border_1()
        .border_color(theme.border_subtle);

    for (idx, &tool) in RIBBON_TOOLS.iter().enumerate() {
        let is_active = state.tool == tool;
        let tool_dispatch = dispatch.clone();
        tool_strip = tool_strip.child(
            div()
                .id(("ribbon-tool", idx))
                .flex()
                .flex_row()
                .items_center()
                .gap_0p5()
                .px_1p5()
                .py(px(2.))
                .rounded(px(5.))
                .bg(if is_active {
                    theme.accent_soft
                } else {
                    theme.bg_app
                })
                .border_1()
                .border_color(if is_active {
                    theme.accent
                } else {
                    theme.bg_app
                })
                .text_xs()
                .whitespace_nowrap()
                .font_weight(if is_active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if is_active {
                    theme.accent
                } else {
                    theme.text_secondary
                })
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(if is_active {
                        theme.accent_soft
                    } else {
                        theme.bg_hover
                    })
                })
                .on_click(move |_ev, window, cx| {
                    tool_dispatch(UiAction::SetTool(tool), window, cx);
                })
                .child(compact_tool_label(tool))
                .child(
                    div()
                        .px(px(3.))
                        .py(px(0.5))
                        .rounded(px(3.))
                        .bg(if is_active {
                            theme.accent
                        } else {
                            theme.badge_bg
                        })
                        .text_color(if is_active {
                            theme.bg_surface
                        } else {
                            theme.text_muted
                        })
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .child(tool.shortcut()),
                ),
        );
    }

    // Right-center Navigation & Zoom
    let page_count = active_tab.map(|t| t.page_infos.len()).unwrap_or(0);
    let current_page_num = active_tab
        .map(|t| {
            if page_count == 0 {
                0
            } else {
                t.current_page + 1
            }
        })
        .unwrap_or(0);
    let zoom_pct = active_tab
        .map(|t| (t.zoom * 100.0).round() as i32)
        .unwrap_or(100);
    let view_mode = active_tab
        .map(|t| t.view_mode)
        .unwrap_or(ViewMode::Continuous);

    let nav_zoom_cluster = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap_1()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_0p5()
                .px_0p5()
                .py(px(1.))
                .rounded(px(5.))
                .bg(theme.bg_surface_elevated)
                .border_1()
                .border_color(theme.border_subtle)
                .child(stepper_button(
                    "tb-prev-page",
                    "<",
                    theme.bg_hover,
                    theme.text_secondary,
                    UiAction::PrevPage,
                    dispatch.clone(),
                ))
                .child(
                    div()
                        .px(px(2.))
                        .text_xs()
                        .whitespace_nowrap()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .child(format!("{current_page_num}/{page_count}")),
                )
                .child(stepper_button(
                    "tb-next-page",
                    ">",
                    theme.bg_hover,
                    theme.text_secondary,
                    UiAction::NextPage,
                    dispatch.clone(),
                )),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_0p5()
                .px_0p5()
                .py(px(1.))
                .rounded(px(5.))
                .bg(theme.bg_surface_elevated)
                .border_1()
                .border_color(theme.border_subtle)
                .child(stepper_button(
                    "tb-zoom-out",
                    "-",
                    theme.bg_hover,
                    theme.text_secondary,
                    UiAction::ZoomOut,
                    dispatch.clone(),
                ))
                .child(stepper_button(
                    "tb-zoom-reset",
                    format!("{zoom_pct}%"),
                    theme.bg_hover,
                    theme.text_primary,
                    UiAction::ZoomReset,
                    dispatch.clone(),
                ))
                .child(stepper_button(
                    "tb-zoom-in",
                    "+",
                    theme.bg_hover,
                    theme.text_secondary,
                    UiAction::ZoomIn,
                    dispatch.clone(),
                )),
        )
        .child(compact_pill(
            "tb-zoom-fit",
            "Fit",
            false,
            theme.bg_surface_elevated,
            theme.bg_hover,
            theme.border_subtle,
            theme.text_secondary,
            UiAction::ZoomFitWidth,
            dispatch.clone(),
        ))
        .child(compact_pill(
            "tb-view-mode",
            view_mode_label(view_mode),
            false,
            theme.bg_surface_elevated,
            theme.bg_hover,
            theme.border_subtle,
            theme.text_secondary,
            UiAction::SetViewMode(next_view_mode(view_mode)),
            dispatch.clone(),
        ))
        .child(compact_pill(
            "tb-reading-mode",
            reading_mode_label(state.reading_mode),
            state.reading_mode != ReadingMode::Normal,
            if state.reading_mode != ReadingMode::Normal {
                theme.accent_soft
            } else {
                theme.bg_surface_elevated
            },
            theme.bg_hover,
            if state.reading_mode != ReadingMode::Normal {
                theme.accent
            } else {
                theme.border_subtle
            },
            if state.reading_mode != ReadingMode::Normal {
                theme.accent
            } else {
                theme.text_secondary
            },
            UiAction::SetReadingMode(next_reading_mode(state.reading_mode)),
            dispatch.clone(),
        ))
        .child(compact_pill(
            "tb-find-toggle",
            "⌘F",
            state.modal_form.search_bar_open,
            if state.modal_form.search_bar_open {
                theme.accent_soft
            } else {
                theme.bg_surface_elevated
            },
            theme.bg_hover,
            if state.modal_form.search_bar_open {
                theme.accent
            } else {
                theme.border_subtle
            },
            if state.modal_form.search_bar_open {
                theme.accent
            } else {
                theme.text_secondary
            },
            UiAction::ToggleSearchBar,
            dispatch.clone(),
        ));

    // Far-right Power Actions: Unlock, Nuke (crimson), Merge, Sign, Inspector toggle
    let sign_page = active_tab.map(|t| t.current_page).unwrap_or(0);
    let nuke_dispatch = dispatch.clone();
    let power_cluster = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap_1()
        .child(compact_pill(
            "tb-power-unlock",
            "Unlock",
            is_locked,
            if is_locked {
                theme.warning_soft
            } else {
                theme.bg_surface_elevated
            },
            theme.bg_hover,
            if is_locked {
                theme.warning
            } else {
                theme.border
            },
            if is_locked {
                theme.warning
            } else {
                theme.text_primary
            },
            UiAction::StripAllLocks,
            dispatch.clone(),
        ))
        .child(
            div()
                .id("tb-power-nuke")
                .px_1p5()
                .py(px(3.))
                .rounded(px(5.))
                .bg(theme.danger_soft)
                .border_1()
                .border_color(theme.danger)
                .text_xs()
                .whitespace_nowrap()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.danger)
                .cursor_pointer()
                .hover(move |s| s.bg(theme.danger).text_color(theme.bg_surface))
                .on_click(move |_ev, window, cx| {
                    nuke_dispatch(UiAction::OpenModal(ModalKind::NukeConfirm), window, cx);
                })
                .child("Nuke"),
        )
        .child(compact_pill(
            "tb-power-merge",
            "Merge",
            false,
            theme.bg_surface_elevated,
            theme.bg_hover,
            theme.border,
            theme.text_primary,
            UiAction::OpenModal(ModalKind::MergeQueue),
            dispatch.clone(),
        ))
        .child(compact_pill(
            "tb-power-sign",
            "Sign",
            true,
            theme.accent_soft,
            theme.bg_hover,
            theme.accent,
            theme.accent,
            UiAction::OpenModal(ModalKind::SignDocument {
                target_field: None,
                target_page: sign_page,
                target_rect: PdfRect::new(72.0, 72.0, 290.0, 132.0),
            }),
            dispatch.clone(),
        ))
        .child(compact_pill(
            "tb-inspector-toggle",
            "◨",
            state.right_inspector_open,
            if state.right_inspector_open {
                theme.accent_soft
            } else {
                theme.bg_surface_elevated
            },
            theme.bg_hover,
            if state.right_inspector_open {
                theme.accent
            } else {
                theme.border_subtle
            },
            if state.right_inspector_open {
                theme.accent
            } else {
                theme.text_secondary
            },
            UiAction::ToggleRightInspector,
            dispatch.clone(),
        ));

    let row2 = div()
        .h(px(38.))
        .w_full()
        .px_2()
        .bg(theme.bg_surface)
        .border_b_1()
        .border_color(theme.border)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_1()
        .overflow_hidden()
        .child(left_cluster)
        .child(tool_strip)
        .child(nav_zoom_cluster)
        .child(power_cluster);

    let mut container = div().w_full().flex().flex_col().child(row1).child(row2);

    // -------------------------------------------------------------------------
    // Optional Row 3: Inline Search Bar
    // -------------------------------------------------------------------------
    if state.modal_form.search_bar_open {
        let query = &state.modal_form.search_input;
        let match_label = match active_tab {
            Some(tab) if !tab.search_matches.is_empty() => {
                let current = (tab.active_match_index + 1).min(tab.search_matches.len());
                format!("{current} / {}", tab.search_matches.len())
            }
            Some(_) if !query.is_empty() => "No matches".to_string(),
            _ => "Type to search...".to_string(),
        };

        let search_row = div()
            .h(px(34.))
            .w_full()
            .px(px(12.))
            .bg(theme.bg_surface_elevated)
            .border_b_1()
            .border_color(theme.border)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_secondary)
                            .child("Find:"),
                    )
                    .child(
                        div()
                            .w(px(280.))
                            .h(px(24.))
                            .px(px(8.))
                            .rounded(px(5.))
                            .bg(theme.bg_app)
                            .border_1()
                            .border_color(theme.accent)
                            .flex()
                            .flex_row()
                            .items_center()
                            .text_xs()
                            .text_color(if query.is_empty() {
                                theme.text_muted
                            } else {
                                theme.text_primary
                            })
                            .child(if query.is_empty() {
                                "Search text in document...".to_string()
                            } else {
                                format!("{query}|")
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_muted)
                            .child(match_label),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .child(pill_button(
                        "search-prev-btn",
                        "Prev",
                        false,
                        theme.bg_surface,
                        theme.bg_hover,
                        theme.border_subtle,
                        theme.text_primary,
                        UiAction::PrevSearchMatch,
                        dispatch.clone(),
                    ))
                    .child(pill_button(
                        "search-next-btn",
                        "Next",
                        false,
                        theme.bg_surface,
                        theme.bg_hover,
                        theme.border_subtle,
                        theme.text_primary,
                        UiAction::NextSearchMatch,
                        dispatch.clone(),
                    ))
                    .child(pill_button(
                        "search-close-btn",
                        "Close (Esc)",
                        false,
                        theme.bg_surface,
                        theme.bg_hover,
                        theme.border_subtle,
                        theme.text_secondary,
                        UiAction::ToggleSearchBar,
                        dispatch.clone(),
                    )),
            );

        container = container.child(search_row);
    }

    container.into_any_element()
}

/// Render dismissible 1-click contextual smart banners for Security Locks, XFA XML, and PDF Portfolios.
pub fn render_smart_banners(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let Some(tab) = state.current_tab() else {
        return div().into_any_element();
    };

    let theme = state.theme;
    let mut banners = div().w_full().flex().flex_col();
    let mut any_banner = false;

    // 1. Security Lock Banner
    if tab.security.has_any_restrictions() && !tab.dismissed_lock_banner {
        any_banner = true;
        let mut reasons: Vec<String> = Vec::new();
        if tab.security.is_encrypted || tab.security.has_owner_restrictions {
            reasons.push("Owner encryption".to_string());
        }
        if tab.security.has_doc_mdp_lock {
            reasons.push("DocMDP lock".to_string());
        }
        if tab.security.has_usage_rights_drm {
            reasons.push("UR3 DRM".to_string());
        }
        if tab.security.has_field_mdp_locks {
            reasons.push("FieldMDP locks".to_string());
        }
        if !tab.security.locked_signature_fields.is_empty() {
            reasons.push(format!(
                "{} locked sig field(s)",
                tab.security.locked_signature_fields.len()
            ));
        }
        if tab.security.readonly_form_fields > 0 {
            reasons.push(format!(
                "{} ReadOnly field(s)",
                tab.security.readonly_form_fields
            ));
        }
        let detail = if reasons.is_empty() {
            "Document restrictions active".to_string()
        } else {
            reasons.join(" · ")
        };

        let strip_dispatch = dispatch.clone();
        let dismiss_dispatch = dispatch.clone();

        banners = banners.child(
            div()
                .w_full()
                .px(px(12.))
                .py(px(7.))
                .bg(theme.danger_soft)
                .border_b_1()
                .border_color(theme.danger)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(4.))
                                .bg(theme.danger)
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.bg_surface)
                                .child("LOCKED"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child(format!("Security restrictions detected: {detail}")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .id("banner-strip-locks-btn")
                                .px(px(10.))
                                .py(px(4.))
                                .rounded(px(6.))
                                .bg(theme.danger)
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.bg_surface)
                                .cursor_pointer()
                                .on_click(move |_ev, window, cx| {
                                    strip_dispatch(UiAction::StripAllLocks, window, cx);
                                })
                                .child("Strip All Locks Now"),
                        )
                        .child(pill_button(
                            "banner-dismiss-lock",
                            "Dismiss",
                            false,
                            theme.bg_surface,
                            theme.bg_hover,
                            theme.border_subtle,
                            theme.text_secondary,
                            UiAction::DismissBanner("lock".to_string()),
                            dismiss_dispatch,
                        )),
                ),
        );
    }

    // 2. XFA XML Banner
    if tab.xfa.is_xfa && !tab.dismissed_xfa_banner {
        any_banner = true;
        let xfa_dispatch = dispatch.clone();
        let dismiss_dispatch = dispatch.clone();

        banners = banners.child(
            div()
                .w_full()
                .px(px(12.))
                .py(px(7.))
                .bg(theme.warning_soft)
                .border_b_1()
                .border_color(theme.warning)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(4.))
                                .bg(theme.warning)
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.bg_app)
                                .child("XFA XML"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child(format!(
                                    "Adobe XFA XML form detected ({} fields) — convert to a clean standard PDF",
                                    tab.xfa.field_count
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .id("banner-convert-xfa-btn")
                                .px(px(10.))
                                .py(px(4.))
                                .rounded(px(6.))
                                .bg(theme.warning)
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.bg_app)
                                .cursor_pointer()
                                .on_click(move |_ev, window, cx| {
                                    xfa_dispatch(UiAction::ExecuteXfaConvert, window, cx);
                                })
                                .child("Convert XFA to Standard PDF"),
                        )
                        .child(pill_button(
                            "banner-dismiss-xfa",
                            "Dismiss",
                            false,
                            theme.bg_surface,
                            theme.bg_hover,
                            theme.border_subtle,
                            theme.text_secondary,
                            UiAction::DismissBanner("xfa".to_string()),
                            dismiss_dispatch,
                        )),
                ),
        );
    }

    // 3. PDF Portfolio Banner
    if tab.portfolio.is_portfolio && !tab.dismissed_portfolio_banner {
        any_banner = true;
        let portfolio_dispatch = dispatch.clone();
        let dismiss_dispatch = dispatch.clone();

        banners = banners.child(
            div()
                .w_full()
                .px(px(12.))
                .py(px(7.))
                .bg(theme.warning_soft)
                .border_b_1()
                .border_color(theme.warning)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(4.))
                                .bg(theme.warning)
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.bg_app)
                                .child("PORTFOLIO"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child(format!(
                                    "PDF Portfolio detected ({} embedded files)",
                                    tab.portfolio.embedded_files.len()
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .id("banner-flatten-portfolio-btn")
                                .px(px(10.))
                                .py(px(4.))
                                .rounded(px(6.))
                                .bg(theme.warning)
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.bg_app)
                                .cursor_pointer()
                                .on_click(move |_ev, window, cx| {
                                    portfolio_dispatch(
                                        UiAction::ExecuteFlattenPortfolio,
                                        window,
                                        cx,
                                    );
                                })
                                .child("Flatten Portfolio"),
                        )
                        .child(pill_button(
                            "banner-dismiss-portfolio",
                            "Dismiss",
                            false,
                            theme.bg_surface,
                            theme.bg_hover,
                            theme.border_subtle,
                            theme.text_secondary,
                            UiAction::DismissBanner("portfolio".to_string()),
                            dismiss_dispatch,
                        )),
                ),
        );
    }

    if !any_banner {
        return div().into_any_element();
    }

    banners.into_any_element()
}
