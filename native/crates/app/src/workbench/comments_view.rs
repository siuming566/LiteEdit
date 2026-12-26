//! The Comments panel: commentsView.ts and commentsTreeViewer.ts. Each resource with comments, then each thread
//! with its first comment (icon, author, time, the text's first line, `[Ln n]`) and, with replies, a second line
//! naming the count and the last author. The title has the filter box with its Show Resolved, Show Unresolved and
//! Sort By menu, and Collapse All. A thread row has `commentsView/commentThread/context`'s inline actions and context
//! menu with Reply. The filter matches draw no highlights: commentsTreeViewer.ts's renderers ignore the filter data.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{Bounds, Context, Div, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Task, Window, div, prelude::*, px};
use serde_json::{Value, json};

use super::Workbench;
use super::comments::Thread;
use super::hover::{HoverContent, HoverOptions};
use super::input_box_view::{InputId, InputView};
use super::markdown_view::MarkdownStyle;
use super::panel::PanelView;
use super::view_filter::ViewFilter;
use crate::commands::Outcome;
use crate::filters::matches_fuzzy;
use crate::history::HistoryNavigator;
use crate::input_box::InputBox;
use crate::markdown::{Block, MarkdownString, parse_labeling_images, plain_text};
use crate::markers_filter::matches_fuzzy2;
use crate::contextkey::Expr;
use crate::menus::{Entry, MenuAction, MenuId, MenuItem, menu_group_actions};

/// mainThreadComments.ts `COMMENTS_VIEW_ID`.
pub(super) const COMMENTS_VIEW_ID: &str = "workbench.panel.comments";
/// commentsView.ts `VIEW_STORAGE_ID` in a `Memento`.
const MEMENTO_KEY: &str = "memento/commentsViewState";

/// The view's filter and tree state (`CommentsFilters`, the filter widget, the tree's focus and selection).
pub(super) struct ViewState {
    pub(super) filter: InputBox,
    pub(super) filter_view: InputView,
    pub(super) filter_focus: FocusHandle,
    filtering: Option<Task<()>>,
    filters: Filters,
    menu_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub(super) tree_focus: FocusHandle,
    /// The focused and selected row: a resource's uri or a thread.
    selected: Option<Row>,
}

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Resource(String),
    Thread(u64, u64),
}

impl ViewState {
    pub(super) fn new(cx: &mut Context<Workbench>) -> ViewState {
        ViewState {
            filter: InputBox::default(),
            filter_view: InputView::default(),
            filter_focus: cx.focus_handle(),
            filtering: None,
            filters: Filters { text: String::new(), history: HistoryNavigator::new(Vec::new(), 100), show_resolved: true, show_unresolved: true, sort_by_updated: false },
            menu_bounds: Rc::default(),
            tree_focus: cx.focus_handle(),
            selected: None,
        }
    }
}

/// `CommentsFilters` and the applied filter text, stored in the view's memento.
struct Filters {
    text: String,
    /// The filter box's history (`filterHistory`), at HistoryInputBox's limit of 100.
    history: HistoryNavigator,
    show_resolved: bool,
    show_unresolved: bool,
    /// `CommentsSortOrder.UpdatedAtDescending`, else `ResourceAscending`.
    sort_by_updated: bool,
}

impl Filters {
    fn memento(&self) -> Value {
        let sort_by = if self.sort_by_updated { "updatedAtDescending" } else { "resourceAscending" };
        json!({ "filter": self.text, "filterHistory": self.history.elements(), "showResolved": self.show_resolved, "showUnresolved": self.show_unresolved, "sortBy": sort_by })
    }

}


/// `ResourceWithCommentThreads`: the threads with comments of one resource, by their controller.
struct Resource<'a> {
    uri: String,
    path: PathBuf,
    owner: Option<&'a str>,
    threads: Vec<(u64, &'a Thread)>,
}

impl Workbench {

    /// `saveState`: the filters in the workspace memento.
    fn comments_view_state_changed(&mut self, cx: &mut Context<Self>) {
        self.workspace_storage.lock().unwrap().set(MEMENTO_KEY, self.comments.view.filters.memento().to_string());
        cx.notify();
    }

