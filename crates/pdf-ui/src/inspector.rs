use crate::state::{
    ActionDispatcher, DocumentTab, InspectorTab, ModalKind, UiAction, WorkspaceState,
};
use crate::theme::Theme;
use gpui::{
    AnyElement, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Rgba, SharedString, StatefulInteractiveElement, Styled, div, px, rgb,
};
use pdf_engine::{AnnotationInfo, AnnotationKind, FormFieldInfo, FormFieldKind};

/// Render the slim right Properties, Form Fields & Info inspector (`236px`) for fuckadobe.
pub fn render_inspector(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let tab = state.current_tab();
    let field_count = tab.map(|t| t.form_fields.len()).unwrap_or(0);

    let header_tabs = render_underline_tabs(state.inspector_tab, field_count, theme, &dispatch);

    let body: AnyElement = match tab {
        None => render_empty_state(
            "No Document Open",
            "Open a PDF in fuckadobe to inspect properties, forms, and document info.",
            theme,
        ),
        Some(doc_tab) => match state.inspector_tab {
            InspectorTab::Properties => render_properties_tab(doc_tab, theme, &dispatch),
            InspectorTab::FormFields => render_form_fields_tab(doc_tab, theme, &dispatch),
            InspectorTab::Metadata => render_metadata_tab(doc_tab, theme),
        },
    };

    div()
        .w(px(236.0))
        .h_full()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .bg(theme.bg_surface)
        .border_l_1()
        .border_color(theme.border_subtle)
        .text_color(theme.text_primary)
        .child(header_tabs)
        .child(body)
        .into_any_element()
}

fn render_underline_tabs(
    active: InspectorTab,
    field_count: usize,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let forms_badge =
        (field_count > 0).then(|| (field_count.to_string(), theme.badge_bg, theme.text_muted));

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
            "inspector-tab-properties",
            "Inspect",
            InspectorTab::Properties,
            active == InspectorTab::Properties,
            None,
            theme,
            dispatch,
        ))
        .child(render_tab_item(
            "inspector-tab-forms",
            "Forms",
            InspectorTab::FormFields,
            active == InspectorTab::FormFields,
            forms_badge,
            theme,
            dispatch,
        ))
        .child(render_tab_item(
            "inspector-tab-metadata",
            "Info",
            InspectorTab::Metadata,
            active == InspectorTab::Metadata,
            None,
            theme,
            dispatch,
        ))
        .into_any_element()
}

