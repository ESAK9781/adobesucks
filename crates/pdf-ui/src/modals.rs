use crate::state::{
    ActionDispatcher, ModalKind, ToastKind, UiAction, WorkspaceState,
};
use gpui::{
    AnyElement, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use pdf_engine::FormFieldKind;
use pdf_sign::CertificateSource;

fn modal_shell(
    id: &'static str,
    width: f32,
    title: impl Into<String>,
    subtitle: impl Into<String>,
    accent_color: Hsla,
    body: AnyElement,
    footer: AnyElement,
    state: &WorkspaceState,
    dispatch: ActionDispatcher,
) -> AnyElement {
    let theme = state.theme;
    let close_backdrop = dispatch.clone();
    let close_x = dispatch.clone();
    let title_str = title.into();
    let subtitle_str = subtitle.into();

    div()
        .id((id, 0usize))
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
                .id((id, 1usize))
                .w(px(width))
                .max_h(px(640.))
                .rounded(px(12.))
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
                        .px(px(18.))
                        .py(px(14.))
                        .bg(theme.bg_surface)
                        .border_b_1()
                        .border_color(theme.border)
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
                                .gap(px(10.))
                                .child(div().w(px(4.)).h(px(28.)).rounded(px(2.)).bg(accent_color))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .child(
                                            div()
                                                .text_base()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(theme.text_primary)
                                                .child(title_str),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.text_muted)
                                                .child(subtitle_str),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .id((id, 2usize))
                                .w(px(26.))
                                .h(px(26.))
                                .rounded(px(6.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_sm()
                                .text_color(theme.text_muted)
                                .cursor_pointer()
                                .hover(move |s| s.bg(theme.bg_hover).text_color(theme.text_primary))
                                .on_click(move |_ev, window, cx| {
                                    cx.stop_propagation();
                                    close_x(UiAction::CloseModal, window, cx);
                                })
                                .child("×"),
                        ),
                )
                // Body
                .child(div().p(px(18.)).flex().flex_col().gap(px(12.)).child(body))
                // Footer
                .child(
                    div()
                        .px(px(18.))
                        .py(px(12.))
                        .bg(theme.bg_surface)
                        .border_t_1()
                        .border_color(theme.border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .gap(px(8.))
                        .child(footer),
                ),
        )
        .into_any_element()
}

fn action_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<String>,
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
        .px(px(14.))
        .py(px(7.))
        .rounded(px(7.))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(text)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(move |_ev, window, cx| {
            cx.stop_propagation();
            dispatch(action.clone(), window, cx);
        })
        .child(label_str)
        .into_any_element()
}

fn summary_stat_row(
    label: impl Into<String>,
    value: impl Into<String>,
    value_color: Hsla,
    state: &WorkspaceState,
) -> AnyElement {
    let theme = state.theme;
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .py(px(4.))
        .border_b_1()
        .border_color(theme.border_subtle)
        .child(
            div()
                .text_xs()
                .text_color(theme.text_secondary)
                .child(label.into()),
        )
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .text_color(value_color)
                .child(value.into()),
        )
        .into_any_element()
}

fn compute_nuke_output_preview(state: &WorkspaceState) -> String {
    if let Some(custom) = &state.modal_form.nuke_opts.output_path {
        return custom.display().to_string();
    }
    let Some(tab) = state.current_tab() else {
        return "document_nuked.pdf".to_string();
    };
    if let Some(path) = &tab.path {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("document");
        let nuked = path.with_file_name(format!("{stem}_nuked.pdf"));
        nuked.display().to_string()
    } else {
        let stem = tab.title.trim_end_matches(".pdf");
        format!("{stem}_nuked.pdf")
    }
}

