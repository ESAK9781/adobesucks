//! Shared, byte-snapshot Undo / Redo history engine used by both the native GPUI
//! desktop app (`pdf-ui`) and the WebAssembly Studio (`pdf-wasm`).

use std::sync::Arc;

/// A single snapshot stored in the undo/redo history.
#[derive(Debug, Clone)]
pub struct UndoEntry {
    pub label: String,
    pub pdf_bytes: Arc<Vec<u8>>,
    pub page_index: usize,
    pub coalesce_key: Option<String>,
}

/// Bounded linear undo/redo history stack with deduplication and rollback support.
#[derive(Debug, Clone)]
pub struct UndoHistory {
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
    max_entries: usize,
}

impl Default for UndoHistory {
    fn default() -> Self {
        Self::new(40)
    }
}

impl UndoHistory {
    pub fn new(max_entries: usize) -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            max_entries: max_entries.max(1),
        }
    }

    /// Record a pre-mutation snapshot. Clears the redo stack.
    pub fn push(&mut self, label: impl Into<String>, pdf_bytes: Arc<Vec<u8>>, page_index: usize) {
        self.push_inner(label, pdf_bytes, page_index, None);
    }

    /// Record a pre-mutation snapshot, coalescing consecutive edits with the same `key`
    /// (e.g. debounced typing in the same form field) into a single undo step.
    /// Returns `true` if a new entry was pushed, `false` if coalesced into the top entry.
    pub fn push_coalesced(
        &mut self,
        key: impl Into<String>,
        label: impl Into<String>,
        pdf_bytes: Arc<Vec<u8>>,
        page_index: usize,
    ) -> bool {
        let key = key.into();
        if self.redo_stack.is_empty()
            && self
                .undo_stack
                .last()
                .and_then(|e| e.coalesce_key.as_deref())
                == Some(key.as_str())
        {
            return false;
        }
        self.push_inner(label, pdf_bytes, page_index, Some(key));
        true
    }

    fn push_inner(
        &mut self,
        label: impl Into<String>,
        pdf_bytes: Arc<Vec<u8>>,
        page_index: usize,
        coalesce_key: Option<String>,
    ) {
        self.undo_stack.push(UndoEntry {
            label: label.into(),
            pdf_bytes,
            page_index,
            coalesce_key,
        });
        if self.undo_stack.len() > self.max_entries {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    /// Discard the most recently pushed undo entry (e.g., when the mutation failed).
    pub fn pop_last(&mut self) -> Option<UndoEntry> {
        self.undo_stack.pop()
    }

    /// Pop the previous snapshot for Undo, pushing the current state onto the Redo stack.
    pub fn undo(&mut self, current_bytes: Arc<Vec<u8>>, current_page: usize) -> Option<UndoEntry> {
        let entry = self.undo_stack.pop()?;
        self.redo_stack.push(UndoEntry {
            label: entry.label.clone(),
            pdf_bytes: current_bytes,
            page_index: current_page,
            coalesce_key: None,
        });
        if self.redo_stack.len() > self.max_entries {
            self.redo_stack.remove(0);
        }
        Some(entry)
    }

    /// Pop the next snapshot for Redo, pushing the current state back onto the Undo stack.
    pub fn redo(&mut self, current_bytes: Arc<Vec<u8>>, current_page: usize) -> Option<UndoEntry> {
        let entry = self.redo_stack.pop()?;
        self.undo_stack.push(UndoEntry {
            label: entry.label.clone(),
            pdf_bytes: current_bytes,
            page_index: current_page,
            coalesce_key: None,
        });
        if self.undo_stack.len() > self.max_entries {
            self.undo_stack.remove(0);
        }
        Some(entry)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo_stack.last().map(|e| e.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo_stack.last().map(|e| e.label.as_str())
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_roundtrip_and_branch_clear() {
        let mut h = UndoHistory::new(3);
        let b0 = Arc::new(vec![0u8]);
        let b1 = Arc::new(vec![1u8]);
        let b2 = Arc::new(vec![2u8]);

        h.push("Watermark", b0.clone(), 0);
        h.push("Rotate", b1.clone(), 1);
        assert_eq!(h.undo_len(), 2);
        assert_eq!(h.undo_label(), Some("Rotate"));

        let u1 = h.undo(b2.clone(), 1).unwrap();
        assert_eq!(u1.pdf_bytes, b1);
        assert_eq!(h.redo_len(), 1);
        assert_eq!(h.redo_label(), Some("Rotate"));

        let r1 = h.redo(b1.clone(), 1).unwrap();
        assert_eq!(r1.pdf_bytes, b2);
        assert_eq!(h.undo_len(), 2);
        assert!(!h.can_redo());

        // New edit clears redo
        let _ = h.undo(b2.clone(), 1);
        assert!(h.can_redo());
        h.push("Bates", b1.clone(), 0);
        assert!(!h.can_redo());
    }

    #[test]
    fn enforces_max_entries() {
        let mut h = UndoHistory::new(2);
        h.push("A", Arc::new(vec![1]), 0);
        h.push("B", Arc::new(vec![2]), 0);
        h.push("C", Arc::new(vec![3]), 0);
        assert_eq!(h.undo_len(), 2);
        assert_eq!(h.undo_label(), Some("C"));
        let _ = h.undo(Arc::new(vec![4]), 0);
        assert_eq!(h.undo_label(), Some("B"));
    }
}
