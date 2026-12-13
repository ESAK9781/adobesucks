use crate::panel_ui::{info_row, push_button, resize_handle, section_header};
use crate::state::{
    ActionDispatcher, DocumentTab, InspectorTab, ModalKind, TextTarget, UiAction, WorkspaceState,
};
use crate::theme::Theme;
use crate::widgets::text_input;
use gpui::{
    AnyElement, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Rgba, SharedString, StatefulInteractiveElement, Styled, div, px,
};
use pdf_engine::{AnnotationInfo, AnnotationKind, FormFieldInfo, FormFieldKind};

/// Render the right inspector: Inspect / Forms / Info.
pub fn render_inspector(state: &WorkspaceState, dispatch: ActionDispatcher) -> AnyElement {
    let theme = state.theme;
    let tab = state.current_tab();
    let field_count = tab.map(|t| t.form_fields.len()).unwrap_or(0);

    let header_tabs = render_underline_tabs(state.inspector_tab, field_count, theme, &dispatch);

    let body: AnyElement = match tab {
        None => render_empty_state(
            "No Document Open",
            "Open a PDF to inspect properties, forms, and document info.",
            theme,
        ),
        Some(doc_tab) => match state.inspector_tab {
            InspectorTab::Properties => render_properties_tab(state, doc_tab, &dispatch),
            InspectorTab::FormFields => render_form_fields_tab(state, doc_tab, &dispatch),
            InspectorTab::Metadata => render_metadata_tab(state, doc_tab, &dispatch),
        },
    };

    div()
        .relative()
        .w(px(state.inspector_width))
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
        .child(resize_handle(true, theme, dispatch))
        .into_any_element()
}

fn render_underline_tabs(
    active: InspectorTab,
    field_count: usize,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let forms_count = (field_count > 0).then(|| field_count.to_string());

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
            forms_count,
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
    count: Option<String>,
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

    if let Some(text) = count {
        row = row.child(
            div()
                .text_color(theme.text_muted)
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
                .h(px(1.5))
                .bg(theme.text_primary),
        );
    }

    btn.into_any_element()
}

// ============================================================================
// Tab 1: Inspect (selected annotation / selected field / document)
// ============================================================================

fn scroll_col(id: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .overflow_y_scroll()
        .pb(px(10.0))
        .flex()
        .flex_col()
}

fn render_properties_tab(
    state: &WorkspaceState,
    tab: &DocumentTab,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let theme = state.theme;
    if let Some(annot_id) = tab.selected_annotation_id.as_deref()
        && let Some(annot) = tab.annotations.iter().find(|a| a.id == annot_id)
    {
        return render_selected_annotation(annot, theme, dispatch);
    }

    if let Some(field_name) = tab.selected_field_name.as_deref()
        && let Some(field) = tab.form_fields.iter().find(|f| f.name == field_name)
    {
        let mut col = scroll_col("inspector-selected-field-scroll")
            .child(
                div()
                    .w_full()
                    .px(px(10.0))
                    .pt(px(10.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .truncate()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(field.name.clone()),
                    )
                    .child(link_button(
                        "inspector-clear-field-selection",
                        "Deselect",
                        theme,
                        {
                            let d = dispatch.clone();
                            move |w, cx| d(UiAction::SelectField(None), w, cx)
                        },
                    )),
            )
            .child(field_status_line(field, theme));
        col = col.child(render_field_editor(state, tab, field, dispatch));
        return col.into_any_element();
    }

    render_document_health_dashboard(tab, theme, dispatch)
}

/// Quiet text-only button (no border), for secondary actions in headers.
fn link_button(
    id: &'static str,
    label: &'static str,
    theme: Theme,
    on_press: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex_shrink_0()
        .px(px(4.0))
        .py(px(1.0))
        .rounded(px(3.0))
        .text_size(px(11.0))
        .text_color(theme.text_muted)
        .cursor_pointer()
        .hover(move |s| s.bg(theme.bg_hover).text_color(theme.text_primary))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| on_press(window, cx))
        .child(label)
        .into_any_element()
}