fn render_tab_item(
    id: &'static str,
    label: &'static str,
    tab_kind: InspectorTab,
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
        .gap(px(3.5))
        .child(label);

    if let Some((text, bg_color, fg_color)) = badge {
        row = row.child(
            div()
                .px(px(4.0))
                .py(px(0.5))
                .rounded_full()
                .bg(bg_color)
                .text_color(fg_color)
                .text_size(px(9.0))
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
        .px(px(3.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_size(px(11.0))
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
            dispatch(UiAction::SetInspectorTab(tab_kind), window, cx);
        })
        .child(row);

    if is_active {
        btn = btn.child(
            div()
                .absolute()
                .bottom_0()
                .left(px(6.0))
                .right(px(6.0))
                .h(px(2.0))
                .rounded_t_full()
                .bg(theme.brand),
        );
    }

    btn.into_any_element()
}

// ============================================================================
// Tab 1: Properties (Selected Annotation / Selected Form Field / Doc Health)
// ============================================================================

fn render_properties_tab(
    tab: &DocumentTab,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    if let Some(annot_id) = tab.selected_annotation_id.as_deref()
        && let Some(annot) = tab.annotations.iter().find(|a| a.id == annot_id)
    {
        return render_selected_annotation(annot, theme, dispatch);
    }

    if let Some(field_name) = tab.selected_field_name.as_deref()
        && let Some(field) = tab.form_fields.iter().find(|f| f.name == field_name)
    {
        return render_selected_field(field, theme, dispatch);
    }

    render_document_health_dashboard(tab, theme, dispatch)
}

fn render_selected_annotation(
    annot: &AnnotationInfo,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let (kind_label, kind_bg, kind_fg) = annotation_kind_badge(&annot.kind, theme);
    let is_redact = annot.kind == AnnotationKind::Redact;
    let page_index = annot.page_index;
    let annot_id = annot.id.clone();

    let dispatch_clear = dispatch.clone();
    let dispatch_jump = dispatch.clone();
    let dispatch_delete = dispatch.clone();
    let dispatch_redact = dispatch.clone();

    let current_swatch = rgb_f32_to_hsla(annot.color);
    let preset_swatches: [[f32; 3]; 5] = [
        [1.0, 0.88, 0.25],  // Yellow
        [0.22, 0.74, 0.49], // Green
        [0.23, 0.51, 0.96], // Blue
        [0.94, 0.27, 0.27], // Red
        [0.12, 0.14, 0.18], // Charcoal
    ];

    let mut content = div()
        .id("inspector-selected-annot-scroll")
        .flex_1()
        .w_full()
        .overflow_y_scroll()
        .p(px(8.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .child(render_pill(kind_label.to_string(), kind_bg, kind_fg))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(theme.text_muted)
                                .child(format!("Page {}", annot.page_index + 1)),
                        ),
                )
                .child(
                    div()
                        .id("inspector-clear-annot-selection")
                        .px(px(5.0))
                        .py(px(1.5))
                        .rounded_sm()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .cursor_pointer()
                        .hover(move |s| s.bg(theme.bg_hover).text_color(theme.text_primary))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            dispatch_clear(UiAction::SelectAnnotation(None), window, cx);
                        })
                        .child("×"),
                ),
        )
        .child(
            div()
                .w_full()
                .p(px(8.0))
                .rounded_md()
                .bg(theme.bg_surface_elevated)
                .border_1()
                .border_color(theme.border_subtle)
                .flex()
                .flex_col()
                .gap(px(7.0))
                .child(render_section_label("CONTENTS", theme))
                .child(
                    div()
                        .w_full()
                        .p(px(7.0))
                        .rounded_sm()
                        .bg(theme.bg_app)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .text_size(px(11.0))
                        .text_color(if annot.contents.as_deref().is_some_and(|c| !c.is_empty()) {
                            theme.text_primary
                        } else {
                            theme.text_muted
                        })
                        .child(
                            annot
                                .contents
                                .as_deref()
                                .filter(|c| !c.is_empty())
                                .unwrap_or("No text contents")
                                .to_string(),
                        ),
                )
                .child(render_prop_row(
                    "Author",
                    annot.author.as_deref().unwrap_or("—"),
                    theme,
                ))
                .child(render_prop_row(
                    "Opacity",
                    &format!("{:.0}%", (annot.opacity * 100.0).clamp(0.0, 100.0)),
                    theme,
                ))
                .child(render_prop_row(
                    "Bounds",
                    &format!(
                        "{:.0} × {:.0} pt",
                        annot.rect.width(),
                        annot.rect.height()
                    ),
                    theme,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(render_section_label("COLOR", theme))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .w(px(20.0))
                                        .h(px(20.0))
                                        .rounded_sm()
                                        .bg(current_swatch)
                                        .border_1()
                                        .border_color(theme.text_primary),
                                )
                                .children(preset_swatches.into_iter().map(|c| {
                                    div()
                                        .w(px(15.0))
                                        .h(px(15.0))
                                        .rounded_full()
                                        .bg(rgb_f32_to_hsla(c))
                                        .border_1()
                                        .border_color(theme.border_subtle)
                                })),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(
                    div()
                        .id("inspector-annot-jump")
                        .w_full()
                        .h(px(28.0))
                        .px(px(8.0))
                        .rounded_md()
                        .bg(theme.bg_surface_elevated)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(theme.bg_hover))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            dispatch_jump(UiAction::GoToPage(page_index), window, cx);
                        })
                        .child(format!("Jump to Page {}", page_index + 1)),
                )
                .child(
                    div()
                        .id("inspector-annot-delete")
                        .w_full()
                        .h(px(28.0))
                        .px(px(8.0))
                        .rounded_md()
                        .bg(theme.danger_soft)
                        .border_1()
                        .border_color(theme.danger)
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.danger)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(theme.danger).text_color(rgb(0xFFFFFF)))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            dispatch_delete(
                                UiAction::RemoveAnnotation {
                                    page_index,
                                    id: annot_id.clone(),
                                },
                                window,
                                cx,
                            );
                        })
                        .child("Delete Annotation"),
                ),
        );

    if is_redact {
        content = content.child(
            div()
                .id("inspector-burn-redactions")
                .w_full()
                .h(px(30.0))
                .px(px(8.0))
                .rounded_md()
                .bg(theme.danger)
                .text_color(rgb(0xFFFFFF))
                .text_size(px(11.0))
                .font_weight(FontWeight::BOLD)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.opacity(0.9))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    dispatch_redact(UiAction::ExecuteApplyRedactions, window, cx);
                })
                .child("Burn In Redactions"),
        );
    }

    content.into_any_element()
}

