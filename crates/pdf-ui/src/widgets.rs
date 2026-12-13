//! Small reusable controls shared by modals, the inspector and the sidebar.

use crate::state::{ActionDispatcher, TextTarget, UiAction, WorkspaceState};
use gpui::{
    AnyElement, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, div, px,
};

/// A focusable single-line text input.
///
/// Click focuses it (dispatching `FocusText(Some(target))`); while focused, the root key
/// handler routes typing / Backspace / ⌘V / ⌘A+Backspace into
/// `WorkspaceState::text_buffer_mut(target)` and Enter dispatches `SubmitText(target)`.
pub fn text_input(
    state: &WorkspaceState,
    target: TextTarget,
    value: &str,
    placeholder: &str,
    dispatch: ActionDispatcher,
) -> AnyElement {
    let theme = state.theme;
    let focused = state.text_focus == Some(target);
    let shown: SharedString = if value.is_empty() {
        placeholder.to_string().into()
    } else if target.is_secret() {
        "•".repeat(value.chars().count()).into()
    } else {
        value.to_string().into()
    };

    let caret = move || div().w(px(1.)).h(px(14.)).bg(theme.text_primary);

    div()
        .id(SharedString::from(format!("text-input-{target:?}")))
        .debug_selector(move || format!("text-input-{target:?}"))
        .h(px(28.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(4.))
        .bg(theme.bg_app)
        .border_1()
        .border_color(if focused { theme.text_secondary } else { theme.border })
        .cursor_text()
        .overflow_hidden()
        .text_sm()
        .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            dispatch(UiAction::FocusText(Some(target)), window, cx);
        })
        .child(
            div()
                .flex()
                .items_center()
                .whitespace_nowrap()
                .text_color(if value.is_empty() { theme.text_muted } else { theme.text_primary })
                .when_some_focus(focused && value.is_empty(), caret())
                .child(shown)
                .when_some_focus(focused && !value.is_empty(), caret()),
        )
        .into_any_element()
}

trait WhenFocus: ParentElement + Sized {
    fn when_some_focus(self, cond: bool, el: impl IntoElement) -> Self {
        if cond { self.child(el) } else { self }
    }
}
impl<T: ParentElement + Sized> WhenFocus for T {}
