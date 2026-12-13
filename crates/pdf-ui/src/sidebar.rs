use crate::panel_ui::{
    DragGhost, PageDrag, info_row, push_button, resize_handle, section_header, tooltip,
};
use crate::state::{ActionDispatcher, DocumentTab, ModalKind, SidebarTab, UiAction, WorkspaceState};
use crate::theme::Theme;
use gpui::{
    AppContext as _,
    AnyElement, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ObjectFit, ParentElement, SharedString, StatefulInteractiveElement, Styled, StyledImage,
    anchored, deferred, div, img, point, px, rgb,
};
use pdf_engine::{EmbeddedFileInfo, OutlineItem, PdfRect};
use pdf_sign::{SignatureInspection, SignatureStatus};

/// Render the left navigation sidebar (Pages / Outline / Files / Locks).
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
            "Open a PDF to browse pages, outline, files, and locks.",
            theme,
        ),
        Some(doc_tab) => match state.sidebar_tab {
            SidebarTab::Thumbnails => {
                render_thumbnails_tab(doc_tab, state.sidebar_width, theme, &dispatch, &state.thumbs_scroll)
            }
            SidebarTab::Outline => render_outline_tab(doc_tab, theme, &dispatch),
            SidebarTab::Attachments => render_attachments_tab(doc_tab, theme, &dispatch),
            SidebarTab::SecurityAndSignatures => render_security_tab(doc_tab, theme, &dispatch),
        },
    };

    let mut root = div()
        .relative()
        .w(px(state.sidebar_width))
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
        .child(resize_handle(false, theme, dispatch.clone()));

    if let (Some((page, x, y)), Some(doc_tab)) = (state.page_menu, tab)
        && state.sidebar_tab == SidebarTab::Thumbnails
    {
        root = root.child(render_page_menu(doc_tab, page, x, y, theme, &dispatch));
    }
    root.into_any_element()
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
    let pages_count = (page_count > 0).then(|| (page_count.to_string(), theme.text_muted));
    let files_count = (attachment_count > 0 || is_portfolio).then(|| {
        let label = if attachment_count > 0 {
            attachment_count.to_string()
        } else {
            "!".to_string()
        };
        (label, theme.text_muted)
    });
    let locks_count = if has_restrictions {
        let label = if lock_count > 0 {
            lock_count.to_string()
        } else {
            "!".to_string()
        };
        Some((label, theme.danger))
    } else if sig_count > 0 {
        Some((sig_count.to_string(), theme.text_muted))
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
            pages_count,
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
            files_count,
            theme,
            dispatch,
        ))
        .child(render_tab_item(
            "sidebar-tab-locks",
            "Locks",
            SidebarTab::SecurityAndSignatures,
            active == SidebarTab::SecurityAndSignatures,
            locks_count,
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
    count: Option<(String, Hsla)>,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let dispatch = dispatch.clone();
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(3.0))
        .child(label);

    if let Some((text, fg_color)) = count {
        row = row.child(
            div()
                .text_color(fg_color)
                .text_size(px(9.5))
                .font_weight(FontWeight::MEDIUM)
                .child(text),
        );
    }

    let mut btn = div()
        .id(id)
        .debug_selector(move || id.to_string())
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
                .h(px(1.5))
                .bg(theme.text_primary),
        );
    }

    btn.into_any_element()
}

// ============================================================================
// Tab 1: Pages
// ============================================================================