    /// `FilterWidget.onDidChangeFilterText` after its 300 ms delay: the filter text applies.
    pub(super) fn edit_comments_filter(&mut self, edit: impl FnOnce(&mut InputBox), window: &mut Window, cx: &mut Context<Self>) {
        let before = self.comments.view.filter.value.clone();
        edit(&mut self.comments.view.filter);
        cx.notify();
        if self.comments.view.filter.value == before {
            return;
        }
        self.comments.view.filtering = Some(cx.spawn_in(window, async move |workbench, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
            let _ = workbench.update(cx, |workbench, cx| {
                let view = &mut workbench.comments.view;
                view.filters.text = view.filter.value.clone();
                view.filters.history.add_to_history(&view.filters.text, false);
                workbench.comments_view_state_changed(cx);
            });
        }));
    }

    /// `history.showPrevious` and `history.showNext` in the filter box.
    pub(super) fn show_comments_filter_history_value(&mut self, previous: bool, window: &mut Window, cx: &mut Context<Self>) {
        let view = &mut self.comments.view;
        let value = match previous {
            true => view.filters.history.show_previous_value(&view.filter.value),
            false => Some(view.filters.history.show_next_value(&view.filter.value)),
        };
        if let Some(value) = value {
            self.edit_comments_filter(|input| input.set_value(value), window, cx);
        }
    }

    /// `commentsFilterFocus` (the filter widget's `focusContextKey`) and the history input's keys.
    pub(super) fn comments_filter_context(&self, window: &Window, context: &mut crate::contextkey::KeyContext) {
        let focused = self.comments.view.filter_focus.is_focused(window);
        context.insert("commentsFilterFocus".into(), json!(focused));
        if focused {
            for key in ["inputFocus", "historyNavigationWidgetFocus", "historyNavigationForwardsEnabled", "historyNavigationBackwardsEnabled"] {
                context.insert(key.into(), json!(true));
            }
        }
    }










    /// listWidget.ts `style`: the selected row's background and, in the focused tree, the focused row's outline
    /// (`list.focusAndSelectionOutline` on a selected one, `list.focusOutline` else).
    pub(super) fn list_row_selection(&self, row: gpui::Stateful<Div>, selected: bool, is_focus: bool, tree_focused: bool) -> gpui::Stateful<Div> {
        let outline = match (tree_focused && is_focus, selected) {
            (false, _) => None,
            (true, true) => self.theme.color("list.focusAndSelectionOutline").or(self.theme.color("list.focusOutline")),
            (true, false) => self.theme.color("list.focusOutline"),
        };
        let row = match (selected, is_focus) {
            (false, false) => return row.hover(|row| row.bg(self.color("list.hoverBackground"))),
            (false, true) => row.relative(),
            (true, _) => {
                let (background, foreground) = match tree_focused {
                    true => (self.color("list.activeSelectionBackground"), self.theme.color("list.activeSelectionForeground")),
                    false => (self.color("list.inactiveSelectionBackground"), self.theme.color("list.inactiveSelectionForeground")),
                };
                row.relative().bg(background).when_some(foreground, |row, color| row.text_color(color))
            }
        };
        // The row's own rounding (the Problems rows' 4px) shows only on the background; the outline takes it too.
        row.when_some(outline, |mut row, color| {
            let radius = row.style().corner_radii.top_left;
            row.child(div().absolute().inset_0().border_1().border_color(color).debug_selector(|| "list-focus-outline".into()).when_some(radius, |outline, radius| outline.rounded(radius)))
        })
    }







}








