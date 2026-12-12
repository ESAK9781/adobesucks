use crate::state::{ActionDispatcher, DocumentTab, ModalKind, SidebarTab, UiAction, WorkspaceState};
use crate::theme::Theme;
use gpui::{
    AnyElement, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ObjectFit, ParentElement, SharedString, StatefulInteractiveElement, Styled, StyledImage, div,
    img, px, rgb,
};
use pdf_engine::{EmbeddedFileInfo, OutlineItem, PdfRect};
use pdf_sign::{SignatureInspection, SignatureStatus};

/// Render the slim left navigation rail (`208px`) for fuckadobe.
pub fn render_sidebar(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let tab = state.current_tab();

    let page_count = tab.map(|t| t.page_infos.len()).unwrap_or(0);
    let attachment_count = tab.map(|t| t.portfolio.embedded_files.len()).unwrap_or(0);
    let is_portfolio = tab.map(|t| t.portfolio.is_portfolio).unwrap_or(false);
    let has_restrictions = tab
        .map(|t| t.security.has_any_restrictions())
        .unwrap_or(false);
    let lock_count = tab.map(count_security_locks).unwrap_or(0);
    let sig_count = tab.map(|t| t.signatures.len()).unwrap_or(0);

    let header_tabs = render_underline_tabs(
        state.sidebar_tab,
        page_count,
        attachment_count,
        is_portfolio,
        has_restrictions,
        lock_count,
        sig_count,
        theme,
        &dispatch,
    );

    let body: AnyElement = match tab {
        None => render_empty_state(
            "No Document Open",
            "Open a PDF in fuckadobe to browse pages, outline, files, and locks.",
            theme,
        ),
        Some(doc_tab) => match state.sidebar_tab {
            SidebarTab::Thumbnails => render_thumbnails_tab(doc_tab, theme, &dispatch),
            SidebarTab::Outline => render_outline_tab(doc_tab, theme, &dispatch),
            SidebarTab::Attachments => render_attachments_tab(doc_tab, theme, &dispatch),
            SidebarTab::SecurityAndSignatures => render_security_tab(doc_tab, theme, &dispatch),
        },
    };

    div()
        .w(px(208.0))
        .h_full()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .bg(theme.bg_surface)
        .border_r_1()
        .border_color(theme.border_subtle)
        .text_color(theme.text_primary)
        .child(header_tabs)
        .child(body)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_underline_tabs(
    active: SidebarTab,
    page_count: usize,
    attachment_count: usize,
    is_portfolio: bool,
    has_restrictions: bool,
    lock_count: usize,
    sig_count: usize,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let pages_badge = (page_count > 0).then(|| {
        (
            page_count.to_string(),
            theme.badge_bg,
            theme.text_muted,
        )
    });
    let files_badge = (attachment_count > 0 || is_portfolio).then(|| {
        let label = if attachment_count > 0 {
            attachment_count.to_string()
        } else {
            "!".to_string()
        };
        if is_portfolio {
            (label, theme.warning_soft, theme.warning)
        } else {
            (label, theme.badge_bg, theme.text_muted)
        }
    });
    let locks_badge = if has_restrictions {
        let label = if lock_count > 0 {
            lock_count.to_string()
        } else {
            "!".to_string()
        };
        Some((label, theme.brand, rgb(0xFFFFFF).into()))
    } else if sig_count > 0 {
        Some((sig_count.to_string(), theme.accent_soft, theme.accent))
    } else {
        None
    };

    div()
        .w_full()
        .h(px(32.0))
        .px(px(4.0))
        .flex_shrink_0()
        .border_b_1()
        .border_color(theme.border_subtle)
        .flex()
        .flex_row()
        .items_stretch()
        .child(render_tab_item(
            "sidebar-tab-pages",
            "Pages",
            SidebarTab::Thumbnails,
            active == SidebarTab::Thumbnails,
            pages_badge,
            theme,
            dispatch,
        ))
        .child(render_tab_item(
            "sidebar-tab-outline",
            "Outline",
            SidebarTab::Outline,
            active == SidebarTab::Outline,
            None,
            theme,
            dispatch,
        ))
        .child(render_tab_item(
            "sidebar-tab-files",
            "Files",
            SidebarTab::Attachments,
            active == SidebarTab::Attachments,
            files_badge,
            theme,
            dispatch,
        ))
        .child(render_tab_item(
            "sidebar-tab-locks",
            "Locks",
            SidebarTab::SecurityAndSignatures,
            active == SidebarTab::SecurityAndSignatures,
            locks_badge,
            theme,
            dispatch,
        ))
        .into_any_element()
}

fn render_tab_item(
    id: &'static str,
    label: &'static str,
    tab_kind: SidebarTab,
    is_active: bool,
    badge: Option<(String, Hsla, Hsla)>,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let dispatch = dispatch.clone();
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(2.5))
        .child(label);

    if let Some((text, bg_color, fg_color)) = badge {
        row = row.child(
            div()
                .px(px(3.5))
                .py(px(0.5))
                .rounded_full()
                .bg(bg_color)
                .text_color(fg_color)
                .text_size(px(8.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text),
        );
    }

    let mut btn = div()
        .id(id)
        .relative()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .px(px(2.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_size(px(10.5))
        .text_color(if is_active {
            theme.text_primary
        } else {
            theme.text_muted
        })
        .font_weight(if is_active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .hover(move |s| {
            if is_active {
                s
            } else {
                s.bg(theme.bg_hover).text_color(theme.text_secondary)
            }
        })
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            dispatch(UiAction::SetSidebarTab(tab_kind), window, cx);
        })
        .child(row);

    if is_active {
        btn = btn.child(
            div()
                .absolute()
                .bottom_0()
                .left(px(4.0))
                .right(px(4.0))
                .h(px(2.0))
                .rounded_t_full()
                .bg(theme.brand),
        );
    }

    btn.into_any_element()
}

// ============================================================================
// Tab 1: Thumbnails
// ============================================================================

fn render_thumbnails_tab(
    tab: &DocumentTab,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let page_count = tab.page_infos.len();
    let insert_at = if page_count == 0 {
        0
    } else {
        (tab.current_page + 1).min(page_count)
    };
    let dispatch_insert = dispatch.clone();

    let header = div()
        .w_full()
        .px(px(8.0))
        .py(px(6.0))
        .border_b_1()
        .border_color(theme.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_muted)
                .child(format!(
                    "{} {}",
                    page_count,
                    if page_count == 1 { "page" } else { "pages" }
                )),
        )
        .child(
            div()
                .id("sidebar-insert-blank-page")
                .px(px(6.0))
                .py(px(2.5))
                .rounded_sm()
                .text_color(theme.text_secondary)
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .hover(move |s| s.bg(theme.bg_hover).text_color(theme.text_primary))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    dispatch_insert(UiAction::InsertBlankPage(insert_at), window, cx);
                })
                .child("+ Blank"),
        );

    let mut list = div()
        .id("sidebar-thumbnails-scroll")
        .flex_1()
        .w_full()
        .overflow_y_scroll()
        .p(px(8.0))
        .flex()
        .flex_col()
        .gap(px(8.0));

    if page_count == 0 {
        list = list.child(render_empty_state(
            "No Pages",
            "Click + Blank to add a page to this document.",
            theme,
        ));
    } else {
        for (idx, page_info) in tab.page_infos.iter().enumerate() {
            let is_active = idx == tab.current_page;
            let (eff_w, eff_h) = if page_info.rotation.rem_euclid(180) == 90 {
                (page_info.height_pt.max(1.0), page_info.width_pt.max(1.0))
            } else {
                (page_info.width_pt.max(1.0), page_info.height_pt.max(1.0))
            };
            let thumb_w = 172.0_f32;
            let thumb_h = (thumb_w * (eff_h / eff_w)).clamp(76.0, 224.0);

            let dispatch_select = dispatch.clone();
            let preview_inner: AnyElement = if let Some(thumb) = tab.thumb_cache.get(&idx) {
                div()
                    .w_full()
                    .h(px(thumb_h))
                    .rounded_sm()
                    .overflow_hidden()
                    .bg(rgb(0xFFFFFF))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(img(thumb.clone()).w_full().h_full().object_fit(ObjectFit::Contain))
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .h(px(thumb_h))
                    .rounded_sm()
                    .bg(theme.bg_canvas)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_secondary)
                            .child(format!("Page {}", idx + 1)),
                    )
                    .child(
                        div()
                            .text_size(px(9.5))
                            .text_color(theme.text_muted)
                            .child(format!("{:.0} × {:.0} pt", eff_w, eff_h)),
                    )
                    .into_any_element()
            };

            let preview = div()
                .id(ElementId::Name(SharedString::from(format!(
                    "sidebar-thumb-preview-{idx}"
                ))))
                .w_full()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    dispatch_select(UiAction::GoToPage(idx), window, cx);
                })
                .child(preview_inner);

            let dispatch_num = dispatch.clone();
            let dispatch_rot_l = dispatch.clone();
            let dispatch_rot_r = dispatch.clone();
            let dispatch_up = dispatch.clone();
            let dispatch_down = dispatch.clone();
            let dispatch_del = dispatch.clone();

            let can_up = idx > 0;
            let can_down = idx + 1 < page_count;
            let can_del = page_count > 1;

            let mut page_label_row = div()
                .id(ElementId::Name(SharedString::from(format!(
                    "sidebar-thumb-num-{idx}"
                ))))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(3.0))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    dispatch_num(UiAction::GoToPage(idx), window, cx);
                })
                .child(
                    div()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded_sm()
                        .bg(if is_active {
                            theme.brand
                        } else {
                            theme.badge_bg
                        })
                        .text_color(if is_active {
                            rgb(0xFFFFFF).into()
                        } else {
                            theme.text_secondary
                        })
                        .text_size(px(10.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("{}", idx + 1)),
                );

            if page_info.rotation != 0 {
                page_label_row = page_label_row.child(
                    div()
                        .text_size(px(9.0))
                        .text_color(theme.text_muted)
                        .child(format!("{}°", page_info.rotation)),
                );
            }

            let action_bar = div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(2.0))
                .child(page_label_row)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(1.0))
                        .child(render_mini_icon_btn(
                            format!("thumb-rot-l-{idx}"),
                            "↺",
                            true,
                            false,
                            theme,
                            move |w, cx| dispatch_rot_l(UiAction::RotatePage(idx, -90), w, cx),
                        ))
                        .child(render_mini_icon_btn(
                            format!("thumb-rot-r-{idx}"),
                            "↻",
                            true,
                            false,
                            theme,
                            move |w, cx| dispatch_rot_r(UiAction::RotatePage(idx, 90), w, cx),
                        ))
                        .child(render_mini_icon_btn(
                            format!("thumb-up-{idx}"),
                            "↑",
                            can_up,
                            false,
                            theme,
                            move |w, cx| {
                                if can_up {
                                    dispatch_up(
                                        UiAction::MovePage {
                                            from: idx,
                                            to: idx - 1,
                                        },
                                        w,
                                        cx,
                                    );
                                }
                            },
                        ))
                        .child(render_mini_icon_btn(
                            format!("thumb-down-{idx}"),
                            "↓",
                            can_down,
                            false,
                            theme,
                            move |w, cx| {
                                if can_down {
                                    dispatch_down(
                                        UiAction::MovePage {
                                            from: idx,
                                            to: idx + 1,
                                        },
                                        w,
                                        cx,
                                    );
                                }
                            },
                        ))
                        .child(render_mini_icon_btn(
                            format!("thumb-del-{idx}"),
                            "×",
                            can_del,
                            true,
                            theme,
                            move |w, cx| {
                                if can_del {
                                    dispatch_del(UiAction::DeletePage(idx), w, cx);
                                }
                            },
                        )),
                );

            let card = div()
                .w_full()
                .p(px(5.0))
                .rounded_md()
                .bg(if is_active {
                    theme.brand_soft
                } else {
                    theme.bg_surface_elevated
                })
                .border_1()
                .border_color(if is_active {
                    theme.brand
                } else {
                    theme.border_subtle
                })
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(preview)
                .child(action_bar);

            list = list.child(card);
        }
    }

    div()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .flex()
        .flex_col()
        .child(header)
        .child(list)
        .into_any_element()
}