fn render_thumbnails_tab(
    tab: &DocumentTab,
    sidebar_width: f32,
    theme: Theme,
    dispatch: &ActionDispatcher,
    scroll: &gpui::ScrollHandle,
) -> AnyElement {
    let page_count = tab.page_infos.len();
    let insert_at = if page_count == 0 {
        0
    } else {
        (tab.current_page + 1).min(page_count)
    };
    let dispatch_insert = dispatch.clone();

    let summary = if tab.selected_pages.len() > 1 {
        format!("{} of {} pages selected", tab.selected_pages.len(), page_count)
    } else {
        format!("{} {}", page_count, if page_count == 1 { "page" } else { "pages" })
    };

    let header = div()
        .w_full()
        .px(px(10.0))
        .py(px(6.0))
        .flex_shrink_0()
        .text_size(px(11.0))
        .text_color(theme.text_muted)
        .child(summary);

    let footer = div()
        .w_full()
        .flex_shrink_0()
        .p(px(8.0))
        .border_t_1()
        .border_color(theme.border_subtle)
        .child(
            div().w_full().flex().child(
                div().flex_1().min_w(px(0.0)).child(push_button(
                    "sidebar-insert-blank-page",
                    "Insert Blank Page After Current",
                    false,
                    false,
                    theme,
                    move |window, cx| {
                        dispatch_insert(UiAction::InsertBlankPage(insert_at), window, cx);
                    },
                )),
            ),
        );

    let mut list = div()
        .id("sidebar-thumbnails-scroll")
        .debug_selector(|| "sidebar-thumbnails-scroll".to_string())
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .px(px(8.0))
        .py(px(4.0))
        .flex()
        .flex_col()
        .gap(px(2.0));

    if page_count == 0 {
        list = list.child(render_empty_state(
            "No Pages",
            "Insert a blank page to get started.",
            theme,
        ));
    } else {
        let thumb_w = (sidebar_width - 40.0).clamp(80.0, 360.0);
        for (idx, page_info) in tab.page_infos.iter().enumerate() {
            let is_selected = if tab.selected_pages.is_empty() {
                idx == tab.current_page
            } else {
                tab.selected_pages.contains(&idx)
            };
            let (eff_w, eff_h) = if page_info.rotation.rem_euclid(180) == 90 {
                (page_info.height_pt.max(1.0), page_info.width_pt.max(1.0))
            } else {
                (page_info.width_pt.max(1.0), page_info.height_pt.max(1.0))
            };
            let thumb_h = (thumb_w * (eff_h / eff_w)).clamp(48.0, 480.0);

            let preview_inner: AnyElement = if let Some(thumb) = tab.thumb_cache.get(&idx) {
                div()
                    .w_full()
                    .h_full()
                    .bg(rgb(0xFFFFFF))
                    .child(img(thumb.clone()).w_full().h_full().object_fit(ObjectFit::Contain))
                    .into_any_element()
            } else {
                div().w_full().h_full().bg(theme.bg_canvas).into_any_element()
            };

            let preview = div()
                .w(px(thumb_w))
                .h(px(thumb_h))
                .rounded(px(2.0))
                .overflow_hidden()
                .border_2()
                .border_color(if is_selected { theme.accent } else { theme.border_subtle })
                .child(preview_inner);

            let number = div()
                .px(px(7.0))
                .py(px(1.0))
                .rounded(px(8.0))
                .bg(if is_selected { theme.accent } else { gpui::transparent_black() })
                .text_size(px(11.0))
                .text_color(if is_selected { rgb(0xFFFFFF).into() } else { theme.text_secondary })
                .child(format!("{}", idx + 1));

            let group: SharedString = format!("thumb-group-{idx}").into();
            let dispatch_click = dispatch.clone();
            let dispatch_menu = dispatch.clone();
            let dispatch_drop = dispatch.clone();

            let item = div()
                .id(ElementId::Name(SharedString::from(format!("sidebar-thumb-{idx}"))))
                .debug_selector(move || format!("sidebar-thumb-{idx}"))
                .group(group.clone())
                .relative()
                .w_full()
                .py(px(6.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.0))
                .rounded(px(4.0))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    dispatch_click(
                        UiAction::SelectPage {
                            page: idx,
                            extend: ev.modifiers.shift,
                            toggle: ev.modifiers.platform || ev.modifiers.control,
                        },
                        window,
                        cx,
                    );
                })
                .on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                    dispatch_menu(
                        UiAction::OpenPageMenu {
                            page: idx,
                            x: f32::from(ev.position.x),
                            y: f32::from(ev.position.y),
                        },
                        window,
                        cx,
                    );
                })
                .on_drag(PageDrag { from: idx }, move |d, _, _, cx| {
                    let label = format!("Page {}", d.from + 1);
                    cx.new(|_| DragGhost { label, theme })
                })
                .on_drop::<PageDrag>(move |d, window, cx| {
                    let to = if d.from < idx { idx - 1 } else { idx };
                    dispatch_drop(UiAction::MovePage { from: d.from, to }, window, cx);
                })
                .child(preview)
                .child(number)
                .child(insertion_indicator(group, theme));

            list = list.child(item);
        }

        // Trailing drop zone: move to the end.
        let dispatch_end = dispatch.clone();
        let last = page_count - 1;
        let group: SharedString = "thumb-group-end".into();
        list = list.child(
            div()
                .id("sidebar-thumb-end")
                .debug_selector(|| "sidebar-thumb-end".to_string())
                .group(group.clone())
                .relative()
                .w_full()
                .h(px(24.0))
                .on_drop::<PageDrag>(move |d, window, cx| {
                    dispatch_end(UiAction::MovePage { from: d.from, to: last }, window, cx);
                })
                .child(insertion_indicator(group, theme)),
        );
    }

    div()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .flex()
        .flex_col()
        .child(header)
        .child(
            // List + hover scrollbar overlay for fast scrubbing through long documents.
            div()
                .group("sidebar-thumbs")
                .relative()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .flex()
                .flex_col()
                .child(list)
                .child(crate::panel_ui::overlay_scrollbar(
                    "sidebar-thumbs-scrollbar",
                    "sidebar-thumbs",
                    scroll,
                    theme,
                )),
        )
        .child(footer)
        .into_any_element()
}