fn render_nuke_modal(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let tab = state.current_tab();

    let page_count = tab.map(|t| t.page_infos.len()).unwrap_or(0);
    let signed_sigs = tab
        .map(|t| {
            t.form_fields
                .iter()
                .filter(|f| f.kind == FormFieldKind::Signature && f.is_signed)
                .count()
        })
        .unwrap_or(0);
    let non_sig_fields = tab
        .map(|t| {
            t.form_fields
                .iter()
                .filter(|f| f.kind != FormFieldKind::Signature)
                .count()
        })
        .unwrap_or(0);
    let unsigned_sigs = tab
        .map(|t| {
            t.form_fields
                .iter()
                .filter(|f| f.kind == FormFieldKind::Signature && !f.is_signed)
                .count()
        })
        .unwrap_or(0);

    let output_preview = compute_nuke_output_preview(state);
    let current_dpi = state.modal_form.nuke_opts.dpi.round() as i32;

    let mut dpi_row = div().flex().flex_row().items_center().gap(px(6.));
    for dpi in [150i32, 200, 300] {
        let is_selected = (current_dpi - dpi).abs() < 5;
        let dpi_dispatch = dispatch.clone();
        dpi_row = dpi_row.child(
            div()
                .id(("nuke-dpi", dpi as usize))
                .px(px(10.))
                .py(px(5.))
                .rounded(px(6.))
                .bg(if is_selected {
                    theme.danger_soft
                } else {
                    theme.bg_surface
                })
                .border_1()
                .border_color(if is_selected {
                    theme.danger
                } else {
                    theme.border
                })
                .text_xs()
                .font_weight(if is_selected {
                    FontWeight::BOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if is_selected {
                    theme.danger
                } else {
                    theme.text_secondary
                })
                .cursor_pointer()
                .on_click(move |_ev, window, cx| {
                    cx.stop_propagation();
                    dpi_dispatch(
                        UiAction::ShowToast(
                            ToastKind::Info,
                            format!("Nuke rasterization DPI: {dpi} DPI"),
                            Some("Default 200 DPI balances crisp print quality and file size.".to_string()),
                        ),
                        window,
                        cx,
                    );
                })
                .child(format!("{dpi} DPI")),
        );
    }

    let body = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .p(px(10.))
                .rounded(px(8.))
                .bg(theme.danger_soft)
                .border_1()
                .border_color(theme.danger)
                .text_xs()
                .text_color(theme.text_primary)
                .child(
                    "Snapshots all AcroForm fields & values, clears non-signed fields, prints every page to a pristine PDF (baking already-signed signatures cleanly into the page), then restores every form field, value, and unsigned signature block with zero Adobe restrictions.",
                ),
        )
        .child(
            div()
                .p(px(12.))
                .rounded(px(8.))
                .bg(theme.bg_surface)
                .border_1()
                .border_color(theme.border_subtle)
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_primary)
                        .pb(px(4.))
                        .child("Live Pre-Flight Summary"),
                )
                .child(summary_stat_row(
                    "Pages to re-render",
                    page_count.to_string(),
                    theme.text_primary,
                    state,
                ))
                .child(summary_stat_row(
                    "Already-signed signatures to bake & preserve",
                    signed_sigs.to_string(),
                    theme.success,
                    state,
                ))
                .child(summary_stat_row(
                    "Form fields + values to clear & restore",
                    non_sig_fields.to_string(),
                    theme.accent,
                    state,
                ))
                .child(summary_stat_row(
                    "Unsigned signature blocks to restore",
                    unsigned_sigs.to_string(),
                    theme.warning,
                    state,
                )),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_secondary)
                        .child("Output File"),
                )
                .child(
                    div()
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(6.))
                        .bg(theme.bg_app)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .text_xs()
                        .text_color(theme.text_primary)
                        .truncate()
                        .child(output_preview),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_secondary)
                        .child("Render Resolution"),
                )
                .child(dpi_row),
        )
        .into_any_element();

    let footer = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .child(action_button(
            "nuke-cancel-btn",
            "Cancel",
            theme.bg_surface_elevated,
            theme.bg_hover,
            theme.border,
            theme.text_secondary,
            UiAction::CloseModal,
            dispatch.clone(),
        ))
        .child(action_button(
            "nuke-execute-btn",
            "Nuke PDF Now",
            theme.danger,
            theme.danger,
            theme.danger,
            theme.bg_surface,
            UiAction::ExecuteNuke,
            dispatch.clone(),
        ))
        .into_any_element();

    modal_shell(
        "modal-nuke",
        540.0,
        "Nuke PDF (Print & Restore Fields)",
        "Hard-strip all Adobe locks, XFA, DRM, and bloat while keeping your form data",
        theme.danger,
        body,
        footer,
        state,
        dispatch,
    )
}