fn render_selected_field(
    field: &FormFieldInfo,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let (kind_label, kind_bg, kind_fg) = field_kind_badge(&field.kind, theme);
    let dispatch_clear_sel = dispatch.clone();
    let dispatch_jump = dispatch.clone();
    let page_index = field.page_index;

    let value_display = match field.kind {
        FormFieldKind::Checkbox | FormFieldKind::Radio => {
            if field.is_checked {
                "Checked".to_string()
            } else {
                "Unchecked".to_string()
            }
        }
        FormFieldKind::Signature => {
            if field.is_signed {
                "Signed".to_string()
            } else {
                "Unsigned".to_string()
            }
        }
        _ => field
            .value
            .as_deref()
            .filter(|v| !v.is_empty())
            .unwrap_or("Empty")
            .to_string(),
    };

    let mut status_badges = div().flex().flex_row().flex_wrap().gap(px(4.0));
    if field.is_readonly {
        status_badges = status_badges.child(render_pill(
            "Read-Only".to_string(),
            theme.danger_soft,
            theme.danger,
        ));
    } else {
        status_badges = status_badges.child(render_pill(
            "Editable".to_string(),
            theme.success_soft,
            theme.success,
        ));
    }
    if field.is_required {
        status_badges = status_badges.child(render_pill(
            "Required".to_string(),
            theme.warning_soft,
            theme.warning,
        ));
    }
    if field.is_signed {
        status_badges = status_badges.child(render_pill(
            "Signed".to_string(),
            theme.success_soft,
            theme.success,
        ));
    }

    let mut card = div()
        .w_full()
        .p(px(8.0))
        .rounded_md()
        .bg(theme.bg_surface_elevated)
        .border_1()
        .border_color(theme.border_subtle)
        .flex()
        .flex_col()
        .gap(px(7.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(render_section_label("FIELD NAME", theme))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(field.name.clone()),
                ),
        )
        .child(status_badges)
        .child(render_prop_row(
            "Page",
            &format!("Page {}", field.page_index + 1),
            theme,
        ))
        .child(render_prop_row("Value", &value_display, theme));

    if let Some(tooltip) = field.tooltip.as_deref().filter(|t| !t.is_empty()) {
        card = card.child(render_prop_row("Tooltip", tooltip, theme));
    }

    if !field.options.is_empty() {
        let mut opts_col = div().flex().flex_col().gap(px(2.5));
        for (idx, opt) in field.options.iter().enumerate() {
            let is_selected = field.value.as_deref() == Some(opt.as_str());
            let dispatch_opt = dispatch.clone();
            let field_name = field.name.clone();
            let opt_val = opt.clone();

            opts_col = opts_col.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "inspector-field-opt-{idx}"
                    ))))
                    .w_full()
                    .px(px(7.0))
                    .py(px(3.5))
                    .rounded_sm()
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
                    .text_size(px(11.0))
                    .text_color(if is_selected {
                        theme.accent
                    } else {
                        theme.text_secondary
                    })
                    .cursor_pointer()
                    .hover(move |s| s.bg(theme.bg_hover))
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        dispatch_opt(
                            UiAction::UpdateFormField {
                                name: field_name.clone(),
                                value: opt_val.clone(),
                            },
                            window,
                            cx,
                        );
                    })
                    .child(opt.clone()),
            );
        }

        card = card.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(render_section_label("OPTIONS", theme))
                .child(opts_col),
        );
    }

    let mut actions = div().flex().flex_col().gap(px(5.0));

    match field.kind {
        FormFieldKind::Checkbox | FormFieldKind::Radio => {
            let dispatch_toggle = dispatch.clone();
            let field_name = field.name.clone();
            let next_checked = !field.is_checked;
            actions = actions.child(
                div()
                    .id("inspector-field-toggle")
                    .w_full()
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded_md()
                    .bg(theme.accent)
                    .text_color(rgb(0xFFFFFF))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(theme.accent_hover))
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        dispatch_toggle(
                            UiAction::ToggleCheckbox {
                                name: field_name.clone(),
                                checked: next_checked,
                            },
                            window,
                            cx,
                        );
                    })
                    .child(if field.is_checked {
                        "Uncheck Field"
                    } else {
                        "Check Field"
                    }),
            );
        }
        FormFieldKind::Signature if !field.is_signed => {
            let dispatch_sign = dispatch.clone();
            let field_name = field.name.clone();
            let rect = field.rect;
            actions = actions.child(
                div()
                    .id("inspector-field-sign")
                    .w_full()
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded_md()
                    .bg(theme.accent)
                    .text_color(rgb(0xFFFFFF))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::BOLD)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(theme.accent_hover))
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        dispatch_sign(
                            UiAction::OpenModal(ModalKind::SignDocument {
                                target_field: Some(field_name.clone()),
                                target_page: page_index,
                                target_rect: rect,
                            }),
                            window,
                            cx,
                        );
                    })
                    .child("Sign Signature Block"),
            );
        }
        _ => {}
    }

    if field.kind != FormFieldKind::Signature {
        let dispatch_clear_val = dispatch.clone();
        let field_name = field.name.clone();
        let is_toggle = matches!(field.kind, FormFieldKind::Checkbox | FormFieldKind::Radio);

        actions = actions.child(
            div()
                .id("inspector-field-clear-val")
                .w_full()
                .h(px(28.0))
                .px(px(8.0))
                .rounded_md()
                .bg(theme.bg_surface_elevated)
                .border_1()
                .border_color(theme.border_subtle)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_secondary)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(theme.bg_hover).text_color(theme.text_primary))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    if is_toggle {
                        dispatch_clear_val(
                            UiAction::ToggleCheckbox {
                                name: field_name.clone(),
                                checked: false,
                            },
                            window,
                            cx,
                        );
                    } else {
                        dispatch_clear_val(
                            UiAction::UpdateFormField {
                                name: field_name.clone(),
                                value: String::new(),
                            },
                            window,
                            cx,
                        );
                    }
                })
                .child("Clear Value"),
        );
    }

    actions = actions.child(
        div()
            .id("inspector-field-jump")
            .w_full()
            .h(px(28.0))
            .px(px(8.0))
            .rounded_md()
            .bg(theme.bg_surface_elevated)
            .border_1()
            .border_color(theme.border_subtle)
            .text_size(px(11.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.text_primary)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |s| s.bg(theme.bg_hover))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                dispatch_jump(UiAction::GoToPage(page_index), window, cx);
            })
            .child(format!("Jump to Page {}", page_index + 1)),
    );

    div()
        .id("inspector-selected-field-scroll")
        .flex_1()
        .w_full()
        .overflow_y_scroll()
        .p(px(8.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(render_pill(kind_label.to_string(), kind_bg, kind_fg))
                .child(
                    div()
                        .id("inspector-clear-field-selection")
                        .px(px(5.0))
                        .py(px(1.5))
                        .rounded_sm()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .cursor_pointer()
                        .hover(move |s| s.bg(theme.bg_hover).text_color(theme.text_primary))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            dispatch_clear_sel(UiAction::SelectField(None), window, cx);
                        })
                        .child("×"),
                ),
        )
        .child(card)
        .child(actions)
        .into_any_element()
}