/// 2px accent line at the top of a thumbnail that lights up while a page is dragged over it.
fn insertion_indicator(group: SharedString, theme: Theme) -> AnyElement {
    div()
        .absolute()
        .top(px(-1.0))
        .left_0()
        .right_0()
        .h(px(2.0))
        .rounded(px(1.0))
        .group_drag_over::<PageDrag>(group, move |s| s.bg(theme.accent))
        .into_any_element()
}

fn menu_item(
    id: &'static str,
    label: String,
    enabled: bool,
    danger: bool,
    theme: Theme,
    dispatch: &ActionDispatcher,
    action: UiAction,
) -> AnyElement {
    let dispatch = dispatch.clone();
    let mut row = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .w_full()
        .h(px(24.0))
        .px(px(10.0))
        .rounded(px(4.0))
        .flex()
        .items_center()
        .text_size(px(12.0))
        .text_color(if !enabled {
            theme.text_muted
        } else if danger {
            theme.danger
        } else {
            theme.text_primary
        })
        .child(label);
    if enabled {
        row = row
            .cursor_pointer()
            .hover(move |s| s.bg(theme.bg_active))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                dispatch(UiAction::ClosePageMenu, window, cx);
                dispatch(action.clone(), window, cx);
            });
    }
    row.into_any_element()
}

