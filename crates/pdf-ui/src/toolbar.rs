use crate::state::{ActionDispatcher, ModalKind, ToolMode, UiAction, WorkspaceState};
use crate::theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use pdf_engine::PdfRect;

/// Editing tools shown in the borderless center tool strip.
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

fn ribbon_tool_label(tool: ToolMode) -> &'static str {
    match tool {
        ToolMode::Select => "Select",
        ToolMode::Hand => "Hand",
        ToolMode::Highlight => "Highlight",
        ToolMode::TextBox => "Text",
        ToolMode::StickyNote => "Note",
        ToolMode::Redact => "Redact",
        ToolMode::SignPlace => "Sign",
        ToolMode::FormEdit => "Forms",
        _ => tool.label(),
    }
}

/// Thin 1px vertical hairline used to separate toolbar clusters.
fn hairline(theme: &Theme) -> AnyElement {
    div()
        .flex_shrink_0()
        .w(px(1.))
        .h(px(14.))
        .mx(px(4.))
        .bg(theme.border)
        .into_any_element()
}

/// Visual treatment for a ghost button.
#[derive(Clone, Copy)]
struct GhostStyle {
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
            bg: gpui::transparent_black(),
            hover_bg: theme.bg_hover,
            text,
            hover_text: theme.text_primary,
            weight: FontWeight::MEDIUM,
        }
    }

    /// Subtle tinted active state (used for toggles that are "on").
    fn tinted(bg: Hsla, text: Hsla) -> Self {
        Self {
            bg,
            hover_bg: bg,
            text,
            hover_text: text,
            weight: FontWeight::SEMIBOLD,
        }
    }

    /// Ghost when `active` is false, tinted with the brand crimson when true.
    fn toggle(theme: &Theme, active: bool) -> Self {
        if active {
            Self::tinted(theme.brand_soft, theme.brand)
        } else {
            Self::plain(theme, theme.text_secondary)
        }
    }
}

/// Borderless ghost button: transparent → hover fill, rounded, compact.
fn ghost_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<String>,
    style: GhostStyle,
    action: UiAction,
    dispatch: ActionDispatcher,
) -> gpui::Stateful<gpui::Div> {
    let label_str = label.into();
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap(px(4.))
        .px_2()
        .py(px(3.))
        .rounded_md()
        .bg(style.bg)
        .text_xs()
        .whitespace_nowrap()
        .font_weight(style.weight)
        .text_color(style.text)
        .cursor_pointer()
        .hover(move |s| s.bg(style.hover_bg).text_color(style.hover_text))
        .on_click(move |_ev, window, cx| {
            dispatch(action.clone(), window, cx);
        })
        .child(label_str)
}

/// Small status dot.
fn dot(color: Hsla, size: f32) -> AnyElement {
    div()
        .flex_shrink_0()
        .w(px(size))
        .h(px(size))
        .rounded_full()
        .bg(color)
        .into_any_element()
}

/// Render the slim brand/tab bar, the borderless tool ribbon, and the optional inline search bar.
pub fn render_toolbar(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;

    let mut container = div()
        .w_full()
        .flex()
        .flex_col()
        .child(render_tab_bar(state, &dispatch))
        .child(render_ribbon(state, &dispatch));

    if state.modal_form.search_bar_open {
        container = container.child(render_search_bar(state, &theme, &dispatch));
    }

    container.into_any_element()
}

// -----------------------------------------------------------------------------
// Row 1: Ultra-slim brand & tab bar
// -----------------------------------------------------------------------------

fn render_brand_mark(theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap(px(6.))
        .pl(px(2.))
        .child(
            gpui::img(crate::brand::logo_image())
                .w(px(18.))
                .h(px(18.))
                .rounded(px(4.)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .text_sm()
                .whitespace_nowrap()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child("fuck"),
                )
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.brand)
                        .child("adobe"),
                ),
        )
        .into_any_element()
}

