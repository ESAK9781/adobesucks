use crate::brand::{APP_NAME, logo_image};
use crate::state::{
    ActionDispatcher, ModalKind, ReadingMode, ToastKind, UiAction, ViewMode, WorkspaceState,
};
use gpui::{
    AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, img, px,
};
use pdf_engine::PdfRect;

/// A single executable command in the fuzzy Command Palette (`Cmd+K`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandItem {
    pub id: &'static str,
    pub title: &'static str,
    pub category: &'static str,
    pub shortcut: &'static str,
    pub keywords: &'static str,
}

/// Complete registry of fuckadobe commands available in the Command Palette.
pub static COMMANDS: &[CommandItem] = &[
    CommandItem {
        id: "file.open",
        title: "Open PDF...",
        category: "File",
        shortcut: "⌘O",
        keywords: "load browse document file import",
    },
    CommandItem {
        id: "file.save",
        title: "Save Document",
        category: "File",
        shortcut: "⌘S",
        keywords: "write export commit changes",
    },
    CommandItem {
        id: "file.save_as",
        title: "Save Document As...",
        category: "File",
        shortcut: "⇧⌘S",
        keywords: "copy export rename saveas",
    },
    CommandItem {
        id: "power.strip_locks",
        title: "Strip All Security Locks",
        category: "Power",
        shortcut: "",
        keywords: "unlock decrypt docmdp ur3 drm fieldmdp readonly adobe restrictions remove",
    },
    CommandItem {
        id: "power.nuke",
        title: "Nuke PDF (Print & Restore Fields)",
        category: "Power",
        shortcut: "",
        keywords: "nuke rasterize print flatten clean rebuild restore acroform signatures",
    },
    CommandItem {
        id: "power.xfa_convert",
        title: "Convert XFA to Standard PDF",
        category: "Power",
        shortcut: "",
        keywords: "xfa xml dynamic livecycle form convert standard acroform",
    },
    CommandItem {
        id: "power.flatten_portfolio",
        title: "Flatten PDF Portfolio",
        category: "Power",
        shortcut: "",
        keywords: "portfolio collection embedded attachments extract combine",
    },
    CommandItem {
        id: "power.merge",
        title: "Merge PDFs...",
        category: "Power",
        shortcut: "",
        keywords: "combine join append concat pdf files",
    },
    CommandItem {
        id: "power.split",
        title: "Split PDF by Page Ranges...",
        category: "Power",
        shortcut: "",
        keywords: "split extract pages separate range",
    },
    CommandItem {
        id: "power.sign",
        title: "Sign with CAC / Certificate...",
        category: "Sign",
        shortcut: "S",
        keywords: "cac smartcard piv pkcs11 pkcs12 pfx keychain digital signature cert",
    },
    CommandItem {
        id: "power.watermark",
        title: "Add Watermark...",
        category: "Edit",
        shortcut: "",
        keywords: "watermark stamp confidential draft overlay background",
    },
    CommandItem {
        id: "power.bates",
        title: "Apply Bates Numbering...",
        category: "Edit",
        shortcut: "",
        keywords: "bates numbering legal pagination stamp prefix",
    },
    CommandItem {
        id: "power.burn_redactions",
        title: "Burn In Redactions",
        category: "Security",
        shortcut: "",
        keywords: "redact black out sanitize permanently remove sensitive text",
    },
    CommandItem {
        id: "power.export_images",
        title: "Export Pages as Images...",
        category: "File",
        shortcut: "",
        keywords: "export png jpeg render rasterize pages",
    },
    CommandItem {
        id: "page.rotate_cw",
        title: "Rotate Current Page Clockwise 90°",
        category: "Page",
        shortcut: "⌘]",
        keywords: "rotate turn clockwise right 90 orientation",
    },
    CommandItem {
        id: "page.rotate_ccw",
        title: "Rotate Current Page Counter-Clockwise 90°",
        category: "Page",
        shortcut: "⌘[",
        keywords: "rotate turn counter clockwise left 90 orientation",
    },
    CommandItem {
        id: "page.insert_blank",
        title: "Insert Blank Page",
        category: "Page",
        shortcut: "",
        keywords: "add new empty blank page insert",
    },
    CommandItem {
        id: "page.delete",
        title: "Delete Current Page",
        category: "Page",
        shortcut: "",
        keywords: "remove erase page delete",
    },
    CommandItem {
        id: "edit.find",
        title: "Find Text in Document",
        category: "Edit",
        shortcut: "⌘F",
        keywords: "search find text query match",
    },
    CommandItem {
        id: "edit.undo",
        title: "Undo Last Change",
        category: "Edit",
        shortcut: "⌘Z",
        keywords: "undo revert history back",
    },
    CommandItem {
        id: "edit.redo",
        title: "Redo Change",
        category: "Edit",
        shortcut: "⇧⌘Z",
        keywords: "redo forward history",
    },
    CommandItem {
        id: "view.toggle_theme",
        title: "Toggle Dark / Light Theme",
        category: "View",
        shortcut: "",
        keywords: "theme appearance dark light mode color",
    },
    CommandItem {
        id: "view.cycle_mode",
        title: "Switch View Mode (Continuous / Single / 2-Up)",
        category: "View",
        shortcut: "",
        keywords: "layout continuous single facing two-up spread view mode",
    },
    CommandItem {
        id: "view.cycle_reading",
        title: "Switch Reading Mode (Normal / Sepia / Night)",
        category: "View",
        shortcut: "",
        keywords: "reading filter sepia night invert dark eye comfort",
    },
    CommandItem {
        id: "view.toggle_sidebar",
        title: "Toggle Left Sidebar",
        category: "View",
        shortcut: "⌘\\",
        keywords: "sidebar thumbnails outline attachments rail panel",
    },
    CommandItem {
        id: "view.toggle_inspector",
        title: "Toggle Right Inspector",
        category: "View",
        shortcut: "⌥⌘I",
        keywords: "inspector properties metadata form fields panel",
    },
    CommandItem {
        id: "view.shortcuts",
        title: "Keyboard Shortcuts Cheat Sheet",
        category: "Help",
        shortcut: "?",
        keywords: "help keys hotkeys bindings cheatsheet shortcuts",
    },
    CommandItem {
        id: "fixture.form",
        title: "Load Sample Fixture: Interactive Form",
        category: "Sample",
        shortcut: "",
        keywords: "sample fixture demo test form acroform fields",
    },
    CommandItem {
        id: "fixture.locked",
        title: "Load Sample Fixture: Locked PDF",
        category: "Sample",
        shortcut: "",
        keywords: "sample fixture demo test locked restricted docmdp ur3",
    },
    CommandItem {
        id: "fixture.xfa",
        title: "Load Sample Fixture: Adobe XFA Form",
        category: "Sample",
        shortcut: "",
        keywords: "sample fixture demo test xfa xml",
    },
    CommandItem {
        id: "fixture.portfolio",
        title: "Load Sample Fixture: PDF Portfolio",
        category: "Sample",
        shortcut: "",
        keywords: "sample fixture demo test portfolio embedded collection",
    },
];

