//! Small building blocks shared by the sidebar and inspector: tooltips, drag payloads,
//! resize handles, native-style rows and buttons.

use crate::state::{ActionDispatcher, UiAction, PANEL_MAX_WIDTH, PANEL_MIN_WIDTH};
use crate::theme::Theme;
use gpui::{
    AppContext as _,
    AnyElement, AnyView, App, Context, ElementId, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window,
    div, px,
};

/// Drag payload for reordering a page thumbnail.
#[derive(Clone)]
pub struct PageDrag {
    pub from: usize,
}

/// Drag payload for resizing a side panel.
#[derive(Clone, Copy)]
pub struct PanelResize {
    pub inspector: bool,
}

/// Floating label shown next to the cursor while dragging a page.
pub struct DragGhost {
    pub label: String,
    pub theme: Theme,
}

impl Render for DragGhost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(4.0))
            .bg(self.theme.bg_surface_elevated)
            .border_1()
            .border_color(self.theme.border)
            .text_size(px(11.0))
            .text_color(self.theme.text_primary)
            .child(self.label.clone())
    }
}

/// Invisible ghost (used for panel resizing where no visual is wanted).
pub struct EmptyGhost;

impl Render for EmptyGhost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size(px(0.0))
    }
}

struct TextTooltip {
    text: SharedString,
    theme: Theme,
}

impl Render for TextTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(7.0))
            .py(px(3.0))
            .rounded(px(4.0))
            .bg(self.theme.bg_surface_elevated)
            .border_1()
            .border_color(self.theme.border)
            .text_size(px(11.0))
            .text_color(self.theme.text_primary)
            .child(self.text.clone())
    }
}

/// Builder usable with `.tooltip(...)`.
pub fn tooltip(text: &'static str, theme: Theme) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| cx.new(|_| TextTooltip { text: text.into(), theme }).into()
}

/// A 4px drag handle on the inner edge of a side panel.
pub fn resize_handle(inspector: bool, theme: Theme, dispatch: ActionDispatcher) -> AnyElement {
    let base = div()
        .id(if inspector { "inspector-resize" } else { "sidebar-resize" })
        .absolute()
        .top_0()
        .bottom_0()
        .w(px(4.0))
        .cursor_col_resize()
        .hover(move |s| s.bg(theme.border))
        .on_drag(PanelResize { inspector }, |_, _, _, cx| cx.new(|_| EmptyGhost))
        .on_drag_move::<PanelResize>(move |ev, window, cx| {
            if ev.drag(cx).inspector != inspector {
                return;
            }
            let x = f32::from(ev.event.position.x);
            let width = if inspector {
                f32::from(window.viewport_size().width) - x
            } else {
                x
            };
            dispatch(
                UiAction::SetPanelWidth {
                    inspector,
                    width: width.clamp(PANEL_MIN_WIDTH, PANEL_MAX_WIDTH),
                },
                window,
                cx,
            );
        });
    if inspector { base.left_0() } else { base.right_0() }.into_any_element()
}

/// Small muted section header (e.g. "Document", "Signatures").
pub fn section_header(label: impl Into<SharedString>, theme: Theme) -> AnyElement {
    div()
        .w_full()
        .px(px(10.0))
        .pt(px(10.0))
        .pb(px(4.0))
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.text_muted)
        .child(label.into())
        .into_any_element()
}

/// A bordered push button, `h=24`.
pub fn push_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    primary: bool,
    danger: bool,
    theme: Theme,
    on_press: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let fg = if danger { theme.danger } else { theme.text_primary };
    let id: ElementId = id.into();
    let sel = id.to_string();
    div()
        .id(id)
        .debug_selector(move || sel)
        .h(px(24.0))
        .px(px(10.0))
        .rounded(px(5.0))
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .border_1()
        .border_color(if primary { theme.text_secondary } else { theme.border })
        .bg(if primary { theme.bg_active } else { theme.bg_surface_elevated })
        .text_size(px(11.5))
        .text_color(fg)
        .cursor_pointer()
        .hover(move |s| s.bg(theme.bg_active))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_press(window, cx)
        })
        .child(label.into())
        .into_any_element()
}

/// A flat, full-width list row (`h=24`) with hover and optional selected state.
pub fn list_row(id: impl Into<ElementId>, selected: bool, theme: Theme) -> gpui::Stateful<gpui::Div> {
    let id: ElementId = id.into();
    let sel = id.to_string();
    div()
        .id(id)
        .debug_selector(move || sel)
        .w_full()
        .min_h(px(24.0))
        .px(px(10.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .text_size(px(12.0))
        .text_color(if selected { theme.text_primary } else { theme.text_secondary })
        .bg(if selected { theme.bg_active } else { gpui::transparent_black() })
        .cursor_pointer()
        .hover(move |s| if selected { s } else { s.bg(theme.bg_hover) })
}

/// A key/value info row (`h=22`): muted label left, value right.
pub fn info_row(label: &'static str, value: &str, theme: Theme) -> AnyElement {
    div()
        .w_full()
        .min_h(px(22.0))
        .px(px(10.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .text_size(px(12.0))
        .child(div().flex_shrink_0().text_color(theme.text_muted).child(label))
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