fn render_page_menu(
    tab: &DocumentTab,
    page: usize,
    x: f32,
    y: f32,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let count = tab.page_infos.len();
    let n = if tab.selected_pages.is_empty() { 1 } else { tab.selected_pages.len() };
    let noun = if n == 1 { "Page".to_string() } else { format!("{n} Pages") };
    let sep = || div().w_full().h(px(1.0)).my(px(3.0)).bg(theme.border_subtle);
    let dispatch_close = dispatch.clone();

    let menu = div()
        .id("sidebar-page-menu")
        .debug_selector(|| "sidebar-page-menu".to_string())
        .w(px(196.0))
        .p(px(4.0))
        .rounded(px(6.0))
        .bg(theme.bg_surface_elevated)
        .border_1()
        .border_color(theme.border)
        .shadow_md()
        .occlude()
        .flex()
        .flex_col()
        .on_mouse_down_out(move |_, window, cx| {
            dispatch_close(UiAction::ClosePageMenu, window, cx);
        })
        .child(menu_item("pm-rot-l", format!("Rotate {noun} Left"), true, false, theme, dispatch, UiAction::RotateSelectedPages(-90)))
        .child(menu_item("pm-rot-r", format!("Rotate {noun} Right"), true, false, theme, dispatch, UiAction::RotateSelectedPages(90)))
        .child(sep())
        .child(menu_item("pm-blank", "Insert Blank Page After".to_string(), true, false, theme, dispatch, UiAction::InsertBlankPage(page + 1)))
        .child(menu_item("pm-extract", format!("Extract {noun}…"), true, false, theme, dispatch, UiAction::ExtractSelectedPages))
        .child(sep())
        .child(menu_item("pm-delete", format!("Delete {noun}"), n < count, true, theme, dispatch, UiAction::DeleteSelectedPages));

    deferred(
        anchored()
            .position(point(px(x), px(y)))
            .snap_to_window_with_margin(px(8.0))
            .child(menu),
    )
    .with_priority(10)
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
    if tab.outline.is_empty() {
        return render_empty_state(
            "No Bookmarks",
            "This PDF has no outline.",
            theme,
        );
    }

    let mut rows = Vec::new();
    let mut counter = 0usize;
    collect_outline_rows(
        &tab.outline,
        0,
        "",
        tab,
        theme,
        dispatch,
        &mut counter,
        &mut rows,
    );

    div()
        .id("sidebar-outline-scroll")
        .debug_selector(|| "sidebar-outline-scroll".to_string())
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .overflow_y_scroll()
        .py(px(6.0))
        .px(px(4.0))
        .flex()
        .flex_col()
        .children(rows)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn collect_outline_rows(
    items: &[OutlineItem],
    depth: usize,
    parent_key: &str,
    tab: &DocumentTab,
    theme: Theme,
    dispatch: &ActionDispatcher,
    counter: &mut usize,
    out: &mut Vec<AnyElement>,
) {
    for (i, item) in items.iter().enumerate() {
        let row_idx = *counter;
        *counter += 1;
        let key = if parent_key.is_empty() { i.to_string() } else { format!("{parent_key}/{i}") };

        let indent = 6.0 + (depth.min(6) as f32) * 14.0;
        let is_current = item.page_index == Some(tab.current_page);
        let has_children = !item.children.is_empty();
        let collapsed = has_children && tab.collapsed_outline.contains(&key);
        let enabled = item.page_index.is_some();

        let disclosure: AnyElement = if has_children {
            let dispatch_toggle = dispatch.clone();
            let key_toggle = key.clone();
            div()
                .id(ElementId::Name(SharedString::from(format!("outline-toggle-{row_idx}"))))
                .debug_selector(move || format!("outline-toggle-{row_idx}"))
                .w(px(14.0))
                .h(px(20.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(3.0))
                .text_size(px(9.0))
                .text_color(theme.text_muted)
                .cursor_pointer()
                .hover(move |s| s.bg(theme.bg_hover).text_color(theme.text_primary))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    dispatch_toggle(UiAction::ToggleOutlineNode(key_toggle.clone()), window, cx);
                })
                .child(if collapsed { "▸" } else { "▾" })
                .into_any_element()
        } else {
            div().w(px(14.0)).flex_shrink_0().into_any_element()
        };

        let mut row = div()
            .id(ElementId::Name(SharedString::from(format!("outline-row-{row_idx}"))))
            .debug_selector(move || format!("outline-row-{row_idx}"))
            .w_full()
            .min_h(px(24.0))
            .pl(px(indent))
            .pr(px(8.0))
            .rounded(px(4.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .bg(if is_current { theme.bg_active } else { gpui::transparent_black() })
            .text_color(if !enabled {
                theme.text_muted
            } else if is_current {
                theme.text_primary
            } else {
                theme.text_secondary
            })
            .child(disclosure)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_size(px(12.0))
                    .font_weight(if depth == 0 { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                    .child(item.title.clone()),
            );

        if let Some(page_idx) = item.page_index {
            let dispatch_jump = dispatch.clone();
            row = row
                .cursor_pointer()
                .hover(move |s| if is_current { s } else { s.bg(theme.bg_hover).text_color(theme.text_primary) })
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    dispatch_jump(UiAction::GoToPage(page_idx), window, cx);
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.0))
                        .text_color(theme.text_muted)
                        .child(format!("{}", page_idx + 1)),
                );
        }

        out.push(row.into_any_element());

        if has_children && !collapsed {
            collect_outline_rows(
                &item.children,
                depth + 1,
                &key,
                tab,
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
            "This PDF has no embedded files.",
            theme,
        );
    }

    let mut content = div()
        .id("sidebar-attachments-scroll")
        .debug_selector(|| "sidebar-attachments-scroll".to_string())
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .overflow_y_scroll()
        .pb(px(8.0))
        .flex()
        .flex_col();

    if is_portfolio {
        let dispatch_flatten = dispatch.clone();
        content = content
            .child(section_header("Portfolio", theme))
            .child(
                div()
                    .w_full()
                    .px(px(10.0))
                    .pb(px(6.0))
                    .text_size(px(11.0))
                    .text_color(theme.text_muted)
                    .child("Combine the embedded files into one PDF."),
            )
            .child(
                div().w_full().px(px(10.0)).flex().child(div().flex_1().child(push_button(
                    "sidebar-flatten-portfolio",
                    "Flatten Portfolio",
                    false,
                    false,
                    theme,
                    move |window, cx| {
                        dispatch_flatten(UiAction::ExecuteFlattenPortfolio, window, cx);
                    },
                ))),
            );
    }

    if !files.is_empty() {
        content = content.child(section_header(
            format!("Embedded Files ({})", files.len()),
            theme,
        ));
        for (idx, file) in files.iter().enumerate() {
            content = content.child(render_embedded_file_row(idx, file, theme, dispatch));
        }
    }

    content.into_any_element()
}

fn render_embedded_file_row(
    idx: usize,
    file: &EmbeddedFileInfo,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let kind_label = classify_embedded_file(file);
    let is_pdf = kind_label == "PDF";
    let meta = format!("{kind_label} · {}", format_bytes(file.size_bytes as u64));

    let dispatch_save = dispatch.clone();
    let name_save = file.name.clone();
    let mut actions = div().flex().flex_row().gap(px(6.0)).pt(px(4.0));
    if is_pdf {
        let dispatch_open = dispatch.clone();
        let name_open = file.name.clone();
        actions = actions.child(push_button(
            ElementId::Name(SharedString::from(format!("attach-open-{idx}"))),
            "Open",
            false,
            false,
            theme,
            move |window, cx| dispatch_open(UiAction::OpenAttachment(name_open.clone()), window, cx),
        ));
    }
    actions = actions.child(push_button(
        ElementId::Name(SharedString::from(format!("attach-save-{idx}"))),
        "Save…",
        false,
        false,
        theme,
        move |window, cx| dispatch_save(UiAction::SaveAttachment(name_save.clone()), window, cx),
    ));

    let mut row = div()
        .w_full()
        .px(px(10.0))
        .py(px(6.0))
        .border_b_1()
        .border_color(theme.border_subtle)
        .flex()
        .flex_col()
        .gap(px(1.0))
        .child(
            div()
                .w_full()
                .truncate()
                .text_size(px(12.0))
                .text_color(theme.text_primary)
                .child(file.name.clone()),
        )
        .child(div().text_size(px(11.0)).text_color(theme.text_muted).child(meta));

    if let Some(desc) = file.description.as_ref().filter(|s| !s.trim().is_empty()) {
        row = row.child(
            div()
                .w_full()
                .truncate()
                .text_size(px(11.0))
                .text_color(theme.text_secondary)
                .child(desc.clone()),
        );
    }
    row.child(actions).into_any_element()
}

fn classify_embedded_file(file: &EmbeddedFileInfo) -> &'static str {
    let lower = file.name.to_ascii_lowercase();
    let mime = file
        .mime_type
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();

    if file.is_pdf || lower.ends_with(".pdf") || mime.contains("pdf") {
        "PDF"
    } else if lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".gif")
        || lower.ends_with(".webp")
        || lower.ends_with(".tif")
        || lower.ends_with(".tiff")
        || mime.starts_with("image/")
    {
        "IMG"
    } else if lower.ends_with(".txt")
        || lower.ends_with(".csv")
        || lower.ends_with(".xml")
        || lower.ends_with(".json")
        || lower.ends_with(".md")
        || mime.starts_with("text/")
    {
        "TXT"
    } else {
        "FILE"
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
    let mut col = div()
        .id("sidebar-security-scroll")
        .debug_selector(|| "sidebar-security-scroll".to_string())
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .overflow_y_scroll()
        .pb(px(10.0))
        .flex()
        .flex_col();
    col = render_security_restrictions(col, tab, theme, dispatch);
    col = render_signatures_section(col, tab, theme, dispatch);
    col.into_any_element()
}

