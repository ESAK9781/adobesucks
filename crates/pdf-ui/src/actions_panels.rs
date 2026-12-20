//! Action handlers for the sidebar and inspector (page organization, attachments,
//! annotation style, metadata editing, panel sizing).

use crate::dialogs::DialogExt;
use crate::state::{
    DocumentTab, TextTarget, ToastKind, UiAction, WorkspaceState, PANEL_MAX_WIDTH, PANEL_MIN_WIDTH,
};
use crate::AdobeSucksApp;
use gpui::{Context, Window};
use std::sync::Arc;

impl AdobeSucksApp {
    /// Cheap per-frame housekeeping for panel state (called at the start of `render`).
    pub(crate) fn sync_panels(&mut self) {
        let st = &mut self.state;
        if let Some(tab) = st.tabs.get_mut(st.active_tab)
            && tab.selected_pages.len() == 1
            && !tab.selected_pages.contains(&tab.current_page)
        {
            tab.selected_pages.clear();
        }

        // Metadata drafts follow the document shown in the Info tab.
        let key = st
            .tabs
            .get(st.active_tab)
            .map(|t| (t.id.clone(), Arc::as_ptr(&t.doc.raw_bytes) as usize));
        if st.inspector_tab == crate::state::InspectorTab::Metadata
            && key.is_some()
            && st.meta_draft_key != key
        {
            if let Some(tab) = st.tabs.get(st.active_tab) {
                let m = &tab.metadata;
                st.meta_draft = [
                    m.title.clone().unwrap_or_default(),
                    m.author.clone().unwrap_or_default(),
                    m.subject.clone().unwrap_or_default(),
                    m.keywords.clone().unwrap_or_default(),
                ];
            }
            st.meta_draft_key = key;
        }

        // Selecting a text field focuses its value input once.
        let editing = st.tabs.get(st.active_tab).and_then(|t| t.editing_field_name.clone());
        if editing != st.field_focus_seen {
            if editing.is_some()
                && st.text_focus.is_none()
                && st.active_modal == crate::state::ModalKind::None
            {
                st.text_focus = Some(TextTarget::InspectorFieldValue);
            }
            st.field_focus_seen = editing;
        }
    }

    /// Action to run when Enter is pressed in a panel text input.
    pub(crate) fn panel_submit_action(&self, target: TextTarget) -> Option<UiAction> {
        match target {
            TextTarget::MetaTitle
            | TextTarget::MetaAuthor
            | TextTarget::MetaSubject
            | TextTarget::MetaKeywords => Some(UiAction::ApplyMetadataDraft),
            TextTarget::InspectorFieldValue => {
                let tab = self.state.current_tab()?;
                let name = tab.editing_field_name.clone()?;
                Some(UiAction::UpdateFormField { name, value: tab.editing_field_buffer.clone() })
            }
            _ => None,
        }
    }

    /// Edit with a cache remap: `map[new_index] = Some(old_index)` keeps that render.
    fn edit_tab_remap<T>(
        &mut self,
        label: &str,
        cx: &mut Context<Self>,
        map: Vec<Option<usize>>,
        f: impl FnOnce(&mut pdf_engine::PdfDocument) -> pdf_engine::PdfResult<T>,
    ) -> Option<T> {
        if let Some(t) = self.state.current_tab_mut() {
            t.keep_cache_map = Some(map);
        }
        let r = self.edit_tab(label, cx, f);
        if let Some(t) = self.state.current_tab_mut() {
            t.keep_cache_map = None;
            if r.is_none() {
                t.page_cache.clear();
                t.thumb_cache.clear();
            }
        }
        r
    }

    pub(crate) fn rotate_pages_impl(&mut self, mut pages: Vec<usize>, delta: i32, cx: &mut Context<Self>) {
        let Some(count) = self.state.current_tab().map(|t| t.page_infos.len()) else { return };
        pages.retain(|p| *p < count);
        pages.sort_unstable();
        pages.dedup();
        if pages.is_empty() {
            return;
        }
        let map = (0..count).map(|i| (!pages.contains(&i)).then_some(i)).collect();
        self.edit_tab_remap("Rotate pages", cx, map, |doc| {
            for p in &pages {
                pdf_engine::pages::rotate_page(&mut doc.doc, *p, delta)?;
            }
            Ok(())
        });
    }

