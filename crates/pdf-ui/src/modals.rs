//! Modal sheets (merge, nuke, split, sign, watermark, Bates, export) and toasts.

use crate::actions_modals::nuke_default_output;
use crate::state::{
    ActionDispatcher, ModalFlag, ModalKind, ModalSetting, TextTarget, ToastKind, UiAction,
    WorkspaceState,
};
use crate::theme::Theme;
use crate::widgets::text_input;
use gpui::{
    AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};
use std::path::Path;

const LABEL_W: f32 = 110.0;

struct Primary {
    label: &'static str,
    action: UiAction,
    enabled: bool,
}

fn modal_shell(
    id: &'static str,
    width: f32,
    title: &str,
    help: Option<String>,
    rows: Vec<AnyElement>,
    primary: Primary,
    state: &WorkspaceState,
    dispatch: ActionDispatcher,
) -> AnyElement {
    let theme = state.theme;
    let busy = state.modal_form.modal_busy;
    let close_backdrop = dispatch.clone();

    let mut header = div()
        .px(px(16.))
        .pt(px(14.))
        .pb(px(10.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(title.to_string()),
        );
    if let Some(h) = help {
        header = header.child(div().text_xs().text_color(theme.text_muted).child(h));
    }

    let body = div()
        .id(SharedString::from(format!("{id}-body")))
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(16.))
        .py(px(8.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .children(rows);

    let footer = div()
        .px(px(16.))
        .py(px(10.))
        .border_t_1()
        .border_color(theme.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .child(button(
            "modal-cancel",
            "Cancel",
            UiAction::CloseModal,
            false,
            true,
            theme,
            dispatch.clone(),
        ))
        .child(button(
            "modal-primary",
            if busy { "Working…" } else { primary.label },
            primary.action,
            true,
            primary.enabled && !busy,
            theme,
            dispatch.clone(),
        ));

    div()
        .id(SharedString::from(format!("{id}-backdrop")))
        .debug_selector(move || format!("{id}-backdrop"))
        .absolute()
        .inset_0()
        .occlude()
        .bg(theme.shadow_overlay)
        .flex()
        .items_center()
        .justify_center()
        .on_click(move |_ev, window, cx| close_backdrop(UiAction::CloseModal, window, cx))
        .child(
            div()
                .id(SharedString::from(format!("{id}-panel")))
                .debug_selector(move || format!("{id}-panel"))
                .w(px(width))
                .max_h(px(600.))
                .rounded(px(10.))
                .bg(theme.bg_surface_elevated)
                .border_1()
                .border_color(theme.border)
                .shadow_lg()
                .flex()
                .flex_col()
                .overflow_hidden()
                .on_click(|_ev, _window, cx| cx.stop_propagation())
                .child(header)
                .child(body)
                .child(footer),
        )
        .into_any_element()
}

fn button(
    id: &'static str,
    label: &str,
    action: UiAction,
    primary: bool,
    enabled: bool,
    theme: Theme,
    dispatch: ActionDispatcher,
) -> AnyElement {
    let mut b = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .h(px(26.))
        .px(px(12.))
        .flex()
        .items_center()
        .rounded(px(5.))
        .border_1()
        .text_xs()
        .whitespace_nowrap()
        .border_color(theme.border)
        .bg(if primary { theme.bg_active } else { theme.bg_surface })
        .text_color(theme.text_primary)
        .font_weight(if primary { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
        .child(label.to_string());
    if enabled {
        b = b
            .cursor_pointer()
            .hover(move |s| s.bg(theme.bg_hover))
            .on_click(move |_ev, window, cx| {
                cx.stop_propagation();
                dispatch(action.clone(), window, cx);
            });
    } else {
        b = b.opacity(0.45);
    }
    b.into_any_element()
}

fn small_button(
    id: SharedString,
    label: &str,
    action: UiAction,
    enabled: bool,
    theme: Theme,
    dispatch: ActionDispatcher,
) -> AnyElement {
    let sel = id.to_string();
    let mut b = div()
        .id(id)
        .debug_selector(move || sel)
        .h(px(22.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(4.))
        .border_1()
        .border_color(theme.border)
        .text_xs()
        .whitespace_nowrap()
        .text_color(theme.text_secondary)
        .child(label.to_string());
    if enabled {
        b = b
            .cursor_pointer()
            .hover(move |s| s.bg(theme.bg_hover))
            .on_click(move |_ev, window, cx| {
                cx.stop_propagation();
                dispatch(action.clone(), window, cx);
            });
    } else {
        b = b.opacity(0.4);
    }
    b.into_any_element()
}

/// Labeled form row: fixed-width label column on the left, control on the right.
fn form_row(label: &str, control: AnyElement, theme: Theme) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(12.))
        .child(
            div()
                .w(px(LABEL_W))
                .flex_shrink_0()
                .pt(px(6.))
                .text_xs()
                .text_color(theme.text_secondary)
                .child(label.to_string()),
        )
        .child(div().flex_1().min_w_0().child(control))
        .into_any_element()
}

fn stack(children: Vec<AnyElement>, gap: f32) -> AnyElement {
    div().flex().flex_col().gap(px(gap)).children(children).into_any_element()
}

fn note(text: impl Into<String>, color: gpui::Hsla) -> AnyElement {
    div().text_xs().text_color(color).child(text.into()).into_any_element()
}

fn segmented(
    prefix: &'static str,
    items: Vec<(String, bool, UiAction)>,
    theme: Theme,
    dispatch: ActionDispatcher,
) -> AnyElement {
    let mut row = div()
        .flex()
        .flex_row()
        .rounded(px(5.))
        .border_1()
        .border_color(theme.border)
        .overflow_hidden()
        .h(px(24.))
        .w_auto();
    let n = items.len();
    for (i, (label, selected, action)) in items.into_iter().enumerate() {
        let d = dispatch.clone();
        let mut seg = div()
            .id(SharedString::from(format!("{prefix}-{i}")))
            .debug_selector(move || format!("{prefix}-{i}"))
            .px(px(10.))
            .flex()
            .items_center()
            .text_xs()
            .whitespace_nowrap()
            .cursor_pointer()
            .text_color(if selected { theme.text_primary } else { theme.text_muted })
            .bg(if selected { theme.bg_active } else { gpui::transparent_black() })
            .hover(move |s| s.bg(theme.bg_hover))
            .on_click(move |_ev, window, cx| {
                cx.stop_propagation();
                d(action.clone(), window, cx);
            })
            .child(label);
        if i + 1 < n {
            seg = seg.border_r_1().border_color(theme.border);
        }
        row = row.child(seg);
    }
    div().flex().flex_row().child(row).into_any_element()
}

fn checkbox(
    id: &'static str,
    label: &str,
    checked: bool,
    action: UiAction,
    theme: Theme,
    dispatch: ActionDispatcher,
) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .cursor_pointer()
        .on_click(move |_ev, window, cx| {
            cx.stop_propagation();
            dispatch(action.clone(), window, cx);
        })
        .child(
            div()
                .w(px(14.))
                .h(px(14.))
                .rounded(px(3.))
                .border_1()
                .border_color(theme.text_muted)
                .bg(if checked { theme.text_secondary } else { gpui::transparent_black() })
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.bg_app)
                .text_size(px(10.))
                .child(if checked { "✓" } else { "" }),
        )
        .child(div().text_xs().text_color(theme.text_primary).child(label.to_string()))
        .into_any_element()
}

/// Path text with a "Change…" button.
/// `~`-relative path, trimmed from the left so the file/folder name stays visible.
fn short_path(path: &str) -> String {
    let mut p = path.to_string();
    if let Some(home) = std::env::var_os("HOME").map(|h| h.to_string_lossy().into_owned())
        && !home.is_empty()
        && p.starts_with(&home)
    {
        p = format!("~{}", &p[home.len()..]);
    }
    let n = p.chars().count();
    if n > 44 {
        let tail: String = p.chars().skip(n - 43).collect();
        p = format!("…{tail}");
    }
    p
}

fn path_row(
    id: &'static str,
    path: String,
    action: UiAction,
    theme: Theme,
    dispatch: ActionDispatcher,
) -> AnyElement {
    let path = short_path(&path);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(28.))
                .px(px(8.))
                .flex()
                .items_center()
                .rounded(px(4.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.bg_app)
                .overflow_hidden()
                .text_xs()
                .text_color(theme.text_secondary)
                .whitespace_nowrap()
                .child(path),
        )
        .child(small_button(SharedString::from(id), "Change…", action, true, theme, dispatch))
        .into_any_element()
}

fn dir_display(dir: Option<&Path>, fallback: Option<&Path>) -> String {
    dir.or(fallback)
        .map(|d| d.display().to_string())
        .unwrap_or_else(|| "Choose when saving".to_string())
}

fn seg_items<T: Copy>(
    values: &[(&str, T)],
    is_selected: impl Fn(T) -> bool,
    to_action: impl Fn(T) -> UiAction,
) -> Vec<(String, bool, UiAction)> {
    values.iter().map(|(l, v)| (l.to_string(), is_selected(*v), to_action(*v))).collect()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.5
}

// ---------------------------------------------------------------------------
// Merge
// ---------------------------------------------------------------------------

fn render_merge_modal(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let entries = &state.modal_form.merge_entries;
    let n = entries.len();

    let mut list = div()
        .id("merge-list")
        .max_h(px(260.))
        .overflow_y_scroll()
        .rounded(px(5.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.bg_app)
        .flex()
        .flex_col();
    if entries.is_empty() {
        list = list.child(
            div().p(px(12.)).text_xs().text_color(theme.text_muted).child("No files. Use Add Files to choose PDFs."),
        );
    }
    for (i, e) in entries.iter().enumerate() {
        let mut row = div()
            .px(px(8.))
            .py(px(5.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .w(px(18.))
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(format!("{}", i + 1)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_xs()
                    .text_color(theme.text_primary)
                    .child(e.name.clone()),
            )
            .child(small_button(
                SharedString::from(format!("merge-up-{i}")),
                "Up",
                UiAction::MergeMove(i, -1),
                i > 0,
                theme,
                dispatch.clone(),
            ))
            .child(small_button(
                SharedString::from(format!("merge-down-{i}")),
                "Down",
                UiAction::MergeMove(i, 1),
                i + 1 < n,
                theme,
                dispatch.clone(),
            ))
            .child(small_button(
                SharedString::from(format!("merge-rm-{i}")),
                "Remove",
                UiAction::MergeRemove(i),
                true,
                theme,
                dispatch.clone(),
            ));
        if i + 1 < n {
            row = row.border_b_1().border_color(theme.border_subtle);
        }
        list = list.child(row);
    }

    let rows = vec![
        list.into_any_element(),
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(small_button(
                "merge-add".into(),
                "Add Files…",
                UiAction::MergeAddFiles,
                true,
                theme,
                dispatch.clone(),
            ))
            .child(note(
                if n < 2 { "Add at least two PDFs".to_string() } else { format!("{n} files") },
                theme.text_muted,
            ))
            .into_any_element(),
    ];
    modal_shell(
        "modal-merge",
        500.0,
        "Merge PDFs",
        Some("Files are merged in the order shown.".into()),
        rows,
        Primary { label: "Merge…", action: UiAction::ExecuteMerge, enabled: n >= 2 },
        state,
        dispatch,
    )
}

// ---------------------------------------------------------------------------
// Nuke
// ---------------------------------------------------------------------------

fn render_nuke_modal(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let o = &state.modal_form.nuke_opts;
    let pages = state.current_tab().map(|t| t.page_infos.len()).unwrap_or(0);

    let dpi = segmented(
        "nuke-dpi",
        seg_items(
            &[("150", 150.0f32), ("200", 200.0), ("300", 300.0), ("600", 600.0)],
            |v| close(o.dpi, v),
            |v| UiAction::SetModalSetting(ModalSetting::NukeDpi(v)),
        ),
        theme,
        dispatch.clone(),
    );
    let keep = stack(
        vec![
            checkbox(
                "nuke-fields",
                "Form fields and values",
                o.restore_form_fields,
                UiAction::ToggleModalFlag(ModalFlag::NukeRestoreFields),
                theme,
                dispatch.clone(),
            ),
            checkbox(
                "nuke-unsigned",
                "Empty signature fields",
                o.restore_unsigned_signatures,
                UiAction::ToggleModalFlag(ModalFlag::NukeRestoreUnsigned),
                theme,
                dispatch.clone(),
            ),
            checkbox(
                "nuke-signed",
                "Appearance of signed signatures",
                o.preserve_signed_signatures,
                UiAction::ToggleModalFlag(ModalFlag::NukePreserveSigned),
                theme,
                dispatch.clone(),
            ),
        ],
        8.0,
    );
    let out = o
        .output_path
        .as_ref()
        .map(|p| p.display().to_string())
        .or_else(|| state.current_tab().and_then(nuke_default_output).map(|p| p.display().to_string()))
        .unwrap_or_else(|| "Choose when saving".to_string());

    let rows = vec![
        form_row("Resolution (dpi)", dpi, theme),
        form_row("Keep", keep, theme),
        form_row("Save To", path_row("nuke-out", out, UiAction::ChooseNukeOutput, theme, dispatch.clone()), theme),
    ];
    modal_shell(
        "modal-nuke",
        500.0,
        "Nuke PDF",
        Some(format!(
            "Rebuilds {pages} {} as images to remove restrictions.",
            if pages == 1 { "page" } else { "pages" }
        )),
        rows,
        Primary { label: "Nuke PDF", action: UiAction::ExecuteNuke, enabled: pages > 0 },
        state,
        dispatch,
    )
}

// ---------------------------------------------------------------------------
// Split
// ---------------------------------------------------------------------------

fn render_split_modal(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let f = &state.modal_form;
    let count = state.current_tab().map(|t| t.page_infos.len()).unwrap_or(0);

    let (msg, ok) = if f.split_ranges.trim().is_empty() {
        (note(format!("Document has {count} pages."), theme.text_muted), false)
    } else {
        match crate::parse_page_ranges(&f.split_ranges, count) {
            Ok(r) => (note(format!("Creates {} file(s).", r.len()), theme.text_muted), true),
            Err(e) => (note(e.to_string(), theme.danger), false),
        }
    };
    let input = text_input(state, TextTarget::SplitRanges, &f.split_ranges, "e.g. 1-3, 5, 7-9", dispatch.clone());
    let src_dir = state.current_tab().and_then(|t| t.path.as_deref()).and_then(Path::parent);
    let rows = vec![
        form_row("Pages", stack(vec![input, msg], 4.0), theme),
        form_row(
            "Save In",
            path_row(
                "split-dir",
                dir_display(f.split_dir.as_deref(), src_dir),
                UiAction::ChooseSplitDir,
                theme,
                dispatch.clone(),
            ),
            theme,
        ),
    ];
    modal_shell(
        "modal-split",
        460.0,
        "Split PDF",
        Some("Each range is saved as its own PDF.".into()),
        rows,
        Primary { label: "Split", action: UiAction::ExecuteSplit, enabled: ok },
        state,
        dispatch,
    )
}

// ---------------------------------------------------------------------------
// Sign
// ---------------------------------------------------------------------------

fn render_sign_modal(
    state: &WorkspaceState,
    dispatch: ActionDispatcher,
    target_field: &Option<String>,
    target_page: usize,
) -> AnyElement {
    let theme = state.theme;
    let f = &state.modal_form;
    let help = match target_field {
        Some(name) => format!("Signing field {name}."),
        None => format!("New signature on page {}.", target_page + 1),
    };

    let mut certs = div()
        .id("sign-certs")
        .max_h(px(130.))
        .overflow_y_scroll()
        .rounded(px(5.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.bg_app)
        .flex()
        .flex_col();
    if f.discovered_certs.is_empty() {
        certs = certs.child(
            div().p(px(10.)).text_xs().text_color(theme.text_muted).child("No smartcard certificates found."),
        );
    }
    for (i, c) in f.discovered_certs.iter().enumerate() {
        let selected = f.selected_cert_index == Some(i) && f.sign_p12_path.is_empty();
        let d = dispatch.clone();
        let mut row = div()
            .id(SharedString::from(format!("cert-{i}")))
            .px(px(8.))
            .py(px(5.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .bg(if selected { theme.bg_active } else { gpui::transparent_black() })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_xs()
                            .whitespace_nowrap()
                            .text_color(theme.text_primary)
                            .child(c.subject_cn.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .whitespace_nowrap()
                            .text_color(theme.text_muted)
                            .child(format!("Issued by {}", c.issuer_cn)),
                    ),
            );
        row = row.cursor_pointer().hover(move |s| s.bg(theme.bg_hover));
        row = row.on_click(move |_ev, window, cx| {
            cx.stop_propagation();
            d(UiAction::SelectCertificate(i), window, cx);
        });
        certs = certs.child(row);
    }

    let p12_name = if f.sign_p12_path.is_empty() {
        "No file chosen".to_string()
    } else {
        Path::new(&f.sign_p12_path).file_name().and_then(|s| s.to_str()).unwrap_or("").to_string()
    };
    let file_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .child(small_button("sign-p12".into(), "Choose .p12/.pfx…", UiAction::ChooseP12, true, theme, dispatch.clone()))
        .child(note(p12_name, theme.text_muted))
        .into_any_element();

    let rows = vec![
        form_row(
            "Certificate",
            stack(
                vec![
                    certs.into_any_element(),
                    div()
                        .flex()
                        .flex_row()
                        .child(small_button(
                            "sign-refresh".into(),
                            "Refresh",
                            UiAction::RefreshCertificates,
                            true,
                            theme,
                            dispatch.clone(),
                        ))
                        .into_any_element(),
                ],
                6.0,
            ),
            theme,
        ),
        form_row("Or Use File", file_row, theme),
        form_row(
            "Password / PIN",
            text_input(state, TextTarget::SignPassword, &f.sign_password, "", dispatch.clone()),
            theme,
        ),
        form_row(
            "Reason",
            text_input(state, TextTarget::SignReason, &f.sign_reason, "Optional", dispatch.clone()),
            theme,
        ),
        form_row(
            "Location",
            text_input(state, TextTarget::SignLocation, &f.sign_location, "Optional", dispatch.clone()),
            theme,
        ),
        form_row(
            "Appearance",
            checkbox(
                "sign-visible",
                "Show signature on the page",
                f.sign_visible,
                UiAction::ToggleModalFlag(ModalFlag::SignVisible),
                theme,
                dispatch.clone(),
            ),
            theme,
        ),
    ];
    let ready = !f.sign_p12_path.is_empty() || f.selected_cert_index.is_some();
    modal_shell(
        "modal-sign",
        520.0,
        "Sign Document",
        Some(help),
        rows,
        Primary { label: "Sign…", action: UiAction::ExecuteSign, enabled: ready },
        state,
        dispatch,
    )
}

// ---------------------------------------------------------------------------
// Watermark / Bates
// ---------------------------------------------------------------------------

fn render_watermark_modal(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let f = &state.modal_form;
    let opacity = segmented(
        "wm-opacity",
        seg_items(
            &[("10%", 0.10f32), ("25%", 0.25), ("50%", 0.5), ("75%", 0.75), ("100%", 1.0)],
            |v| (f.watermark_opacity - v).abs() < 0.01,
            |v| UiAction::SetModalSetting(ModalSetting::WatermarkOpacity(v)),
        ),
        theme,
        dispatch.clone(),
    );
    let size = segmented(
        "wm-size",
        seg_items(
            &[("24", 24.0f32), ("48", 48.0), ("72", 72.0), ("96", 96.0)],
            |v| close(f.watermark_font_size, v),
            |v| UiAction::SetModalSetting(ModalSetting::WatermarkSize(v)),
        ),
        theme,
        dispatch.clone(),
    );
    let rot = segmented(
        "wm-rot",
        seg_items(
            &[("0°", 0.0f32), ("45°", 45.0), ("90°", 90.0)],
            |v| close(f.watermark_rotation, v),
            |v| UiAction::SetModalSetting(ModalSetting::WatermarkRotation(v)),
        ),
        theme,
        dispatch.clone(),
    );
    let rows = vec![
        form_row(
            "Text",
            text_input(state, TextTarget::WatermarkText, &f.watermark_text, "CONFIDENTIAL", dispatch.clone()),
            theme,
        ),
        form_row("Opacity", opacity, theme),
        form_row("Font Size", size, theme),
        form_row("Rotation", rot, theme),
    ];
    modal_shell(
        "modal-watermark",
        460.0,
        "Add Watermark",
        Some("Stamped diagonally on every page.".into()),
        rows,
        Primary { label: "Add Watermark", action: UiAction::ExecuteWatermark, enabled: !f.watermark_text.trim().is_empty() },
        state,
        dispatch,
    )
}

fn render_bates_modal(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let f = &state.modal_form;
    let pages = state.current_tab().map(|t| t.page_infos.len()).unwrap_or(0) as u64;
    let start = f.bates_start_text.trim().parse::<u64>().ok();

    let digits = segmented(
        "bates-digits",
        seg_items(
            &[("3", 3usize), ("4", 4), ("5", 5), ("6", 6), ("8", 8)],
            |v| f.bates_digits == v,
            |v| UiAction::SetModalSetting(ModalSetting::BatesDigits(v)),
        ),
        theme,
        dispatch.clone(),
    );
    let pos_row = |prefix: &'static str, items: &[(&str, &'static str)]| {
        segmented(
            prefix,
            seg_items(
                items,
                |v| f.bates_position == v,
                |v| UiAction::SetModalSetting(ModalSetting::BatesPosition(v)),
            ),
            theme,
            dispatch.clone(),
        )
    };
    let position = stack(
        vec![
            pos_row(
                "bates-top",
                &[("Top Left", "top-left"), ("Top Center", "top-center"), ("Top Right", "top-right")],
            ),
            pos_row(
                "bates-bottom",
                &[
                    ("Bottom Left", "bottom-left"),
                    ("Bottom Center", "bottom-center"),
                    ("Bottom Right", "bottom-right"),
                ],
            ),
        ],
        6.0,
    );
    let preview = match start {
        Some(s) => {
            let o = pdf_engine::BatesOptions {
                prefix: f.bates_prefix.clone(),
                start_number: s,
                digits: f.bates_digits,
                ..Default::default()
            };
            note(
                format!(
                    "{} to {}",
                    pdf_engine::pages::bates_label(&o, 0),
                    pdf_engine::pages::bates_label(&o, pages.saturating_sub(1))
                ),
                theme.text_muted,
            )
        }
        None => note("Start must be a whole number.", theme.danger),
    };
    let rows = vec![
        form_row("Prefix", text_input(state, TextTarget::BatesPrefix, &f.bates_prefix, "DOC-", dispatch.clone()), theme),
        form_row(
            "Start At",
            text_input(state, TextTarget::BatesStart, &f.bates_start_text, "1", dispatch.clone()),
            theme,
        ),
        form_row("Digits", digits, theme),
        form_row("Position", position, theme),
        form_row("Preview", preview, theme),
    ];
    modal_shell(
        "modal-bates",
        500.0,
        "Bates Numbering",
        Some("Numbers every page sequentially.".into()),
        rows,
        Primary { label: "Apply", action: UiAction::ExecuteBates, enabled: start.is_some() },
        state,
        dispatch,
    )
}

// ---------------------------------------------------------------------------
// Export images
// ---------------------------------------------------------------------------

fn render_export_images_modal(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let f = &state.modal_form;
    let count = state.current_tab().map(|t| t.page_infos.len()).unwrap_or(0);

    let dpi = segmented(
        "exp-dpi",
        seg_items(
            &[("72", 72.0f32), ("150", 150.0), ("300", 300.0)],
            |v| close(f.export_dpi, v),
            |v| UiAction::SetModalSetting(ModalSetting::ExportDpi(v)),
        ),
        theme,
        dispatch.clone(),
    );
    let format = segmented(
        "exp-fmt",
        seg_items(
            &[("PNG", false), ("JPEG", true)],
            |v| f.export_jpeg == v,
            |v| UiAction::SetModalSetting(ModalSetting::ExportJpeg(v)),
        ),
        theme,
        dispatch.clone(),
    );
    let (msg, ok) = if f.export_pages.trim().is_empty() {
        (note(format!("All {count} pages."), theme.text_muted), true)
    } else {
        match crate::parse_page_ranges(&f.export_pages, count) {
            Ok(r) => {
                let n: usize = r.iter().map(|(a, b)| b - a + 1).sum();
                (note(format!("{n} page(s)."), theme.text_muted), true)
            }
            Err(e) => (note(e.to_string(), theme.danger), false),
        }
    };
    let src_dir = state.current_tab().and_then(|t| t.path.as_deref()).and_then(Path::parent);
    let rows = vec![
        form_row("Resolution (dpi)", dpi, theme),
        form_row("Format", format, theme),
        form_row(
            "Pages",
            stack(
                vec![text_input(state, TextTarget::ExportPages, &f.export_pages, "All pages", dispatch.clone()), msg],
                4.0,
            ),
            theme,
        ),
        form_row(
            "Save In",
            path_row(
                "export-dir",
                dir_display(f.export_dir.as_deref(), src_dir),
                UiAction::ChooseExportDir,
                theme,
                dispatch.clone(),
            ),
            theme,
        ),
    ];
    modal_shell(
        "modal-export",
        480.0,
        "Export Images",
        Some("Saves each page as an image file.".into()),
        rows,
        Primary { label: "Export", action: UiAction::ExecuteExportImages, enabled: ok },
        state,
        dispatch,
    )
}

pub fn render_active_modal(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    match &state.active_modal {
        ModalKind::None | ModalKind::CommandPalette | ModalKind::ShortcutsHelp => div().into_any_element(),
        ModalKind::NukeConfirm => render_nuke_modal(state, dispatch),
        ModalKind::MergeQueue => render_merge_modal(state, dispatch),
        ModalKind::SplitPages => render_split_modal(state, dispatch),
        ModalKind::SignDocument { target_field, target_page, .. } => {
            render_sign_modal(state, dispatch, target_field, *target_page)
        }
        ModalKind::Watermark => render_watermark_modal(state, dispatch),
        ModalKind::BatesNumbering => render_bates_modal(state, dispatch),
        ModalKind::ExportImages => render_export_images_modal(state, dispatch),
        ModalKind::FirstRunSetup => render_first_run_setup_modal(state, dispatch),
    }
}

fn render_first_run_setup_modal(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let f = &state.modal_form;

    let options = stack(
        vec![
            checkbox(
                "setup-install-cli",
                "Install `adobesucks` CLI onto PATH (de-adobe, nuke, merge, strip, split)",
                f.setup_install_cli,
                UiAction::ToggleModalFlag(ModalFlag::SetupInstallCli),
                theme,
                dispatch.clone(),
            ),
            checkbox(
                "setup-install-explorer",
                "Add PDF right-click actions in File Explorer / Finder (Open, Merge, Nuke, Remove Locks — auto-converts Adobe XFA)",
                f.setup_install_explorer,
                UiAction::ToggleModalFlag(ModalFlag::SetupInstallExplorer),
                theme,
                dispatch.clone(),
            ),
        ],
        8.0,
    );

    let note = div()
        .text_xs()
        .text_color(theme.text_muted)
        .child("You can change these anytime from the Command Palette (⌘K → Setup CLI & File Explorer).");

    let primary_label = if f.setup_install_cli || f.setup_install_explorer {
        "Apply Setup"
    } else {
        "Continue Without Installing"
    };

    modal_shell(
        "first-run-setup",
        500.0,
        "Welcome to adobesucks",
        Some("Choose optional system integrations to install right now:".to_string()),
        vec![options, note.into_any_element()],
        Primary {
            label: primary_label,
            action: UiAction::ExecuteFirstRunSetup,
            enabled: true,
        },
        state,
        dispatch,
    )
}

/// Render the fixed bottom-right stack of transient toast notifications.
pub fn render_toasts(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    if state.toasts.is_empty() {
        return div().into_any_element();
    }

    let theme = state.theme;
    let mut stack = div()
        .absolute()
        .bottom(px(14.))
        .right(px(14.))
        .w(px(320.))
        .flex()
        .flex_col()
        .gap(px(6.));

    for toast in &state.toasts {
        let accent = match toast.kind {
            ToastKind::Info => theme.accent,
            ToastKind::Success => theme.success,
            ToastKind::Warning => theme.warning,
            ToastKind::Error => theme.danger,
        };

        let toast_id = toast.id;
        let dismiss_dispatch = dispatch.clone();

        let mut text_col = div().flex().flex_col().gap(px(1.)).flex_1().child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(toast.title.clone()),
        );

        if let Some(detail) = &toast.detail {
            text_col = text_col.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(detail.clone()),
            );
        }

        stack = stack.child(
            div()
                .rounded_lg()
                .bg(theme.bg_surface_elevated)
                .border_1()
                .border_color(theme.border)
                .shadow_md()
                .overflow_hidden()
                .flex()
                .flex_row()
                .items_stretch()
                .child(div().w(px(2.)).flex_shrink_0().bg(accent))
                .child(
                    div()
                        .flex_1()
                        .px(px(10.))
                        .py(px(8.))
                        .flex()
                        .flex_row()
                        .items_start()
                        .justify_between()
                        .gap(px(8.))
                        .child(text_col)
                        .child(
                            div()
                                .id(("toast-dismiss", toast_id as usize))
                                .w(px(18.))
                                .h(px(18.))
                                .rounded(px(4.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(theme.bg_hover).text_color(theme.text_primary)
                                })
                                .on_click(move |_ev, window, cx| {
                                    cx.stop_propagation();
                                    dismiss_dispatch(UiAction::DismissToast(toast_id), window, cx);
                                })
                                .child("×"),
                        ),
                ),
        );
    }

    stack.into_any_element()
}