fn render_mini_icon_btn(
    id: String,
    label: &'static str,
    enabled: bool,
    is_danger: bool,
    theme: Theme,
    on_press: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let base = div()
        .id(ElementId::Name(SharedString::from(id)))
        .w(px(18.0))
        .h(px(18.0))
        .rounded_sm()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if !enabled {
            theme.border
        } else {
            theme.text_muted
        });

    if !enabled {
        return base.child(label).into_any_element();
    }

    base.cursor_pointer()
        .hover(move |s| {
            if is_danger {
                s.bg(theme.danger_soft).text_color(theme.danger)
            } else {
                s.bg(theme.bg_hover).text_color(theme.text_primary)
            }
        })
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            on_press(window, cx);
        })
        .child(label)
        .into_any_element()
}

// ============================================================================
// Tab 2: Outline / Bookmarks
// ============================================================================

fn render_outline_tab(
    tab: &DocumentTab,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let total = count_outline_items(&tab.outline);

    let header = div()
        .w_full()
        .px(px(8.0))
        .py(px(6.0))
        .border_b_1()
        .border_color(theme.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_muted)
                .child("Outline"),
        )
        .child(
            div()
                .text_size(px(10.5))
                .text_color(theme.text_muted)
                .child(format!("{total}")),
        );

    if tab.outline.is_empty() {
        return div()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .flex()
            .flex_col()
            .child(header)
            .child(render_empty_state(
                "No Bookmarks",
                "This PDF does not contain an outline or table of contents.",
                theme,
            ))
            .into_any_element();
    }

    let mut rows = Vec::new();
    let mut counter = 0usize;
    collect_outline_rows(
        &tab.outline,
        0,
        tab.current_page,
        theme,
        dispatch,
        &mut counter,
        &mut rows,
    );

    let scroll = div()
        .id("sidebar-outline-scroll")
        .flex_1()
        .w_full()
        .overflow_y_scroll()
        .p(px(6.0))
        .flex()
        .flex_col()
        .gap(px(1.0))
        .children(rows);

    div()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .flex()
        .flex_col()
        .child(header)
        .child(scroll)
        .into_any_element()
}