fn field_status_line(field: &FormFieldInfo, theme: Theme) -> AnyElement {
    let mut parts: Vec<String> = vec![
        field_kind_label(&field.kind).to_string(),
        format!("Page {}", field.page_index + 1),
    ];
    if field.is_readonly {
        parts.push("Read-only".into());
    }
    if field.is_required {
        parts.push("Required".into());
    }
    div()
        .w_full()
        .px(px(10.0))
        .pt(px(2.0))
        .text_size(px(11.0))
        .text_color(theme.text_muted)
        .child(parts.join(" · "))
        .into_any_element()
}

/// Editing controls for a form field (shared by the Inspect and Forms tabs).
fn render_field_editor(
    state: &WorkspaceState,
    tab: &DocumentTab,
    field: &FormFieldInfo,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let theme = state.theme;
    let name = field.name.clone();
    let mut col = div().w_full().flex().flex_col().gap(px(8.0)).px(px(10.0)).py(px(8.0));

    match field.kind {
        FormFieldKind::Text if !field.is_readonly => {
            let editing = tab.editing_field_name.as_deref() == Some(field.name.as_str());
            let value = if editing {
                tab.editing_field_buffer.clone()
            } else {
                field.value.clone().unwrap_or_default()
            };
            let dispatch_apply = dispatch.clone();
            let name_apply = name.clone();
            let value_apply = value.clone();
            col = col.child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(div().flex_1().min_w(px(0.0)).child(text_input(
                        state,
                        TextTarget::InspectorFieldValue,
                        &value,
                        "Value",
                        dispatch.clone(),
                    )))
                    .child(push_button(
                        "inspector-field-apply",
                        "Apply",
                        true,
                        false,
                        theme,
                        move |w, cx| {
                            dispatch_apply(
                                UiAction::UpdateFormField {
                                    name: name_apply.clone(),
                                    value: value_apply.clone(),
                                },
                                w,
                                cx,
                            )
                        },
                    )),
            );
        }
        FormFieldKind::Checkbox | FormFieldKind::Radio => {
            let dispatch_toggle = dispatch.clone();
            let name_toggle = name.clone();
            let next = !field.is_checked;
            let checked = field.is_checked;
            col = col.child(
                div()
                    .id("inspector-field-toggle")
                    .debug_selector(|| "inspector-field-toggle".to_string())
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        dispatch_toggle(
                            UiAction::ToggleCheckbox { name: name_toggle.clone(), checked: next },
                            w,
                            cx,
                        );
                    })
                    .child(
                        div()
                            .w(px(15.0))
                            .h(px(15.0))
                            .rounded(px(if field.kind == FormFieldKind::Radio { 8.0 } else { 3.0 }))
                            .border_1()
                            .border_color(if checked { theme.accent } else { theme.text_muted })
                            .bg(if checked { theme.accent } else { theme.bg_app })
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(10.0))
                            .text_color(gpui::white())
                            .child(if checked { "✓" } else { "" }),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .child(if checked { "Checked" } else { "Unchecked" }),
                    ),
            );
        }
        FormFieldKind::Dropdown | FormFieldKind::ListBox if !field.options.is_empty() => {
            let mut list = div().w_full().flex().flex_col().gap(px(1.0));
            for (idx, opt) in field.options.iter().enumerate() {
                let selected = field.value.as_deref() == Some(opt.as_str());
                let d = dispatch.clone();
                let n = name.clone();
                let v = opt.clone();
                let mut row = div()
                    .id(ElementId::Name(SharedString::from(format!("inspector-field-opt-{idx}"))))
                    .debug_selector(move || format!("inspector-field-opt-{idx}"))
                    .w_full()
                    .min_h(px(24.0))
                    .px(px(8.0))
                    .rounded(px(4.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .text_size(px(12.0))
                    .text_color(if selected { theme.text_primary } else { theme.text_secondary })
                    .bg(if selected { theme.bg_active } else { gpui::transparent_black() });
                if !field.is_readonly {
                    row = row
                        .cursor_pointer()
                        .hover(move |s| if selected { s } else { s.bg(theme.bg_hover) })
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            d(UiAction::UpdateFormField { name: n.clone(), value: v.clone() }, w, cx)
                        });
                }
                list = list.child(row.child(div().truncate().child(opt.clone())).child(
                    div().text_color(theme.text_muted).child(if selected { "✓" } else { "" }),
                ));
            }
            col = col.child(list);
        }
        FormFieldKind::Signature => {
            let status = if field.is_signed { "Signed" } else { "Unsigned" };
            col = col.child(info_row("Status", status, theme));
            if !field.is_signed {
                let d = dispatch.clone();
                let n = name.clone();
                let (rect, page_index) = (field.rect, field.page_index);
                col = col.child(push_button(
                    "inspector-field-sign",
                    "Sign…",
                    true,
                    false,
                    theme,
                    move |w, cx| {
                        d(
                            UiAction::OpenModal(ModalKind::SignDocument {
                                target_field: Some(n.clone()),
                                target_page: page_index,
                                target_rect: rect,
                            }),
                            w,
                            cx,
                        )
                    },
                ));
            }
        }
        _ => {
            let shown = field
                .value
                .as_deref()
                .filter(|v| !v.is_empty())
                .unwrap_or("Empty");
            col = col.child(info_row("Value", shown, theme));
        }
    }

    if let Some(tip) = field.tooltip.as_deref().filter(|t| !t.is_empty()) {
        col = col.child(
            div().text_size(px(11.0)).text_color(theme.text_muted).child(tip.to_string()),
        );
    }

    // Secondary actions.
    let mut actions = div().w_full().flex().flex_row().gap(px(6.0));
    if field.kind != FormFieldKind::Signature && !field.is_readonly {
        let d = dispatch.clone();
        let n = name.clone();
        let toggle = matches!(field.kind, FormFieldKind::Checkbox | FormFieldKind::Radio);
        actions = actions.child(push_button(
            "inspector-field-clear-val",
            "Clear",
            false,
            false,
            theme,
            move |w, cx| {
                if toggle {
                    d(UiAction::ToggleCheckbox { name: n.clone(), checked: false }, w, cx)
                } else {
                    d(UiAction::UpdateFormField { name: n.clone(), value: String::new() }, w, cx)
                }
            },
        ));
    }
    let d = dispatch.clone();
    let page_index = field.page_index;
    actions = actions.child(push_button(
        "inspector-field-jump",
        format!("Go to Page {}", page_index + 1),
        false,
        false,
        theme,
        move |w, cx| d(UiAction::GoToPage(page_index), w, cx),
    ));
    col.child(actions).into_any_element()
}

