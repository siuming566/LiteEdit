//! The Debug Console (repl.ts, replViewer.ts): the REPL elements of the focused session's output and evaluations,
//! and the input that evaluates an expression in the focused frame.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui::{Bounds, ClickEvent, Context, Div, FocusHandle, MouseButton, MouseDownEvent, Pixels, SharedString, StyledText, Task, Window, div, prelude::*, px};
use serde_json::{Value, json};

use super::Workbench;
use super::debug_commands::REPL_VIEW_ID;
use super::debug_console_find::{FIND_PADDING, repl_output_label};
use super::input_box_view::{InputId, InputLook, InputView};
use crate::commands::Outcome;
use crate::debug::ansi::AnsiColor;
use crate::debug::session::{ReplElement, Severity, Variable};
use super::panel::PanelView;
use super::text_selection::TextSurface;
use super::view_filter::ViewFilter;
use crate::history::HistoryNavigator;
use crate::input_box::InputBox;

mod repl_suggest;

/// debug.ts `DEBUG_PANEL_ID`, the panel container of the Debug Console view.
pub const DEBUG_PANEL_ID: &str = "workbench.panel.repl";

/// repl.ts workspace storage keys.
const HISTORY_STORAGE_KEY: &str = "debug.repl.history";
const FILTER_HISTORY_STORAGE_KEY: &str = "debug.repl.filterHistory";
const FILTER_VALUE_STORAGE_KEY: &str = "debug.repl.filterValue";


pub struct DebugConsole {
    pub focus: FocusHandle,
    pub input_focus: FocusHandle,
    pub input: InputBox,
    pub input_view: InputView,
    /// The evaluated inputs, newest last, stored in the workspace for the next window.
    history: HistoryNavigator,
    pub filter: InputBox,
    pub filter_view: InputView,
    pub filter_focus: FocusHandle,
    filter_history: HistoryNavigator,
    /// The `ReplFilter` query, applied 300 ms after the filter input changes.
    filter_query: String,
    filtering: Option<Task<()>>,
    filter_menu_bounds: Rc<Cell<Bounds<Pixels>>>,
    session_menu_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The `workbench.action.debug.selectRepl.<index>` commands registered so far.
    select_commands: usize,
    /// The tree's input while it is not the focused session's console: an inactive session picked, or the ended one.
    pub(super) selected_session: Option<String>,
    /// repl.ts `sessionsToIgnore`: inactive sessions whose console was cleared.
    ignored_sessions: HashSet<String>,
    pub(super) find: super::debug_hover::TreeFind,
    /// The input's suggest widget, and the `completions` request that will fill it.
    suggest: Option<repl_suggest::ReplSuggest>,
    suggest_request: Option<Task<()>>,
}

impl DebugConsole {
    pub fn new(cx: &mut gpui::App) -> Self {
        DebugConsole {
            focus: cx.focus_handle(),
            input_focus: cx.focus_handle(),
            input: InputBox::default(),
            input_view: InputView::default(),
            history: HistoryNavigator::new(Vec::new(), 100),
            filter: InputBox::default(),
            filter_view: InputView::default(),
            filter_focus: cx.focus_handle(),
            filter_history: HistoryNavigator::new(Vec::new(), 100),
            filter_query: String::new(),
            filtering: None,
            filter_menu_bounds: Rc::default(),
            session_menu_bounds: Rc::default(),
            select_commands: 0,
            selected_session: None,
            ignored_sessions: HashSet::new(),
            find: super::debug_hover::TreeFind::new(cx),
            suggest: None,
            suggest_request: None,
        }
    }
}

impl Workbench {

    /// The Repl view's constructor: the input history, the filter text and its history from workspace storage.
    pub(super) fn restore_debug_console_state(&mut self) {
        let storage = self.workspace_storage.lock().unwrap();
        let input_history = storage.get(HISTORY_STORAGE_KEY).and_then(|raw| serde_json::from_str(raw).ok()).unwrap_or_default();
        let filter_text = storage.get(FILTER_VALUE_STORAGE_KEY).unwrap_or_default().to_owned();
        let history = storage.get(FILTER_HISTORY_STORAGE_KEY).and_then(|raw| serde_json::from_str(raw).ok()).unwrap_or_default();
        drop(storage);
        let console = &mut self.debug_console;
        console.history = HistoryNavigator::new(input_history, 100);
        console.filter = InputBox::default();
        console.filter.set_value(filter_text.clone());
        console.filter_query = filter_text;
        console.filter_history = HistoryNavigator::new(history, 100);
    }