/// Compute a fuzzy match score for a single lowercase token against a lowercase haystack.
/// Returns `Some(score)` if matched (higher is better), or `None` if not matched.
fn fuzzy_token_score(token: &str, haystack: &str) -> Option<i32> {
    if token.is_empty() {
        return Some(0);
    }

    // Exact substring match gets a strong bonus, with extra weight for prefix / word-start.
    if let Some(pos) = haystack.find(token) {
        let mut score = 120 - (pos as i32).min(60);
        if pos == 0 {
            score += 40;
        } else if haystack
            .as_bytes()
            .get(pos.saturating_sub(1))
            .is_some_and(|b| !b.is_ascii_alphanumeric())
        {
            score += 25;
        }
        return Some(score);
    }

    // Subsequence match: every character of `token` must appear in order in `haystack`.
    let mut hay_chars = haystack.char_indices();
    let mut score: i32 = 20;
    let mut prev_pos: Option<usize> = None;

    for tc in token.chars() {
        let mut found = None;
        for (idx, hc) in hay_chars.by_ref() {
            if hc == tc {
                found = Some(idx);
                break;
            }
        }
        let idx = found?;
        if let Some(p) = prev_pos {
            if idx == p + 1 {
                score += 10; // contiguous run bonus
            } else {
                score -= ((idx - p) as i32).min(5);
            }
        } else if idx == 0 {
            score += 12;
        }
        if idx > 0
            && haystack
                .as_bytes()
                .get(idx - 1)
                .is_some_and(|b| !b.is_ascii_alphanumeric())
        {
            score += 6; // word boundary bonus
        }
        prev_pos = Some(idx);
    }

    Some(score.max(1))
}

