//! testResultsTree.ts `OutputPeekTree` and testResultsViewContent.ts: the Test Results view's tree of runs, tasks,
//! tests and their error messages, beside the opened row's message or output.

use std::cmp::Reverse;
use std::path::PathBuf;

use gpui::{ClickEvent, Context, Div, MouseButton, MouseDownEvent, Window, div, prelude::*, px};
use serde_json::{Value, json};

use super::Workbench;
use super::hover::{HoverContent, HoverOptions};
use super::markdown_view::MarkdownStyle;
use super::testing_item_menu::result_state_context;
use super::testing_message_colorizer;
use super::testing_view::state_icon;
use crate::commands::Outcome;
use crate::diff_editor::{DIFF_EDITOR_SCHEME, DiffInput, Side};
use crate::editor::{OpenEditor, PeekOwner, TEST_RESULTS_GROUP, TextDocument};
use crate::markdown::MarkdownString;
use crate::menus::{MenuAction, MenuId, menu_actions, menu_group_actions};
use crate::testing::{GROUP_DEBUG, GROUP_RUN, ResultState, TEST_DATA_SCHEME, TestResult, parent_id};


/// A tree element: `TestResultElement`, `OlderResultsElement`, `TaskElement`, `TestCaseElement` or
/// `TestMessageElement`, by result id, task index, test id and message index.
#[derive(Clone, Debug, PartialEq)]
pub enum ResultsElement {
    Result { result: String },
    Older { count: usize },
    Task { result: String, task: usize },
    Coverage { result: String, task: usize },
    Test { result: String, task: usize, test: String },
    Message { result: String, task: usize, test: String, message: usize },
}

impl ResultsElement {
    fn id(&self) -> String {
        match self {
            ResultsElement::Result { result } => result.clone(),
            ResultsElement::Older { count } => format!("older-{count}"),
            ResultsElement::Task { result, task } => format!("{result}/{task}"),
            ResultsElement::Coverage { result, task } => format!("coverage-{result}/{task}"),
            ResultsElement::Test { result, test, .. } => format!("{result}/{test}"),
            ResultsElement::Message { result, task, test, message } => format!("{result}/{task}/{test}/message/{message}"),
        }
    }

}

/// testResultsSubject.ts `InspectSubject`: what the content beside the tree shows.
#[derive(Clone, Debug, PartialEq)]
pub enum InspectSubject {
    Task { result: String, task: usize },
    Message { result: String, task: usize, test: String, message: usize },
    Output { result: String, task: usize, test: String },
}

/// A drawn row. A compressed row draws `element` with its only child `subject`, a task or an error message, as
/// `TestRunElementRenderer.renderCompressedElements` does; the tree's events see the child.
#[derive(Clone, Debug, PartialEq)]
pub struct ResultsRow {
    pub element: ResultsElement,
    pub subject: Option<ResultsElement>,
    pub depth: usize,
    pub collapsible: bool,
    pub collapsed: bool,
}

impl ResultsRow {
    /// The element the tree selects and opens.
    fn target(&self) -> &ResultsElement {
        self.subject.as_ref().unwrap_or(&self.element)
    }
}

/// An `ICompressedTreeElement` of `getRootChildren`.
struct Node {
    element: ResultsElement,
    incompressible: bool,
    collapsed: bool,
    children: Vec<Node>,
}

/// A built-in action of `TreeActionsProvider.provideActionBar`, or a menu item when `icon` is None.
pub struct ResultsAction {
    icon: Option<&'static str>,
    title: String,
    command: String,
    args: Vec<Value>,
}

impl ResultsAction {
}

/// The tests of a result in the order they were added: each chain's parents before its children.
fn tests_in_order(result: &TestResult) -> Vec<&String> {
    let mut ordered = Vec::new();
    let mut stack: Vec<&String> = result.roots.iter().rev().collect();
    while let Some(id) = stack.pop() {
        ordered.push(id);
        stack.extend(result.items[id].children.iter().rev());
    }
    ordered
}

/// `renderTestMessageAsText` of an `ITestMessage.Serialized`: its string, or its markdown's source.
pub(super) fn message_text(message: &Value) -> &str {
    message["message"].as_str().or(message["message"]["value"].as_str()).unwrap_or_default()
}