    /// `FilterWidget.onDidChangeFilterText` after its 300 ms delay: the query applies and `saveState` stores it.
    pub(super) fn edit_debug_console_filter(&mut self, edit: impl FnOnce(&mut InputBox), window: &mut Window, cx: &mut Context<Self>) {
        let before = self.debug_console.filter.value.clone();
        edit(&mut self.debug_console.filter);
        cx.notify();
        if self.debug_console.filter.value == before {
            return;
        }
        self.debug_console.filtering = Some(cx.spawn_in(window, async move |workbench, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
            let _ = workbench.update(cx, |workbench, cx| {
                let console = &mut workbench.debug_console;
                console.filter_query = console.filter.value.clone();
                console.filter_history.add_to_history(&console.filter_query, false);
                let mut storage = workbench.workspace_storage.lock().unwrap();
                match console.filter_query.is_empty() {
                    true => storage.delete(FILTER_VALUE_STORAGE_KEY),
                    false => storage.set(FILTER_VALUE_STORAGE_KEY, console.filter_query.clone()),
                }
                match console.filter_history.elements().is_empty() {
                    true => storage.delete(FILTER_HISTORY_STORAGE_KEY),
                    false => storage.set(FILTER_HISTORY_STORAGE_KEY, json!(console.filter_history.elements()).to_string()),
                }
                drop(storage);
                cx.notify();
            });
        }));
    }

    /// `history.showPrevious` and `history.showNext` in the filter box.
    pub(super) fn show_debug_console_filter_history_value(&mut self, previous: bool, window: &mut Window, cx: &mut Context<Self>) {
        let console = &mut self.debug_console;
        let value = match previous {
            true => console.filter_history.show_previous_value(&console.filter.value),
            false => Some(console.filter_history.show_next_value(&console.filter.value)),
        };
        if let Some(value) = value {
            self.edit_debug_console_filter(|input| input.set_value(value), window, cx);
        }
    }



    /// repl.ts `selectSession`: the picked or ended session, the focused one, else the first not cleared.
    pub(super) fn shown_repl_session(&self) -> Option<String> {
        let ignored = &self.debug_console.ignored_sessions;
        if let Some(selected) = self.debug_console.selected_session.as_ref().filter(|id| !ignored.contains(*id)) {
            return Some(self.repl_owner(selected));
        }
        if let Some(focused) = &self.debug.focus.session {
            return Some(self.repl_owner(focused));
        }
        let first = self.debug.sessions_including_inactive().into_iter().find(|session| !ignored.contains(&session.id));
        first.map(|session| self.repl_owner(&session.id)).or_else(|| self.debug.repl.last().map(|element| self.repl_owner(repl_element_session(element))))
    }

    /// `mapFocusedSessionToSelected`: a session that merges its console with its parent's writes to the parent's.
    fn repl_owner(&self, session_id: &str) -> String {
        let mut owner = session_id;
        while let Some(session) = self.debug.sessions_including_inactive().into_iter().find(|session| session.id == owner) {
            match &session.parent {
                Some(parent) if session.options["repl"] == "mergeWithParent" => owner = parent,
                _ => break,
            }
        }
        owner.to_owned()
    }










    /// `viewsService.openView(REPL_VIEW_ID, focus)`.
    pub(crate) fn open_debug_console(&mut self, focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open_panel_view(DEBUG_PANEL_ID, cx);
        if focus {
            window.focus(&self.debug_console.input_focus, cx);
        }
    }



    /// repl.ts `navigateHistory`, through `history.showPrevious` and `history.showNext`.
    pub(super) fn walk_repl_history(&mut self, back: bool, cx: &mut Context<Self>) {
        let console = &mut self.debug_console;
        let value = match back {
            true => console.history.previous().or_else(|| console.history.first()),
            false => console.history.next(),
        };
        let value = value.unwrap_or_default();
        console.input = InputBox::default();
        console.input.set_value(value);
        self.hide_repl_suggest();
        cx.notify();
    }


    pub(super) fn edit_debug_console_input(&mut self, edit: impl FnOnce(&mut InputBox), cx: &mut Context<Self>) {
        let before = self.debug_console.input.len();
        edit(&mut self.debug_console.input);
        let input = &self.debug_console.input;
        let typed = (input.len() == before + 1).then(|| input.value.chars().nth(input.selection.1.wrapping_sub(1))).flatten();
        self.update_repl_suggest(typed, cx);
        cx.notify();
    }







}