fn render_document_health_dashboard(
    tab: &DocumentTab,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let has_locks = tab.security.has_any_restrictions();
    let is_xfa = tab.xfa.is_xfa;
    let is_portfolio = tab.portfolio.is_portfolio;
    let redaction_count = tab
        .annotations
        .iter()
        .filter(|a| a.kind == AnnotationKind::Redact)
        .count();

    let editable_count = tab
        .form_fields
        .iter()
        .filter(|f| f.kind != FormFieldKind::Signature)
        .count();
    let signed_count = tab
        .form_fields
        .iter()
        .filter(|f| f.kind == FormFieldKind::Signature && f.is_signed)
        .count();
    let unsigned_count = tab
        .form_fields
        .iter()
        .filter(|f| f.kind == FormFieldKind::Signature && !f.is_signed)
        .count();
    let total_fields = editable_count + signed_count + unsigned_count;

    let dispatch_xfa = dispatch.clone();
    let dispatch_flatten = dispatch.clone();
    let dispatch_nuke = dispatch.clone();
    let dispatch_strip = dispatch.clone();
    let dispatch_watermark = dispatch.clone();
    let dispatch_bates = dispatch.clone();
    let dispatch_redact = dispatch.clone();

    let fields_pill: AnyElement = if total_fields == 0 {
        render_pill("None".to_string(), theme.badge_bg, theme.text_muted)
    } else if unsigned_count > 0 {
        render_pill(
            format!("{total_fields} · {unsigned_count} unsigned"),
            theme.accent_soft,
            theme.accent,
        )
    } else if signed_count > 0 {
        render_pill(
            format!("{total_fields} · {signed_count} signed"),
            theme.success_soft,
            theme.success,
        )
    } else {
        render_pill(
            format!("{editable_count} editable"),
            theme.badge_bg,
            theme.text_secondary,
        )
    };

    let health_card = div()
        .w_full()
        .p(px(8.0))
        .rounded_md()
        .bg(theme.bg_surface_elevated)
        .border_1()
        .border_color(theme.border_subtle)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(render_section_label("DOCUMENT HEALTH", theme))
        // Security
        .child(render_health_row(
            "Security",
            if has_locks {
                render_pill("Locked".to_string(), theme.brand_soft, theme.brand)
            } else {
                render_pill("Unrestricted".to_string(), theme.success_soft, theme.success)
            },
            theme,
        ))
        // XFA
        .child(render_health_row(
            "XFA",
            if is_xfa {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .child(render_pill(
                        if tab.xfa.is_dynamic_xfa {
                            "Dynamic".to_string()
                        } else {
                            "Static".to_string()
                        },
                        theme.warning_soft,
                        theme.warning,
                    ))
                    .child(
                        div()
                            .id("inspector-quick-xfa-convert")
                            .px(px(5.0))
                            .py(px(1.5))
                            .rounded_sm()
                            .bg(theme.warning)
                            .text_color(rgb(0x111317))
                            .text_size(px(9.5))
                            .font_weight(FontWeight::BOLD)
                            .cursor_pointer()
                            .hover(move |s| s.opacity(0.9))
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                dispatch_xfa(UiAction::ExecuteXfaConvert, window, cx);
                            })
                            .child("Convert"),
                    )
                    .into_any_element()
            } else {
                render_pill("Standard".to_string(), theme.badge_bg, theme.text_muted)
            },
            theme,
        ))
        // Portfolio
        .child(render_health_row(
            "Portfolio",
            if is_portfolio {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .child(render_pill(
                        format!("{} files", tab.portfolio.embedded_files.len()),
                        theme.warning_soft,
                        theme.warning,
                    ))
                    .child(
                        div()
                            .id("inspector-quick-flatten-portfolio")
                            .px(px(5.0))
                            .py(px(1.5))
                            .rounded_sm()
                            .bg(theme.warning)
                            .text_color(rgb(0x111317))
                            .text_size(px(9.5))
                            .font_weight(FontWeight::BOLD)
                            .cursor_pointer()
                            .hover(move |s| s.opacity(0.9))
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                dispatch_flatten(UiAction::ExecuteFlattenPortfolio, window, cx);
                            })
                            .child("Flatten"),
                    )
                    .into_any_element()
            } else {
                render_pill("None".to_string(), theme.badge_bg, theme.text_muted)
            },
            theme,
        ))
        // Fields
        .child(render_health_row("Fields", fields_pill, theme));

    let mut action_rows = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(render_action_row(
            "inspector-power-nuke",
            "Nuke PDF",
            theme.brand,
            theme.text_primary,
            Some(theme.brand_soft),
            Some(("Reset".to_string(), theme.brand_soft, theme.brand)),
            theme,
            move |w, cx| dispatch_nuke(UiAction::OpenModal(ModalKind::NukeConfirm), w, cx),
        ))
        .child(render_action_row(
            "inspector-power-strip",
            "Strip All Locks",
            if has_locks {
                theme.brand
            } else {
                theme.text_muted
            },
            if has_locks {
                theme.brand
            } else {
                theme.text_primary
            },
            has_locks.then_some(theme.brand_soft),
            has_locks.then(|| ("Locked".to_string(), theme.brand, rgb(0xFFFFFF).into())),
            theme,
            move |w, cx| dispatch_strip(UiAction::StripAllLocks, w, cx),
        ))
        .child(render_action_row(
            "inspector-power-watermark",
            "Add Watermark",
            theme.accent,
            theme.text_primary,
            None,
            None,
            theme,
            move |w, cx| dispatch_watermark(UiAction::OpenModal(ModalKind::Watermark), w, cx),
        ))
        .child(render_action_row(
            "inspector-power-bates",
            "Bates Numbering",
            theme.text_muted,
            theme.text_primary,
            None,
            None,
            theme,
            move |w, cx| dispatch_bates(UiAction::OpenModal(ModalKind::BatesNumbering), w, cx),
        ));

    if redaction_count > 0 {
        action_rows = action_rows.child(render_action_row(
            "inspector-power-redactions",
            "Burn In Redactions",
            theme.danger,
            theme.danger,
            Some(theme.danger_soft),
            Some((
                redaction_count.to_string(),
                theme.danger,
                rgb(0xFFFFFF).into(),
            )),
            theme,
            move |w, cx| dispatch_redact(UiAction::ExecuteApplyRedactions, w, cx),
        ));
    }

    let power_actions = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(render_section_label("QUICK ACTIONS", theme))
        .child(action_rows);

    div()
        .id("inspector-health-scroll")
        .flex_1()
        .w_full()
        .overflow_y_scroll()
        .p(px(8.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(health_card)
        .child(power_actions)
        .into_any_element()
}

fn render_health_row(label: &'static str, right: AnyElement, theme: Theme) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(11.0))
                .text_color(theme.text_secondary)
                .child(label),
        )
        .child(right)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_action_row(
    id: &'static str,
    label: &'static str,
    dot_color: Hsla,
    label_color: Hsla,
    tint_bg: Option<Hsla>,
    right_badge: Option<(String, Hsla, Hsla)>,
    theme: Theme,
    on_press: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let base_bg = tint_bg.unwrap_or_else(gpui::transparent_black);
    let mut right = div()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0));

    if let Some((text, badge_bg, badge_fg)) = right_badge {
        right = right.child(
            div()
                .px(px(5.0))
                .py(px(0.5))
                .rounded_full()
                .bg(badge_bg)
                .text_color(badge_fg)
                .text_size(px(9.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text),
        );
    }

    right = right.child(
        div()
            .text_size(px(12.0))
            .text_color(theme.text_muted)
            .child("›"),
    );

    div()
        .id(id)
        .w_full()
        .h(px(30.0))
        .px_2()
        .rounded_md()
        .bg(base_bg)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .cursor_pointer()
        .hover(move |s| s.bg(theme.bg_hover))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            on_press(window, cx);
        })
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .child(
                    div()
                        .flex_shrink_0()
                        .w(px(6.0))
                        .h(px(6.0))
                        .rounded_full()
                        .bg(dot_color),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(11.5))
                        .font_weight(if tint_bg.is_some() {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(label_color)
                        .child(label),
                ),
        )
        .child(right)
        .into_any_element()
}