fn count_outline_items(items: &[OutlineItem]) -> usize {
    items
        .iter()
        .map(|item| 1 + count_outline_items(&item.children))
        .sum()
}

fn collect_outline_rows(
    items: &[OutlineItem],
    depth: usize,
    current_page: usize,
    theme: Theme,
    dispatch: &ActionDispatcher,
    counter: &mut usize,
    out: &mut Vec<AnyElement>,
) {
    for item in items {
        let row_idx = *counter;
        *counter += 1;

        let indent = 6.0 + (depth.min(5) as f32) * 10.0;
        let is_current = item.page_index == Some(current_page);
        let has_children = !item.children.is_empty();
        let marker = if has_children { "▾" } else { "•" };

        let mut row = div()
            .id(ElementId::Name(SharedString::from(format!(
                "outline-row-{row_idx}"
            ))))
            .w_full()
            .pl(px(indent))
            .pr(px(6.0))
            .py(px(4.0))
            .rounded_sm()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(4.0))
            .bg(if is_current {
                theme.brand_soft
            } else {
                gpui::transparent_black()
            })
            .text_color(if is_current {
                theme.text_primary
            } else {
                theme.text_secondary
            })
            .hover(move |s| {
                if is_current {
                    s
                } else {
                    s.bg(theme.bg_hover).text_color(theme.text_primary)
                }
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(9.5))
                            .text_color(if is_current {
                                theme.brand
                            } else {
                                theme.text_muted
                            })
                            .child(marker),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .truncate()
                            .text_size(px(11.0))
                            .font_weight(if depth == 0 || is_current {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .child(item.title.clone()),
                    ),
            );

        if let Some(page_idx) = item.page_index {
            let dispatch_jump = dispatch.clone();
            row = row
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    dispatch_jump(UiAction::GoToPage(page_idx), window, cx);
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .px(px(4.5))
                        .py(px(0.5))
                        .rounded_sm()
                        .bg(if is_current {
                            theme.brand
                        } else {
                            theme.badge_bg
                        })
                        .text_color(if is_current {
                            rgb(0xFFFFFF).into()
                        } else {
                            theme.text_muted
                        })
                        .text_size(px(9.5))
                        .child(format!("{}", page_idx + 1)),
                );
        }

        out.push(row.into_any_element());

        if !item.children.is_empty() {
            collect_outline_rows(
                &item.children,
                depth + 1,
                current_page,
                theme,
                dispatch,
                counter,
                out,
            );
        }
    }
}