pub(super) fn repl_element_session(element: &ReplElement) -> &str {
    match element {
        ReplElement::Output { session_id, .. } | ReplElement::Variable { session_id, .. } | ReplElement::Evaluation { session_id, .. } => session_id,
    }
}


/// The text without its escape sequences, for views that draw no ANSI styles.
pub(super) fn strip_ansi(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
            continue;
        }
        result.push(c);
    }
    result
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gpui::TestAppContext;
    use serde_json::Value;

    use super::*;

    #[gpui::test]
    fn output_draws_its_sgr_styles_with_the_themes_ansi_colors(cx: &mut TestAppContext) {
        let app_root = Path::new(env!("VSCODE_SRC")).to_path_buf();
        let themes = exthost::scan::scan_extension(&app_root.join("extensions/theme-defaults"), true).unwrap();
        let theme = crate::theme::load_theme(&[themes], "Dark Modern").unwrap();
        let (workbench, cx) = cx.add_window_view(|_, cx| Workbench::new(theme, app_root.clone(), None, crate::languages::Languages::new(&[]), crate::default_settings(), crate::host_sync::HostSync::new(std::sync::mpsc::channel().0), cx));
        // replViewer.test.ts: a huge line renders its first 10,000 characters and an ellipsis; one cut at an escape
        // sequence keeps the sequence whole.
        let huge = workbench.read_with(cx, |workbench, _| workbench.ansi_output(&"A".repeat(100_000)).0);
        assert_eq!(huge.chars().count(), 10_001);
        let cut = workbench.read_with(cx, |workbench, _| workbench.ansi_output(&format!("{}\u{1b}[31m{}\nhello", "a".repeat(9_998), "b".repeat(10))).0);
        assert!(cut.ends_with("aaabb\u{2026}\nhello"), "{}", &cut[9_990..]);
        let (text, highlights) = workbench.read_with(cx, |workbench, _| workbench.ansi_output("ok \u{1b}[1;31mfailed\u{1b}[0m done"));
        assert_eq!(text, "ok failed done");
        assert_eq!(highlights.len(), 1);
        let (range, style) = &highlights[0];
        assert_eq!(&text[range.clone()], "failed");
        assert_eq!(style.font_weight, Some(gpui::FontWeight::BOLD));
        let red = workbench.read_with(cx, |workbench, _| crate::terminal::colors::TerminalColors::new(&workbench.theme).palette[1]);
        let red = workbench.read_with(cx, |workbench, _| crate::terminal::colors::ensure_contrast_ratio(workbench.color("panel.background"), red, 4.).unwrap_or(red));
        assert_eq!(style.color, Some(red.into()));
    }

    fn workbench(cx: &mut TestAppContext) -> (gpui::Entity<Workbench>, &mut gpui::VisualTestContext) {
        let app_root = Path::new(env!("VSCODE_SRC")).to_path_buf();
        let themes = exthost::scan::scan_extension(&app_root.join("extensions/theme-defaults"), true).unwrap();
        let theme = crate::theme::load_theme(&[themes], "Dark Modern").unwrap();
        cx.add_window_view(|_, cx| Workbench::new(theme, app_root.clone(), None, crate::languages::Languages::new(&[]), crate::default_settings(), crate::host_sync::HostSync::new(std::sync::mpsc::channel().0), cx))
    }

    fn output(session_id: &str, value: &str) -> ReplElement {
        ReplElement::Output { session_id: session_id.into(), value: value.into(), severity: Severity::Info, source: None, count: 1 }
    }

    fn session(id: &str, parent: Option<&str>, repl: &str) -> crate::debug::session::Session {
        let mut session = crate::debug::session::Session::new(id.into(), 1, json!({ "type": "node", "name": id }), json!({}), None, json!({ "repl": repl }));
        session.parent = parent.map(str::to_owned);
        session
    }

    #[gpui::test]
    fn the_filter_keeps_include_matches_drops_exclude_matches_and_always_shows_evaluations(cx: &mut TestAppContext) {
        let (workbench, cx) = workbench(cx);
        workbench.update(cx, |workbench, _| {
            let elements = [output("s", "server started"), output("s", "request failed"), output("s", "!literal bang"), ReplElement::Evaluation { session_id: "s".into(), input: "1+1".into(), result: None }];
            let shown = |workbench: &mut Workbench, query: &str| {
                workbench.debug_console.filter_query = query.into();
                elements.iter().map(|element| workbench.repl_element_visible(element)).collect::<Vec<_>>()
            };
            assert_eq!(shown(workbench, ""), [true, true, true, true]);
            assert_eq!(shown(workbench, "server"), [true, false, false, true]);
            assert_eq!(shown(workbench, "STARTED, failed"), [true, true, false, true]);
            assert_eq!(shown(workbench, "!failed"), [true, false, true, true]);
            assert_eq!(shown(workbench, "\\!literal"), [false, false, true, true]);
        });
    }

    #[gpui::test]
    fn the_find_widget_filters_the_console_and_says_when_nothing_matches(cx: &mut TestAppContext) {
        let (workbench, cx) = workbench(cx);
        workbench.update_in(cx, |workbench, window, cx| {
            workbench.debug.repl = vec![output("s", "server started"), output("s", "request failed"), ReplElement::Evaluation { session_id: "s".into(), input: "failures".into(), result: None }];
            workbench.debug_console.selected_session = Some("s".into());
            workbench.open_debug_console(true, window, cx);
            drop(workbench.execute_command("repl.action.find", Vec::new(), window, cx));
            assert!(workbench.debug_console.find.focus.is_focused(window));
            workbench.edit_repl_find_input(|input| input.set_value("fail".into()), cx);
            let keeps = |workbench: &Workbench| workbench.debug.repl.iter().map(|element| workbench.repl_find_keeps(element)).collect::<Vec<_>>();
            assert_eq!(keeps(workbench), [true, true, true], "highlight mode keeps every element");
            workbench.toggle_repl_find(true, cx);
            assert_eq!(keeps(workbench), [false, true, true]);
            let variable = Variable { name: "failed".into(), value: "fail".into(), ..Default::default() };
            assert_eq!(workbench.repl_find_name_highlights(&variable), [0..4], "only the name's match, not the value's");
            let message = |workbench: &Workbench| workbench.repl_find_message(&workbench.debug.repl.iter().collect::<Vec<_>>());
            assert_eq!(message(workbench), None);
            workbench.edit_repl_find_input(|input| input.set_value("zzz".into()), cx);
            assert_eq!(message(workbench).as_deref(), Some("No results found."));
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("tree-find-input").is_some());
        workbench.update_in(cx, |workbench, window, cx| {
            workbench.close_repl_find(window, cx);
            assert_eq!(workbench.debug.repl.iter().filter(|element| workbench.repl_find_keeps(element)).count(), 3);
            assert!(workbench.debug_console.focus.is_focused(window));
            drop(workbench.execute_command("repl.action.find", Vec::new(), window, cx));
            assert_eq!(workbench.debug_console.find.input.value, "zzz", "a reopened widget starts with the last pattern");
        });
    }

    #[gpui::test]
    fn the_filter_text_and_history_persist_in_workspace_storage(cx: &mut TestAppContext) {
        let (workbench, cx) = workbench(cx);
        workbench.update_in(cx, |workbench, window, cx| workbench.edit_debug_console_filter(|input| input.set_value("server".into()), window, cx));
        cx.executor().advance_clock(std::time::Duration::from_millis(300));
        cx.run_until_parked();
        workbench.update(cx, |workbench, _| {
            assert_eq!(workbench.debug_console.filter_query, "server");
            let storage = workbench.workspace_storage.lock().unwrap();
            assert_eq!(storage.get(FILTER_VALUE_STORAGE_KEY), Some("server"));
            assert_eq!(storage.get(FILTER_HISTORY_STORAGE_KEY), Some(r#"["server"]"#));
        });
        workbench.update(cx, |workbench, _| {
            workbench.debug_console.filter_query.clear();
            workbench.restore_debug_console_state();
            assert_eq!(workbench.debug_console.filter.value, "server");
            assert_eq!(workbench.debug_console.filter_query, "server");
        });
    }

    #[gpui::test]
    fn the_input_history_is_stored_in_the_workspace_and_walked_after_a_restore(cx: &mut TestAppContext) {
        let (workbench, cx) = workbench(cx);
        workbench.update_in(cx, |workbench, window, cx| {
            for expression in ["a", "b", "a"] {
                workbench.debug_console.input.set_value(expression.into());
                drop(workbench.execute_command("repl.action.acceptInput", Vec::new(), window, cx));
            }
            assert_eq!(workbench.workspace_storage.lock().unwrap().get(HISTORY_STORAGE_KEY), Some(r#"["b","a"]"#));
            workbench.debug_console.history = HistoryNavigator::new(Vec::new(), 100);
            workbench.restore_debug_console_state();
            let mut walked = Vec::new();
            for back in [true, true, true, false, false] {
                workbench.walk_repl_history(back, cx);
                walked.push(workbench.debug_console.input.value.clone());
            }
            assert_eq!(walked, ["a", "b", "b", "a", ""]);
        });
    }

    #[gpui::test]
    fn the_console_shows_the_focused_sessions_elements_with_merged_children_and_the_picker_focuses_another(cx: &mut TestAppContext) {
        let (workbench, cx) = workbench(cx);
        workbench.update(cx, |workbench, _| {
            workbench.debug.sessions = vec![session("a", None, "separate"), session("a-child", Some("a"), "mergeWithParent"), session("b", None, "separate")];
            workbench.debug.repl = vec![output("a", "from a"), output("a-child", "from a's child"), output("b", "from b")];
            workbench.debug.focus.session = Some("a-child".into());
            let shown: Vec<_> = workbench.shown_repl_elements().into_iter().cloned().collect();
            assert_eq!(shown.len(), 2);
            assert!(matches!(&shown[1], ReplElement::Output { value, .. } if value == "from a's child"));
            let names: Vec<_> = workbench.repl_sessions().iter().map(|session| session.id.clone()).collect();
            assert_eq!(names, ["a", "b"]);
        });
        workbench.update_in(cx, |workbench, window, cx| workbench.select_repl("b", window, cx));
        workbench.update(cx, |workbench, _| {
            assert_eq!(workbench.debug.focus.session.as_deref(), Some("b"));
            assert!(matches!(workbench.shown_repl_elements()[..], [ReplElement::Output { value, .. }] if value == "from b"));
        });
    }

    #[gpui::test]
    fn an_ended_session_stays_in_the_picker_until_cleared_or_started_again(cx: &mut TestAppContext) {
        let (workbench, cx) = workbench(cx);
        let started = |id: &str, handle: u32| crate::debug::session::Session::new(id.into(), handle, json!({ "type": "node", "name": id.to_uppercase() }), json!({}), None, json!({}));
        let ids = |sessions: Vec<&crate::debug::session::Session>| sessions.iter().map(|session| session.id.clone()).collect::<Vec<_>>();
        workbench.update_in(cx, |workbench, window, cx| {
            workbench.debug.sessions = vec![started("a", 1), started("b", 2), started("c", 3)];
            workbench.debug.repl = vec![output("a", "from a"), output("b", "from b"), output("c", "from c")];
            workbench.debug.focus.session = Some("a".into());
            workbench.session_ended("a", window, cx);
            assert_eq!(ids(workbench.repl_sessions()), ["a", "b", "c"]);
            workbench.select_repl("a", window, cx);
            assert!(matches!(workbench.shown_repl_elements()[..], [ReplElement::Output { value, .. }] if value == "from a"));
            drop(workbench.execute_command("workbench.debug.panel.action.clearReplAction", Vec::new(), window, cx));
            assert_eq!(ids(workbench.repl_sessions()), ["b", "c"]);
            assert_eq!(workbench.debug.repl.len(), 2);
            workbench.session_ended("b", window, cx);
            workbench.debug.add_session(started("b", 4));
            assert_eq!(ids(workbench.repl_sessions()), ["c", "b"]);
            assert!(matches!(workbench.debug.repl[..], [ReplElement::Output { ref value, .. }] if value == "from c"));
        });
    }

    fn workbench_with_host(cx: &mut TestAppContext) -> (gpui::Entity<Workbench>, std::sync::mpsc::Receiver<crate::host_sync::HostMessage>, &mut gpui::VisualTestContext) {
        let app_root = Path::new(env!("VSCODE_SRC")).to_path_buf();
        let themes = exthost::scan::scan_extension(&app_root.join("extensions/theme-defaults"), true).unwrap();
        let theme = crate::theme::load_theme(&[themes], "Dark Modern").unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let (workbench, cx) = cx.add_window_view(|_, cx| Workbench::new(theme, app_root.clone(), None, crate::languages::Languages::new(&[]), crate::default_settings(), crate::host_sync::HostSync::new(sender), cx));
        (workbench, receiver, cx)
    }

    fn running(capabilities: Value) -> crate::debug::session::Session {
        let mut session = crate::debug::session::Session::new("a".into(), 7, json!({ "type": "node", "name": "A", "request": "launch" }), json!({}), None, json!({}));
        session.capabilities = capabilities;
        session.initialized = true;
        session
    }

    /// The `$sendDAMessage` requests and `$startDASession` session DTOs sent so far.
    fn adapter_traffic(receiver: &std::sync::mpsc::Receiver<crate::host_sync::HostMessage>) -> (Vec<Value>, Vec<(Value, Value)>) {
        let (mut requests, mut starts) = (Vec::new(), Vec::new());
        for message in receiver.try_iter() {
            match message.method {
                "$sendDAMessage" => requests.push(message.args[1].clone()),
                "$startDASession" => starts.push((message.args[0].clone(), message.args[1].clone())),
                _ => {}
            }
        }
        (requests, starts)
    }

    #[gpui::test]
    fn an_adapter_restart_relaunches_the_same_session_and_keeps_its_console(cx: &mut TestAppContext) {
        let (workbench, receiver, cx) = workbench_with_host(cx);
        workbench.update_in(cx, |workbench, window, cx| {
            workbench.debug.sessions = vec![running(json!({}))];
            workbench.debug.repl = vec![output("a", "before the restart")];
            workbench.debug.focus.session = Some("a".into());
            drop(workbench.restart_session("a".into(), Some(json!({ "port": 9229 })), window, cx));
        });
        cx.run_until_parked();
        cx.executor().advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
        cx.executor().advance_clock(std::time::Duration::from_millis(300));
        cx.run_until_parked();
        let (requests, starts) = adapter_traffic(&receiver);
        assert_eq!(requests[0]["command"], "disconnect");
        assert_eq!(requests[0]["arguments"], json!({ "restart": true, "terminateDebuggee": false }));
        let [(handle, dto)] = &starts[..] else { panic!("one relaunch, got {starts:?}") };
        assert_ne!(handle, &json!(7));
        assert_eq!(dto["id"], "a");
        assert_eq!(dto["configuration"]["__restart"], json!({ "port": 9229 }));
        workbench.update(cx, |workbench, _| {
            assert_eq!(workbench.debug.sessions.iter().map(|session| session.id.as_str()).collect::<Vec<_>>(), ["a"]);
            assert!(matches!(workbench.debug.repl[..], [ReplElement::Output { ref value, .. }] if value == "before the restart"));
        });
    }

    #[gpui::test]
    fn the_restart_command_clears_the_console_and_sends_restart_when_the_adapter_supports_it(cx: &mut TestAppContext) {
        let (workbench, receiver, cx) = workbench_with_host(cx);
        workbench.update_in(cx, |workbench, window, cx| {
            workbench.debug.sessions = vec![running(json!({ "supportsRestartRequest": true }))];
            workbench.debug.repl = vec![output("a", "before the restart")];
            workbench.debug.focus.session = Some("a".into());
            drop(workbench.execute_command("workbench.action.debug.restart", Vec::new(), window, cx));
        });
        cx.run_until_parked();
        let (requests, starts) = adapter_traffic(&receiver);
        assert_eq!(requests.iter().map(|request| request["command"].clone()).collect::<Vec<_>>(), [json!("restart")]);
        assert_eq!(requests[0]["arguments"]["arguments"]["name"], "A");
        assert!(starts.is_empty());
        workbench.update(cx, |workbench, _| assert!(workbench.debug.repl.is_empty()));
    }

    /// repl.css `user-select: text`: a drag across the rows selects their text and Copy copies it; a click without a
    /// drag gives the input the focus (repl.ts `tree.onMouseClick`).
    #[gpui::test]
    fn a_drag_selects_the_consoles_text_and_copy_copies_it(cx: &mut TestAppContext) {
        let (workbench, cx) = workbench(cx);
        workbench.update_in(cx, |workbench, window, cx| {
            workbench.debug.repl = vec![output("s", "first line\n"), ReplElement::Evaluation { session_id: "s".into(), input: "1 + 1".into(), result: Some(Variable { value: "2".into(), ..Default::default() }) }];
            workbench.debug_console.selected_session = Some("s".into());
            workbench.open_debug_console(true, window, cx);
        });
        cx.run_until_parked();
        let first = cx.debug_bounds("repl-element-0").expect("drawn");
        let evaluation = cx.debug_bounds("repl-element-1").expect("drawn");
        let none = gpui::Modifiers::none();
        cx.simulate_mouse_down(first.origin + gpui::point(px(1.), px(8.)), gpui::MouseButton::Left, none);
        cx.simulate_mouse_move(evaluation.bottom_right() - gpui::point(px(1.), px(4.)), gpui::MouseButton::Left, none);
        cx.simulate_mouse_up(evaluation.bottom_right() - gpui::point(px(1.), px(4.)), gpui::MouseButton::Left, none);
        workbench.update_in(cx, |workbench, window, _| {
            assert_eq!(workbench.text_selection.to_text(), "first line\n1 + 1\n2");
            assert!(workbench.debug_console.focus.is_focused(window), "a selection keeps the focus off the input");
        });
        // The test workbench loads no keybindings: Cmd+C runs this command.
        workbench.update_in(cx, |workbench, window, cx| drop(workbench.execute_command("editor.action.clipboardCopyAction", Vec::new(), window, cx)));
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("first line\n1 + 1\n2"));
        cx.simulate_click(first.origin + gpui::point(px(30.), px(8.)), none);
        workbench.update_in(cx, |workbench, window, _| {
            assert_eq!(workbench.text_selection.to_text(), "");
            assert!(workbench.debug_console.input_focus.is_focused(window));
        });
    }

    /// repl.ts's `MenuId.DebugConsoleContext` actions: Copy copies the row without its escape sequences when nothing
    /// is selected, Copy All the shown rows (`getVisibleContent`).
    #[gpui::test]
    fn the_context_menu_copies_the_row_or_every_shown_row(cx: &mut TestAppContext) {
        let (workbench, cx) = workbench(cx);
        workbench.update_in(cx, |workbench, window, cx| {
            let repeated = ReplElement::Output { session_id: "s".into(), value: "again".into(), severity: Severity::Info, source: None, count: 2 };
            workbench.debug.repl = vec![output("s", "\u{1b}[31mred\u{1b}[0m  \n"), output("other", "hidden"), repeated];
            workbench.debug_console.selected_session = Some("s".into());
            workbench.open_debug_console(true, window, cx);
        });
        cx.run_until_parked();
        let first = cx.debug_bounds("repl-element-0").expect("drawn");
        cx.simulate_mouse_down(first.center(), gpui::MouseButton::Right, gpui::Modifiers::none());
        let (titles, args) = workbench.read_with(cx, |workbench, _| {
            let menu = workbench.context_menu.as_ref().expect("a context menu shows");
            let title = |action: &crate::menus::MenuAction| match action {
                crate::menus::MenuAction::Command { title, enabled: true, .. } => title.clone(),
                crate::menus::MenuAction::Command { title, .. } => format!("({title})"),
                _ => "---".into(),
            };
            (menu.levels[0].actions.iter().map(title).collect::<Vec<_>>(), menu.args.clone())
        });
        assert_eq!(titles, ["Copy", "Copy All", "(Paste)", "---", "Collapse All", "Clear Console", "Debug Console: Focus Find"]);
        workbench.update_in(cx, |workbench, window, cx| drop(workbench.execute_command("debug.replCopy", args, window, cx)));
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("red  \n"));
        workbench.update_in(cx, |workbench, window, cx| drop(workbench.execute_command("workbench.debug.action.copyAll", Vec::new(), window, cx)));
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("\u{1b}[31mred\u{1b}[0m\nagain\nagain\n"));
    }

    /// repl.ts `tryEvaluateAndCopy`: Copy on an evaluation's result evaluates its expression again with the
    /// `clipboard` context when the adapter supports it.
    #[gpui::test]
    fn copy_on_a_result_evaluates_it_for_the_clipboard(cx: &mut TestAppContext) {
        let (workbench, receiver, cx) = workbench_with_host(cx);
        workbench.update_in(cx, |workbench, window, cx| {
            workbench.debug.sessions = vec![running(json!({ "supportsClipboardContext": true }))];
            workbench.debug.focus = super::super::debug_service::DebugFocus { session: Some("a".into()), thread: Some(1), frame: Some(3) };
            workbench.debug.repl = vec![ReplElement::Evaluation { session_id: "a".into(), input: "user".into(), result: Some(Variable { value: "{…}".into(), ..Default::default() }) }];
            drop(workbench.execute_command("debug.replCopy", vec![json!(0), json!(true)], window, cx));
        });
        cx.run_until_parked();
        let (requests, _) = adapter_traffic(&receiver);
        let evaluate = requests.iter().find(|request| request["command"] == "evaluate").expect("an evaluate request");
        assert_eq!(evaluate["arguments"], json!({ "expression": "user", "frameId": 3, "context": "clipboard" }));
    }

    /// repl.css `.word-wrap .monaco-tl-contents`: a long output wraps, and the row below starts under its last line,
    /// also once the rows overflow the panel (a flex item shrinks to its `min-height` there).
    #[gpui::test]
    fn a_wrapped_output_pushes_the_next_row_down(cx: &mut TestAppContext) {
        let (workbench, cx) = workbench(cx);
        cx.simulate_resize(gpui::size(px(1024.), px(768.)));
        let long = "Another exception was thrown: Assertion failed: file:///Volumes/Dados/Dev/flutter_bin/flutter/packages/flutter/lib/src/widgets/framework.dart:5940:12\n";
        workbench.update_in(cx, |workbench, window, cx| {
            workbench.debug.repl = [long, "next\n"].repeat(20).into_iter().map(|value| output("s", value)).collect();
            workbench.debug_console.selected_session = Some("s".into());
            workbench.open_debug_console(true, window, cx);
        });
        cx.run_until_parked();
        let long = cx.debug_bounds("repl-element-0").expect("drawn");
        let next = cx.debug_bounds("repl-element-1").expect("drawn");
        assert!(long.size.height >= px(17.) * 2., "the long output wraps: {long:?}");
        assert!(next.top() >= long.bottom(), "{next:?} under {long:?}");
    }
}