fn is_error_message(message: &Value) -> bool {
    message["type"] == 0
}

/// testTypes.ts `ITestMessage.isDiffable`: an error message with both an expected and an actual value.
fn is_diffable(message: &Value) -> bool {
    is_error_message(message) && message["expected"].is_string() && message["actual"].is_string()
}

/// PlainTextMessagePeek `update`: a string message that is no `TestMessageType.Output` and not `ITestMessage.isDiffable`.
fn is_plain_text_message(message: &Value) -> bool {
    message["message"].is_string() && message["type"] != 1 && !is_diffable(message)
}

/// callStackWidget.ts `CallStackFrame` of a message's `ITestMessageStackFrame`: its source by scheme and path,
/// its 1-based line and column, each 1 when the frame has no position.
#[derive(Clone, Debug, PartialEq)]
pub struct CallStackFrame {
    pub label: String,
    pub source: Option<(String, PathBuf)>,
    pub line: usize,
    pub column: usize,
}

/// A header of the call stack widget: the message's frame (`CustomRenderer`), a frame with a source and its code
/// editor (`FrameCodeRenderer`) or one without (`MissingCodeRenderer`), `icon` None for a file's icon.
#[derive(Debug)]
pub(super) struct CallStackRow {
    pub icon: Option<&'static str>,
    pub label: String,
    pub suffix: Option<String>,
    pub description: Option<String>,
    pub editor: Option<u32>,
}

/// callStackWidget.ts `CONTEXT_LINES` around a frame's line, and `CALL_STACK_WIDGET_HEADER_HEIGHT`.
const CONTEXT_LINES: usize = 2;

/// testingUri.ts `TestUriParts` of a message's models.
const MESSAGE_PART: &str = "TestFailureMessage";
const EXPECTED_PART: &str = "ExpectedOutput";
const ACTUAL_PART: &str = "ActualOutput";

const DIFF_LENS_ZONE_HEIGHT: f32 = 20.;

/// testingUri.ts `buildTestUri` of a result message's `part`, with its authority and query in the path as models keep them.
fn message_path(result: &str, task: usize, test: &str, message: usize, part: &str) -> PathBuf {
    PathBuf::from(format!("//results/{result}/message/{task}/{message}/{part}?{test}"))
}

/// `getResultChildren`: a node per task with its tests that ran or have messages, worst state first, each with
/// its error messages.
fn result_children(result: &TestResult) -> Vec<Node> {
    let order = tests_in_order(result);
    let mut tasks = Vec::new();
    for task in 0..result.tasks.len() {
        let mut tests: Vec<&String> = order.iter().copied().filter(|id| {
            let state = &result.items[*id].tasks[task];
            state.state.to_value() >= ResultState::Running.to_value() || !state.messages.is_empty()
        }).collect();
        tests.sort_by_key(|id| Reverse(result.items[*id].tasks[task].state.priority()));
        let mut children = Vec::new();
        if result.tasks[task].coverage.is_some() {
            let element = ResultsElement::Coverage { result: result.id.clone(), task };
            children.push(Node { element, incompressible: true, collapsed: false, children: Vec::new() });
        }
        for test in tests {
            let messages = &result.items[test].tasks[task].messages;
            let mut message_nodes = Vec::new();
            for (message, value) in messages.iter().enumerate() {
                if is_error_message(value) {
                    let element = ResultsElement::Message { result: result.id.clone(), task, test: test.clone(), message };
                    message_nodes.push(Node { element, incompressible: false, collapsed: false, children: Vec::new() });
                }
            }
            let element = ResultsElement::Test { result: result.id.clone(), task, test: test.clone() };
            children.push(Node { element, incompressible: true, collapsed: false, children: message_nodes });
        }
        tasks.push(Node { element: ResultsElement::Task { result: result.id.clone(), task }, incompressible: false, collapsed: false, children });
    }
    tasks
}

