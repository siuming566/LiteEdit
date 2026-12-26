//! testingOutputPeek.ts: `vscode.peekTestError` and the `TestResultsPeek` it opens at a failed test's message,
//! with the message as its body (`TestResultsViewContent` with the history split hidden, its default).

use gpui::{AnyElement, Context, Window, div, prelude::*, px};
use serde_json::{Value, json};

use super::Workbench;
use super::peek_view::{PeekKind, PeekLayout};
use super::testing_results::{InspectSubject, message_text};
use crate::commands::Outcome;
use crate::editor::{OpenEditor, Position, VerticalReveal};
use crate::testing::{ResultItem, ResultState, TestResult};

/// The content's padding and line height (`results_content`).
const CONTENT_PADDING: f32 = 16.;
const CONTENT_LINE_HEIGHT: f32 = 18.;

pub(super) struct TestingPeek {
    pub(super) layout: PeekLayout,
    subject: InspectSubject,
}


impl Workbench {




    /// `testing.isPeekVisible` on the editor that has the peek.
    pub(super) fn testing_peek_context(&self, editor: &OpenEditor, context: &mut crate::contextkey::KeyContext) {
        if self.testing_peek.as_ref().is_some_and(|peek| peek.layout.model_id == editor.model_id) {
            context.insert("testing.isPeekVisible".into(), json!(true));
        }
    }

    /// `TestResultsPeek`: `showInPlace` titles it with the message's first line and the test's label; the error
    /// colors of `applyTheme`; the head's `MenuId.TestPeekTitle` actions and the close action.
    pub(super) fn testing_peek_widget(&self, editor: &OpenEditor, content_left: f32, char_width: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (label, description, text) = self.testing_peek_message()?;
        let title = self.peek_title_parts(div().id("testing-peek-title"), label, description, String::new());
        let actions = vec![self.peek_action("close", "Close", "editor.closeTestPeek", cx).into_any_element()];
        let head = self.peek_head(title, actions).bg(self.color("editor.background")).child(div().absolute().inset_0().bg(self.color("testing.peekHeaderBackground")));
        let lines: Vec<_> = text.lines().map(|line| div().whitespace_nowrap().child(line.to_owned())).collect();
        self.peek_zone(PeekKind::Testing, editor, content_left, char_width, head.relative(), |_, _, _| {
            let content = div().id("testing-peek-content").size_full().overflow_y_scroll().p(px(CONTENT_PADDING / 2.)).font_family("Menlo").text_size(px(12.)).line_height(px(CONTENT_LINE_HEIGHT)).flex().flex_col().children(lines);
            (content.into_any_element(), false)
        }, cx)
    }

    /// The peek's title (the message's first line), its description (the test's label) and the message.
    fn testing_peek_message(&self) -> Option<(String, String, String)> {
        let InspectSubject::Message { result, task, test, message } = &self.testing_peek.as_ref()?.subject else { return None };
        let item = self.testing.results.iter().find(|candidate| candidate.id == *result)?.items.get(test)?;
        let text = super::debug_console::strip_ansi(message_text(&item.tasks[*task].messages[*message]));
        let label = text.lines().next().unwrap_or_default().to_owned();
        Some((label, crate::command_palette::strip_icons(item.label()).trim().to_owned(), text))
    }
}


#[cfg(test)]
mod tests;