// ============================================================================
// Tab 3: Attachments & Portfolio
// ============================================================================

fn render_attachments_tab(
    tab: &DocumentTab,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let is_portfolio = tab.portfolio.is_portfolio;
    let files = &tab.portfolio.embedded_files;

    if !is_portfolio && files.is_empty() {
        return render_empty_state(
            "No Attachments",
            "This PDF has no embedded files or Adobe Portfolio container.",
            theme,
        );
    }

    let mut content = div()
        .id("sidebar-attachments-scroll")
        .flex_1()
        .w_full()
        .overflow_y_scroll()
        .p(px(8.0))
        .flex()
        .flex_col()
        .gap(px(8.0));

    if is_portfolio {
        let dispatch_flatten = dispatch.clone();
        let portfolio_card = div()
            .w_full()
            .p(px(8.0))
            .rounded_md()
            .bg(theme.warning_soft)
            .border_1()
            .border_color(theme.warning)
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.warning)
                            .child("PDF Portfolio"),
                    )
                    .child(render_pill(
                        format!("{} files", files.len()),
                        theme.warning,
                        rgb(0x111317).into(),
                    )),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(theme.text_secondary)
                    .child("Flatten embedded documents, images, and text into one standard PDF."),
            )
            .child(
                div()
                    .id("sidebar-flatten-portfolio")
                    .w_full()
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded_md()
                    .bg(theme.warning)
                    .text_color(rgb(0x111317))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::BOLD)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.opacity(0.9))
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        dispatch_flatten(UiAction::ExecuteFlattenPortfolio, window, cx);
                    })
                    .child("Flatten Portfolio"),
            );

        content = content.child(portfolio_card);
    }

    if !files.is_empty() {
        content = content.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(10.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_muted)
                        .child("EMBEDDED FILES"),
                )
                .child(
                    div()
                        .text_size(px(10.0))
                        .text_color(theme.text_muted)
                        .child(format!("{}", files.len())),
                ),
        );

        for file in files {
            content = content.child(render_embedded_file_card(file, theme));
        }
    }

    content.into_any_element()
}

