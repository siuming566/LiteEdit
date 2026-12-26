//! The debug commands of debugCommands.ts, debugEditorActions.ts and the views' actions, with the context keys of
//! debug.ts that their keybindings and menus read.

use std::path::PathBuf;

use futures::channel::oneshot;
use gpui::{Context, Window};
use serde_json::{Value, json};

use super::Workbench;
use super::search_view::SideBarView;
use crate::commands::Outcome;
use crate::debug::BreakpointData;
use crate::debug::session::State;

/// debug.ts `REPL_VIEW_ID` and `VIEWLET_ID`.
pub const REPL_VIEW_ID: &str = "workbench.panel.repl.view";
pub const VIEWLET_ID: &str = "workbench.view.debug";

impl Workbench {

    /// `debugService.getConfigurationManager().selectedConfiguration`: the stored choice while it exists or is a
    /// dynamic one, else the first folder's first configuration.
    pub(crate) fn selected_launch(&self) -> (Option<PathBuf>, Option<String>) {
        if let Some((folder, name, _)) = self.selected_dynamic() {
            return (folder, Some(name));
        }
        let folders = self.workspace_folders();
        if let Some((root, name)) = &self.debug.selected {
            let folder = root.clone().or_else(|| folders.first().cloned());
            if let Some(folder) = &folder
                && self.folder_launch(folder).configuration_names().contains(name)
            {
                return (Some(folder.clone()), Some(name.clone()));
            }
        }
        for folder in &folders {
            if let Some(name) = self.folder_launch(folder).configuration_names().into_iter().next() {
                return (Some(folder.clone()), Some(name));
            }
        }
        (folders.first().cloned(), None)
    }








    /// `removeTempBreakPoint` on a stop or a session's end.
    pub(super) fn remove_run_to_cursor_breakpoint(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.debug_view.run_to_cursor.take() else { return };
        let change = self.debug.model.remove_breakpoints(&[id]);
        self.breakpoints_changed(change, true, cx);
    }


    /// debugAdapterManager.ts `canSetBreakpointsIn`: languages of `contributes.breakpoints`, or everywhere with
    /// `debug.allowBreakpointsEverywhere`; never in jsonc or log files.
    pub(crate) fn can_set_breakpoints_in_active_editor(&self) -> bool {
        self.editors.active().is_some_and(|editor| self.can_set_breakpoints_in(editor))
    }

    pub(crate) fn can_set_breakpoints_in(&self, editor: &crate::editor::OpenEditor) -> bool {
        let language = editor.document().language_id.clone();
        let language = language.as_str();
        if language.is_empty() || language == "jsonc" || language == "log" {
            return false;
        }
        if self.setting("debug.allowBreakpointsEverywhere") == true {
            return true;
        }
        self.extensions.iter().any(|extension| extension.description["contributes"]["breakpoints"].as_array().is_some_and(|breakpoints| breakpoints.iter().any(|breakpoint| breakpoint["language"] == language)))
    }