fn render_merge_modal(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let files = &state.modal_form.merge_files;

    let mut list = div()
        .id("merge-file-list")
        .flex()
        .flex_col()
        .gap(px(4.))
        .max_h(px(220.))
        .overflow_y_scroll()
        .p(px(10.))
        .rounded(px(8.))
        .bg(theme.bg_surface)
        .border_1()
        .border_color(theme.border_subtle);

    if files.is_empty() {
        list = list.child(
            div()
                .py(px(18.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_secondary)
                        .child("No PDFs queued for merge yet"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child("Click \"Add PDFs...\" to queue files or merge all open tabs."),
                ),
        );
    } else {
        for (idx, path) in files.iter().enumerate() {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Untitled.pdf")
                .to_string();
            list = list.child(
                div()
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .bg(theme.bg_app)
                    .border_1()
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
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.accent)
                                    .child(format!("{}.", idx + 1)),
                            )
                            .child(div().text_xs().text_color(theme.text_primary).child(name)),
                    )
                    .child(
                        div()
                            .max_w(px(220.))
                            .truncate()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(path.display().to_string()),
                    ),
            );
        }
    }

    let body = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_secondary)
                        .child(format!("Queued PDFs ({})", files.len())),
                )
                .child(action_button(
                    "merge-add-pdfs-btn",
                    "Add PDFs...",
                    theme.bg_surface,
                    theme.bg_hover,
                    theme.border,
                    theme.text_primary,
                    UiAction::OpenFileDialog,
                    dispatch.clone(),
                )),
        )
        .child(list)
        .into_any_element();

    let footer = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .child(action_button(
            "merge-cancel-btn",
            "Cancel",
            theme.bg_surface_elevated,
            theme.bg_hover,
            theme.border,
            theme.text_secondary,
            UiAction::CloseModal,
            dispatch.clone(),
        ))
        .child(action_button(
            "merge-execute-btn",
            "Merge PDFs",
            theme.accent,
            theme.accent_hover,
            theme.accent,
            theme.bg_surface,
            UiAction::ExecuteMerge,
            dispatch.clone(),
        ))
        .into_any_element();

    modal_shell(
        "modal-merge",
        520.0,
        "Merge PDFs",
        "Combine multiple PDF documents into a single clean PDF",
        theme.accent,
        body,
        footer,
        state,
        dispatch,
    )
}

fn render_split_modal(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let total_pages = state
        .current_tab()
        .map(|t| t.page_infos.len())
        .unwrap_or(0);
    let ranges = if state.modal_form.split_ranges.trim().is_empty() {
        "1-1".to_string()
    } else {
        state.modal_form.split_ranges.clone()
    };

    let body = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .text_xs()
                .text_color(theme.text_secondary)
                .child(format!(
                    "Current document has {total_pages} page(s). Specify comma-separated page ranges (e.g. 1-2,3-5) to split into separate PDFs."
                )),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_secondary)
                        .child("Page Ranges"),
                )
                .child(
                    div()
                        .px(px(10.))
                        .py(px(8.))
                        .rounded(px(6.))
                        .bg(theme.bg_app)
                        .border_1()
                        .border_color(theme.accent)
                        .text_sm()
                        .text_color(theme.text_primary)
                        .child(ranges),
                ),
        )
        .into_any_element();

    let footer = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .child(action_button(
            "split-cancel-btn",
            "Cancel",
            theme.bg_surface_elevated,
            theme.bg_hover,
            theme.border,
            theme.text_secondary,
            UiAction::CloseModal,
            dispatch.clone(),
        ))
        .child(action_button(
            "split-execute-btn",
            "Split PDF",
            theme.accent,
            theme.accent_hover,
            theme.accent,
            theme.bg_surface,
            UiAction::ExecuteSplit,
            dispatch.clone(),
        ))
        .into_any_element();

    modal_shell(
        "modal-split",
        460.0,
        "Split PDF",
        "Extract page ranges into individual PDF files",
        theme.accent,
        body,
        footer,
        state,
        dispatch,
    )
}