#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_times_use_full_words() {
        let now = 1_000_000_000_000;
        assert_eq!(from_now_full_words(now - 3 * 60_000, now), "3 minutes ago");
        assert_eq!(from_now_full_words(now - 3_600_000, now), "1 hour ago");
        assert_eq!(from_now_full_words(now - 2 * 86_400_000, now), "2 days ago");
        assert_eq!(from_now_full_words(now, now), "now");
        assert_eq!(preview_text(&serde_json::json!("\nPlain start\nmore")), "Plain start");
    }

    /// commentsTreeViewer.ts `getRenderedComment`: a markdown body shows rendered, from its first block after the
    /// leading rules, a heading as its text.
    #[test]
    fn a_markdown_comment_previews_its_first_rendered_block() {
        let preview = |value: &str| plain_text(&preview_blocks(&json!({ "value": value })));
        assert_eq!(preview("---\n\n# **Bold** title\n\nmore"), "Bold title");
        assert_eq!(preview("Some `code` and [a link](https://example.com)\n\n- item"), "Some code and a link");
        assert_eq!(preview("See ![the chart](chart.png) and ![](x.png)"), "See Image: the chart and Image");
        let _pack = crate::nls::test_pack::set(json!({
            "vs/workbench/contrib/comments/browser/commentsTreeViewer": { "imageWithLabel": "Bild: {0}", "image": "Bild" },
        }));
        assert_eq!(preview("See ![the chart](chart.png) and ![](x.png)"), "See Bild: the chart and Bild");
    }

    /// commentsTreeViewer.ts `commentsOnContextMenu`: a thread's menu has the built-in Reply, enabled while the thread
    /// can reply; it opens the thread's file with the zone expanded and the reply editor open.
    #[gpui::test]
    fn the_thread_menu_replies_to_the_thread(cx: &mut gpui::TestAppContext) {
        let (workbench, cx, _, dir) = crate::workbench::goto_symbol::tests::open(cx, "comments-reply", "one\ntwo\n");
        let resource = exthost::scan::file_uri(&dir.join("a.txt"));
        let range = json!({ "startLineNumber": 2, "startColumn": 1, "endLineNumber": 2, "endColumn": 4 });
        let comment = json!({ "uniqueIdInThread": 1, "body": "Looks good", "userName": "Ann" });
        let menu = |cx: &mut gpui::VisualTestContext| workbench.update_in(cx, |workbench, window, _| workbench.comments_thread_menu_actions(1, 7, window).0);
        let reply = |enabled| vec![MenuAction::Command { id: "comments.reply".into(), title: "Reply".into(), enabled, checked: false, alt: None }];
        workbench.update_in(cx, |workbench, window, cx| {
            drop(workbench.handle_comments_request("$registerCommentController", &[json!(1), json!("review"), json!("Review"), json!("test.ext")], window, cx));
            drop(workbench.handle_comments_request("$createCommentThread", &[json!(1), json!(7), json!("t"), resource.clone(), range, json!([comment]), json!({ "value": "test.ext" }), json!(false)], window, cx));
            drop(workbench.handle_comments_request("$updateCommentThread", &[json!(1), json!(7), json!("t"), resource.clone(), json!({ "canReply": false })], window, cx));
        });
        assert_eq!(menu(cx), reply(false));
        workbench.update_in(cx, |workbench, window, cx| drop(workbench.handle_comments_request("$updateCommentThread", &[json!(1), json!(7), json!("t"), resource.clone(), json!({ "canReply": true })], window, cx)));
        assert_eq!(menu(cx), reply(true));
        workbench.update_in(cx, |workbench, window, cx| drop(workbench.execute_command("comments.reply", vec![marshalled_thread(1, 7)], window, cx)));
        let state = workbench.read_with(cx, |workbench, _| (workbench.comments.controllers[0].threads[0].collapse_state, workbench.comments.forms.first().map(|form| form.thread)));
        assert_eq!(state, (1, Some(7)));
    }

    /// viewFilter.ts: the filter is a history input whose applied texts are kept in the memento's `filterHistory`;
    /// commentsViewActions.ts: Escape clears it and Cmd+Down focuses the tree while `commentsFilterFocus`.
    #[gpui::test]
    fn the_filter_keeps_its_history_and_escape_clears_it(cx: &mut gpui::TestAppContext) {
        let (workbench, cx, _, dir) = crate::workbench::goto_symbol::tests::open(cx, "comments-filter-history", "one\n");
        workbench.update_in(cx, |workbench, _, _| workbench.load_keybindings(crate::keybindings::default_keybindings(&[]), dir.join("keybindings.json")));
        let resource = exthost::scan::file_uri(&dir.join("a.txt"));
        let range = json!({ "startLineNumber": 1, "startColumn": 1, "endLineNumber": 1, "endColumn": 2 });
        let comment = json!({ "uniqueIdInThread": 1, "body": "Looks good", "userName": "Ann" });
        workbench.update_in(cx, |workbench, window, cx| {
            drop(workbench.handle_comments_request("$registerCommentController", &[json!(1), json!("review"), json!("Review"), json!("test.ext")], window, cx));
            drop(workbench.handle_comments_request("$createCommentThread", &[json!(1), json!(7), json!("t"), resource, range, json!([comment]), json!({ "value": "test.ext" }), json!(false)], window, cx));
            drop(workbench.execute_command("workbench.action.focusCommentsPanel", Vec::new(), window, cx));
        });
        cx.simulate_keystrokes(&crate::keybindings::primary_keys("secondary-f a n n"));
        cx.executor().advance_clock(std::time::Duration::from_millis(300));
        cx.simulate_keystrokes("escape");
        cx.executor().advance_clock(std::time::Duration::from_millis(300));
        let filter = |cx: &mut gpui::VisualTestContext| workbench.read_with(cx, |workbench, _| (workbench.comments.view.filter.value.clone(), workbench.comments.view.filters.text.clone()));
        assert_eq!(filter(cx), (String::new(), String::new()));
        cx.simulate_keystrokes("up");
        cx.executor().advance_clock(std::time::Duration::from_millis(300));
        assert_eq!(filter(cx), ("ann".to_owned(), "ann".to_owned()));
        let stored = workbench.read_with(cx, |workbench, _| workbench.workspace_storage.lock().unwrap().get(MEMENTO_KEY).map(str::to_owned).unwrap());
        assert_eq!(serde_json::from_str::<Value>(&stored).unwrap()["filterHistory"], json!(["ann"]));
        cx.simulate_keystrokes(&crate::keybindings::primary_keys("secondary-down"));
        assert!(workbench.update_in(cx, |workbench, window, _| workbench.comments.view.tree_focus.is_focused(window)));
    }

    /// commentsTreeViewer.ts `Filter`: the resolved state first, then the text on bodies and authors, `!` negating
    /// it unless the resource's name matched.
    #[test]
    fn the_filter_takes_the_state_then_the_text() {
        let thread = |state: Option<u64>, body: &str, author: &str| Thread {
            handle: 1,
            thread_id: String::new(),
            resource: Value::Null,
            range: None,
            label: None,
            context_value: None,
            comments: vec![json!({ "body": body, "userName": author })],
            collapse_state: 0,
            revealed: false,
            can_reply: json!(true),
            state,
            is_template: false,
            state_styled_in: Vec::new(),
        };
        let filters = |text: &str, show_resolved: bool| Filters { text: text.into(), history: HistoryNavigator::new(Vec::new(), 100), show_resolved, show_unresolved: true, sort_by_updated: false };
        let resolved = thread(Some(1), "Rename total", "Cid");
        assert!(filters("", true).thread_visible(&resolved, false));
        assert!(!filters("", false).thread_visible(&resolved, false));
        assert!(filters("cid", true).thread_visible(&resolved, false));
        assert!(filters("renam", true).thread_visible(&resolved, false));
        assert!(!filters("ann", true).thread_visible(&resolved, false));
        assert!(filters("ann", true).thread_visible(&resolved, true));
        assert!(!filters("!cid", true).thread_visible(&resolved, false));
        assert!(filters(" ! ann ", true).thread_visible(&resolved, false));
    }
}


#[test]
fn localized_reply_count_uses_separate_singular_and_plural_keys() {
    let _pack = crate::nls::test_pack::set(serde_json::json!({ "vs/workbench/contrib/comments/browser/commentsTreeViewer": {
        "commentsCountReply": "Jedna odpowiedź", "commentsCountReplies": "Odpowiedzi: {0}"
    }}));
    assert_eq!(reply_count(1), "Jedna odpowiedź");
    assert_eq!(reply_count(3), "Odpowiedzi: 3");
}