fn render_embedded_file_card(file: &EmbeddedFileInfo, theme: Theme) -> AnyElement {
    let (kind_label, kind_bg, kind_fg) = classify_embedded_file(file, theme);

    let mut card = div()
        .w_full()
        .p(px(7.0))
        .rounded_md()
        .bg(theme.bg_surface_elevated)
        .border_1()
        .border_color(theme.border_subtle)
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(4.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .child(file.name.clone()),
                )
                .child(render_pill(kind_label.to_string(), kind_bg, kind_fg)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(10.0))
                        .text_color(theme.text_muted)
                        .child(format_bytes(file.size_bytes as u64)),
                )
                .children(file.mime_type.as_ref().map(|mime| {
                    div()
                        .max_w(px(104.0))
                        .truncate()
                        .text_size(px(9.5))
                        .text_color(theme.text_muted)
                        .child(mime.clone())
                })),
        );

    if let Some(desc) = file.description.as_ref().filter(|s| !s.trim().is_empty()) {
        card = card.child(
            div()
                .text_size(px(10.0))
                .text_color(theme.text_secondary)
                .child(desc.clone()),
        );
    }

    card.into_any_element()
}

fn classify_embedded_file(file: &EmbeddedFileInfo, theme: Theme) -> (&'static str, Hsla, Hsla) {
    let lower = file.name.to_ascii_lowercase();
    let mime = file
        .mime_type
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();

    if file.is_pdf || lower.ends_with(".pdf") || mime.contains("pdf") {
        ("PDF", theme.brand_soft, theme.brand)
    } else if lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".gif")
        || lower.ends_with(".webp")
        || lower.ends_with(".tif")
        || lower.ends_with(".tiff")
        || mime.starts_with("image/")
    {
        ("IMG", theme.accent_soft, theme.accent)
    } else if lower.ends_with(".txt")
        || lower.ends_with(".csv")
        || lower.ends_with(".xml")
        || lower.ends_with(".json")
        || lower.ends_with(".md")
        || mime.starts_with("text/")
    {
        ("TXT", theme.success_soft, theme.success)
    } else {
        ("FILE", theme.badge_bg, theme.text_secondary)
    }
}