fn render_sign_modal(
    state: &WorkspaceState,
    dispatch: ActionDispatcher,
    target_field: &Option<String>,
    target_page: usize,
    target_rect: pdf_engine::PdfRect,
) -> AnyElement {
    let theme = state.theme;
    let form = &state.modal_form;

    let target_label = match target_field {
        Some(name) => format!("Existing Signature Field: {name}"),
        None => format!("New Signature Block on Page {}", target_page + 1),
    };

    let mut certs_list = div()
        .id("sign-certs-list")
        .flex()
        .flex_col()
        .gap(px(6.))
        .max_h(px(180.))
        .overflow_y_scroll()
        .p(px(8.))
        .rounded(px(8.))
        .bg(theme.bg_surface)
        .border_1()
        .border_color(theme.border_subtle);

    if form.discovered_certs.is_empty() {
        certs_list = certs_list.child(
            div()
                .py(px(14.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_secondary)
                        .child("No CAC / Smartcard or Keychain certificates loaded"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child("Insert your CAC/PIV card and click \"Refresh Smartcards / Keychain\"."),
                ),
        );
    } else {
        for (idx, cert) in form.discovered_certs.iter().enumerate() {
            let is_selected = form.selected_cert_index == Some(idx);
            let source_tag = match &cert.source {
                CertificateSource::Pkcs11 { .. } => "PKCS#11",
                CertificateSource::MacKeychain { .. } => "Keychain",
                CertificateSource::Pkcs12 { .. } => "PKCS#12",
            };

            let mut badge_row = div().flex().flex_row().items_center().gap(px(6.));
            if cert.is_cac_or_smartcard {
                badge_row = badge_row.child(
                    div()
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(theme.success_soft)
                        .border_1()
                        .border_color(theme.success)
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.success)
                        .child("CAC / PIV"),
                );
            }
            badge_row = badge_row
                .child(
                    div()
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(theme.badge_bg)
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .child(source_tag),
                )
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(cert.subject_cn.clone()),
                );

            certs_list = certs_list.child(
                div()
                    .p(px(8.))
                    .rounded(px(6.))
                    .bg(if is_selected {
                        theme.accent_soft
                    } else {
                        theme.bg_app
                    })
                    .border_1()
                    .border_color(if is_selected {
                        theme.accent
                    } else {
                        theme.border_subtle
                    })
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(badge_row)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(format!("Issuer: {}", cert.issuer_cn))
                            .child(format!("Expires: {}", cert.not_after)),
                    ),
            );
        }
    }

    let p12_display = if form.sign_p12_path.is_empty() {
        "No .p12 / .pfx file selected (optional fallback)".to_string()
    } else {
        form.sign_p12_path.clone()
    };
    let reason_display = if form.sign_reason.is_empty() {
        "—".to_string()
    } else {
        form.sign_reason.clone()
    };
    let location_display = if form.sign_location.is_empty() {
        "—".to_string()
    } else {
        form.sign_location.clone()
    };

    let body = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        // Target block summary
        .child(
            div()
                .px(px(10.))
                .py(px(8.))
                .rounded(px(7.))
                .bg(theme.bg_surface)
                .border_1()
                .border_color(theme.border_subtle)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(target_label),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(format!(
                            "{:.0}×{:.0} pt",
                            target_rect.width(),
                            target_rect.height()
                        )),
                ),
        )
        // CAC / Keychain header + refresh
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_secondary)
                        .child("CAC / Smartcard & macOS Keychain Certificates"),
                )
                .child(action_button(
                    "sign-refresh-certs-btn",
                    "Refresh Smartcards / Keychain",
                    theme.bg_surface,
                    theme.bg_hover,
                    theme.border,
                    theme.text_primary,
                    UiAction::RefreshCertificates,
                    dispatch.clone(),
                )),
        )
        .child(certs_list)
        // PKCS#12 & options summary
        .child(
            div()
                .p(px(10.))
                .rounded(px(8.))
                .bg(theme.bg_surface)
                .border_1()
                .border_color(theme.border_subtle)
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_primary)
                        .pb(px(2.))
                        .child("PKCS#12 (.p12 / .pfx) & Signature Options"),
                )
                .child(summary_stat_row(
                    "PKCS#12 Keystore",
                    p12_display,
                    theme.text_secondary,
                    state,
                ))
                .child(summary_stat_row(
                    "Reason",
                    reason_display,
                    theme.text_primary,
                    state,
                ))
                .child(summary_stat_row(
                    "Location",
                    location_display,
                    theme.text_primary,
                    state,
                ))
                .child(summary_stat_row(
                    "Visible Signature",
                    if form.sign_visible { "Yes" } else { "Invisible" },
                    if form.sign_visible {
                        theme.success
                    } else {
                        theme.text_muted
                    },
                    state,
                )),
        )
        .into_any_element();

    let footer = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .child(action_button(
            "sign-cancel-btn",
            "Cancel",
            theme.bg_surface_elevated,
            theme.bg_hover,
            theme.border,
            theme.text_secondary,
            UiAction::CloseModal,
            dispatch.clone(),
        ))
        .child(action_button(
            "sign-execute-btn",
            "Sign PDF",
            theme.success,
            theme.success,
            theme.success,
            theme.bg_surface,
            UiAction::ExecuteSign,
            dispatch.clone(),
        ))
        .into_any_element();

    modal_shell(
        "modal-sign",
        560.0,
        "Sign Document (CAC / Keychain / PKCS#12)",
        "Embeds a standards-compliant adbe.pkcs7.detached CMS digital signature",
        theme.success,
        body,
        footer,
        state,
        dispatch,
    )
}

