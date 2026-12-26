//! commentsEditorContribution.ts: Collapse All, Expand All and Expand Unresolved Comments, Dismiss Comment, Toggle
//! Editor Commenting, Focus Comment on Current Line, and the controller's next and previous comment thread (Alt+F9,
//! Shift+Alt+F9), commented range (Alt+F10, Shift+Alt+F10) and commenting range. The thread reached by next and
//! previous thread or Focus Comment on Current Line takes the focus in its comments (`CommentWidgetFocus.Widget`).

use gpui::{Context, Window};
use serde_json::{Value, json};

use super::Workbench;
use crate::commands::Outcome;
use crate::editor::{Position, Selection, VerticalReveal};


#[cfg(test)]
mod tests;

impl Workbench {





    /// commentThreadBody.ts `focus()`: the thread's comments take the focus, no comment yet singled out.
    pub(super) fn focus_comment_thread(&mut self, controller: u64, thread: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.comments.focused_thread = Some((controller, thread, None));
        window.focus(&self.comments.thread_focus, cx);
        cx.notify();
    }
}

impl Workbench {


}