fn render_selected_annotation(
    annot: &AnnotationInfo,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let kind_label = annotation_kind_label(&annot.kind);
    let page_index = annot.page_index;
    let is_redact = annot.kind == AnnotationKind::Redact;
    let styleable = !matches!(annot.kind, AnnotationKind::Link | AnnotationKind::Other(_));

    let mut col = scroll_col("inspector-selected-annot-scroll").child(
        div()
            .w_full()
            .px(px(10.0))
            .pt(px(10.0))
            .pb(px(4.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(kind_label),
            )
            .child(link_button("inspector-clear-annot-selection", "Deselect", theme, {
                let d = dispatch.clone();
                move |w, cx| d(UiAction::SelectAnnotation(None), w, cx)
            })),
    );

    col = col
        .child(info_row("Page", &format!("{}", page_index + 1), theme))
        .child(info_row("Author", annot.author.as_deref().unwrap_or("—"), theme))
        .child(info_row(
            "Size",
            &format!("{:.0} × {:.0} pt", annot.rect.width(), annot.rect.height()),
            theme,
        ));

    let contents = annot.contents.as_deref().filter(|c| !c.is_empty());
    col = col.child(section_header("Contents", theme)).child(
        div()
            .w_full()
            .px(px(10.0))
            .text_size(px(12.0))
            .text_color(if contents.is_some() { theme.text_primary } else { theme.text_muted })
            .child(contents.unwrap_or("None").to_string()),
    );

    if styleable {
        let swatches: [[f32; 3]; 6] = [
            [1.0, 0.88, 0.25],
            [0.96, 0.60, 0.20],
            [0.22, 0.74, 0.49],
            [0.23, 0.51, 0.96],
            [0.94, 0.27, 0.27],
            [0.12, 0.14, 0.18],
        ];
        let mut sw_row = div().w_full().px(px(10.0)).flex().flex_row().gap(px(6.0));
        for (i, c) in swatches.into_iter().enumerate() {
            let is_current = (0..3).all(|k| (annot.color[k] - c[k]).abs() < 0.02);
            let d = dispatch.clone();
            let id = annot.id.clone();
            let opacity = annot.opacity;
            sw_row = sw_row.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!("inspector-swatch-{i}"))))
                    .debug_selector(move || format!("inspector-swatch-{i}"))
                    .w(px(20.0))
                    .h(px(20.0))
                    .rounded(px(4.0))
                    .bg(rgb_f32_to_hsla(c))
                    .border_2()
                    .border_color(if is_current { theme.text_primary } else { theme.border })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        d(
                            UiAction::UpdateAnnotationStyle {
                                page_index,
                                id: id.clone(),
                                color: c,
                                opacity,
                            },
                            w,
                            cx,
                        )
                    }),
            );
        }
        col = col.child(section_header("Color", theme)).child(sw_row);

        let mut seg = div()
            .mx(px(10.0))
            .h(px(24.0))
            .rounded(px(5.0))
            .border_1()
            .border_color(theme.border)
            .overflow_hidden()
            .flex()
            .flex_row();
        for (i, pct) in [25u32, 50, 75, 100].into_iter().enumerate() {
            let on = ((annot.opacity * 100.0).round() as i32 - pct as i32).abs() <= 2;
            let d = dispatch.clone();
            let id = annot.id.clone();
            let color = annot.color;
            let mut cell = div()
                .id(ElementId::Name(SharedString::from(format!("inspector-opacity-{pct}"))))
                .debug_selector(move || format!("inspector-opacity-{pct}"))
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.5))
                .text_color(if on { theme.text_primary } else { theme.text_secondary })
                .bg(if on { theme.bg_active } else { gpui::transparent_black() })
                .cursor_pointer()
                .hover(move |s| if on { s } else { s.bg(theme.bg_hover) })
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    d(
                        UiAction::UpdateAnnotationStyle {
                            page_index,
                            id: id.clone(),
                            color,
                            opacity: pct as f32 / 100.0,
                        },
                        w,
                        cx,
                    )
                })
                .child(format!("{pct}%"));
            if i > 0 {
                cell = cell.border_l_1().border_color(theme.border_subtle);
            }
            seg = seg.child(cell);
        }
        col = col.child(section_header("Opacity", theme)).child(seg);
    }

    let d_jump = dispatch.clone();
    let d_del = dispatch.clone();
    let del_id = annot.id.clone();
    let mut actions = div()
        .w_full()
        .px(px(10.0))
        .pt(px(14.0))
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(6.0))
        .child(push_button(
            "inspector-annot-jump",
            format!("Go to Page {}", page_index + 1),
            false,
            false,
            theme,
            move |w, cx| d_jump(UiAction::GoToPage(page_index), w, cx),
        ))
        .child(push_button(
            "inspector-annot-delete",
            "Delete",
            false,
            true,
            theme,
            move |w, cx| {
                d_del(UiAction::RemoveAnnotation { page_index, id: del_id.clone() }, w, cx)
            },
        ));
    if is_redact {
        let d = dispatch.clone();
        actions = actions.child(push_button(
            "inspector-burn-redactions",
            "Burn In Redactions",
            true,
            true,
            theme,
            move |w, cx| d(UiAction::ExecuteApplyRedactions, w, cx),
        ));
    }
    col.child(actions).into_any_element()
}

