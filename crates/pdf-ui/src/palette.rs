use crate::state::{ActionDispatcher, WorkspaceState};
use gpui::{AnyElement, IntoElement, div};

pub fn render_command_palette(_state: &WorkspaceState, _dispatch: ActionDispatcher) -> AnyElement {
    div().into_any_element()
}

pub fn render_shortcuts_help(_state: &WorkspaceState, _dispatch: ActionDispatcher) -> AnyElement {
    div().into_any_element()
}