    /// launch.ts `openConfigFile` of a folder's launch.json, created when missing.
    pub(super) fn open_folder_launch_json(&mut self, folder: &std::path::Path, add: bool, window: &mut Window, cx: &mut Context<Self>) -> Outcome {
        let file = launch_file(folder);
        let created = !file.exists();
        if created {
            let content = initial_launch_json();
            let written = file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&file, content));
            if let Err(error) = written {
                return Outcome::error(format!("writing {}: {error}", file.display()));
            }
        }
        self.open_file(file.clone(), true, window, cx);
        if add && !created && self.editors.active().is_some_and(|editor| {
            let doc = editor.document();
            doc.is_on_disk("file", &file) && doc.open_error.is_none()
        }) && !self.edit_blocked(false, cx) {
            self.add_launch_configuration(cx);
        }
        Outcome::done()
    }

    /// debugEditorContribution.ts `addLaunchConfiguration`: make room after the array opener, then suggest.
    fn add_launch_configuration(&mut self, cx: &mut Context<Self>) {
        use config::json::{NodeType, ParseOptions, Segment, parse_tree};
        const CONFIGURATIONS: &str = "configurations";
        let array_start = |this: &Self| {
            let doc = this.editors.active()?.document();
            let mut errors = Vec::new();
            let tree = parse_tree(&doc.lines.join("\n"), &mut errors, ParseOptions { allow_empty_content: true, ..Default::default() });
            let root = tree.root.map(|root| tree.node(root));
            if !errors.is_empty() || root.is_some_and(|root| root.kind != NodeType::Object) {
                return None;
            }
            let mut properties = root.into_iter().flat_map(|root| &root.children).map(|&index| tree.node(index))
                .filter(|property| property.children.first().is_some_and(|&key| tree.node(key).value == CONFIGURATIONS));
            let Some(property) = properties.next() else { return Some(None) };
            let array = tree.node(*property.children.get(1)?);
            if array.kind != NodeType::Array || properties.next().is_some() {
                return None;
            }
            Some(Some(crate::smart_snippet_inserter::offset_to_position(&doc.lines, "\n", array.offset + 1)))
        };
        let Some(position) = array_start(self) else { return };
        let Some(position) = position.or_else(|| {
            self.editors.active_mut().expect("the launch editor").push_undo_stop();
            self.edit_active_json_property(&[Segment::Key(CONFIGURATIONS.into())], &json!([]), cx);
            array_start(self).flatten()
        }) else { return };
        self.set_active_position(position);
        if self.editors.active().expect("the launch editor").document().lines[position.line].trim_end().chars().count() > position.column {
            self.run_indenting(|editor, auto| editor.line_break_insert(auto).into_iter().collect(), cx);
            self.set_active_position(position);
        }
        self.run_indenting(|editor, auto| editor.insert_line_after(auto).into_iter().collect(), cx);
        self.trigger_suggest(super::suggest_controller::TriggerOptions::new(false), cx);
    }

    /// debug.ts context keys.
    pub(super) fn debug_context(&self, window: &Window, context: &mut crate::contextkey::KeyContext) {
        let state = self.debug.state();
        let focused = self.debug.focused_session();
        context.insert("debugState".into(), json!(state.context_value()));
        context.insert("inDebugMode".into(), json!(state != State::Inactive));
        context.insert("debuggersAvailable".into(), json!(!self.debug.debuggers.is_empty()));
        context.insert("debugType".into(), json!(focused.map(|session| session.session_type()).unwrap_or_default()));
        context.insert("focusedSessionIsAttach".into(), json!(focused.is_some_and(|session| session.configuration["request"] == "attach")));
        context.insert("multiSessionDebug".into(), json!(self.debug.multi_session_view));
        context.insert("focusedSessionIsNoDebug".into(), json!(focused.is_some_and(|session| session.configuration["noDebug"] == true)));
        for (key, capability) in [("terminateDebuggeeSupported", "supportTerminateDebuggee"), ("suspendDebuggeeSupported", "supportSuspendDebuggee"), ("terminateThreadsSupported", "supportsTerminateThreadsRequest"), ("debugSetVariableSupported", "supportsSetVariable"), ("debugSetExpressionSupported", "supportsSetExpression")] {
            context.insert(key.into(), json!(focused.is_some_and(|session| session.capabilities[capability] == true)));
        }
        context.insert("breakpointsExist".into(), json!(!self.debug.model.breakpoints.is_empty()));
        context.insert("watchExpressionsExist".into(), json!(!self.debug.model.watch_expressions.is_empty()));
        context.insert("variablesFocused".into(), json!(self.debug_view.list_focus[super::debug_view::VARIABLES_VIEW].is_focused(window)));
        context.insert("watchExpressionsFocused".into(), json!(self.debug_view.list_focus[super::debug_view::WATCH_VIEW].is_focused(window)));
        context.insert("expressionSelected".into(), json!(self.debug_view.editing.is_some()));
        context.insert("loadedScriptsSupported".into(), json!(focused.is_some_and(|session| session.capabilities["supportsLoadedSourcesRequest"] == true)));
        context.insert("stepBackSupported".into(), json!(focused.is_some_and(|session| session.capabilities["supportsStepBack"] == true)));
        context.insert("restartFrameSupported".into(), json!(focused.is_some_and(|session| session.capabilities["supportsRestartFrame"] == true)));
        let thread = focused.zip(self.debug.focus.thread).and_then(|(session, id)| session.thread(id));
        context.insert("threadHasMultipleStackFrames".into(), json!(thread.is_some_and(super::call_stack_menu::has_multiple_stack_frames)));
        context.insert("disassembleRequestSupported".into(), json!(focused.is_some_and(|session| session.capabilities["supportsDisassembleRequest"] == true)));
        context.insert("focusedStackFrameHasInstructionReference".into(), json!(self.debug.focused_frame().is_some_and(|frame| frame.instruction_pointer_reference.is_some())));
        context.insert("disassemblyViewFocus".into(), json!(self.disassembly_view_active()));
        self.disassembly_list_context(window, context);
        let language = self.editors.active().filter(|editor| editor.document().scheme == "file").map(|editor| editor.document().language_id.clone());
        context.insert("languageSupportsDisassembleRequest".into(), json!(language.is_some_and(|language| self.debug.debuggers.iter().any(|debugger| debugger.interested_in_language(&language)))));
        let simple = state == State::Inactive && !self.has_launch_configuration();
        context.insert("debugUx".into(), json!(if simple { "simple" } else { "default" }));
        for setting in ["debug.toolBarLocation", "debug.hideLauncherWhileDebugging"] {
            context.insert(format!("config.{setting}"), self.setting(setting));
        }
        context.insert(format!("viewContainer.{VIEWLET_ID}.enabled"), json!(true));
        context.insert(format!("{REPL_VIEW_ID}.active"), json!(true));
        context.insert("inDebugRepl".into(), json!(self.debug_console.focus.is_focused(window) || self.debug_console.input_focus.is_focused(window) || self.debug_console.find.focus.is_focused(window)));
        // repl.ts: the input is a code editor and a history navigation widget.
        if self.debug_console.input_focus.is_focused(window) {
            for key in ["textInputFocus", "inputFocus", "historyNavigationWidgetFocus", "historyNavigationForwardsEnabled", "historyNavigationBackwardsEnabled"] {
                context.insert(key.into(), json!(true));
            }
            self.repl_suggest_context(context);
        }
        context.insert("breakpointWidgetVisible".into(), json!(self.breakpoint_widget.is_some()));
        context.insert("inBreakpointWidget".into(), json!(self.breakpoint_widget.is_some() && self.debug_view.widget_focus.is_focused(window)));
        if self.side_bar_view == SideBarView::Debug {
            context.insert("activeViewlet".into(), json!(VIEWLET_ID));
        }
    }
}