fn lock_row(label: String, theme: Theme) -> AnyElement {
    div()
        .w_full()
        .min_h(px(24.0))
        .px(px(10.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .child(
            div()
                .w(px(14.0))
                .h(px(14.0))
                .flex_shrink_0()
                .rounded_full()
                .border_1()
                .border_color(theme.warning)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(9.0))
                .font_weight(FontWeight::BOLD)
                .text_color(theme.warning)
                .child("!"),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(12.0))
                .text_color(theme.text_primary)
                .child(label),
        )
        .into_any_element()
}

fn perm_row(label: &'static str, allowed: bool, theme: Theme) -> AnyElement {
    div()
        .w_full()
        .min_h(px(22.0))
        .px(px(10.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .text_size(px(12.0))
        .child(div().text_color(theme.text_muted).child(label))
        .child(
            div()
                .text_color(if allowed { theme.text_primary } else { theme.danger })
                .child(if allowed { "Allowed" } else { "Not Allowed" }),
        )
        .into_any_element()
}

fn render_security_restrictions(
    mut col: gpui::Stateful<gpui::Div>,
    tab: &DocumentTab,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> gpui::Stateful<gpui::Div> {
    let sec = &tab.security;
    col = col.child(section_header("Restrictions", theme));
    if !sec.has_any_restrictions() {
        return col.child(info_row("Status", "None", theme));
    }

    let mut lock_items: Vec<String> = Vec::new();
    if sec.is_encrypted {
        let alg = sec.encryption_algorithm.as_deref().unwrap_or("Encrypted");
        lock_items.push(format!("Encrypted ({alg})"));
    }
    if sec.has_owner_restrictions {
        lock_items.push("Owner password restrictions".to_string());
    }
    if sec.has_doc_mdp_lock {
        lock_items.push("Certifying signature lock".to_string());
    }
    if sec.has_usage_rights_drm {
        lock_items.push("Usage rights (UR3)".to_string());
    }
    if sec.has_field_mdp_locks {
        lock_items.push("Field lock".to_string());
    }
    if !sec.locked_signature_fields.is_empty() {
        let n = sec.locked_signature_fields.len();
        lock_items.push(format!("{n} locked signature field{}", if n == 1 { "" } else { "s" }));
    }
    if sec.readonly_form_fields > 0 {
        let n = sec.readonly_form_fields;
        lock_items.push(format!("{n} read-only field{}", if n == 1 { "" } else { "s" }));
    }
    for item in lock_items {
        col = col.child(lock_row(item, theme));
    }

    col = col
        .child(section_header("Permissions", theme))
        .child(perm_row("Print", sec.can_print, theme))
        .child(perm_row("Modify", sec.can_modify, theme))
        .child(perm_row("Copy", sec.can_copy, theme))
        .child(perm_row("Annotate", sec.can_annotate, theme))
        .child(perm_row("Fill Forms", sec.can_fill_forms, theme));

    let dispatch_strip = dispatch.clone();
    col.child(
        div().w_full().px(px(10.0)).pt(px(10.0)).flex().child(div().flex_1().child(push_button(
            "sidebar-strip-all-locks",
            "Strip All Locks",
            false,
            false,
            theme,
            move |window, cx| dispatch_strip(UiAction::StripAllLocks, window, cx),
        ))),
    )
}

fn render_signatures_section(
    mut col: gpui::Stateful<gpui::Div>,
    tab: &DocumentTab,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> gpui::Stateful<gpui::Div> {
    let dispatch_sign = dispatch.clone();
    let target_page = tab.current_page;

    col = col.child(section_header(
        format!("Signatures ({})", tab.signatures.len()),
        theme,
    ));

    if tab.signatures.is_empty() {
        col = col.child(
            div()
                .w_full()
                .px(px(10.0))
                .pb(px(4.0))
                .text_size(px(11.0))
                .text_color(theme.text_muted)
                .child("No signature fields."),
        );
    } else {
        for (idx, sig) in tab.signatures.iter().enumerate() {
            col = col.child(render_signature_row(idx, sig, theme, dispatch));
        }
    }

    col.child(
        div().w_full().px(px(10.0)).pt(px(8.0)).flex().child(div().flex_1().child(push_button(
            "sidebar-sign-document",
            "Sign Document…",
            false,
            false,
            theme,
            move |window, cx| {
                dispatch_sign(
                    UiAction::OpenModal(ModalKind::SignDocument {
                        target_field: None,
                        target_page,
                        target_rect: PdfRect::new(72.0, 72.0, 288.0, 132.0),
                    }),
                    window,
                    cx,
                );
            },
        ))),
    )
}

fn render_signature_row(
    idx: usize,
    sig: &SignatureInspection,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let (status_label, status_fg): (&str, Hsla) = match &sig.status {
        SignatureStatus::Valid => ("Valid", theme.text_secondary),
        SignatureStatus::DigestMismatch => ("Modified", theme.danger),
        SignatureStatus::Unsigned => ("Unsigned", theme.text_muted),
        SignatureStatus::ParseError(_) => ("Error", theme.warning),
    };

    let page_index = sig.page_index;
    let dispatch_jump = dispatch.clone();

    let mut row = div()
        .w_full()
        .px(px(10.0))
        .py(px(6.0))
        .border_b_1()
        .border_color(theme.border_subtle)
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!("sidebar-sig-page-{idx}"))))
                        .debug_selector(move || format!("sidebar-sig-page-{idx}"))
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(12.0))
                        .text_color(theme.text_primary)
                        .cursor_pointer()
                        .tooltip(tooltip("Go to Signature", theme))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            dispatch_jump(UiAction::GoToPage(page_index), window, cx);
                        })
                        .child(if sig.field_name.is_empty() {
                            format!("Signature {}", idx + 1)
                        } else {
                            sig.field_name.clone()
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.0))
                        .text_color(status_fg)
                        .child(status_label),
                ),
        );

    let mut meta: Vec<(&'static str, String)> = Vec::new();
    if let Some(v) = sig.signer_name.as_ref().filter(|s| !s.is_empty()) {
        meta.push(("Signer", v.clone()));
    }
    if let Some(v) = sig.issuer.as_ref().filter(|s| !s.is_empty()) {
        meta.push(("Issuer", v.clone()));
    }
    if let Some(v) = sig.signing_time.as_ref().filter(|s| !s.is_empty()) {
        meta.push(("Time", v.clone()));
    }
    if let Some(v) = sig.reason.as_ref().filter(|s| !s.is_empty()) {
        meta.push(("Reason", v.clone()));
    }
    if let SignatureStatus::ParseError(err) = &sig.status {
        meta.push(("Error", err.clone()));
    }
    meta.push(("Page", format!("{}", sig.page_index + 1)));
    for (k, v) in meta {
        row = row.child(render_sig_meta_line(k, &v, theme));
    }
    if sig.has_doc_mdp_lock {
        row = row.child(render_sig_meta_line("Lock", "Certifying", theme));
    }

    if !sig.is_signed || sig.status == SignatureStatus::Unsigned {
        let dispatch_sign_now = dispatch.clone();
        let field_name = sig.field_name.clone();
        let rect = PdfRect::new(sig.rect[0], sig.rect[1], sig.rect[2], sig.rect[3]);
        row = row.child(div().pt(px(4.0)).flex().child(push_button(
            ElementId::Name(SharedString::from(format!("sidebar-sign-now-{idx}"))),
            "Sign…",
            false,
            false,
            theme,
            move |window, cx| {
                dispatch_sign_now(
                    UiAction::OpenModal(ModalKind::SignDocument {
                        target_field: Some(field_name.clone()),
                        target_page: page_index,
                        target_rect: rect,
                    }),
                    window,
                    cx,
                );
            },
        )));
    }

    row.into_any_element()
}

fn render_sig_meta_line(label: &'static str, value: &str, theme: Theme) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(6.0))
        .text_size(px(11.0))
        .child(
            div()
                .w(px(44.0))
                .flex_shrink_0()
                .text_color(theme.text_muted)
                .child(label),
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