// ============================================================================
// Tab 4: Security & Signatures
// ============================================================================

fn render_security_tab(
    tab: &DocumentTab,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let security_card = render_security_restrictions_card(tab, theme, dispatch);
    let signatures_section = render_signatures_section(tab, theme, dispatch);

    div()
        .id("sidebar-security-scroll")
        .flex_1()
        .w_full()
        .overflow_y_scroll()
        .p(px(8.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(security_card)
        .child(signatures_section)
        .into_any_element()
}

fn count_security_locks(tab: &DocumentTab) -> usize {
    let sec = &tab.security;
    let mut n = 0usize;
    if sec.is_encrypted {
        n += 1;
    }
    if sec.has_owner_restrictions {
        n += 1;
    }
    if sec.has_doc_mdp_lock {
        n += 1;
    }
    if sec.has_usage_rights_drm {
        n += 1;
    }
    if sec.has_field_mdp_locks {
        n += 1;
    }
    if !sec.locked_signature_fields.is_empty() {
        n += 1;
    }
    if sec.readonly_form_fields > 0 {
        n += 1;
    }
    n
}

fn render_security_restrictions_card(
    tab: &DocumentTab,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let sec = &tab.security;
    if !sec.has_any_restrictions() {
        return div()
            .w_full()
            .p(px(8.0))
            .rounded_md()
            .bg(theme.bg_surface_elevated)
            .border_1()
            .border_color(theme.border_subtle)
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .child(
                        div()
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(theme.success),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child("Unrestricted"),
                    ),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(theme.text_muted)
                    .child("No encryption, DocMDP, UR3 DRM, or field locks detected."),
            )
            .into_any_element();
    }

    let mut lock_items: Vec<String> = Vec::new();
    if sec.is_encrypted {
        let alg = sec
            .encryption_algorithm
            .as_deref()
            .unwrap_or("Encrypted");
        lock_items.push(format!("Encrypted ({alg})"));
    }
    if sec.has_owner_restrictions {
        lock_items.push("Owner Password Restrictions".to_string());
    }
    if sec.has_doc_mdp_lock {
        lock_items.push("DocMDP Certifying Lock".to_string());
    }
    if sec.has_usage_rights_drm {
        lock_items.push("Adobe UR3 DRM".to_string());
    }
    if sec.has_field_mdp_locks {
        lock_items.push("FieldMDP Lock".to_string());
    }
    if !sec.locked_signature_fields.is_empty() {
        let n = sec.locked_signature_fields.len();
        lock_items.push(format!(
            "{n} Signature /Lock dict{}",
            if n == 1 { "" } else { "s" }
        ));
    }
    if sec.readonly_form_fields > 0 {
        let n = sec.readonly_form_fields;
        lock_items.push(format!(
            "{n} Read-Only Field{}",
            if n == 1 { "" } else { "s" }
        ));
    }

    let perm_grid = div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(3.0))
        .child(render_perm_chip("Print", sec.can_print, theme))
        .child(render_perm_chip("Modify", sec.can_modify, theme))
        .child(render_perm_chip("Copy", sec.can_copy, theme))
        .child(render_perm_chip("Annotate", sec.can_annotate, theme))
        .child(render_perm_chip("Fill", sec.can_fill_forms, theme));

    let dispatch_strip = dispatch.clone();

    div()
        .w_full()
        .p(px(8.0))
        .rounded_md()
        .bg(theme.brand_soft)
        .border_1()
        .border_color(theme.brand)
        .flex()
        .flex_col()
        .gap(px(7.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.brand)
                        .child("Locked PDF"),
                )
                .child(render_pill(
                    format!("{} locked", lock_items.len()),
                    theme.brand,
                    rgb(0xFFFFFF).into(),
                )),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.5))
                .children(lock_items.into_iter().map(|item| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(px(10.5))
                        .text_color(theme.text_primary)
                        .child(
                            div()
                                .text_color(theme.brand)
                                .font_weight(FontWeight::BOLD)
                                .child("•"),
                        )
                        .child(item)
                })),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .text_size(px(9.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_muted)
                        .child("PERMISSIONS"),
                )
                .child(perm_grid),
        )
        .child(
            div()
                .id("sidebar-strip-all-locks")
                .w_full()
                .h(px(28.0))
                .px(px(8.0))
                .rounded_md()
                .bg(theme.brand)
                .text_color(rgb(0xFFFFFF))
                .text_size(px(11.0))
                .font_weight(FontWeight::BOLD)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.opacity(0.9))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    dispatch_strip(UiAction::StripAllLocks, window, cx);
                })
                .child("Strip All Locks"),
        )
        .into_any_element()
}