fn score_command(query: &str, cmd: &CommandItem) -> Option<i32> {
    let title_lower = cmd.title.to_lowercase();
    let category_lower = cmd.category.to_lowercase();
    let keywords_lower = cmd.keywords.to_lowercase();
    let id_lower = cmd.id.to_lowercase();
    let combined = format!("{title_lower} {category_lower} {keywords_lower} {id_lower}");

    let mut total_score = 0i32;
    for token in query.split_whitespace() {
        let token_lower = token.to_lowercase();
        // Prefer matches in title over category/keywords.
        let best = [
            fuzzy_token_score(&token_lower, &title_lower).map(|s| s + 50),
            fuzzy_token_score(&token_lower, &category_lower).map(|s| s + 20),
            fuzzy_token_score(&token_lower, &keywords_lower),
            fuzzy_token_score(&token_lower, &combined).map(|s| s.saturating_sub(10)),
        ]
        .into_iter()
        .flatten()
        .max()?;
        total_score += best;
    }

    Some(total_score)
}

/// Filter `COMMANDS` using case-insensitive substring/subsequence fuzzy matching.
pub fn filter_commands(query: &str) -> Vec<&'static CommandItem> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return COMMANDS.iter().collect();
    }

    let mut scored: Vec<(usize, i32, &'static CommandItem)> = COMMANDS
        .iter()
        .enumerate()
        .filter_map(|(idx, cmd)| score_command(trimmed, cmd).map(|score| (idx, score, cmd)))
        .collect();

    scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    scored.into_iter().map(|(_, _, cmd)| cmd).collect()
}

