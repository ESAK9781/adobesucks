use crate::state::{ActionDispatcher, DocumentTab, WorkspaceState};
use gpui::{AnyElement, IntoElement, div};

pub fn render_page_overlays(
    _state: &WorkspaceState,
    _tab: &DocumentTab,
    _page_index: usize,
    _display_width_px: f32,
    _display_height_px: f32,
    _dispatch: ActionDispatcher,
) -> AnyElement {
    div().into_any_element()
}