// ============================================================================
// Tab 2: Form Fields
// ============================================================================

fn render_form_fields_tab(
    tab: &DocumentTab,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    if tab.form_fields.is_empty() {
        return render_empty_state(
            "No Form Fields",
            "This PDF has no interactive AcroForm fields or signature blocks.",
            theme,
        );
    }

    let unsigned_sigs: Vec<&FormFieldInfo> = tab
        .form_fields
        .iter()
        .filter(|f| f.kind == FormFieldKind::Signature && !f.is_signed)
        .collect();
    let signed_sigs: Vec<&FormFieldInfo> = tab
        .form_fields
        .iter()
        .filter(|f| f.kind == FormFieldKind::Signature && f.is_signed)
        .collect();
    let editable_fields: Vec<&FormFieldInfo> = tab
        .form_fields
        .iter()
        .filter(|f| f.kind != FormFieldKind::Signature)
        .collect();

    let mut content = div()
        .id("inspector-forms-scroll")
        .flex_1()
        .w_full()
        .overflow_y_scroll()
        .p(px(8.0))
        .flex()
        .flex_col()
        .gap(px(10.0));

    // Group 1: Unsigned Signature Blocks
    if !unsigned_sigs.is_empty() {
        let mut group = div().flex().flex_col().gap(px(5.0)).child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(render_section_label("UNSIGNED SIGNATURES", theme))
                .child(render_pill(
                    unsigned_sigs.len().to_string(),
                    theme.accent_soft,
                    theme.accent,
                )),
        );

        for (idx, field) in unsigned_sigs.iter().enumerate() {
            let is_selected = tab.selected_field_name.as_deref() == Some(field.name.as_str());
            let dispatch_select = dispatch.clone();
            let dispatch_sign = dispatch.clone();
            let field_name_sel = field.name.clone();
            let field_name_sign = field.name.clone();
            let page_index = field.page_index;
            let rect = field.rect;

            group = group.child(
                div()
                    .w_full()
                    .p(px(7.0))
                    .rounded_md()
                    .bg(if is_selected {
                        theme.accent_soft
                    } else {
                        theme.bg_surface_elevated
                    })
                    .border_1()
                    .border_color(if is_selected {
                        theme.accent
                    } else {
                        theme.border_subtle
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(5.0))
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "inspector-unsigned-sig-row-{idx}"
                            ))))
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(1.5))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                dispatch_select(UiAction::GoToPage(page_index), window, cx);
                                dispatch_select(
                                    UiAction::SelectField(Some(field_name_sel.clone())),
                                    window,
                                    cx,
                                );
                            })
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child(field.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(9.5))
                                    .text_color(theme.text_muted)
                                    .child(format!("Page {} · Unsigned", page_index + 1)),
                            ),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "inspector-unsigned-sig-btn-{idx}"
                            ))))
                            .flex_shrink_0()
                            .px(px(7.0))
                            .py(px(3.5))
                            .rounded_sm()
                            .bg(theme.accent)
                            .text_color(rgb(0xFFFFFF))
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .hover(move |s| s.bg(theme.accent_hover))
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                dispatch_sign(
                                    UiAction::OpenModal(ModalKind::SignDocument {
                                        target_field: Some(field_name_sign.clone()),
                                        target_page: page_index,
                                        target_rect: rect,
                                    }),
                                    window,
                                    cx,
                                );
                            })
                            .child("Sign"),
                    ),
            );
        }

        content = content.child(group);
    }

    // Group 2: Signed Signatures
    if !signed_sigs.is_empty() {
        let mut group = div().flex().flex_col().gap(px(5.0)).child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(render_section_label("SIGNED SIGNATURES", theme))
                .child(render_pill(
                    signed_sigs.len().to_string(),
                    theme.success_soft,
                    theme.success,
                )),
        );

        for (idx, field) in signed_sigs.iter().enumerate() {
            let is_selected = tab.selected_field_name.as_deref() == Some(field.name.as_str());
            let dispatch_select = dispatch.clone();
            let field_name = field.name.clone();
            let page_index = field.page_index;

            group = group.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "inspector-signed-sig-row-{idx}"
                    ))))
                    .w_full()
                    .p(px(7.0))
                    .rounded_md()
                    .bg(if is_selected {
                        theme.accent_soft
                    } else {
                        theme.bg_surface_elevated
                    })
                    .border_1()
                    .border_color(if is_selected {
                        theme.accent
                    } else {
                        theme.border_subtle
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(5.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(theme.bg_hover))
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        dispatch_select(UiAction::GoToPage(page_index), window, cx);
                        dispatch_select(
                            UiAction::SelectField(Some(field_name.clone())),
                            window,
                            cx,
                        );
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(1.5))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child(field.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(9.5))
                                    .text_color(theme.text_muted)
                                    .child(format!("Page {}", page_index + 1)),
                            ),
                    )
                    .child(render_pill(
                        "Signed".to_string(),
                        theme.success_soft,
                        theme.success,
                    )),
            );
        }

        content = content.child(group);
    }

    // Group 3: Editable Form Fields
    if !editable_fields.is_empty() {
        let mut group = div().flex().flex_col().gap(px(5.0)).child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(render_section_label("EDITABLE FIELDS", theme))
                .child(render_pill(
                    editable_fields.len().to_string(),
                    theme.badge_bg,
                    theme.text_secondary,
                )),
        );

        for (idx, field) in editable_fields.iter().enumerate() {
            let is_selected = tab.selected_field_name.as_deref() == Some(field.name.as_str());
            let (kind_label, kind_bg, kind_fg) = field_kind_badge(&field.kind, theme);
            let dispatch_select = dispatch.clone();
            let field_name = field.name.clone();
            let page_index = field.page_index;

            let value_preview = match field.kind {
                FormFieldKind::Checkbox | FormFieldKind::Radio => {
                    if field.is_checked {
                        "✓ Checked".to_string()
                    } else {
                        "☐ Unchecked".to_string()
                    }
                }
                _ => field
                    .value
                    .as_deref()
                    .filter(|v| !v.is_empty())
                    .unwrap_or("Empty")
                    .to_string(),
            };

            group = group.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "inspector-editable-field-row-{idx}"
                    ))))
                    .w_full()
                    .p(px(7.0))
                    .rounded_md()
                    .bg(if is_selected {
                        theme.accent_soft
                    } else {
                        theme.bg_surface_elevated
                    })
                    .border_1()
                    .border_color(if is_selected {
                        theme.accent
                    } else {
                        theme.border_subtle
                    })
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(theme.bg_hover))
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        dispatch_select(UiAction::GoToPage(page_index), window, cx);
                        dispatch_select(
                            UiAction::SelectField(Some(field_name.clone())),
                            window,
                            cx,
                        );
                    })
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .truncate()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_primary)
                                    .child(field.name.clone()),
                            )
                            .child(render_pill(kind_label.to_string(), kind_bg, kind_fg)),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .truncate()
                                    .text_size(px(10.0))
                                    .text_color(theme.text_secondary)
                                    .child(value_preview),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(9.5))
                                    .text_color(theme.text_muted)
                                    .child(if field.is_readonly {
                                        format!("P{} · RO", page_index + 1)
                                    } else {
                                        format!("P{}", page_index + 1)
                                    }),
                            ),
                    ),
            );
        }

        content = content.child(group);
    }

    content.into_any_element()
}