/// `getRootChildren`: the tasks of the newest result with tasks, then "n older results" holding the others.
fn root_nodes(results: &[TestResult]) -> Vec<Node> {
    let mut children = Vec::new();
    let mut older = Vec::new();
    for result in results {
        if children.is_empty() && !result.tasks.is_empty() {
            children = result_children(result);
        } else {
            older.push(Node { element: ResultsElement::Result { result: result.id.clone() }, incompressible: true, collapsed: true, children: result_children(result) });
        }
    }
    if children.is_empty() {
        return older;
    }
    if !older.is_empty() {
        children.push(Node { element: ResultsElement::Older { count: older.len() }, incompressible: true, collapsed: true, children: older });
    }
    children
}

/// The visible rows below `node`, compressing a node with its only compressible child.
fn push_rows(node: &Node, depth: usize, toggled: &std::collections::HashSet<String>, rows: &mut Vec<ResultsRow>) {
    let mut last = node;
    let mut chain = vec![&node.element];
    while let [child] = last.children.as_slice()
        && !child.incompressible
    {
        chain.push(&child.element);
        last = child;
    }
    let (element, subject) = match chain.as_slice() {
        [.., parent, child @ (ResultsElement::Task { .. } | ResultsElement::Message { .. })] => (*parent, Some((*child).clone())),
        [.., only] => (*only, None),
        [] => unreachable!("the chain starts with the node"),
    };
    let collapsible = !last.children.is_empty();
    let collapsed = collapsible && node.collapsed != toggled.contains(&element.id());
    rows.push(ResultsRow { element: element.clone(), subject, depth, collapsible, collapsed });
    if collapsible && !collapsed {
        for child in &last.children {
            push_rows(child, depth + 1, toggled, rows);
        }
    }
}

impl Workbench {

    /// The rows the tree shows, `testing_view.results_toggled` holding the rows flipped from their default.
    pub(super) fn results_rows(&self) -> Vec<ResultsRow> {
        let mut rows = Vec::new();
        for node in root_nodes(&self.testing.results) {
            push_rows(&node, 0, &self.testing_view.results_toggled, &mut rows);
        }
        rows
    }

    /// `CoverageElement.isOpen`.
    fn is_coverage_open(&self, element: &ResultsElement) -> bool {
        let ResultsElement::Coverage { result, task } = element else { return false };
        let task_id = &self.result_by_id(result).expect("rows come from the results").tasks[*task].id;
        self.testing.coverage.selected.as_ref().is_some_and(|(selected_result, selected_task)| selected_result == result && selected_task == task_id)
    }

    /// `onDidOpen` of a `CoverageElement`: closes the open coverage, else opens the task's with focus.
    pub(super) fn open_coverage_element(&mut self, element: &ResultsElement, cx: &mut Context<Self>) {
        let ResultsElement::Coverage { result, task } = element else { return };
        match self.is_coverage_open(element) {
            // testCoverageService.ts `closeCoverage`: the results row's label, the editors' coverage and the
            // Test Coverage view all follow.
            true => {
                self.testing.coverage.selected = None;
                cx.notify();
            }
            false => self.open_coverage(result, *task, true, cx),
        }
    }

    fn result_by_id(&self, id: &str) -> Option<&TestResult> {
        self.testing.results.iter().find(|result| result.id == id)
    }










    /// listService.ts keys of the focused results tree: `listFocus` and the focused row's `treeElement*` keys.
    pub(super) fn testing_results_list_context(&self, window: &Window, context: &mut crate::contextkey::KeyContext) {
        if !self.testing_view.results_focus.is_focused(window) {
            return;
        }
        context.insert("listFocus".into(), json!(true));
        let rows = self.results_rows();
        let Some(index) = rows.iter().position(|row| self.testing_view.results_focused.as_ref() == Some(&row.target().id())) else { return };
        let depths: Vec<usize> = rows.iter().map(|row| row.depth).collect();
        context.insert("listHasSelectionOrFocus".into(), json!(true));
        context.insert("treeElementCanCollapse".into(), json!(rows[index].collapsible && !rows[index].collapsed));
        context.insert("treeElementCanExpand".into(), json!(rows[index].collapsed));
        context.insert("treeElementHasChild".into(), json!(depths.get(index + 1).is_some_and(|child| *child > depths[index])));
        context.insert("treeElementHasParent".into(), json!(crate::list_tree::parent(&depths, index).is_some()));
    }

