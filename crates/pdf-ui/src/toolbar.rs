use crate::state::{ActionDispatcher, WorkspaceState};
use gpui::{AnyElement, IntoElement, div};

pub fn render_toolbar(_state: &WorkspaceState, _dispatch: ActionDispatcher) -> AnyElement {
    div().into_any_element()
}

pub fn render_smart_banners(_state: &WorkspaceState, _dispatch: ActionDispatcher) -> AnyElement {
    div().into_any_element()
}