fn render_perm_chip(label: &'static str, allowed: bool, theme: Theme) -> AnyElement {
    let (bg, fg, prefix) = if allowed {
        (theme.success_soft, theme.success, "✓ ")
    } else {
        (theme.bg_surface, theme.danger, "✕ ")
    };

    div()
        .px(px(5.0))
        .py(px(1.5))
        .rounded_sm()
        .bg(bg)
        .border_1()
        .border_color(if allowed {
            theme.success_soft
        } else {
            theme.danger_soft
        })
        .text_size(px(9.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(format!("{prefix}{label}"))
        .into_any_element()
}

fn render_signatures_section(
    tab: &DocumentTab,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let dispatch_sign = dispatch.clone();
    let target_page = tab.current_page;

    let mut section = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(10.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_muted)
                        .child("SIGNATURES"),
                )
                .child(
                    div()
                        .text_size(px(10.0))
                        .text_color(theme.text_muted)
                        .child(format!("{}", tab.signatures.len())),
                ),
        )
        .child(
            div()
                .id("sidebar-sign-document")
                .w_full()
                .h(px(28.0))
                .px(px(8.0))
                .rounded_md()
                .bg(theme.bg_surface_elevated)
                .border_1()
                .border_color(theme.border)
                .text_color(theme.text_primary)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(theme.bg_hover))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    dispatch_sign(
                        UiAction::OpenModal(ModalKind::SignDocument {
                            target_field: None,
                            target_page,
                            target_rect: PdfRect::new(72.0, 72.0, 288.0, 132.0),
                        }),
                        window,
                        cx,
                    );
                })
                .child("+ Sign Document"),
        );

    if tab.signatures.is_empty() {
        section = section.child(
            div()
                .w_full()
                .p(px(8.0))
                .rounded_md()
                .bg(theme.bg_surface_elevated)
                .border_1()
                .border_color(theme.border_subtle)
                .text_size(px(10.5))
                .text_color(theme.text_muted)
                .child("No signature fields in this document."),
        );
    } else {
        for (idx, sig) in tab.signatures.iter().enumerate() {
            section = section.child(render_signature_card(idx, sig, theme, dispatch));
        }
    }

    section.into_any_element()
}