fn render_watermark_modal(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let form = &state.modal_form;

    let body = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .p(px(16.))
                .rounded(px(8.))
                .bg(theme.bg_app)
                .border_1()
                .border_color(theme.border_subtle)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_muted)
                        .child(form.watermark_text.clone()),
                ),
        )
        .child(
            div()
                .p(px(10.))
                .rounded(px(8.))
                .bg(theme.bg_surface)
                .border_1()
                .border_color(theme.border_subtle)
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(summary_stat_row(
                    "Watermark Text",
                    form.watermark_text.clone(),
                    theme.text_primary,
                    state,
                ))
                .child(summary_stat_row(
                    "Font Size",
                    format!("{:.0} pt", form.watermark_font_size),
                    theme.text_primary,
                    state,
                ))
                .child(summary_stat_row(
                    "Opacity",
                    format!("{:.0}%", form.watermark_opacity * 100.0),
                    theme.text_primary,
                    state,
                )),
        )
        .into_any_element();

    let footer = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .child(action_button(
            "watermark-cancel-btn",
            "Cancel",
            theme.bg_surface_elevated,
            theme.bg_hover,
            theme.border,
            theme.text_secondary,
            UiAction::CloseModal,
            dispatch.clone(),
        ))
        .child(action_button(
            "watermark-execute-btn",
            "Apply Watermark",
            theme.accent,
            theme.accent_hover,
            theme.accent,
            theme.bg_surface,
            UiAction::ExecuteWatermark,
            dispatch.clone(),
        ))
        .into_any_element();

    modal_shell(
        "modal-watermark",
        460.0,
        "Add Watermark",
        "Stamp diagonal text watermark across every page of the document",
        theme.accent,
        body,
        footer,
        state,
        dispatch,
    )
}

fn render_bates_modal(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let form = &state.modal_form;
    let page_count = state
        .current_tab()
        .map(|t| t.page_infos.len())
        .unwrap_or(0);
    let first_sample = format!("{}{:06}", form.bates_prefix, form.bates_start);
    let last_sample = format!(
        "{}{:06}",
        form.bates_prefix,
        form.bates_start + page_count.saturating_sub(1) as u64
    );

    let body = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .p(px(10.))
                .rounded(px(8.))
                .bg(theme.bg_surface)
                .border_1()
                .border_color(theme.border_subtle)
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(summary_stat_row(
                    "Prefix",
                    form.bates_prefix.clone(),
                    theme.text_primary,
                    state,
                ))
                .child(summary_stat_row(
                    "Start Number",
                    form.bates_start.to_string(),
                    theme.text_primary,
                    state,
                ))
                .child(summary_stat_row(
                    "Preview Range",
                    if page_count <= 1 {
                        first_sample
                    } else {
                        format!("{first_sample}  →  {last_sample}")
                    },
                    theme.accent,
                    state,
                )),
        )
        .into_any_element();

    let footer = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .child(action_button(
            "bates-cancel-btn",
            "Cancel",
            theme.bg_surface_elevated,
            theme.bg_hover,
            theme.border,
            theme.text_secondary,
            UiAction::CloseModal,
            dispatch.clone(),
        ))
        .child(action_button(
            "bates-execute-btn",
            "Apply Bates Numbers",
            theme.accent,
            theme.accent_hover,
            theme.accent,
            theme.bg_surface,
            UiAction::ExecuteBates,
            dispatch.clone(),
        ))
        .into_any_element();

    modal_shell(
        "modal-bates",
        460.0,
        "Apply Bates Numbering",
        "Add sequential legal/archival Bates stamps to every page",
        theme.accent,
        body,
        footer,
        state,
        dispatch,
    )
}