/// Map a command `id` from `COMMANDS` to the corresponding `UiAction`.
pub fn action_for_command(id: &str, state: &WorkspaceState) -> UiAction {
    let current_page = state.current_tab().map(|t| t.current_page).unwrap_or(0);
    let current_view = state
        .current_tab()
        .map(|t| t.view_mode)
        .unwrap_or(ViewMode::Continuous);

    match id {
        "file.open" => UiAction::OpenFileDialog,
        "file.save" => UiAction::SaveDocument,
        "file.save_as" => UiAction::SaveDocumentAs,
        "power.strip_locks" => UiAction::StripAllLocks,
        "power.nuke" => UiAction::OpenModal(ModalKind::NukeConfirm),
        "power.xfa_convert" => UiAction::ExecuteXfaConvert,
        "power.flatten_portfolio" => UiAction::ExecuteFlattenPortfolio,
        "power.merge" => UiAction::OpenModal(ModalKind::MergeQueue),
        "power.split" => UiAction::OpenModal(ModalKind::SplitPages),
        "power.sign" => UiAction::OpenModal(ModalKind::SignDocument {
            target_field: None,
            target_page: current_page,
            target_rect: PdfRect::new(72.0, 72.0, 290.0, 132.0),
        }),
        "power.watermark" => UiAction::OpenModal(ModalKind::Watermark),
        "power.bates" => UiAction::OpenModal(ModalKind::BatesNumbering),
        "power.burn_redactions" => UiAction::ExecuteApplyRedactions,
        "power.export_images" => UiAction::OpenModal(ModalKind::ExportImages),
        "page.rotate_cw" => UiAction::RotateCurrentPage(90),
        "page.rotate_ccw" => UiAction::RotateCurrentPage(-90),
        "page.insert_blank" => UiAction::InsertBlankPage(current_page + 1),
        "page.delete" => UiAction::DeletePage(current_page),
        "edit.find" => UiAction::ToggleSearchBar,
        "edit.undo" => UiAction::Undo,
        "edit.redo" => UiAction::Redo,
        "view.toggle_theme" => UiAction::ToggleTheme,
        "view.cycle_mode" => {
            let next = match current_view {
                ViewMode::Continuous => ViewMode::SinglePage,
                ViewMode::SinglePage => ViewMode::FacingTwoUp,
                ViewMode::FacingTwoUp => ViewMode::Continuous,
            };
            UiAction::SetViewMode(next)
        }
        "view.cycle_reading" => {
            let next = match state.reading_mode {
                ReadingMode::Normal => ReadingMode::Sepia,
                ReadingMode::Sepia => ReadingMode::NightInvert,
                ReadingMode::NightInvert => ReadingMode::Normal,
            };
            UiAction::SetReadingMode(next)
        }
        "view.toggle_sidebar" => UiAction::ToggleLeftSidebar,
        "view.toggle_inspector" => UiAction::ToggleRightInspector,
        "view.shortcuts" => UiAction::OpenModal(ModalKind::ShortcutsHelp),
        "fixture.form" => UiAction::NewSampleDocument("form".to_string()),
        "fixture.locked" => UiAction::NewSampleDocument("locked".to_string()),
        "fixture.xfa" => UiAction::NewSampleDocument("xfa".to_string()),
        "fixture.portfolio" => UiAction::NewSampleDocument("portfolio".to_string()),
        other => UiAction::ShowToast(
            ToastKind::Warning,
            format!("Unknown command: {other}"),
            None,
        ),
    }
}