    pub(crate) fn delete_pages_impl(&mut self, mut pages: Vec<usize>, cx: &mut Context<Self>) {
        let Some((count, cur)) = self.state.current_tab().map(|t| (t.page_infos.len(), t.current_page))
        else {
            return;
        };
        pages.retain(|p| *p < count);
        pages.sort_unstable();
        pages.dedup();
        if pages.is_empty() {
            return;
        }
        if pages.len() >= count {
            return self.toast(ToastKind::Warning, "Can't delete every page", None, cx);
        }
        let map: Vec<Option<usize>> = (0..count).filter(|i| !pages.contains(i)).map(Some).collect();
        let before = pages.iter().filter(|p| **p < cur).count();
        let new_cur = (cur - before).min(count - pages.len() - 1);
        if self
            .edit_tab_remap("Delete pages", cx, map, |doc| pdf_engine::pages::delete_pages(&mut doc.doc, &pages))
            .is_some()
        {
            if let Some(t) = self.state.current_tab_mut() {
                t.selected_pages.clear();
                t.current_page = new_cur;
            }
            self.go_to_page(new_cur);
            let n = pages.len();
            let msg = if n == 1 { format!("Deleted page {}", pages[0] + 1) } else { format!("Deleted {n} pages") };
            self.toast(ToastKind::Success, msg, None, cx);
        }
    }

    pub(crate) fn move_page_impl(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let Some(count) = self.state.current_tab().map(|t| t.page_infos.len()) else { return };
        if from >= count || to >= count || from == to {
            return;
        }
        let mut order: Vec<usize> = (0..count).collect();
        let moved = order.remove(from);
        order.insert(to, moved);
        let map = order.iter().map(|o| Some(*o)).collect();
        if self
            .edit_tab_remap("Move page", cx, map, |doc| pdf_engine::pages::reorder_pages(&mut doc.doc, &order))
            .is_some()
        {
            if let Some(t) = self.state.current_tab_mut() {
                t.selected_pages.clear();
                t.selected_pages.insert(to);
                t.page_anchor = Some(to);
                t.current_page = to;
            }
            self.go_to_page(to);
        }
    }

    pub(crate) fn insert_blank_impl(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.state.current_tab() else { return };
        let count = tab.page_infos.len();
        let (w, h) = tab
            .page_infos
            .get(tab.current_page)
            .map(|i| (i.width_pt, i.height_pt))
            .unwrap_or((612.0, 792.0));
        let at = at.min(count);
        let map = (0..=count)
            .map(|i| match i.cmp(&at) {
                std::cmp::Ordering::Less => Some(i),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some(i - 1),
            })
            .collect();
        if self
            .edit_tab_remap("Insert page", cx, map, |doc| pdf_engine::pages::insert_blank_page(&mut doc.doc, at, w, h))
            .is_some()
        {
            if let Some(t) = self.state.current_tab_mut() {
                t.selected_pages.clear();
                t.selected_pages.insert(at);
                t.page_anchor = Some(at);
                t.current_page = at;
            }
            self.go_to_page(at);
        }
    }

    /// Selected pages, or the current page when nothing is selected.
    fn target_pages(tab: &DocumentTab) -> Vec<usize> {
        if tab.selected_pages.is_empty() {
            vec![tab.current_page]
        } else {
            tab.selected_pages.iter().copied().collect()
        }
    }

