//! Native file-dialog indirection. In production every call goes straight to `rfd`; tests
//! install a per-thread script of answers so headless runs never block on a real dialog.

use rfd::FileDialog;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;

thread_local! {
    static SCRIPT: RefCell<Option<VecDeque<Option<Vec<PathBuf>>>>> = const { RefCell::new(None) };
}

/// Test hook: from now on (on this thread) dialogs never open; each pops the next answer
/// (`None` = user cancelled). An exhausted script cancels.
#[doc(hidden)]
pub fn script(answers: Vec<Option<Vec<PathBuf>>>) {
    SCRIPT.with(|s| *s.borrow_mut() = Some(answers.into()));
}

/// Test hook: queue one more answer on an active script.
#[doc(hidden)]
pub fn push_answer(answer: Option<Vec<PathBuf>>) {
    SCRIPT.with(|s| s.borrow_mut().get_or_insert_with(VecDeque::new).push_back(answer));
}

fn scripted() -> Option<Option<Vec<PathBuf>>> {
    SCRIPT.with(|s| s.borrow_mut().as_mut().map(|q| q.pop_front().flatten()))
}

pub trait DialogExt {
    fn pick_files_h(self) -> Option<Vec<PathBuf>>;
    fn pick_file_h(self) -> Option<PathBuf>;
    fn pick_folder_h(self) -> Option<PathBuf>;
    fn save_file_h(self) -> Option<PathBuf>;
}

impl DialogExt for FileDialog {
    fn pick_files_h(self) -> Option<Vec<PathBuf>> {
        match scripted() {
            Some(a) => a,
            None => self.pick_files(),
        }
    }
    fn pick_file_h(self) -> Option<PathBuf> {
        match scripted() {
            Some(a) => a.and_then(|v| v.into_iter().next()),
            None => self.pick_file(),
        }
    }
    fn pick_folder_h(self) -> Option<PathBuf> {
        match scripted() {
            Some(a) => a.and_then(|v| v.into_iter().next()),
            None => self.pick_folder(),
        }
    }
    fn save_file_h(self) -> Option<PathBuf> {
        match scripted() {
            Some(a) => a.and_then(|v| v.into_iter().next()),
            None => self.save_file(),
        }
    }
}