fn status_text(text: String, color: Hsla) -> AnyElement {
    div().text_size(px(12.0)).text_color(color).child(text).into_any_element()
}

fn health_row(label: &'static str, value: AnyElement, action: Option<AnyElement>, theme: Theme) -> AnyElement {
    div()
        .w_full()
        .min_h(px(26.0))
        .px(px(10.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(div().flex_shrink_0().text_size(px(12.0)).text_color(theme.text_muted).child(label))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(value)
                .children(action),
        )
        .into_any_element()
}

fn action_row(
    id: &'static str,
    label: &'static str,
    theme: Theme,
    on_press: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .w_full()
        .h(px(26.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .text_size(px(12.0))
        .text_color(theme.text_secondary)
        .cursor_pointer()
        .hover(move |s| s.bg(theme.bg_hover).text_color(theme.text_primary))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| on_press(window, cx))
        .child(label)
        .into_any_element()
}

fn render_document_health_dashboard(
    tab: &DocumentTab,
    theme: Theme,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let has_locks = tab.security.has_any_restrictions();
    let redaction_count = tab.annotations.iter().filter(|a| a.kind == AnnotationKind::Redact).count();
    let editable = tab.form_fields.iter().filter(|f| f.kind != FormFieldKind::Signature).count();
    let sigs = tab.form_fields.len() - editable;

    let fields_text = match (editable, sigs) {
        (0, 0) => "None".to_string(),
        (e, 0) => format!("{e} field{}", if e == 1 { "" } else { "s" }),
        (0, s) => format!("{s} signature{}", if s == 1 { "" } else { "s" }),
        (e, s) => format!("{e} fields, {s} signature{}", if s == 1 { "" } else { "s" }),
    };

    let (d_xfa, d_flat) = (dispatch.clone(), dispatch.clone());
    let xfa_action = tab.xfa.is_xfa.then(|| {
        push_button("inspector-quick-xfa-convert", "Convert", false, false, theme, move |w, cx| {
            d_xfa(UiAction::ExecuteXfaConvert, w, cx)
        })
    });
    let portfolio_action = tab.portfolio.is_portfolio.then(|| {
        push_button("inspector-quick-flatten-portfolio", "Flatten", false, false, theme, move |w, cx| {
            d_flat(UiAction::ExecuteFlattenPortfolio, w, cx)
        })
    });

    let (d_nuke, d_strip, d_wm, d_bates, d_redact) = (
        dispatch.clone(),
        dispatch.clone(),
        dispatch.clone(),
        dispatch.clone(),
        dispatch.clone(),
    );

    let mut col = scroll_col("inspector-health-scroll")
        .child(section_header("Document", theme))
        .child(health_row(
            "Security",
            status_text(
                if has_locks { "Locked".into() } else { "Unrestricted".into() },
                if has_locks { theme.warning } else { theme.text_primary },
            ),
            None,
            theme,
        ))
        .child(health_row(
            "XFA",
            status_text(
                if !tab.xfa.is_xfa {
                    "None".into()
                } else if tab.xfa.is_dynamic_xfa {
                    "Dynamic".into()
                } else {
                    "Static".into()
                },
                if tab.xfa.is_xfa { theme.warning } else { theme.text_primary },
            ),
            xfa_action,
            theme,
        ))
        .child(health_row(
            "Portfolio",
            status_text(
                if tab.portfolio.is_portfolio {
                    format!("{} files", tab.portfolio.embedded_files.len())
                } else {
                    "None".into()
                },
                theme.text_primary,
            ),
            portfolio_action,
            theme,
        ))
        .child(health_row("Forms", status_text(fields_text, theme.text_primary), None, theme))
        .child(section_header("Actions", theme))
        .child(action_row("inspector-power-nuke", "Nuke PDF…", theme, move |w, cx| {
            d_nuke(UiAction::OpenModal(ModalKind::NukeConfirm), w, cx)
        }))
        .child(action_row("inspector-power-strip", "Strip All Locks", theme, move |w, cx| {
            d_strip(UiAction::StripAllLocks, w, cx)
        }))
        .child(action_row("inspector-power-watermark", "Add Watermark…", theme, move |w, cx| {
            d_wm(UiAction::OpenModal(ModalKind::Watermark), w, cx)
        }))
        .child(action_row("inspector-power-bates", "Bates Numbering…", theme, move |w, cx| {
            d_bates(UiAction::OpenModal(ModalKind::BatesNumbering), w, cx)
        }));
    if redaction_count > 0 {
        col = col.child(action_row("inspector-power-redactions", "Burn In Redactions", theme, move |w, cx| {
            d_redact(UiAction::ExecuteApplyRedactions, w, cx)
        }));
    }
    col.into_any_element()
}

// ============================================================================
// Tab 2: Forms
// ============================================================================

fn field_value_preview(field: &FormFieldInfo) -> String {
    match field.kind {
        FormFieldKind::Checkbox | FormFieldKind::Radio => {
            if field.is_checked { "Checked".into() } else { "Unchecked".into() }
        }
        FormFieldKind::Signature => {
            if field.is_signed { "Signed".into() } else { "Unsigned".into() }
        }
        _ => field.value.as_deref().filter(|v| !v.is_empty()).unwrap_or("Empty").to_string(),
    }
}

fn render_form_fields_tab(
    state: &WorkspaceState,
    tab: &DocumentTab,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let theme = state.theme;
    if tab.form_fields.is_empty() {
        return render_empty_state("No Form Fields", "This PDF has no interactive fields.", theme);
    }

    let mut col = scroll_col("inspector-forms-scroll");
    let groups: [(&'static str, bool); 2] = [("Fields", false), ("Signatures", true)];
    for (title, sig_group) in groups {
        let fields: Vec<(usize, &FormFieldInfo)> = tab
            .form_fields
            .iter()
            .enumerate()
            .filter(|(_, f)| (f.kind == FormFieldKind::Signature) == sig_group)
            .collect();
        if fields.is_empty() {
            continue;
        }
        col = col.child(section_header(format!("{title} ({})", fields.len()), theme));
        for (idx, field) in fields {
            let selected = tab.selected_field_name.as_deref() == Some(field.name.as_str());
            let d = dispatch.clone();
            let name = field.name.clone();
            let page_index = field.page_index;
            let preview = field_value_preview(field);
            let muted_preview = matches!(preview.as_str(), "Empty" | "Unsigned" | "Unchecked");

            let row = div()
                .id(ElementId::Name(SharedString::from(format!("inspector-field-row-{idx}"))))
                .debug_selector(move || format!("inspector-field-row-{idx}"))
                .w_full()
                .min_h(px(26.0))
                .px(px(10.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .bg(if selected { theme.bg_active } else { gpui::transparent_black() })
                .cursor_pointer()
                .hover(move |s| if selected { s } else { s.bg(theme.bg_hover) })
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    d(UiAction::GoToPage(page_index), w, cx);
                    d(UiAction::SelectField(Some(name.clone())), w, cx);
                })
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(12.0))
                        .text_color(if selected { theme.text_primary } else { theme.text_secondary })
                        .child(field.name.clone()),
                )
                .child(
                    div()
                        .max_w(px(96.0))
                        .flex_shrink_0()
                        .truncate()
                        .text_size(px(11.0))
                        .text_color(if muted_preview { theme.text_muted } else { theme.text_secondary })
                        .child(preview),
                );
            col = col.child(row);
            if selected {
                col = col.child(
                    div()
                        .w_full()
                        .bg(theme.bg_surface)
                        .border_b_1()
                        .border_color(theme.border_subtle)
                        .child(render_field_editor(state, tab, field, dispatch)),
                );
            }
        }
    }
    col.into_any_element()
}

// ============================================================================
// Tab 3: Info (editable metadata)
// ============================================================================

fn render_metadata_tab(
    state: &WorkspaceState,
    tab: &DocumentTab,
    dispatch: &ActionDispatcher,
) -> AnyElement {
    let theme = state.theme;
    let meta = &tab.metadata;
    let source_path = tab
        .path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "Not saved".to_string());
    let page_count = if meta.page_count > 0 { meta.page_count } else { tab.page_infos.len() };
    let file_size = if meta.file_size_bytes > 0 { meta.file_size_bytes } else { tab.doc.raw_bytes.len() as u64 };
    let pdf_version = if meta.pdf_version.is_empty() { "—".to_string() } else { meta.pdf_version.clone() };

    let draft = &state.meta_draft;
    let inputs: [(&'static str, TextTarget, &str); 4] = [
        ("Title", TextTarget::MetaTitle, &draft[0]),
        ("Author", TextTarget::MetaAuthor, &draft[1]),
        ("Subject", TextTarget::MetaSubject, &draft[2]),
        ("Keywords", TextTarget::MetaKeywords, &draft[3]),
    ];

    let mut form = div().w_full().px(px(10.0)).flex().flex_col().gap(px(8.0));
    for (label, target, value) in inputs {
        form = form.child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(div().text_size(px(11.0)).text_color(theme.text_muted).child(label))
                .child(text_input(state, target, value, label, dispatch.clone())),
        );
    }
    let dirty = {
        let o = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
        o(&draft[0]) != meta.title
            || o(&draft[1]) != meta.author
            || o(&draft[2]) != meta.subject
            || o(&draft[3]) != meta.keywords
    };
    let d_apply = dispatch.clone();
    form = form.child(
        div().w_full().flex().flex_row().justify_end().child(push_button(
            "inspector-meta-apply",
            "Apply",
            dirty,
            false,
            theme,
            move |w, cx| d_apply(UiAction::ApplyMetadataDraft, w, cx),
        )),
    );

    scroll_col("inspector-metadata-scroll")
        .child(section_header("Properties", theme))
        .child(form)
        .child(section_header("Details", theme))
        .child(info_row("Creator", &opt_str(&meta.creator), theme))
        .child(info_row("Producer", &opt_str(&meta.producer), theme))
        .child(info_row("Created", &opt_str(&meta.creation_date), theme))
        .child(info_row("Modified", &opt_str(&meta.mod_date), theme))
        .child(info_row("PDF Version", &pdf_version, theme))
        .child(info_row("Pages", &page_count.to_string(), theme))
        .child(info_row("File Size", &format_bytes(file_size), theme))
        .child(info_row("Location", &source_path, theme))
        .into_any_element()
}

// ============================================================================
// Shared UI helpers
// ============================================================================

fn annotation_kind_label(kind: &AnnotationKind) -> &'static str {
    match kind {
        AnnotationKind::Highlight => "Highlight",
        AnnotationKind::Underline => "Underline",
        AnnotationKind::StrikeOut => "Strikeout",
        AnnotationKind::TextNote => "Sticky Note",
        AnnotationKind::FreeText => "Text Box",
        AnnotationKind::Ink => "Ink Draw",
        AnnotationKind::Square => "Rectangle",
        AnnotationKind::Circle => "Circle",
        AnnotationKind::Line => "Line",
        AnnotationKind::Stamp => "Stamp",
        AnnotationKind::Redact => "Redaction",
        AnnotationKind::Link => "Link",
        AnnotationKind::Other(_) => "Annotation",
    }
}

fn field_kind_label(kind: &FormFieldKind) -> &'static str {
    match kind {
        FormFieldKind::Text => "Text",
        FormFieldKind::Checkbox => "Check",
        FormFieldKind::Radio => "Radio",
        FormFieldKind::Dropdown => "Dropdown",
        FormFieldKind::ListBox => "List",
        FormFieldKind::Signature => "Signature",
        FormFieldKind::Button => "Button",
        FormFieldKind::Unknown(_) => "Field",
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