    /// listCommands.ts on the results tree while it has the focus; false for a command of another list.
    pub(super) fn testing_results_list_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.testing_view.results_focus.is_focused(window) {
            return false;
        }
        let rows = self.results_rows();
        if rows.is_empty() {
            return true;
        }
        let focus = rows.iter().position(|row| self.testing_view.results_focused.as_ref() == Some(&row.target().id()));
        let depths: Vec<usize> = rows.iter().map(|row| row.depth).collect();
        let last = rows.len() - 1;
        let next = match id {
            "list.focusDown" | "list.focusAnyDown" => focus.map_or(0, |index| (index + 1).min(last)),
            "list.focusUp" | "list.focusAnyUp" => focus.map_or(last, |index| index.saturating_sub(1)),
            "list.focusFirst" | "list.focusAnyFirst" => 0,
            "list.focusLast" | "list.focusAnyLast" => last,
            "list.focusParent" => {
                let Some(parent) = focus.and_then(|index| crate::list_tree::parent(&depths, index)) else { return true };
                parent
            }
            // `expand` answers false for an expanded row, which then moves to its first child; `collapse` to the parent.
            "list.expand" | "list.collapse" | "list.toggleExpand" => {
                let Some(index) = focus else { return true };
                let row = &rows[index];
                let expand = id == "list.expand";
                match row.collapsible {
                    true if id == "list.toggleExpand" || row.collapsed == expand => {
                        self.toggle_results_row(&row.element);
                        cx.notify();
                        return true;
                    }
                    _ if expand && depths.get(index + 1).is_some_and(|child| *child > depths[index]) => index + 1,
                    _ if id != "list.collapse" => return true,
                    _ => {
                        let Some(parent) = crate::list_tree::parent(&depths, index) else { return true };
                        parent
                    }
                }
            }
            "list.select" | "list.selectAndPreserveFocus" => {
                let Some(index) = focus else { return true };
                let target = rows[index].target().clone();
                self.testing_view.results_selected = Some(target.id());
                self.open_results_element(&target);
                self.open_coverage_element(&target, cx);
                cx.notify();
                return true;
            }
            "list.clear" => {
                self.testing_view.results_selected = None;
                cx.notify();
                return true;
            }
            _ => return true,
        };
        self.testing_view.results_focused = Some(rows[next].target().id());
        cx.notify();
        true
    }

    fn toggle_results_row(&mut self, element: &ResultsElement) {
        let toggled = &mut self.testing_view.results_toggled;
        if !toggled.remove(&element.id()) {
            toggled.insert(element.id());
        }
    }

    /// `onDidOpen`: a message shows itself, a test its first message or else its output, the others nothing.
    fn open_results_element(&mut self, element: &ResultsElement) {
        let subject = match element {
            ResultsElement::Message { result, task, test, message } => InspectSubject::Message { result: result.clone(), task: *task, test: test.clone(), message: *message },
            ResultsElement::Test { result: result_id, test, .. } => {
                let result = self.result_by_id(result_id).expect("rows come from the results");
                let first = result.items[test].tasks.iter().enumerate().find_map(|(task, state)| (!state.messages.is_empty()).then_some(task));
                match first {
                    Some(task) => InspectSubject::Message { result: result_id.clone(), task, test: test.clone(), message: 0 },
                    None => InspectSubject::Output { result: result_id.clone(), task: 0, test: test.clone() },
                }
            }
            _ => return,
        };
        self.show_results_subject(subject);
    }

    /// testResultsViewContent.ts `reveal`: the subject's content and its call stack.
    pub(super) fn show_results_subject(&mut self, subject: InspectSubject) {
        self.testing_view.results_subject = Some(subject);
        self.text_selection.collapse_in(super::markdown_view::MARKDOWN_TEXTS);
        self.show_message_editor();
        self.show_call_stack();
    }

    /// `setCallStackFrames` with `MessageSubject.stack`: an error message's stack frames, each with a source in a
    /// read-only code editor of its file (`FrameCodeRenderer`) showing its line and `CONTEXT_LINES` around it.
    fn show_call_stack(&mut self) {
        let frames = self.subject_stack();
        let old = std::mem::replace(&mut self.testing_view.call_stack, frames);
        self.testing_view.call_stack_collapsed.clear();
        if old.is_empty() && self.testing_view.call_stack.is_empty() {
            return;
        }
        self.editors.ensure_detached_group(TEST_RESULTS_GROUP);
        self.with_group(TEST_RESULTS_GROUP, |workbench| {
            for index in 0..old.len() {
                workbench.drop_peek_editor(PeekOwner::CallStackFrame(index));
            }
            for (index, frame) in workbench.testing_view.call_stack.clone().into_iter().enumerate() {
                let Some((scheme, path)) = frame.source else { continue };
                if workbench.editors.model(&scheme, &path).is_none() {
                    // `createModelReference` of a file that cannot be read rejects: the frame has no editor.
                    let read = (scheme == "file").then(|| TextDocument::read(&path, &workbench.languages, &workbench.settings.lock().unwrap()));
                    let Some(Ok(document)) = read else { continue };
                    workbench.editors.open_model(document);
                }
                let editor = &mut workbench.editors.show_in_peek_editor(PeekOwner::CallStackFrame(index), &scheme, &path, || unreachable!("the model is open")).editor;
                let count = editor.document().lines.len();
                // `setupEditorAfterModel`: lines 1 to `line - CONTEXT_LINES - 1` (at least line 1) and from `line + CONTEXT_LINES + 1` hidden.
                let before = 0..frame.line.saturating_sub(CONTEXT_LINES + 1).max(1);
                editor.folding.set_hidden_areas(vec![before, (frame.line + CONTEXT_LINES).min(count)..count]);
            }
        });
    }


    /// testResultsSubject.ts `MessageSubject.stack`: the stack trace of an opened error message.
    fn subject_stack(&self) -> Vec<CallStackFrame> {
        let Some(InspectSubject::Message { result, task, test, message }) = &self.testing_view.results_subject else { return Vec::new() };
        let message = &self.result_by_id(result).expect("the subject is a result's").items[test].tasks[*task].messages[*message];
        if !is_error_message(message) {
            return Vec::new();
        }
        let mut frames = Vec::new();
        for frame in message["stackTrace"].as_array().into_iter().flatten() {
            let source = super::host_requests::uri_parts(&frame["uri"]).ok().map(|(scheme, path)| (scheme.to_owned(), path));
            let at = |key: &str| frame["position"][key].as_u64().map_or(1, |value| value as usize);
            frames.push(CallStackFrame { label: frame["label"].as_str().unwrap_or_default().to_owned(), source, line: at("lineNumber"), column: at("column") });
        }
        frames
    }

    /// The call stack frame whose code editor `editor` is.
    pub(super) fn call_stack_frame(&self, editor: &OpenEditor) -> Option<&CallStackFrame> {
        let peek = self.editors.peek_editors.iter().find(|peek| peek.editor.model_id == editor.model_id)?;
        let PeekOwner::CallStackFrame(index) = peek.owner else { return None };
        self.testing_view.call_stack.get(index)
    }


    /// testResultsOutput.ts `DiffContentProvider` and `PlainTextMessagePeek` `update`: a diffable message opens its
    /// `expectedUri` and `actualUri` models in an embedded diff editor, a plain text one its `messageUri` model in a
    /// read-only code editor.
    fn show_message_editor(&mut self) {
        let Some(InspectSubject::Message { result, task, test, message }) = self.testing_view.results_subject.clone() else { return };
        let value = self.result_by_id(&result).expect("the subject is a result's").items[&test].tasks[task].messages[message].clone();
        let diffable = is_diffable(&value);
        if !diffable && !is_plain_text_message(&value) {
            return;
        }
        let path = |part| message_path(&result, task, &test, message, part);
        let document = |workbench: &Self, scheme, part, text: &str| TextDocument::from_text(scheme, &path(part), text, "utf8".into(), None, &workbench.languages, &workbench.settings.lock().unwrap());
        self.editors.ensure_detached_group(TEST_RESULTS_GROUP);
        self.with_group(TEST_RESULTS_GROUP, |workbench| {
            if workbench.editors.editors.first().is_some_and(|editor| editor.document().path == path(MESSAGE_PART)) {
                workbench.editors.activate(0);
                return;
            }
            let replaced = workbench.editors.editors.first().map(|editor| editor.model_id);
            if diffable {
                let (expected, actual) = (value["expected"].as_str().expect("diffable"), value["actual"].as_str().expect("diffable"));
                for (part, text) in [(EXPECTED_PART, expected), (ACTUAL_PART, actual)] {
                    if workbench.editors.model(TEST_DATA_SCHEME, &path(part)).is_none() {
                        workbench.editors.open_model(document(workbench, TEST_DATA_SCHEME, part, text));
                    }
                }
                let side = |part| Side { scheme: TEST_DATA_SCHEME.into(), path: path(part) };
                let input = DiffInput { embedded: true, ..DiffInput::new(side(EXPECTED_PART), side(ACTUAL_PART), None) };
                workbench.editors.open_diff(document(workbench, DIFF_EDITOR_SCHEME, MESSAGE_PART, ""), input, false);
                // DiffContentProvider `getOptions`: line numbers when either side is multiline.
                let line_numbers = (expected.contains('\n') || actual.contains('\n')).then_some("on");
                let id = workbench.editors.active_tab().expect("just opened").model_id;
                let input = workbench.editors.diffs.get_mut(&id).expect("just opened");
                for editor in [&mut input.original_editor, &mut input.modified_editor].into_iter().flatten() {
                    editor.line_numbers_override = line_numbers;
                    // testingDecorations.ts `TitleLensContentWidget`: a 20px zone above line 1 holds the side's title.
                    editor.add_view_zone(None, DIFF_LENS_ZONE_HEIGHT);
                }
            } else {
                let text = testing_message_colorizer::remove_ansi_escape_codes(message_text(&value));
                workbench.editors.open(document(workbench, TEST_DATA_SCHEME, MESSAGE_PART, &text), false);
                let editor = workbench.editors.active_mut().expect("just opened");
                editor.text_decorations = testing_message_colorizer::colorize_test_message(message_text(&value));
                // wordHighlighter.ts runs on an explicit cursor move or the text focus, which a model set here is not.
                editor.highlights.clear();
            }
            if let Some(replaced) = replaced {
                let index = workbench.editors.editors.iter().position(|editor| editor.model_id == replaced).expect("not closed yet");
                workbench.editors.close(index);
            }
        });
    }

    /// testingDecorations.ts `ExpectedLensContentWidget` and `ActualLensContentWidget`: the title above line 1 of an
    /// expected or actual output model, bottom-aligned in the zone `id` that `show_message_editor` added.
    pub(super) fn testing_diff_lens(&self, editor: &crate::editor::OpenEditor, id: u32, height: f32, content_left: f32) -> Option<Div> {
        let document = editor.document();
        let zone = editor.view_zone(id)?;
        let title = match document.path.to_string_lossy() {
            _ if document.scheme != TEST_DATA_SCHEME || zone.anchor.is_some() => return None,
            path if path.contains(&format!("/{EXPECTED_PART}?")) => crate::nls::localize_key(Some("vs/workbench/contrib/testing/browser/testingDecorations#expected.title"), "Expected").into_owned(),
            path if path.contains(&format!("/{ACTUAL_PART}?")) => crate::nls::localize_key(Some("vs/workbench/contrib/testing/browser/testingDecorations#actual.title"), "Actual").into_owned(),
            _ => return None,
        };
        let setting = self.suggest_setting(editor, "editor.codeLensFontSize").as_f64().unwrap_or(0.);
        let line_height = if setting < 5. { self.editors.viewport.line_height } else { self.code_lens_height() };
        let family = self.suggest_setting(editor, "editor.codeLensFontFamily");
        let family = family.as_str().filter(|family| !family.is_empty()).unwrap_or(super::peek_view::UI_FONT).to_owned();
        let label = div().absolute().bottom_0().left(px(content_left)).h(px(line_height)).whitespace_nowrap().font_family(family).text_size(px(self.code_lens_font_size())).line_height(px(line_height)).text_color(self.color("editorCodeLens.foreground")).child(title);
        Some(div().h(px(height)).relative().child(label))
    }
















}

#[cfg(test)]
mod tests;