// ============================================================================
// Tab 3: Metadata
// ============================================================================

fn render_metadata_tab(tab: &DocumentTab, theme: Theme) -> AnyElement {
    let meta = &tab.metadata;
    let source_path = tab
        .path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "In-Memory / Unsaved".to_string());

    let page_count = if meta.page_count > 0 {
        meta.page_count
    } else {
        tab.page_infos.len()
    };
    let file_size = if meta.file_size_bytes > 0 {
        meta.file_size_bytes
    } else {
        tab.doc.raw_bytes.len() as u64
    };
    let pdf_version = if meta.pdf_version.is_empty() {
        "—".to_string()
    } else {
        format!("PDF {}", meta.pdf_version)
    };

    let rows: Vec<(&'static str, String)> = vec![
        ("Title", opt_str(&meta.title)),
        ("Author", opt_str(&meta.author)),
        ("Subject", opt_str(&meta.subject)),
        ("Keywords", opt_str(&meta.keywords)),
        ("Creator", opt_str(&meta.creator)),
        ("Producer", opt_str(&meta.producer)),
        ("Created", opt_str(&meta.creation_date)),
        ("Modified", opt_str(&meta.mod_date)),
        ("PDF Version", pdf_version),
        ("Page Count", page_count.to_string()),
        ("File Size", format_bytes(file_size)),
        ("Source Path", source_path),
    ];

    div()
        .id("inspector-metadata-scroll")
        .flex_1()
        .w_full()
        .overflow_y_scroll()
        .p(px(8.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(render_section_label("DOCUMENT INFO", theme))
        .child(
            div()
                .w_full()
                .rounded_md()
                .bg(theme.bg_surface_elevated)
                .border_1()
                .border_color(theme.border_subtle)
                .overflow_hidden()
                .flex()
                .flex_col()
                .children(rows.into_iter().enumerate().map(|(i, (k, v))| {
                    let mut row = div()
                        .w_full()
                        .px(px(8.0))
                        .py(px(5.5))
                        .flex()
                        .flex_col()
                        .gap(px(1.5));
                    if i > 0 {
                        row = row.border_t_1().border_color(theme.border_subtle);
                    }
                    row.child(
                        div()
                            .text_size(px(9.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_muted)
                            .child(k),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(if v == "—" {
                                theme.text_muted
                            } else {
                                theme.text_primary
                            })
                            .child(v),
                    )
                })),
        )
        .into_any_element()
}

// ============================================================================
// Shared UI helpers
// ============================================================================

fn annotation_kind_badge(kind: &AnnotationKind, theme: Theme) -> (&'static str, Hsla, Hsla) {
    match kind {
        AnnotationKind::Highlight => ("Highlight", theme.warning_soft, theme.warning),
        AnnotationKind::Underline => ("Underline", theme.accent_soft, theme.accent),
        AnnotationKind::StrikeOut => ("Strikeout", theme.danger_soft, theme.danger),
        AnnotationKind::TextNote => ("Sticky Note", theme.warning_soft, theme.warning),
        AnnotationKind::FreeText => ("Text Box", theme.accent_soft, theme.accent),
        AnnotationKind::Ink => ("Ink Draw", theme.accent_soft, theme.accent),
        AnnotationKind::Square => ("Rectangle", theme.badge_bg, theme.text_secondary),
        AnnotationKind::Circle => ("Circle", theme.badge_bg, theme.text_secondary),
        AnnotationKind::Line => ("Line", theme.badge_bg, theme.text_secondary),
        AnnotationKind::Stamp => ("Stamp", theme.success_soft, theme.success),
        AnnotationKind::Redact => ("Redaction", theme.danger_soft, theme.danger),
        AnnotationKind::Link => ("Link", theme.accent_soft, theme.accent),
        AnnotationKind::Other(_) => ("Annotation", theme.badge_bg, theme.text_secondary),
    }
}

fn field_kind_badge(kind: &FormFieldKind, theme: Theme) -> (&'static str, Hsla, Hsla) {
    match kind {
        FormFieldKind::Text => ("Text", theme.accent_soft, theme.accent),
        FormFieldKind::Checkbox => ("Check", theme.success_soft, theme.success),
        FormFieldKind::Radio => ("Radio", theme.success_soft, theme.success),
        FormFieldKind::Dropdown => ("Dropdown", theme.warning_soft, theme.warning),
        FormFieldKind::ListBox => ("List", theme.warning_soft, theme.warning),
        FormFieldKind::Signature => ("Signature", theme.brand_soft, theme.brand),
        FormFieldKind::Button => ("Button", theme.badge_bg, theme.text_secondary),
        FormFieldKind::Unknown(_) => ("Field", theme.badge_bg, theme.text_secondary),
    }
}

fn rgb_f32_to_hsla(c: [f32; 3]) -> Hsla {
    Rgba {
        r: c[0].clamp(0.0, 1.0),
        g: c[1].clamp(0.0, 1.0),
        b: c[2].clamp(0.0, 1.0),
        a: 1.0,
    }
    .into()
}

fn render_section_label(label: &'static str, theme: Theme) -> AnyElement {
    div()
        .text_size(px(9.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_muted)
        .child(label)
        .into_any_element()
}

fn render_prop_row(label: &'static str, value: &str, theme: Theme) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .text_size(px(11.0))
        .child(
            div()
                .flex_shrink_0()
                .text_color(theme.text_muted)
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_right()
                .text_color(theme.text_primary)
                .child(value.to_string()),
        )
        .into_any_element()
}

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

fn opt_str(v: &Option<String>) -> String {
    v.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("—")
        .to_string()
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