/// Render the centered fuzzy Command Palette modal (`Cmd+K`).
pub fn render_command_palette(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    if state.active_modal != ModalKind::CommandPalette {
        return div().into_any_element();
    }

    let theme = state.theme;
    let query = &state.modal_form.palette_query;
    let matches = filter_commands(query);
    let selected_idx = if matches.is_empty() {
        0
    } else {
        state.modal_form.palette_selected.min(matches.len() - 1)
    };

    let mut list = div()
        .id("palette-command-list")
        .flex()
        .flex_col()
        .max_h(px(372.))
        .overflow_y_scroll()
        .py(px(4.));

    if matches.is_empty() {
        list = list.child(
            div()
                .px(px(16.))
                .py(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(theme.text_muted)
                .child(format!("No commands matching \"{query}\"")),
        );
    } else {
        for (idx, cmd) in matches.iter().enumerate() {
            let is_selected = idx == selected_idx;
            let action = action_for_command(cmd.id, state);
            let row_dispatch = dispatch.clone();

            let mut row = div()
                .id(("palette-row", idx))
                .relative()
                .mx(px(6.))
                .px_3()
                .py_1p5()
                .rounded(px(6.))
                .bg(if is_selected {
                    theme.brand_soft
                } else {
                    theme.bg_surface_elevated
                })
                .border_b_1()
                .border_color(if is_selected {
                    theme.brand_soft
                } else {
                    theme.border_subtle
                })
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .overflow_hidden()
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(if is_selected {
                        theme.brand_soft
                    } else {
                        theme.bg_hover
                    })
                })
                .on_click(move |_ev, window, cx| {
                    cx.stop_propagation();
                    row_dispatch(UiAction::CloseModal, window, cx);
                    row_dispatch(action.clone(), window, cx);
                });

            if is_selected {
                row = row.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(3.))
                        .bottom(px(3.))
                        .w(px(2.))
                        .rounded(px(1.))
                        .bg(theme.brand),
                );
            }

            row = row.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(4.))
                            .bg(if is_selected {
                                theme.brand_soft
                            } else {
                                theme.badge_bg
                            })
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if is_selected {
                                theme.brand
                            } else {
                                theme.text_muted
                            })
                            .child(cmd.category),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(if is_selected {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if is_selected {
                                theme.text_primary
                            } else {
                                theme.text_secondary
                            })
                            .child(cmd.title),
                    ),
            );

            if !cmd.shortcut.is_empty() {
                row = row.child(
                    div()
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(theme.bg_app)
                        .border_1()
                        .border_color(theme.border)
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_muted)
                        .child(cmd.shortcut),
                );
            }

            list = list.child(row);
        }
    }

    let close_backdrop = dispatch.clone();
    let close_btn = dispatch.clone();

    div()
        .id("palette-backdrop")
        .absolute()
        .inset_0()
        .bg(theme.shadow_overlay)
        .flex()
        .items_start()
        .justify_center()
        .pt(px(72.))
        .on_click(move |_ev, window, cx| {
            close_backdrop(UiAction::CloseModal, window, cx);
        })
        .child(
            div()
                .id("palette-dialog")
                .w(px(560.))
                .rounded_lg()
                .bg(theme.bg_surface_elevated)
                .border_1()
                .border_color(theme.border)
                .shadow_lg()
                .flex()
                .flex_col()
                .overflow_hidden()
                .on_click(|_ev, _window, cx| {
                    cx.stop_propagation();
                })
                // Search header bar
                .child(
                    div()
                        .px(px(12.))
                        .py(px(10.))
                        .border_b_1()
                        .border_color(theme.border_subtle)
                        .bg(theme.bg_surface)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .flex_1()
                                .child(
                                    img(logo_image())
                                        .w(px(16.))
                                        .h(px(16.))
                                        .rounded(px(3.)),
                                )
                                .child(
                                    div()
                                        .px(px(5.))
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(theme.brand_soft)
                                        .text_xs()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(theme.brand)
                                        .child("⌘K"),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(if query.is_empty() {
                                            theme.text_muted
                                        } else {
                                            theme.text_primary
                                        })
                                        .child(if query.is_empty() {
                                            "Type a command (e.g. nuke, unlock, xfa, cac)..."
                                                .to_string()
                                        } else {
                                            format!("{query}|")
                                        }),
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
                                        .text_xs()
                                        .text_color(theme.text_muted)
                                        .child(format!("{}", matches.len())),
                                )
                                .child(
                                    div()
                                        .id("palette-close-esc")
                                        .px(px(5.))
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(theme.bg_app)
                                        .border_1()
                                        .border_color(theme.border)
                                        .text_xs()
                                        .text_color(theme.text_muted)
                                        .cursor_pointer()
                                        .hover(move |s| {
                                            s.bg(theme.bg_hover).text_color(theme.text_primary)
                                        })
                                        .on_click(move |_ev, window, cx| {
                                            cx.stop_propagation();
                                            close_btn(UiAction::CloseModal, window, cx);
                                        })
                                        .child("Esc"),
                                ),
                        ),
                )
                // Filtered list
                .child(list)
                // Footer hint
                .child(
                    div()
                        .px(px(12.))
                        .py(px(7.))
                        .border_t_1()
                        .border_color(theme.border_subtle)
                        .bg(theme.bg_surface)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child("↑↓ Navigate   ↵ Execute   Esc Close")
                        .child(format!("{APP_NAME} Command Palette")),
                ),
        )
        .into_any_element()
}