fn render_signature_card(
    idx: usize,
    sig: &SignatureInspection,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let (status_label, status_bg, status_fg) = match &sig.status {
        SignatureStatus::Valid => ("Valid", theme.success_soft, theme.success),
        SignatureStatus::DigestMismatch => ("Mismatch", theme.danger_soft, theme.danger),
        SignatureStatus::Unsigned => ("Unsigned", theme.accent_soft, theme.accent),
        SignatureStatus::ParseError(_) => ("Error", theme.warning_soft, theme.warning),
    };

    let page_index = sig.page_index;
    let dispatch_jump = dispatch.clone();

    let mut card = div()
        .w_full()
        .p(px(7.0))
        .rounded_md()
        .bg(theme.bg_surface_elevated)
        .border_1()
        .border_color(theme.border_subtle)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(4.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(if sig.field_name.is_empty() {
                            format!("Signature {}", idx + 1)
                        } else {
                            sig.field_name.clone()
                        }),
                )
                .child(render_pill(
                    status_label.to_string(),
                    status_bg,
                    status_fg,
                )),
        );

    let mut details = div().flex().flex_col().gap(px(2.0));
    if let Some(signer) = sig.signer_name.as_ref().filter(|s| !s.is_empty()) {
        details = details.child(render_sig_meta_line("Signer", signer, theme));
    }
    if let Some(issuer) = sig.issuer.as_ref().filter(|s| !s.is_empty()) {
        details = details.child(render_sig_meta_line("Issuer", issuer, theme));
    }
    if let Some(time) = sig.signing_time.as_ref().filter(|s| !s.is_empty()) {
        details = details.child(render_sig_meta_line("Time", time, theme));
    }
    if let Some(reason) = sig.reason.as_ref().filter(|s| !s.is_empty()) {
        details = details.child(render_sig_meta_line("Reason", reason, theme));
    }
    if let SignatureStatus::ParseError(err) = &sig.status {
        details = details.child(render_sig_meta_line("Error", err, theme));
    }

    details = details.child(
        div()
            .id(ElementId::Name(SharedString::from(format!(
                "sidebar-sig-page-{idx}"
            ))))
            .mt(px(1.0))
            .text_size(px(10.0))
            .text_color(theme.accent)
            .cursor_pointer()
            .hover(move |s| s.text_color(theme.accent_hover))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                dispatch_jump(UiAction::GoToPage(page_index), window, cx);
            })
            .child(format!("Page {}", sig.page_index + 1)),
    );

    card = card.child(details);

    if sig.has_doc_mdp_lock {
        card = card.child(
            div()
                .w_full()
                .px(px(5.0))
                .py(px(2.5))
                .rounded_sm()
                .bg(theme.danger_soft)
                .text_color(theme.danger)
                .text_size(px(9.5))
                .font_weight(FontWeight::MEDIUM)
                .child("⚠ DocMDP lock attached"),
        );
    }

    if !sig.is_signed || sig.status == SignatureStatus::Unsigned {
        let dispatch_sign_now = dispatch.clone();
        let field_name = sig.field_name.clone();
        let rect = PdfRect::new(sig.rect[0], sig.rect[1], sig.rect[2], sig.rect[3]);

        card = card.child(
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "sidebar-sign-now-{idx}"
                ))))
                .w_full()
                .mt(px(2.0))
                .h(px(24.0))
                .px(px(8.0))
                .rounded_sm()
                .bg(theme.accent_soft)
                .text_color(theme.accent)
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(theme.accent).text_color(rgb(0xFFFFFF)))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    dispatch_sign_now(
                        UiAction::OpenModal(ModalKind::SignDocument {
                            target_field: Some(field_name.clone()),
                            target_page: page_index,
                            target_rect: rect,
                        }),
                        window,
                        cx,
                    );
                })
                .child("Sign"),
        );
    }

    card.into_any_element()
}

fn render_sig_meta_line(label: &'static str, value: &str, theme: Theme) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(4.0))
        .text_size(px(10.0))
        .child(
            div()
                .flex_shrink_0()
                .text_color(theme.text_muted)
                .child(format!("{label}:")),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_color(theme.text_secondary)
                .child(value.to_string()),
        )
        .into_any_element()
}

// ============================================================================
// Shared UI helpers
// ============================================================================

fn render_pill(label: String, bg: Hsla, fg: Hsla) -> AnyElement {
    div()
        .flex_shrink_0()
        .px(px(5.0))
        .py(px(1.0))
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .text_size(px(9.5))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
        .into_any_element()
}

fn render_empty_state(title: &'static str, detail: &'static str, theme: Theme) -> AnyElement {
    div()
        .flex_1()
        .w_full()
        .p(px(14.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(5.0))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_secondary)
                .child(title),
        )
        .child(
            div()
                .text_size(px(10.5))
                .text_color(theme.text_muted)
                .text_center()
                .child(detail),
        )
        .into_any_element()
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;

    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