fn launch_file(folder: &std::path::Path) -> PathBuf {
    config::service::folder_config_dir(folder).join("launch.json")
}

/// debugger.ts `getInitialConfigurationContent` with no initial configurations.
fn initial_launch_json() -> String {
    let attributes = crate::nls::localize_key(Some("vs/workbench/contrib/debug/common/debugger#launch.config.comment1"), "Use IntelliSense to learn about possible attributes.");
    let descriptions = crate::nls::localize_key(Some("vs/workbench/contrib/debug/common/debugger#launch.config.comment2"), "Hover to view descriptions of existing attributes.");
    let link = crate::nls::localize_args("vs/workbench/contrib/debug/common/debugger#launch.config.comment3", "For more information, visit: {0}", &["https://go.microsoft.com/fwlink/?linkid=830387"]);
    format!("{{\n\t// {attributes}\n\t// {descriptions}\n\t// {link}\n\t\"version\": \"0.2.0\",\n\t\"configurations\": []\n}}")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use exthost::session::ForwardedRequest;
    use gpui::TestAppContext;

    use super::*;
    use crate::debug::session::Session;
    use crate::editor::{Position, Selection};

    #[test]
    fn localized_launch_comments_preserve_the_link_and_json_keys() {
        let _pack = crate::nls::test_pack::set(serde_json::json!({"vs/workbench/contrib/debug/common/debugger": {
            "launch.config.comment3": "Więcej informacji: {0}"
        }}));
        let content = super::initial_launch_json();
        assert!(content.contains("// Więcej informacji: https://go.microsoft.com/fwlink/?linkid=830387"));
        assert!(content.contains("\"configurations\": []"));
    }

    #[gpui::test]
    fn add_configuration_edits_existing_launch_at_the_array_and_requests_suggestions(cx: &mut TestAppContext) {
        let (workbench, cx, _host, dir) = crate::workbench::goto_symbol::tests::open(cx, "add-launch-configuration", "");
        let file = config::service::folder_config_dir(&dir).join("launch.json");
        let _ = std::fs::remove_file(&file);
        workbench.update_in(cx, |workbench, window, cx| {
            let add = "debug.addConfiguration";
            let uri = |path: &Path| json!(crate::editor::uri_string("file", path));
            let menu = || vec![json!({ "from": "menu" })];
            let buffer = |w: &Workbench| w.editors.active().unwrap().document().lines.join("\n");
            for target in [uri(&dir.join("test.code-workspace")), uri(&dir.join("User/settings.json")), json!({ "from": "menu", "uri": "file:///other/launch.json" })] {
                assert!(matches!(workbench.execute_command(add, vec![target], window, cx), Outcome::Ready(Err(_))));
            }
            assert!(!file.exists(), "an explicit unsupported target must not create the folder launch");
            drop(workbench.execute_command(add, vec![], window, cx));
            drop(workbench.execute_command("workbench.action.debug.configure", vec![], window, cx));
            assert_eq!(std::fs::read_to_string(&file).unwrap(), initial_launch_json());
            assert!(!workbench.editors.active().unwrap().is_dirty() && workbench.suggest.session.is_none());
            for (text, args, edits) in [
                ("[]", menu(), false),
                (r#"{"configurations": }"#, menu(), false),
                (r#"{"configurations":"keep"}"#, menu(), false),
                (r#"{"configurations":[],"configurations":[]}"#, menu(), false),
                (r#"{ /* é [ */ "configurations": [{"name":"keep"}]}"#, menu(), true),
                (r#"{"version":"0.2.0"}"#, vec![uri(&file)], true),
            ] {
                workbench.run_on_active_editor(|editor| { editor.select_all(); editor.type_text(text) }, cx);
                assert!(matches!(workbench.execute_command(add, args, window, cx), Outcome::Ready(Ok(_))));
                if !edits {
                    assert_eq!(buffer(workbench), text);
                    assert!(workbench.suggest.session.is_none());
                    continue;
                }
                let editor = workbench.editors.active().unwrap();
                let document = editor.document();
                let line = editor.selection().head.line;
                assert!(line > 0 && document.lines[line - 1].trim_end().ends_with('[') && document.lines[line].trim().is_empty());
                assert_eq!(document.lines.join("\n").contains(r#""keep""#), text.contains(r#""keep""#));
                assert!(workbench.suggest.session.as_ref().is_some_and(|session| !session.options.auto));
                drop(document);
                for _ in 0..3 {
                    if buffer(workbench) == text { break; }
                    workbench.run_on_active_editor(crate::editor::OpenEditor::undo, cx);
                }
                assert_eq!(buffer(workbench), text, "undo must stop at the untouched unsaved draft");
            }
            assert_eq!(std::fs::read_to_string(&file).unwrap(), initial_launch_json(), "edits stay in the buffer");
        });
    }

    #[gpui::test]
    fn run_to_cursor_continues_the_thread_that_verified_and_removes_its_breakpoint_at_the_stop(cx: &mut TestAppContext) {
        let app_root = Path::new(env!("VSCODE_SRC")).to_path_buf();
        let themes = exthost::scan::scan_extension(&app_root.join("extensions/theme-defaults"), true).unwrap();
        let theme = crate::theme::load_theme(&[themes], "Dark Modern").unwrap();
        let dir = std::env::temp_dir().join(format!("code-gpui-run-to-cursor-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.js");
        std::fs::write(&file, "1\n2\n3\n4\n5\n6\n7\n8\n").unwrap();
        let (sender, host) = std::sync::mpsc::channel();
        let (workbench, cx) = cx.add_window_view(|_, cx| Workbench::new(theme, app_root.clone(), None, crate::languages::Languages::new(&[]), crate::default_settings(), crate::host_sync::HostSync::new(sender), cx));
        workbench.update_in(cx, |workbench, window, cx| {
            for (id, handle, thread) in [("focused", 1, 1), ("other", 2, 5)] {
                let mut session = Session::new(id.into(), handle, json!({ "name": id, "type": "node", "request": "launch" }), json!({}), None, json!({}));
                session.initialized = true;
                session.set_threads(&[json!({ "id": thread, "name": "main" })]);
                session.stop_threads(&json!({ "reason": "pause", "threadId": thread }));
                workbench.debug.sessions.push(session);
            }
            workbench.debug.focus.session = Some("focused".into());
            workbench.debug.focus.thread = Some(1);
            workbench.open_file(file.clone(), true, window, cx);
            workbench.editors.active_mut().unwrap().selections = vec![Selection { anchor: Position::new(6, 0), head: Position::new(6, 0) }];
            drop(workbench.run_to_cursor(window, cx));
        });
        cx.run_until_parked();
        let requests = |host: &std::sync::mpsc::Receiver<crate::host_sync::HostMessage>| -> Vec<(Value, Value)> { host.try_iter().filter(|message| message.method == "$sendDAMessage").map(|message| (message.args[0].clone(), message.args[1].clone())).collect() };
        let sent = requests(&host);
        assert!(!sent.iter().any(|(_, request)| request["command"] == "continue"), "the thread waits for the breakpoint");
        let accept = |handle: &Value, message: Value| ForwardedRequest { req: 1, proxy: "MainThreadDebugService", method: "$acceptDAMessage".into(), args: vec![handle.clone(), message] };
        for (handle, request) in sent.iter().filter(|(_, request)| request["command"] == "setBreakpoints") {
            // Only the other session's adapter binds the breakpoint.
            let breakpoints = if *handle == 2 { json!([{ "verified": true, "line": 7 }]) } else { json!([]) };
            let response = json!({ "type": "response", "seq": 0, "request_seq": request["seq"], "success": true, "command": "setBreakpoints", "body": { "breakpoints": breakpoints } });
            workbench.update_in(cx, |workbench, window, cx| drop(workbench.handle_debug_request(accept(handle, response), window, cx)));
        }
        cx.run_until_parked();
        let continued: Vec<(Value, Value)> = requests(&host).into_iter().filter(|(_, request)| request["command"] == "continue").collect();
        assert_eq!(continued.len(), 1);
        assert_eq!((continued[0].0.clone(), continued[0].1["arguments"]["threadId"].clone()), (json!(2), json!(5)), "the stopped thread of the session that verified, not the focused one");
        assert_eq!(workbench.read_with(cx, |workbench, _| workbench.debug.model.breakpoints.len()), 1);

        let stopped = json!({ "type": "event", "seq": 0, "event": "stopped", "body": { "reason": "breakpoint", "threadId": 5 } });
        workbench.update_in(cx, |workbench, window, cx| drop(workbench.handle_debug_request(accept(&json!(2), stopped), window, cx)));
        cx.run_until_parked();
        assert_eq!(workbench.read_with(cx, |workbench, _| workbench.debug.model.breakpoints.len()), 0, "the stop removes the breakpoint");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui::test]
    fn a_start_or_restart_saves_the_dirty_editors_unless_a_child_session_or_suppressed(cx: &mut TestAppContext) {
        let app_root = Path::new(env!("VSCODE_SRC")).to_path_buf();
        let themes = exthost::scan::scan_extension(&app_root.join("extensions/theme-defaults"), true).unwrap();
        let theme = crate::theme::load_theme(&[themes], "Dark Modern").unwrap();
        let dir = std::env::temp_dir().join(format!("code-gpui-save-before-start-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.js");
        std::fs::write(&file, "").unwrap();
        let (sender, host) = std::sync::mpsc::channel();
        let (workbench, cx) = cx.add_window_view(|_, cx| Workbench::new(theme, app_root.clone(), None, crate::languages::Languages::new(&[]), crate::default_settings(), crate::host_sync::HostSync::new(sender), cx));
        workbench.update_in(cx, |workbench, window, cx| {
            workbench.debug.adapter_types.push("mock".into());
            workbench.open_file(file.clone(), true, window, cx);
        });
        let mut start = |options: Value, typed: &str| {
            cx.simulate_input(typed);
            workbench.update_in(cx, |workbench, window, cx| drop(workbench.start_debugging(None, json!({ "type": "mock", "request": "launch", "name": "Mock" }), options, window, cx)));
            for _ in 0..10 {
                cx.run_until_parked();
                for message in host.try_iter() {
                    // The host answers `$substituteVariables` with the configuration, or the start stops at its error.
                    let answer = if message.method == "$substituteVariables" { message.args[1].clone() } else { Value::Null };
                    if let Some(reply) = message.reply {
                        let _ = reply.send(Ok(answer));
                    }
                }
            }
            std::fs::read_to_string(&file).unwrap()
        };
        assert_eq!(start(json!({ "parentSessionID": "parent" }), "a"), "", "a child session saves nothing");
        assert_eq!(start(json!({ "suppressSaveBeforeStart": true }), "b"), "");
        assert_eq!(start(json!({}), "c"), "abc");

        cx.simulate_input("d");
        workbench.update_in(cx, |workbench, window, cx| {
            workbench.debug.sessions.push(Session::new("s".into(), 1, json!({ "name": "Mock", "type": "mock", "request": "launch" }), json!({}), None, json!({})));
            drop(workbench.restart_session("s".into(), None, window, cx));
        });
        cx.run_until_parked();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "abcd", "saveBeforeRestart");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// rscode#909, debugService.ts `removeBreakpoints`: the file of a removed breakpoint is sent again, with no breakpoints
    /// once its last one is gone, so the adapter stops there no more.
    #[gpui::test]
    fn removing_the_last_breakpoint_of_a_file_sends_the_file_with_none(cx: &mut TestAppContext) {
        let app_root = Path::new(env!("VSCODE_SRC")).to_path_buf();
        let themes = exthost::scan::scan_extension(&app_root.join("extensions/theme-defaults"), true).unwrap();
        let theme = crate::theme::load_theme(&[themes], "Dark Modern").unwrap();
        let (sender, host) = std::sync::mpsc::channel();
        let (workbench, cx) = cx.add_window_view(|_, cx| Workbench::new(theme, app_root.clone(), None, crate::languages::Languages::new(&[]), crate::default_settings(), crate::host_sync::HostSync::new(sender), cx));
        let uri = crate::debug::uri_from_string("file:///tmp/a.dart");
        workbench.update(cx, |workbench, _| {
            let mut session = Session::new("s".into(), 1, json!({ "name": "s", "type": "dart", "request": "launch" }), json!({}), None, json!({}));
            session.initialized = true;
            workbench.debug.sessions.push(session);
            workbench.debug.model.add_breakpoints(&uri, vec![BreakpointData::at(2)]);
        });
        host.try_iter().count();

        workbench.update(cx, |workbench, cx| workbench.toggle_breakpoint(&uri, 2, None, cx));
        let sent: Vec<Value> = host.try_iter().filter(|message| message.method == "$sendDAMessage").map(|message| message.args[1].clone()).collect();
        let set = sent.iter().find(|request| request["command"] == "setBreakpoints").expect("the file is sent again");
        assert_eq!(set["arguments"]["source"]["path"]["path"], "/tmp/a.dart");
        assert_eq!(set["arguments"]["breakpoints"], json!([]));
    }

    #[gpui::test]
    fn a_hit_breakpoint_enables_its_dependents_in_the_session_before_it_resumes(cx: &mut TestAppContext) {
        let app_root = Path::new(env!("VSCODE_SRC")).to_path_buf();
        let themes = exthost::scan::scan_extension(&app_root.join("extensions/theme-defaults"), true).unwrap();
        let theme = crate::theme::load_theme(&[themes], "Dark Modern").unwrap();
        let (sender, host) = std::sync::mpsc::channel();
        let (workbench, cx) = cx.add_window_view(|_, cx| Workbench::new(theme, app_root.clone(), None, crate::languages::Languages::new(&[]), crate::default_settings(), crate::host_sync::HostSync::new(sender), cx));
        let uri = crate::debug::uri_from_string("file:///tmp/a.js");
        let dependent = workbench.update_in(cx, |workbench, _, _| {
            let mut session = Session::new("s".into(), 1, json!({ "name": "s", "type": "node", "request": "launch" }), json!({}), None, json!({}));
            session.initialized = true;
            session.set_threads(&[json!({ "id": 1, "name": "main" })]);
            workbench.debug.sessions.push(session);
            workbench.debug.focus.session = Some("s".into());
            workbench.debug.focus.thread = Some(1);
            let trigger = workbench.debug.model.add_breakpoints(&uri, vec![BreakpointData::at(2)]).added[0].clone();
            let data = crate::debug::SessionData::from_dap(&json!({ "id": 7, "verified": true, "line": 2 }), &json!({}));
            workbench.debug.model.breakpoint_mut(&trigger).unwrap().set_session_data("s", Some(data));
            workbench.debug.model.add_breakpoints(&uri, vec![BreakpointData { triggered_by: Some(trigger), ..BreakpointData::at(5) }]).added[0].clone()
        });
        let accept = |message: Value| ForwardedRequest { req: 1, proxy: "MainThreadDebugService", method: "$acceptDAMessage".into(), args: vec![json!(1), message] };
        let requests = |host: &std::sync::mpsc::Receiver<crate::host_sync::HostMessage>| -> Vec<Value> { host.try_iter().filter(|message| message.method == "$sendDAMessage").map(|message| message.args[1].clone()).collect() };
        let respond = |request: &Value, body: Value| accept(json!({ "type": "response", "seq": 0, "request_seq": request["seq"], "success": true, "command": request["command"], "body": body }));
        let did_trigger = |workbench: &gpui::Entity<Workbench>, cx: &mut gpui::VisualTestContext| workbench.read_with(cx, |workbench, _| workbench.debug.model.breakpoint(&dependent).unwrap().sessions_did_trigger.clone());

        let stopped = json!({ "type": "event", "seq": 0, "event": "stopped", "body": { "reason": "breakpoint", "threadId": 1, "hitBreakpointIds": [7] } });
        workbench.update_in(cx, |workbench, window, cx| drop(workbench.handle_debug_request(accept(stopped), window, cx)));
        cx.run_until_parked();
        assert_eq!(did_trigger(&workbench, cx), vec!["s".to_owned()]);
        let sent = requests(&host);
        let set = sent.iter().find(|request| request["command"] == "setBreakpoints").expect("the file is sent again").clone();
        assert_eq!(set["arguments"]["lines"], json!([2, 5]));
        workbench.update_in(cx, |workbench, window, cx| drop(workbench.execute_command("workbench.action.debug.continue", Vec::new(), window, cx)));
        cx.run_until_parked();
        assert!(!requests(&host).iter().any(|request| request["command"] == "continue"), "continue waits for the dependent breakpoints");
        workbench.update_in(cx, |workbench, window, cx| drop(workbench.handle_debug_request(respond(&set, json!({ "breakpoints": [] })), window, cx)));
        cx.run_until_parked();
        assert!(requests(&host).iter().any(|request| request["command"] == "continue"));

        // Without `hitBreakpointIds` the top frame's position finds the hit breakpoint.
        workbench.update(cx, |workbench, _| workbench.debug.model.breakpoints.iter_mut().for_each(|breakpoint| breakpoint.sessions_did_trigger.clear()));
        let stopped = json!({ "type": "event", "seq": 0, "event": "stopped", "body": { "reason": "breakpoint", "threadId": 1 } });
        workbench.update_in(cx, |workbench, window, cx| drop(workbench.handle_debug_request(accept(stopped), window, cx)));
        for (command, body) in [("threads", json!({ "threads": [{ "id": 1, "name": "main" }] })), ("stackTrace", json!({ "stackFrames": [{ "id": 1, "name": "f", "line": 2, "column": 1, "source": { "path": "/tmp/a.js" } }] }))] {
            cx.run_until_parked();
            let request = requests(&host).into_iter().find(|request| request["command"] == command).unwrap();
            workbench.update_in(cx, |workbench, window, cx| drop(workbench.handle_debug_request(respond(&request, body), window, cx)));
        }
        cx.run_until_parked();
        assert_eq!(did_trigger(&workbench, cx), vec!["s".to_owned()]);

        workbench.update_in(cx, |workbench, window, cx| drop(workbench.restart_session("s".into(), None, window, cx)));
        cx.run_until_parked();
        assert!(did_trigger(&workbench, cx).is_empty(), "a restart clears the session's triggers");
    }

    #[gpui::test]
    fn a_step_in_the_disassembly_view_steps_one_instruction(cx: &mut TestAppContext) {
        let app_root = Path::new(env!("VSCODE_SRC")).to_path_buf();
        let themes = exthost::scan::scan_extension(&app_root.join("extensions/theme-defaults"), true).unwrap();
        let theme = crate::theme::load_theme(&[themes], "Dark Modern").unwrap();
        let (sender, host) = std::sync::mpsc::channel();
        let (workbench, cx) = cx.add_window_view(|_, cx| Workbench::new(theme, app_root.clone(), None, crate::languages::Languages::new(&[]), crate::default_settings(), crate::host_sync::HostSync::new(sender), cx));
        workbench.update_in(cx, |workbench, _, _| {
            let mut session = Session::new("s".into(), 1, json!({ "name": "s", "type": "node", "request": "launch" }), json!({}), None, json!({}));
            session.initialized = true;
            session.capabilities = json!({ "supportsDisassembleRequest": true, "supportsSteppingGranularity": true });
            session.set_threads(&[json!({ "id": 1, "name": "main" })]);
            session.stop_threads(&json!({ "reason": "step", "threadId": 1 }));
            workbench.debug.sessions.push(session);
            workbench.debug.focus.session = Some("s".into());
            workbench.debug.focus.thread = Some(1);
        });
        let step = |cx: &mut gpui::VisualTestContext| {
            workbench.update_in(cx, |workbench, window, cx| drop(workbench.execute_command("workbench.action.debug.stepOver", Vec::new(), window, cx)));
            cx.run_until_parked();
            host.try_iter().filter(|message| message.method == "$sendDAMessage").map(|message| message.args[1].clone()).find(|request| request["command"] == "next").unwrap()["arguments"]["granularity"].clone()
        };
        assert_eq!(step(cx), Value::Null, "a step in a text editor leaves the granularity to the adapter");
        workbench.update_in(cx, |workbench, window, cx| {
            workbench.debug.sessions[0].stop_threads(&json!({ "reason": "step", "threadId": 1 }));
            workbench.open_disassembly_view(window, cx);
        });
        assert_eq!(step(cx), json!("instruction"));
    }

    #[gpui::test]
    fn a_stop_on_a_line_in_view_keeps_the_scroll(cx: &mut TestAppContext) {
        let app_root = Path::new(env!("VSCODE_SRC")).to_path_buf();
        let themes = exthost::scan::scan_extension(&app_root.join("extensions/theme-defaults"), true).unwrap();
        let theme = crate::theme::load_theme(&[themes], "Dark Modern").unwrap();
        let dir = std::env::temp_dir().join(format!("code-gpui-stop-scroll-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.js");
        std::fs::write(&file, "x\n".repeat(100)).unwrap();
        let (sender, _host) = std::sync::mpsc::channel();
        let (workbench, cx) = cx.add_window_view(|_, cx| Workbench::new(theme, app_root.clone(), None, crate::languages::Languages::new(&[]), crate::default_settings(), crate::host_sync::HostSync::new(sender), cx));
        let viewport = crate::editor::Viewport { width: 800., height: 100., char_width: 8., ..Default::default() };
        let scroll_top_at_stop = |line: u32, laid_out: bool, cx: &mut gpui::VisualTestContext| {
            workbench.update_in(cx, |workbench, window, cx| {
                workbench.editors.viewport = if laid_out { viewport } else { Default::default() };
                let mut session = Session::new("s".into(), 1, json!({ "name": "s", "type": "node", "request": "launch" }), json!({}), None, json!({}));
                session.set_threads(&[json!({ "id": 1, "name": "main" })]);
                let frame = crate::debug::session::StackFrame { id: 3, source: json!({ "path": file.to_string_lossy() }), line, column: 1, ..Default::default() };
                session.thread_mut(1).unwrap().frames = vec![frame];
                workbench.debug.sessions = vec![session];
                let focus = super::super::debug_service::DebugFocus { session: Some("s".into()), thread: Some(1), frame: Some(3) };
                workbench.set_debug_focus(focus, super::super::debug_service::Reveal::TakingFocus, window, cx);
                if !laid_out {
                    _ = workbench.editor_laid_out(viewport, None);
                }
                workbench.editors.active().unwrap().scroll.top
            })
        };
        assert_eq!(scroll_top_at_stop(5, true, cx), 0., "line 5 is in the 100px view");
        assert!(scroll_top_at_stop(80, true, cx) > 0., "line 80 is outside it and is centered");
        workbench.update(cx, |workbench, _| workbench.editors.active_mut().unwrap().scroll.top = 0.);
        assert_eq!(scroll_top_at_stop(5, false, cx), 0., "an editor not laid out yet reveals at its size");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