fn shortcut_section(
    title: &'static str,
    rows: &[(&'static str, &'static str)],
    state: &WorkspaceState,
) -> AnyElement {
    let theme = state.theme;
    let mut section = div()
        .flex()
        .flex_col()
        .rounded_lg()
        .bg(theme.bg_surface)
        .border_1()
        .border_color(theme.border_subtle)
        .overflow_hidden()
        .child(
            div()
                .px(px(10.))
                .py(px(7.))
                .border_b_1()
                .border_color(theme.border_subtle)
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .text_color(theme.brand)
                .child(title),
        );

    for (idx, &(desc, keycap)) in rows.iter().enumerate() {
        let mut row = div()
            .px(px(10.))
            .py(px(6.))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.));

        if idx + 1 < rows.len() {
            row = row.border_b_1().border_color(theme.border_subtle);
        }

        section = section.child(
            row.child(div().text_xs().text_color(theme.text_secondary).child(desc))
                .child(
                    div()
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(theme.bg_app)
                        .border_1()
                        .border_color(theme.border)
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .child(keycap),
                ),
        );
    }

    section.into_any_element()
}

/// Render the 2-column Keyboard Shortcuts Cheat Sheet modal (`?`).
pub fn render_shortcuts_help(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    if state.active_modal != ModalKind::ShortcutsHelp {
        return div().into_any_element();
    }

    let theme = state.theme;
    let close_backdrop = dispatch.clone();
    let close_btn = dispatch.clone();

    let nav_rows: &[(&str, &str)] = &[
        ("Previous / Next Page", "← / →  or  PgUp / PgDn"),
        ("Zoom In / Zoom Out", "⌘+ / ⌘-"),
        ("Reset Zoom (100%)", "⌘0"),
        ("Find in Document", "⌘F"),
        ("Toggle Left Sidebar", "⌘\\"),
        ("Toggle Right Inspector", "⌥⌘I"),
    ];

    let tool_rows: &[(&str, &str)] = &[
        ("Select Tool", "V"),
        ("Hand / Pan Tool", "P"),
        ("Highlight / Underline / Strike", "H / U / K"),
        ("Free Text / Sticky Note", "T / N"),
        ("Redact Tool", "R"),
        ("Place Signature / Edit Forms", "S / F"),
    ];

    let power_rows: &[(&str, &str)] = &[
        ("Command Palette", "⌘K  or  ⇧⌘P"),
        ("Strip All Security Locks", "⌘K → unlock"),
        ("Nuke PDF (Print & Restore)", "⌘K → nuke"),
        ("Convert XFA / Flatten Portfolio", "1-click Banner"),
        ("Sign with CAC / Keychain / P12", "S  or  Sign"),
        ("Keyboard Shortcuts Help", "?"),
    ];

    let edit_rows: &[(&str, &str)] = &[
        ("Open PDF", "⌘O"),
        ("Save / Save As", "⌘S / ⇧⌘S"),
        ("Undo / Redo", "⌘Z / ⇧⌘Z"),
        ("Rotate Page CW / CCW", "⌘] / ⌘["),
        ("Close Modal / Search", "Esc"),
    ];

    div()
        .id("shortcuts-backdrop")
        .absolute()
        .inset_0()
        .bg(theme.shadow_overlay)
        .flex()
        .items_center()
        .justify_center()
        .on_click(move |_ev, window, cx| {
            close_backdrop(UiAction::CloseModal, window, cx);
        })
        .child(
            div()
                .id("shortcuts-dialog")
                .w(px(650.))
                .rounded_lg()
                .bg(theme.bg_surface_elevated)
                .border_1()
                .border_color(theme.border)
                .shadow_lg()
                .flex()
                .flex_col()
                .overflow_hidden()
                .on_click(|_ev, _window, cx| {
                    cx.stop_propagation();
                })
                // Header
                .child(
                    div()
                        .px(px(14.))
                        .py(px(10.))
                        .bg(theme.bg_surface)
                        .border_b_1()
                        .border_color(theme.border_subtle)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.))
                                .child(
                                    img(logo_image())
                                        .w(px(20.))
                                        .h(px(20.))
                                        .rounded(px(4.)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(1.))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(6.))
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_weight(FontWeight::BOLD)
                                                        .text_color(theme.brand)
                                                        .child(APP_NAME),
                                                )
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(theme.text_primary)
                                                        .child("Keyboard Shortcuts"),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.text_muted)
                                                .child("Single-key tools & power shortcuts"),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .id("shortcuts-close-btn")
                                .w(px(24.))
                                .h(px(24.))
                                .rounded(px(5.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_sm()
                                .text_color(theme.text_muted)
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(theme.bg_hover).text_color(theme.text_primary)
                                })
                                .on_click(move |_ev, window, cx| {
                                    cx.stop_propagation();
                                    close_btn(UiAction::CloseModal, window, cx);
                                })
                                .child("×"),
                        ),
                )
                // 2-column grid
                .child(
                    div()
                        .p(px(14.))
                        .flex()
                        .flex_row()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(10.))
                                .child(shortcut_section("Navigation", nav_rows, state))
                                .child(shortcut_section("Power Actions", power_rows, state)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(10.))
                                .child(shortcut_section("Tools (Single-Key)", tool_rows, state))
                                .child(shortcut_section("Editing & Files", edit_rows, state)),
                        ),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_commands_empty_returns_all() {
        let all = filter_commands("");
        assert_eq!(all.len(), COMMANDS.len());
        assert!(all.len() >= 24);

        let ws = filter_commands("   ");
        assert_eq!(ws.len(), COMMANDS.len());
    }

    #[test]
    fn filter_commands_exact_and_case_insensitive_substring() {
        let nuke = filter_commands("NUKE");
        assert!(!nuke.is_empty());
        assert_eq!(nuke[0].id, "power.nuke");

        let xfa = filter_commands("xfa");
        assert!(xfa.iter().any(|c| c.id == "power.xfa_convert"));
        assert!(xfa.iter().any(|c| c.id == "fixture.xfa"));
    }

    #[test]
    fn filter_commands_subsequence_fuzzy_match() {
        // "strlck" is a subsequence of "strip all security locks"
        let res = filter_commands("strlck");
        assert!(
            res.iter().any(|c| c.id == "power.strip_locks"),
            "expected power.strip_locks in {:?}",
            res.iter().map(|c| c.id).collect::<Vec<_>>()
        );

        // "bnum" matches "Bates Numbering"
        let bates = filter_commands("bnum");
        assert!(bates.iter().any(|c| c.id == "power.bates"));
    }

    #[test]
    fn filter_commands_multi_token_and_keywords() {
        let cac = filter_commands("sign cac");
        assert!(!cac.is_empty());
        assert_eq!(cac[0].id, "power.sign");

        let portfolio = filter_commands("flatten portfolio");
        assert!(!portfolio.is_empty());
        assert_eq!(portfolio[0].id, "power.flatten_portfolio");
    }

    #[test]
    fn filter_commands_no_match_returns_empty() {
        let none = filter_commands("zzzz_nonexistent_command_xyz");
        assert!(none.is_empty());
    }

    #[test]
    fn action_for_command_maps_known_ids() {
        let state = WorkspaceState::default();
        assert!(matches!(
            action_for_command("power.strip_locks", &state),
            UiAction::StripAllLocks
        ));
        assert!(matches!(
            action_for_command("power.nuke", &state),
            UiAction::OpenModal(ModalKind::NukeConfirm)
        ));
        assert!(matches!(
            action_for_command("power.xfa_convert", &state),
            UiAction::ExecuteXfaConvert
        ));
        assert!(matches!(
            action_for_command("power.flatten_portfolio", &state),
            UiAction::ExecuteFlattenPortfolio
        ));
        assert!(matches!(
            action_for_command("fixture.locked", &state),
            UiAction::NewSampleDocument(ref s) if s == "locked"
        ));
    }
}