    pub(crate) fn handle_panel_action(&mut self, action: UiAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            UiAction::SelectPage { page, extend, toggle } => {
                let Some(tab) = self.state.current_tab_mut() else { return };
                let n = tab.page_infos.len();
                if page >= n {
                    return;
                }
                if extend {
                    let anchor = tab.page_anchor.unwrap_or(tab.current_page).min(n - 1);
                    let (a, b) = (anchor.min(page), anchor.max(page));
                    tab.selected_pages = (a..=b).collect();
                } else if toggle {
                    if !tab.selected_pages.remove(&page) {
                        tab.selected_pages.insert(page);
                    }
                    tab.page_anchor = Some(page);
                } else {
                    tab.selected_pages.clear();
                    tab.selected_pages.insert(page);
                    tab.page_anchor = Some(page);
                }
                self.go_to_page(page);
            }
            UiAction::OpenPageMenu { page, x, y } => {
                if let Some(tab) = self.state.current_tab_mut()
                    && !tab.selected_pages.contains(&page)
                {
                    tab.selected_pages.clear();
                    tab.selected_pages.insert(page);
                    tab.page_anchor = Some(page);
                }
                self.go_to_page(page);
                self.state.page_menu = Some((page, x, y));
            }
            UiAction::ClosePageMenu => self.state.page_menu = None,
            UiAction::RotateSelectedPages(delta) => {
                if let Some(pages) = self.state.current_tab().map(Self::target_pages) {
                    self.rotate_pages_impl(pages, delta, cx);
                }
            }
            UiAction::DeleteSelectedPages => {
                if let Some(pages) = self.state.current_tab().map(Self::target_pages) {
                    self.delete_pages_impl(pages, cx);
                }
            }
            UiAction::ExtractSelectedPages => self.extract_selected_pages(cx),
            UiAction::SaveAttachment(name) => self.save_attachment(&name, cx),
            UiAction::OpenAttachment(name) => {
                let Some(tab) = self.state.current_tab() else { return };
                match pdf_engine::portfolio::extract_embedded_file(&tab.doc.doc, &name) {
                    Ok(bytes) => {
                        if let Err(e) = self.open_bytes_as_tab(bytes, name.clone(), None) {
                            self.error(format!("Couldn't open {name}"), e, cx);
                        }
                    }
                    Err(e) => self.error(format!("Couldn't read {name}"), e, cx),
                }
            }
            UiAction::UpdateAnnotationStyle { page_index, id, color, opacity } => {
                if let Some(false) = self.edit_tab("Edit annotation", cx, |doc| {
                    pdf_engine::annotations::update_annotation_style(&mut doc.doc, page_index, &id, color, opacity)
                }) {
                    self.toast(ToastKind::Warning, "Annotation not found", None, cx);
                }
            }
            UiAction::ToggleOutlineNode(key) => {
                if let Some(tab) = self.state.current_tab_mut()
                    && !tab.collapsed_outline.remove(&key)
                {
                    tab.collapsed_outline.insert(key);
                }
            }
            UiAction::SetPanelWidth { inspector, width } => {
                let w = width.clamp(PANEL_MIN_WIDTH, PANEL_MAX_WIDTH);
                if inspector {
                    self.state.inspector_width = w;
                } else {
                    self.state.sidebar_width = w;
                }
            }
            UiAction::ApplyMetadataDraft => {
                let Some(tab) = self.state.current_tab() else { return };
                let d = &self.state.meta_draft;
                let opt = |s: &str| {
                    let t = s.trim();
                    (!t.is_empty()).then(|| t.to_string())
                };
                let mut meta = tab.metadata.clone();
                meta.title = opt(&d[0]);
                meta.author = opt(&d[1]);
                meta.subject = opt(&d[2]);
                meta.keywords = opt(&d[3]);
                let cur = &tab.metadata;
                if meta.title == cur.title
                    && meta.author == cur.author
                    && meta.subject == cur.subject
                    && meta.keywords == cur.keywords
                {
                    self.state.text_focus = None;
                    return;
                }
                self.state.text_focus = None;
                self.handle_action(UiAction::UpdateMetadata(meta), window, cx);
            }
            _ => {}
        }
    }

    fn extract_selected_pages(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.state.current_tab() else { return };
        let count = tab.page_infos.len();
        let pages: Vec<usize> = Self::target_pages(tab).into_iter().filter(|p| *p < count).collect();
        if pages.is_empty() {
            return;
        }
        let stem = crate::tab_stem(tab);
        let Some(path) = rfd::FileDialog::new()
            .set_title("Extract Pages")
            .set_file_name(format!("{stem}_extract.pdf"))
            .add_filter("PDF", &["pdf"])
            .save_file_h()
        else {
            return;
        };
        let mut part = tab.doc.doc.clone();
        let rest: Vec<usize> = (0..count).filter(|i| !pages.contains(i)).collect();
        let result = (|| -> pdf_engine::PdfResult<()> {
            if !rest.is_empty() {
                pdf_engine::pages::delete_pages(&mut part, &rest)?;
            }
            let mut buf = Vec::new();
            part.save_to(&mut buf)?;
            std::fs::write(&path, buf)?;
            Ok(())
        })();
        match result {
            Ok(()) => self.toast(
                ToastKind::Success,
                format!("Extracted {} page{}", pages.len(), if pages.len() == 1 { "" } else { "s" }),
                Some(path.display().to_string()),
                cx,
            ),
            Err(e) => self.error("Extract failed", e, cx),
        }
    }

    fn save_attachment(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(tab) = self.state.current_tab() else { return };
        let bytes = match pdf_engine::portfolio::extract_embedded_file(&tab.doc.doc, name) {
            Ok(b) => b,
            Err(e) => return self.error(format!("Couldn't read {name}"), e, cx),
        };
        let file_name = std::path::Path::new(name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("attachment")
            .to_string();
        let Some(path) = rfd::FileDialog::new().set_title("Save Attachment").set_file_name(file_name).save_file_h()
        else {
            return;
        };
        match std::fs::write(&path, bytes) {
            Ok(()) => self.toast(ToastKind::Success, format!("Saved {name}"), Some(path.display().to_string()), cx),
            Err(e) => self.error(format!("Couldn't save {name}"), e, cx),
        }
    }
}

/// Delete key with page thumbnails selected (and nothing more specific selected).
pub(crate) fn delete_pages_key_action(state: &WorkspaceState) -> Option<UiAction> {
    let tab = state.current_tab()?;
    (state.left_sidebar_open
        && state.sidebar_tab == crate::state::SidebarTab::Thumbnails
        && !tab.selected_pages.is_empty())
    .then_some(UiAction::DeleteSelectedPages)
}