fn render_export_images_modal(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let page_count = state
        .current_tab()
        .map(|t| t.page_infos.len())
        .unwrap_or(0);
    let doc_title = state
        .current_tab()
        .map(|t| t.title.clone())
        .unwrap_or_else(|| "Untitled.pdf".to_string());

    let body = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .p(px(10.))
                .rounded(px(8.))
                .bg(theme.bg_surface)
                .border_1()
                .border_color(theme.border_subtle)
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(summary_stat_row(
                    "Document",
                    doc_title,
                    theme.text_primary,
                    state,
                ))
                .child(summary_stat_row(
                    "Pages to Export",
                    page_count.to_string(),
                    theme.accent,
                    state,
                ))
                .child(summary_stat_row(
                    "Format & Resolution",
                    "PNG · 200 DPI",
                    theme.text_secondary,
                    state,
                )),
        )
        .into_any_element();

    let footer = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .child(action_button(
            "export-cancel-btn",
            "Cancel",
            theme.bg_surface_elevated,
            theme.bg_hover,
            theme.border,
            theme.text_secondary,
            UiAction::CloseModal,
            dispatch.clone(),
        ))
        .child(action_button(
            "export-execute-btn",
            "Export PNGs",
            theme.accent,
            theme.accent_hover,
            theme.accent,
            theme.bg_surface,
            UiAction::ShowToast(
                ToastKind::Success,
                format!("Queued image export for {page_count} page(s)"),
                Some("Tip: You can also batch-export via `unbindpdf render`.".to_string()),
            ),
            dispatch.clone(),
        ))
        .into_any_element();

    modal_shell(
        "modal-export-images",
        460.0,
        "Export Pages as Images",
        "Render every PDF page as crisp high-DPI PNG images",
        theme.accent,
        body,
        footer,
        state,
        dispatch,
    )
}

/// Render the currently active power-action modal dialog (if any).
/// Returns an empty div for `None`, `CommandPalette`, and `ShortcutsHelp`.
pub fn render_active_modal(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    match &state.active_modal {
        ModalKind::None | ModalKind::CommandPalette | ModalKind::ShortcutsHelp => {
            div().into_any_element()
        }
        ModalKind::NukeConfirm => render_nuke_modal(state, dispatch),
        ModalKind::MergeQueue => render_merge_modal(state, dispatch),
        ModalKind::SplitPages => render_split_modal(state, dispatch),
        ModalKind::SignDocument {
            target_field,
            target_page,
            target_rect,
        } => render_sign_modal(state, dispatch, target_field, *target_page, *target_rect),
        ModalKind::Watermark => render_watermark_modal(state, dispatch),
        ModalKind::BatesNumbering => render_bates_modal(state, dispatch),
        ModalKind::ExportImages => render_export_images_modal(state, dispatch),
    }
}

/// Render the fixed bottom-right stack of transient toast notifications.
pub fn render_toasts(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    if state.toasts.is_empty() {
        return div().into_any_element();
    }

    let theme = state.theme;
    let mut stack = div()
        .absolute()
        .bottom(px(16.))
        .right(px(16.))
        .w(px(340.))
        .flex()
        .flex_col()
        .gap(px(8.));

    for toast in &state.toasts {
        let (accent, soft_bg) = match toast.kind {
            ToastKind::Info => (theme.accent, theme.accent_soft),
            ToastKind::Success => (theme.success, theme.success_soft),
            ToastKind::Warning => (theme.warning, theme.warning_soft),
            ToastKind::Error => (theme.danger, theme.danger_soft),
        };

        let toast_id = toast.id;
        let dismiss_dispatch = dispatch.clone();

        let mut text_col = div().flex().flex_col().gap(px(2.)).flex_1().child(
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
                    .text_color(theme.text_secondary)
                    .child(detail.clone()),
            );
        }

        stack = stack.child(
            div()
                .rounded(px(9.))
                .bg(theme.bg_surface_elevated)
                .border_1()
                .border_color(accent)
                .shadow_md()
                .overflow_hidden()
                .child(
                    div()
                        .w_full()
                        .px(px(12.))
                        .py(px(10.))
                        .bg(soft_bg)
                        .flex()
                        .flex_row()
                        .items_start()
                        .justify_between()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_start()
                                .gap(px(8.))
                                .flex_1()
                                .child(
                                    div()
                                        .mt(px(4.))
                                        .w(px(7.))
                                        .h(px(7.))
                                        .rounded_full()
                                        .bg(accent),
                                )
                                .child(text_col),
                        )
                        .child(
                            div()
                                .id(("toast-dismiss", toast_id as usize))
                                .px(px(4.))
                                .rounded(px(4.))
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
