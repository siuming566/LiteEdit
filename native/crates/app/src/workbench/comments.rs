//! mainThreadComments.ts: the comment controllers extensions register and their threads, kept for the Comments
//! view (workbench/comments_view.rs).

use gpui::{Context, Window};
use serde_json::Value;

use super::Workbench;
use super::comment_thread_widget::{Place, Reply, ThreadWidget};
use crate::commands::Outcome;

#[cfg(test)]
mod tests;

/// `Schemas.commentsInput`: the models of the comment reply and edit editors.
pub const INPUT_SCHEME: &str = "comment";

pub(super) struct Comments {
    pub(super) controllers: Vec<Controller>,
    pub(super) collapsed: std::collections::HashSet<String>,
    pub(super) widgets: Vec<ThreadWidget>,
    /// The open reply and edit forms, any number across threads and comments (`CommentReply`, `CommentNode`).
    pub(super) forms: Vec<Reply>,
    /// Drafts waiting for an extension to recreate their thread and reply editor.
    pub(super) pending: Vec<super::comment_thread_widget::PendingThread>,
    /// The drawn height of each comment's body by controller, thread, editor model and `uniqueIdInThread`, which sizes
    /// its zone in that editor.
    pub(super) body_heights: std::collections::HashMap<(u64, u64, u32, u64), f32>,
    /// The drawn height of each thread's additional actions by controller, thread and editor model, 0 while hidden.
    pub(super) additional_heights: std::collections::HashMap<(u64, u64, u32), f32>,
    /// commentThreadBody.ts `.comments-container` (tabIndex 0): the body `CommentWidgetFocus.Widget` focuses, of the
    /// thread `focused_thread` names (controller, thread, the comment the arrows moved to).
    pub(super) thread_focus: gpui::FocusHandle,
    pub(super) focused_thread: Option<(u64, u64, Option<usize>)>,
    pub(super) view: super::comments_view::ViewState,
    pub(super) commenting: super::commenting_ranges::CommentingRanges,
    /// Toggle Editor Commenting turned commenting off (`commentingEnabled` false): no glyphs, ranges or threads show.
    pub(super) commenting_disabled: bool,
    /// The `reaction.command.<label>` commands of the last reaction picker.
    pub(super) reaction_commands: Vec<(String, crate::commands::Registration)>,
    pub(super) floating: super::comment_thread_floating::FloatingWidgets,
    /// The thread whose widget the pointer is over (`setCurrentCommentThread`).
    pub(super) hovered: Option<(u64, u64)>,
    /// mainThreadComments.ts `_commentsViewRegistered`: set with the first thread or commenting range, never cleared.
    pub(super) view_registered: bool,
    /// commentReply.ts `INMEM_MODEL_ID`: numbers the reply models of threads without comments.
    pub(super) input_models: u64,
}

impl Comments {
    pub(super) fn new(cx: &mut Context<Workbench>) -> Comments {
        let view = super::comments_view::ViewState::new(cx);
        Comments { controllers: Vec::new(), collapsed: Default::default(), widgets: Vec::new(), forms: Vec::new(), pending: Vec::new(), body_heights: Default::default(), additional_heights: Default::default(), thread_focus: cx.focus_handle(), focused_thread: None, view, commenting: Default::default(), commenting_disabled: false, reaction_commands: Vec::new(), floating: Default::default(), hovered: None, view_registered: false, input_models: 0 }
    }
}

/// `MainThreadCommentController`.
pub(super) struct Controller {
    pub(super) handle: u64,
    pub(super) id: String,
    pub(super) extension_id: String,
    pub(super) label: String,
    /// `CommentProviderFeatures.reactionHandler`: reactions toggle.
    pub(super) reaction_handler: bool,
    /// `updateCommentingRanges` was called, which registers the view upstream.
    pub(super) has_commenting_ranges: bool,
    pub(super) threads: Vec<Thread>,
}

/// `MainThreadCommentThread`: the fields of `CommentThreadChanges`.
#[derive(Clone, Debug)]
pub(super) struct Thread {
    pub(super) handle: u64,
    pub(super) thread_id: String,
    pub(super) resource: Value,
    pub(super) range: Option<Value>,
    pub(super) label: Option<String>,
    pub(super) context_value: Option<String>,
    pub(super) comments: Vec<Value>,
    pub(super) collapse_state: u64,
    /// A new empty template shown by `shouldReveal` (ReviewZoneWidget `makeVisible`), until a collapse other than
    /// Dismiss Comment.
    pub(super) revealed: bool,
    pub(super) can_reply: Value,
    /// `CommentThreadState`: 0 unresolved, 1 resolved.
    pub(super) state: Option<u64>,
    pub(super) is_template: bool,
    /// The editors that showed the thread's resource, so had its zone widget, when its state changed:
    /// commentThreadZoneWidget.ts sets the head's background and the body's top border only in `onDidChangeState`.
    pub(super) state_styled_in: Vec<u32>,
}

impl Workbench {


    /// `registerView` runs once a controller has threads or commenting ranges; the container `hideIfEmpty`.
    pub(super) fn comments_view_registered(&self) -> bool {
        self.comments.view_registered
    }

}

impl Thread {
    /// `MainThreadCommentThread.collapsibleState`'s setter: only a change reaches the zone, which then follows it.
    pub(super) fn set_collapse_state(&mut self, state: u64) -> bool {
        if state == self.collapse_state {
            return false;
        }
        self.collapse_state = state;
        // The host's Expanded echo of a revealed template keeps it revealed; a collapse closes it.
        self.revealed &= state == 1;
        true
    }

    /// The zone is shown: Expanded, or revealed and not collapsed since.
    pub(super) fn zone_shown(&self) -> bool {
        self.collapse_state == 1 || self.revealed
    }

}