fn render_tab_bar(state: &WorkspaceState, dispatch: &ActionDispatcher) -> AnyElement {
    let theme = state.theme;

    let mut tab_strip = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.))
        .flex_1()
        .min_w(px(0.))
        .overflow_hidden();

    for (idx, tab) in state.tabs.iter().enumerate() {
        let is_active = idx == state.active_tab;
        let has_lock = tab.security.has_any_restrictions();
        let has_xfa_or_portfolio = tab.xfa.is_xfa || tab.portfolio.is_portfolio;
        let is_dirty = tab.doc.dirty;

        let select_dispatch = dispatch.clone();
        let close_dispatch = dispatch.clone();

        let mut content = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .h_full();

        if has_lock {
            content = content.child(dot(theme.brand, 6.));
        } else if has_xfa_or_portfolio {
            content = content.child(dot(theme.warning, 6.));
        }

        content = content.child(div().max_w(px(160.)).truncate().child(tab.title.clone()));

        if is_dirty {
            content = content.child(
                div()
                    .text_color(theme.brand)
                    .font_weight(FontWeight::BOLD)
                    .child("•"),
            );
        }

        content = content.child(
            div()
                .id(("doc-tab-close", idx))
                .flex()
                .items_center()
                .justify_center()
                .w(px(16.))
                .h(px(16.))
                .rounded(px(4.))
                .text_xs()
                .text_color(if is_active {
                    theme.text_muted
                } else {
                    gpui::transparent_black()
                })
                .hover(move |s| s.bg(theme.bg_active).text_color(theme.text_primary))
                .on_click(move |_ev, window, cx| {
                    cx.stop_propagation();
                    close_dispatch(UiAction::CloseTab(idx), window, cx);
                })
                .child("×"),
        );

        let tab_el = div()
            .id(("doc-tab", idx))
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .h(px(26.))
            .pl(px(10.))
            .pr(px(4.))
            .rounded_md()
            .bg(if is_active {
                theme.bg_surface
            } else {
                gpui::transparent_black()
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
                theme.text_muted
            })
            .cursor_pointer()
            .hover(move |s| {
                if is_active {
                    s
                } else {
                    s.bg(theme.bg_hover).text_color(theme.text_secondary)
                }
            })
            .on_click(move |_ev, window, cx| {
                select_dispatch(UiAction::SelectTab(idx), window, cx);
            })
            .child(content)
            .when(is_active, |el| {
                el.child(
                    div()
                        .absolute()
                        .bottom(px(0.))
                        .left(px(8.))
                        .right(px(8.))
                        .h(px(2.))
                        .rounded_full()
                        .bg(theme.brand),
                )
            });

        tab_strip = tab_strip.child(tab_el);
    }

    let open_dispatch = dispatch.clone();
    tab_strip = tab_strip.child(
        div()
            .id("tab-bar-open-btn")
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .w(px(22.))
            .h(px(22.))
            .rounded_md()
            .text_sm()
            .text_color(theme.text_muted)
            .cursor_pointer()
            .hover(move |s| s.bg(theme.bg_hover).text_color(theme.text_primary))
            .on_click(move |_ev, window, cx| {
                open_dispatch(UiAction::OpenFileDialog, window, cx);
            })
            .child("+"),
    );

    // Right side: ⌘K palette trigger, theme toggle, shortcuts help.
    let palette_dispatch = dispatch.clone();
    let right = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap(px(2.))
        .child(
            div()
                .id("cmd-palette-trigger")
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .h(px(22.))
                .w(px(180.))
                .px(px(8.))
                .mr(px(4.))
                .rounded_md()
                .bg(theme.bg_surface)
                .border_1()
                .border_color(theme.border_subtle)
                .text_xs()
                .text_color(theme.text_muted)
                .cursor_pointer()
                .hover(move |s| s.border_color(theme.border).text_color(theme.text_secondary))
                .on_click(move |_ev, window, cx| {
                    palette_dispatch(UiAction::OpenModal(ModalKind::CommandPalette), window, cx);
                })
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_secondary)
                        .child("⌘K"),
                )
                .child(div().truncate().child("Search commands…")),
        )
        .child(ghost_button(
            "theme-toggle-btn",
            if theme.is_dark { "◐  Light" } else { "◐  Dark" },
            GhostStyle::plain(&theme, theme.text_muted),
            UiAction::ToggleTheme,
            dispatch.clone(),
        ))
        .child(ghost_button(
            "shortcuts-help-btn",
            "?",
            GhostStyle::plain(&theme, theme.text_muted),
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
        .child(div().flex_shrink_0().w(px(1.)).h(px(14.)).mx(px(8.)).bg(theme.border))
        .child(tab_strip)
        .child(right)
        .into_any_element()
}

// -----------------------------------------------------------------------------
// Row 2: Borderless ghost-button tool ribbon
// -----------------------------------------------------------------------------

fn render_ribbon(state: &WorkspaceState, dispatch: &ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let active_tab = state.current_tab();

    let can_undo = active_tab.is_some_and(|t| !t.undo_stack.is_empty());
    let can_redo = active_tab.is_some_and(|t| !t.redo_stack.is_empty());
    let is_dirty = active_tab.is_some_and(|t| t.doc.dirty);
    let is_locked = active_tab.is_some_and(|t| t.security.has_any_restrictions());
    let sign_page = active_tab.map(|t| t.current_page).unwrap_or(0);

    // Left cluster: sidebar toggle, Open, Save, Undo, Redo.
    let save_btn = ghost_button(
        "tb-save",
        "Save",
        GhostStyle::plain(&theme, theme.text_secondary),
        UiAction::SaveDocument,
        dispatch.clone(),
    );
    let save_btn = if is_dirty {
        save_btn.child(dot(theme.brand, 5.))
    } else {
        save_btn
    };

    let history_style = |enabled: bool| {
        GhostStyle::plain(
            &theme,
            if enabled {
                theme.text_secondary
            } else {
                theme.text_muted
            },
        )
    };

    let left_cluster = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap(px(1.))
        .child(ghost_button(
            "tb-sidebar-toggle",
            "◧",
            GhostStyle::toggle(&theme, state.left_sidebar_open),
            UiAction::ToggleLeftSidebar,
            dispatch.clone(),
        ))
        .child(hairline(&theme))
        .child(ghost_button(
            "tb-open",
            "Open",
            GhostStyle::plain(&theme, theme.text_secondary),
            UiAction::OpenFileDialog,
            dispatch.clone(),
        ))
        .child(save_btn)
        .child(hairline(&theme))
        .child(ghost_button(
            "tb-undo",
            "↶",
            history_style(can_undo),
            UiAction::Undo,
            dispatch.clone(),
        ))
        .child(ghost_button(
            "tb-redo",
            "↷",
            history_style(can_redo),
            UiAction::Redo,
            dispatch.clone(),
        ));

    // Center cluster: editing tools with muted single-letter hints.
    let mut tool_strip = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap(px(1.));

    for (idx, &tool) in RIBBON_TOOLS.iter().enumerate() {
        let is_active = state.tool == tool;
        let style = if is_active {
            GhostStyle::tinted(theme.brand_soft, theme.brand)
        } else {
            GhostStyle::plain(&theme, theme.text_secondary)
        };
        tool_strip = tool_strip.child(
            ghost_button(
                ("ribbon-tool", idx),
                ribbon_tool_label(tool),
                style,
                UiAction::SetTool(tool),
                dispatch.clone(),
            )
            .child(
                div()
                    .text_size(px(9.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if is_active {
                        theme.brand
                    } else {
                        theme.text_muted
                    })
                    .opacity(if is_active { 0.75 } else { 1.0 })
                    .child(tool.shortcut()),
            ),
        );
    }

    // Right cluster: Find | Unlock, Nuke, Merge, Sign | inspector toggle.
    let unlock_style = if is_locked {
        GhostStyle {
            bg: theme.warning_soft,
            hover_bg: theme.warning_soft,
            text: theme.warning,
            hover_text: theme.text_primary,
            weight: FontWeight::SEMIBOLD,
        }
    } else {
        GhostStyle::plain(&theme, theme.text_secondary)
    };

    let nuke_style = GhostStyle {
        bg: theme.brand_soft,
        hover_bg: theme.brand,
        text: theme.brand,
        hover_text: gpui::white(),
        weight: FontWeight::SEMIBOLD,
    };

    let sign_style = GhostStyle {
        bg: theme.accent_soft,
        hover_bg: theme.accent_soft,
        text: theme.accent,
        hover_text: theme.text_primary,
        weight: FontWeight::SEMIBOLD,
    };

    let power_cluster = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap(px(4.))
        .child(ghost_button(
            "tb-find-toggle",
            "⌘F  Find",
            GhostStyle::toggle(&theme, state.modal_form.search_bar_open),
            UiAction::ToggleSearchBar,
            dispatch.clone(),
        ))
        .child(hairline(&theme))
        .child(ghost_button(
            "tb-power-unlock",
            "Unlock",
            unlock_style,
            UiAction::StripAllLocks,
            dispatch.clone(),
        ))
        .child(ghost_button(
            "tb-power-nuke",
            "Nuke",
            nuke_style,
            UiAction::OpenModal(ModalKind::NukeConfirm),
            dispatch.clone(),
        ))
        .child(ghost_button(
            "tb-power-merge",
            "Merge",
            GhostStyle::plain(&theme, theme.text_secondary),
            UiAction::OpenModal(ModalKind::MergeQueue),
            dispatch.clone(),
        ))
        .child(ghost_button(
            "tb-power-sign",
            "Sign",
            sign_style,
            UiAction::OpenModal(ModalKind::SignDocument {
                target_field: None,
                target_page: sign_page,
                target_rect: PdfRect::new(72.0, 72.0, 290.0, 132.0),
            }),
            dispatch.clone(),
        ))
        .child(hairline(&theme))
        .child(ghost_button(
            "tb-inspector-toggle",
            "◨",
            GhostStyle::toggle(&theme, state.right_inspector_open),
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
        .gap(px(8.))
        .overflow_hidden()
        .child(left_cluster)
        .child(tool_strip)
        .child(power_cluster)
        .into_any_element()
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
    let match_label = match active_tab {
        Some(tab) if !tab.search_matches.is_empty() => {
            let current = (tab.active_match_index + 1).min(tab.search_matches.len());
            format!("{current} of {}", tab.search_matches.len())
        }
        Some(_) if !query.is_empty() => "No matches".to_string(),
        _ => String::new(),
    };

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
        .child(div().text_color(theme.text_muted).child("⌕"))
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
                    "Find in document…".to_string()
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
        .bg(theme.bg_surface_elevated)
        .border_b_1()
        .border_color(theme.border)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .child(query_field)
        .child(ghost_button(
            "search-prev-btn",
            "↑",
            GhostStyle::plain(theme, theme.text_secondary),
            UiAction::PrevSearchMatch,
            dispatch.clone(),
        ))
        .child(ghost_button(
            "search-next-btn",
            "↓",
            GhostStyle::plain(theme, theme.text_secondary),
            UiAction::NextSearchMatch,
            dispatch.clone(),
        ))
        .child(div().flex_1())
        .child(ghost_button(
            "search-close-btn",
            "×",
            GhostStyle::plain(theme, theme.text_muted),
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
    accent: Hsla,
    tag: &'static str,
    message: String,
    action_label: &'static str,
    action: UiAction,
    dismiss_key: &'static str,
    dismiss_id: &'static str,
}

fn render_banner(spec: BannerSpec, theme: &Theme, dispatch: &ActionDispatcher) -> AnyElement {
    let action_dispatch = dispatch.clone();
    let dismiss_dispatch = dispatch.clone();
    let accent = spec.accent;
    let action = spec.action;
    let dismiss_action = UiAction::DismissBanner(spec.dismiss_key.to_string());

    div()
        .h(px(30.))
        .w_full()
        .bg(theme.bg_surface_elevated)
        .border_b_1()
        .border_color(theme.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .child(div().flex_shrink_0().w(px(3.)).h_full().bg(accent))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .px_3()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .text_color(accent)
                        .child(spec.tag),
                )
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
                        .px(px(10.))
                        .py(px(2.))
                        .rounded_md()
                        .bg(accent)
                        .text_xs()
                        .whitespace_nowrap()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(gpui::white())
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.88))
                        .on_click(move |_ev, window, cx| {
                            action_dispatch(action.clone(), window, cx);
                        })
                        .child(spec.action_label),
                )
                .child(ghost_button(
                    spec.dismiss_id,
                    "×",
                    GhostStyle::plain(theme, theme.text_muted),
                    dismiss_action,
                    dismiss_dispatch,
                )),
        )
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
                "{} read-only field(s)",
                tab.security.readonly_form_fields
            ));
        }
        let message = if reasons.is_empty() {
            "Document restrictions active".to_string()
        } else {
            reasons.join(" · ")
        };
        specs.push(BannerSpec {
            id: "banner-strip-locks-btn",
            accent: theme.brand,
            tag: "Locked",
            message,
            action_label: "Strip All Locks",
            action: UiAction::StripAllLocks,
            dismiss_key: "lock",
            dismiss_id: "banner-dismiss-lock",
        });
    }

    if tab.xfa.is_xfa && !tab.dismissed_xfa_banner {
        specs.push(BannerSpec {
            id: "banner-convert-xfa-btn",
            accent: theme.warning,
            tag: "XFA",
            message: format!(
                "Adobe XFA form ({} fields) — convert to a clean standard PDF",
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
            accent: theme.warning,
            tag: "Portfolio",
            message: format!(
                "PDF Portfolio with {} embedded files",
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
