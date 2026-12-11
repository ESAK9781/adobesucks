use crate::state::{ActionDispatcher, WorkspaceState};
use gpui::{AnyElement, IntoElement, div};

pub fn render_canvas(_state: &WorkspaceState, _dispatch: ActionDispatcher) -> AnyElement {
    div().into_any_element()
}
