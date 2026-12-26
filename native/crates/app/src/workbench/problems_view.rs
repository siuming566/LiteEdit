//! The Problems view (markersView.ts, markersTreeViewer.ts, markersModel.ts): the markers of every resource as a
//! tree, a resource row with its file icon, folder and count over its markers, each with its severity icon, message,
//! source, code and position, its related information below. A click opens the marker's location. The filter box
//! and its menu (markersViewActions.ts, markersFilterOptions.ts) pick what shows.

use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{Bounds, Context, Div, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Task, Window, div, prelude::*, px};
use serde_json::{Value, json};

use super::Workbench;
use super::input_box_view::{InputId, InputView};
use super::panel::PanelView;
use super::problems_table::{ProblemsTable, TableItem, table_items};
use super::view_filter::ViewFilter;
use crate::commands::Outcome;
use crate::history::HistoryNavigator;
use crate::input_box::InputBox;
use crate::markers::{ERROR, INFO, Marker, ReadOptions, WARNING};
use crate::markers_filter::{FilesExclude, FilterOptions, Highlights, Visibility, filter_marker, filter_related, filter_resource, marker_code, marker_lines};
use crate::menus::{MenuAction, MenuId, menu_group_actions};

/// markers.ts `Markers.MARKERS_CONTAINER_ID` and `MARKERS_VIEW_ID`.
pub const MARKERS_CONTAINER_ID: &str = "workbench.panel.markers";
pub(super) const MARKERS_VIEW_ID: &str = "workbench.panel.markers.view";
/// markers.ts `MARKERS_VIEW_STORAGE_ID`: the view's memento in workspace storage.
const MEMENTO_KEY: &str = "memento/workbench.panel.markers";
/// HistoryInputBox's `HistoryNavigator` limit.
const FILTER_HISTORY_LIMIT: usize = 100;

pub struct ProblemsView {
    /// Resources whose markers are hidden, by `URI.toString()`.
    pub collapsed: HashSet<String>,
    /// Markers whose related information is hidden, by resource and index.
    collapsed_markers: HashSet<(String, usize)>,
    /// Markers shown on one line while `multiline` is on, or on all lines while it is off.
    toggled_lines: HashSet<(String, usize)>,
    pub(super) filter: InputBox,
    pub(super) filter_view: InputView,
    pub(super) filter_focus: FocusHandle,
    /// The text applies 300 ms after the last edit (`FilterWidget.onDidChangeFilterText`).
    filtering: Option<Task<()>>,
    /// The applied filter text.
    text: String,
    /// The filter box's history (`filterHistory`).
    filter_history: HistoryNavigator,
    show_errors: bool,
    show_warnings: bool,
    show_infos: bool,
    /// `useFilesExclude`: hide `files.exclude` matches ("Show Excluded Files" unchecked).
    excluded_files: bool,
    active_file: bool,
    /// `MarkersViewModel.multiline`: every marker shows all its message lines.
    multiline: bool,
    /// `MarkersViewMode.Table`; `None` until set, then `problems.defaultViewMode` decides.
    table: Option<bool>,
    pub(super) table_view: ProblemsTable,
    menu_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The focused row.
    selected: Option<Row>,
    /// The selected rows (`multipleSelectionSupport: true`) and the anchor of a Shift range.
    selection: Vec<Row>,
    anchor: Option<Row>,
    /// The light bulb of the selected marker's row, which Cmd+. opens.
    selected_light_bulb: Rc<Cell<Bounds<Pixels>>>,
}

/// A row of the tree: a resource by `URI.toString()`, a marker by resource and index, or a marker's related
/// information by its index.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Resource(String),
    Marker(String, usize),
    Related(String, usize, usize),
}


impl ProblemsView {
    pub fn new(cx: &mut gpui::App) -> ProblemsView {
        ProblemsView {
            collapsed: HashSet::new(),
            collapsed_markers: HashSet::new(),
            toggled_lines: HashSet::new(),
            filter: InputBox::default(),
            filter_view: InputView::default(),
            filter_focus: cx.focus_handle(),
            filtering: None,
            text: String::new(),
            filter_history: HistoryNavigator::new(Vec::new(), FILTER_HISTORY_LIMIT),
            show_errors: true,
            show_warnings: true,
            show_infos: true,
            excluded_files: false,
            active_file: false,
            multiline: true,
            table: None,
            table_view: ProblemsTable::default(),
            menu_bounds: Rc::default(),
            selected: None,
            selection: Vec::new(),
            anchor: None,
            selected_light_bulb: Rc::default(),
        }
    }

    /// `IMarkersPanelState` as markersView.ts reads it: missing severities are shown, multi-line is on.
    fn restore(&mut self, memento: &Value) {
        self.text = memento["filter"].as_str().unwrap_or_default().to_owned();
        self.filter.set_value(self.text.clone());
        let history = memento["filterHistory"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        self.filter_history = HistoryNavigator::new(history, FILTER_HISTORY_LIMIT);
        self.show_errors = memento["showErrors"] != false;
        self.show_warnings = memento["showWarnings"] != false;
        self.show_infos = memento["showInfos"] != false;
        self.excluded_files = memento["useFilesExclude"] == true;
        self.active_file = memento["activeFile"] == true;
        self.multiline = memento["multiline"] != false;
        self.table = memento["viewMode"].as_str().map(|mode| mode == "table");
    }

    fn memento(&self) -> Value {
        json!({
            "filter": self.text,
            "filterHistory": self.filter_history.elements(),
            "showErrors": self.show_errors,
            "showWarnings": self.show_warnings,
            "showInfos": self.show_infos,
            "useFilesExclude": self.excluded_files,
            "activeFile": self.active_file,
            "multiline": self.multiline,
            "viewMode": self.table.map(|table| if table { "table" } else { "tree" }),
        })
    }


}

/// A resource the filter keeps, with the markers and related information it keeps.
pub struct ShownResource<'a> {
    pub resource: &'a ResourceMarkers,
    pub highlights: Highlights,
    pub markers: Vec<ShownMarker<'a>>,
}

pub struct ShownMarker<'a> {
    pub index: usize,
    pub marker: &'a Arc<Marker>,
    pub highlights: Highlights,
    /// The related information the filter keeps, each with its index in the marker's own list.
    pub related: Vec<(usize, &'a Value, Highlights)>,
}







/// `ResourceMarkers`: a resource's file path and its markers in `_compareMarkers` order.
pub struct ResourceMarkers {
    pub resource: String,
    pub path: PathBuf,
    pub markers: Vec<Arc<Marker>>,
}


impl Workbench {

    pub(super) fn restore_problems_state(&mut self) {
        let memento = self.workspace_storage.lock().unwrap().get(MEMENTO_KEY).and_then(|raw| serde_json::from_str::<Value>(raw).ok());
        self.problems.restore(&memento.unwrap_or(Value::Null));
    }

    /// The `${MARKERS_VIEW_ID}.active` key, the filter keys and `focusedView` while the view or its filter has focus.
    pub(super) fn problems_context(&self, window: &Window, context: &mut crate::contextkey::KeyContext) {
        context.insert(format!("{MARKERS_VIEW_ID}.active"), json!(true));
        let filter_focused = self.problems.filter_focus.is_focused(window);
        let tree_focused = self.problems_focus.is_focused(window);
        context.insert("problemsFilterFocus".into(), json!(filter_focused));
        context.insert("problemsViewMode".into(), json!(if self.problems_table_mode() { "table" } else { "tree" }));
        context.insert("problems.filter.errors".into(), json!(self.problems.show_errors));
        context.insert("problems.filter.warnings".into(), json!(self.problems.show_warnings));
        context.insert("problems.filter.info".into(), json!(self.problems.show_infos));
        context.insert("problems.filter.activeFile".into(), json!(self.problems.active_file));
        context.insert("problems.filter.excludedFiles".into(), json!(self.problems.excluded_files));
        if filter_focused || tree_focused {
            context.insert("focusedView".into(), json!(MARKERS_VIEW_ID));
        }
        if filter_focused {
            // contextScopedHistoryWidget.ts: the filter is a history input.
            for key in ["inputFocus", "historyNavigationWidgetFocus", "historyNavigationForwardsEnabled", "historyNavigationBackwardsEnabled"] {
                context.insert(key.into(), json!(true));
            }
        }
        let selected = self.problems.selected.as_ref().filter(|_| tree_focused);
        context.insert("problemsVisibility".into(), json!(!self.problems_table_mode()));
        context.insert("problemFocus".into(), json!(matches!(selected, Some(Row::Marker(..)))));
        context.insert("relatedInformationFocus".into(), json!(matches!(selected, Some(Row::Related(..)))));
    }














    /// `getDefaultViewMode`: the stored mode, else `problems.defaultViewMode`.
    fn problems_table_mode(&self) -> bool {
        self.problems.table.unwrap_or_else(|| self.setting("problems.defaultViewMode") == "table")
    }

    /// `FilterWidget.onDidChangeFilterText` after its 300 ms delay: the filter text applies.
    pub(super) fn edit_problems_filter(&mut self, edit: impl FnOnce(&mut InputBox), window: &mut Window, cx: &mut Context<Self>) {
        let before = self.problems.filter.value.clone();
        edit(&mut self.problems.filter);
        cx.notify();
        if self.problems.filter.value == before {
            return;
        }
        self.problems.filtering = Some(cx.spawn_in(window, async move |workbench, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
            let _ = workbench.update(cx, |workbench, cx| {
                let view = &mut workbench.problems;
                view.text = view.filter.value.clone();
                view.filter_history.add_to_history(&view.text, false);
                workbench.problems_state_changed(cx);
            });
        }));
    }

    /// `history.showPrevious` and `history.showNext` in the filter box.
    pub(super) fn show_problems_filter_history_value(&mut self, previous: bool, window: &mut Window, cx: &mut Context<Self>) {
        let view = &mut self.problems;
        let value = match previous {
            true => view.filter_history.show_previous_value(&view.filter.value),
            false => Some(view.filter_history.show_next_value(&view.filter.value)),
        };
        if let Some(value) = value {
            self.edit_problems_filter(|input| input.set_value(value), window, cx);
        }
    }

    /// `saveState`: the filters and the line mode in the workspace memento.
    fn problems_state_changed(&mut self, cx: &mut Context<Self>) {
        self.workspace_storage.lock().unwrap().set(MEMENTO_KEY, self.problems.memento().to_string());
        cx.notify();
    }













}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn marker(resource: &str, severity: u8, line: usize) -> Arc<Marker> {
        Arc::new(Marker::new("owner", resource, &json!({ "severity": severity, "message": "m", "startLineNumber": line, "startColumn": 1, "endLineNumber": line, "endColumn": 2 })).unwrap())
    }

    #[test]
    fn resources_sort_by_their_worst_marker_then_path_and_markers_by_severity_then_position() {
        let markers = vec![marker("file:///b.ts", WARNING, 3), marker("file:///a.ts", WARNING, 9), marker("file:///c.ts", ERROR, 5), marker("file:///a.ts", ERROR, 7), marker("file:///a.ts", WARNING, 2)];
        let resources = resource_markers(markers);
        let order: Vec<(&str, Vec<(u8, usize)>)> = resources.iter().map(|resource| (resource.resource.as_str(), resource.markers.iter().map(|marker| (marker.severity, marker.start_line)).collect())).collect();
        assert_eq!(order, [("file:///a.ts", vec![(ERROR, 7), (WARNING, 2), (WARNING, 9)]), ("file:///c.ts", vec![(ERROR, 5)]), ("file:///b.ts", vec![(WARNING, 3)])]);
    }

    #[test]
    fn the_filter_keeps_markers_whose_related_information_matches() {
        let related = json!([{ "resource": { "scheme": "file", "path": "/w/other.ts" }, "message": "declared here", "startLineNumber": 4, "startColumn": 2, "endLineNumber": 4, "endColumn": 5 }]);
        let with_related = Arc::new(Marker::new("owner", "file:///w/a.ts", &json!({ "severity": ERROR, "message": "m", "startLineNumber": 1, "startColumn": 1, "endLineNumber": 1, "endColumn": 2, "relatedInformation": related })).unwrap());
        let resources = resource_markers(vec![with_related, marker("file:///w/b.ts", WARNING, 3)]);
        let shown = |filter: &str| -> Vec<(String, usize, usize)> {
            let options = FilterOptions::new(filter, FilesExclude::ByRoot(Vec::new()), true, true, true);
            filter_resources(&resources, &options).iter().flat_map(|resource| resource.markers.iter().map(|marker| (marker.marker.resource.clone(), marker.index, marker.related.len()))).collect()
        };
        assert_eq!(shown(""), [("file:///w/a.ts".to_owned(), 0, 1), ("file:///w/b.ts".to_owned(), 0, 0)]);
        assert_eq!(shown("declared"), [("file:///w/a.ts".to_owned(), 0, 1)]);
        assert_eq!(shown("b.ts"), [("file:///w/b.ts".to_owned(), 0, 0)]);
        assert_eq!(shown("!**/a.ts"), [("file:///w/b.ts".to_owned(), 0, 0)]);
    }

    #[test]
    fn text_globs_and_severities_pick_the_shown_markers() {
        let marker = |message: &str, severity: u8, source: &str| Arc::new(Marker::new("owner", "file:///w/a.ts", &json!({ "severity": severity, "message": message, "source": source, "startLineNumber": 1, "startColumn": 1, "endLineNumber": 1, "endColumn": 2 })).unwrap());
        let resources = resource_markers(vec![marker("missing semicolon", ERROR, "ts"), marker("unused variable", WARNING, "eslint"), marker("hint", INFO, "ts")]);
        let shown = |options: FilterOptions| -> Vec<String> { filter_resources(&resources, &options).iter().flat_map(|resource| resource.markers.iter().map(|marker| marker.marker.message.clone())).collect() };
        let text = |filter: &str| shown(FilterOptions::new(filter, FilesExclude::ByRoot(Vec::new()), true, true, true));
        let all = ["missing semicolon", "unused variable", "hint"];
        assert_eq!(text(""), all);
        assert_eq!(text("unused"), ["unused variable"]);
        assert_eq!(text("!unused"), ["missing semicolon", "hint"]);
        assert!(text("nothing").is_empty());
        // A file name match or an include glob shows every marker of the file.
        assert_eq!(text("a.ts"), all);
        assert_eq!(text(".ts"), all);
        assert!(text("!.ts").is_empty());
        assert_eq!(text("@source:ts"), ["missing semicolon", "hint"]);
        assert_eq!(shown(FilterOptions::new("", FilesExclude::ByRoot(Vec::new()), false, true, false)), ["missing semicolon"]);
    }

    /// markers.contribution.ts `ActivityUpdater`: a file with one error and an unused variable has one problem.
    #[gpui::test]
    fn the_tab_badge_counts_no_hints(cx: &mut gpui::TestAppContext) {
        let (workbench, cx, _, _) = crate::workbench::goto_symbol::tests::open(cx, "problems-badge", "one\ntwo\n");
        workbench.update(cx, |workbench, _| {
            let resource = workbench.editors.active().unwrap().document().uri_string();
            let marker = |severity: u8| json!({ "severity": severity, "message": "m", "startLineNumber": 1, "startColumn": 1, "endLineNumber": 1, "endColumn": 2 });
            let badge = workbench.panel.views.iter().find(|view| view.id == MARKERS_CONTAINER_ID).unwrap().badge;
            let mut count = |severities: &[u8]| {
                workbench.diagnostics.service.change_one("test", &resource, &severities.iter().map(|severity| marker(*severity)).collect::<Vec<_>>(), false);
                badge(workbench).unwrap().number
            };
            assert_eq!([count(&[ERROR, crate::markers::HINT]), count(&[ERROR, WARNING, INFO, crate::markers::HINT]), count(&[crate::markers::HINT])], [1, 3, 0]);
        });
    }

    /// markersView.ts `focus`: opening the view selects the first marker; Up, Down and Enter move through the rows.
    #[gpui::test]
    fn focusing_the_view_selects_the_first_marker_and_keys_move_the_selection(cx: &mut gpui::TestAppContext) {
        use crate::workbench::goto_symbol::tests::{open, run};
        let (workbench, cx, _, _) = open(cx, "problems-selection", "one\ntwo\n");
        let resource = workbench.update(cx, |workbench, cx| {
            workbench.set_default_keybindings(crate::keybindings::default_keybindings(&[]).into_iter().filter(|item| item.command == "problems.action.copy").collect());
            workbench.set_user_keybindings(Vec::new());
            let resource = workbench.editors.active().unwrap().document().uri_string();
            let marker = |line: usize| json!({ "severity": ERROR, "message": "bad", "startLineNumber": line, "startColumn": 1, "endLineNumber": line, "endColumn": 2 });
            workbench.diagnostics.service.change_one("test", &resource, &[marker(1), marker(2)], false);
            cx.notify();
            resource
        });
        run(&workbench, cx, "workbench.actions.view.problems");
        let selected = |cx: &mut gpui::VisualTestContext| workbench.read_with(cx, |workbench, _| workbench.problems.selected.clone());
        assert_eq!(selected(cx), Some(Row::Marker(resource.clone(), 0)));
        cx.simulate_keystrokes("down");
        assert_eq!(selected(cx), Some(Row::Marker(resource.clone(), 1)));
        let click = |click_count| gpui::ClickEvent::Mouse(gpui::MouseClickEvent { up: gpui::MouseUpEvent { click_count, ..Default::default() }, ..Default::default() });
        workbench.update_in(cx, |workbench, window, cx| {
            workbench.problems_row_clicked(Row::Marker(resource.clone(), 1), &click(1), window, cx);
            assert!(workbench.problems_focus.is_focused(window), "a single click keeps Problems focused");
        });
        cx.simulate_keystrokes("secondary-c");
        let copied = cx.read_from_clipboard().and_then(|item| item.text()).unwrap();
        assert!(copied.starts_with("[{\n\t\"resource\": \"") && copied.contains("\t\"startLineNumber\": 2,\n"), "{copied}");
        cx.simulate_keystrokes("up up");
        assert_eq!(selected(cx), Some(Row::Resource(resource.clone())));
        cx.simulate_keystrokes("enter");
        assert!(workbench.read_with(cx, |workbench, _| workbench.problems.collapsed.contains(&resource)), "Enter on a resource collapses it");
        cx.simulate_keystrokes("enter down");
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        workbench.update_in(cx, |workbench, window, cx| {
            assert!(workbench.editor_focus.is_focused(window), "Enter focuses the editor");
            assert_eq!(workbench.editors.active().unwrap().selection().head, crate::editor::Position::new(1, 0), "Enter opens the selected marker");
            window.focus(&workbench.problems_focus, cx);
            workbench.problems_row_clicked(Row::Marker(resource, 1), &click(2), window, cx);
            assert!(workbench.editor_focus.is_focused(window), "a double click focuses the editor");
        });
    }

    /// markersView.ts `multipleSelectionSupport`: Shift+Down and Cmd+click select several markers, Copy takes them
    /// all; `MARKER_OPEN_SIDE_ACTION_ID` opens the focused marker in the group beside.
    #[gpui::test]
    fn markers_select_together_and_open_to_the_side(cx: &mut gpui::TestAppContext) {
        use crate::workbench::goto_symbol::tests::{open, run};
        let (workbench, cx, _, _) = open(cx, "problems-multi", "one\ntwo\nthree\n");
        let resource = workbench.update(cx, |workbench, cx| {
            let resource = workbench.editors.active().unwrap().document().uri_string();
            let marker = |line: usize| json!({ "severity": ERROR, "message": format!("bad {line}"), "startLineNumber": line, "startColumn": 1, "endLineNumber": line, "endColumn": 2 });
            workbench.diagnostics.service.change_one("test", &resource, &[marker(1), marker(2), marker(3)], false);
            cx.notify();
            resource
        });
        run(&workbench, cx, "workbench.actions.view.problems");
        cx.simulate_keystrokes("shift-down");
        let selection = |cx: &mut gpui::VisualTestContext| workbench.read_with(cx, |workbench, _| workbench.problems.selection.clone());
        assert_eq!(selection(cx), [Row::Marker(resource.clone(), 0), Row::Marker(resource.clone(), 1)]);
        run(&workbench, cx, "problems.action.copyMessage");
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).unwrap(), "bad 1\nbad 2");
        workbench.update(cx, |workbench, cx| {
            assert!(workbench.problems_selection_click(&Row::Marker(resource.clone(), 0), crate::workbench::explorer_actions::list_multi_select_key(), cx));
            assert!(workbench.problems_selection_click(&Row::Marker(resource.clone(), 2), crate::workbench::explorer_actions::list_multi_select_key(), cx));
        });
        assert_eq!(selection(cx), [Row::Marker(resource.clone(), 1), Row::Marker(resource.clone(), 2)]);
        run(&workbench, cx, "problems.action.copyMessage");
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).unwrap(), "bad 2\nbad 3");
        run(&workbench, cx, "problems.action.openToSide");
        cx.run_until_parked();
        workbench.read_with(cx, |workbench, _| {
            assert_eq!(workbench.groups_in_grid_order().len(), 2, "Open to the Side splits the editor area");
            assert_eq!(workbench.editors.active().unwrap().selection().head, crate::editor::Position::new(2, 0));
        });
    }

    /// markers.contribution.ts `MenuId.ProblemsPanelContext`: a right-click on a row focuses it and shows Copy (the tree is
    /// visible) and, on a marker, Copy Message; Copy Message copies the message, Copy the marker as markersModel.ts
    /// `Marker.toString` does, in a list.
    #[gpui::test]
    fn right_clicking_a_row_shows_the_problems_context_menu(cx: &mut gpui::TestAppContext) {
        use crate::workbench::goto_symbol::tests::{open, run};
        let (workbench, cx, _, _) = open(cx, "problems-context-menu", "one\ntwo\n");
        workbench.update(cx, |workbench, cx| {
            let resource = workbench.editors.active().unwrap().document().uri_string();
            let marker = |line: usize| json!({ "severity": ERROR, "message": format!("bad {line}"), "startLineNumber": line, "startColumn": 1, "endLineNumber": line, "endColumn": 2 });
            let related = json!([{ "resource": { "scheme": "file", "path": "/w/other.ts" }, "message": "declared here", "startLineNumber": 4, "startColumn": 2, "endLineNumber": 4, "endColumn": 5 }]);
            let mut second = marker(2);
            second["relatedInformation"] = related;
            workbench.diagnostics.service.change_one("test", &resource, &[marker(1), second], false);
            cx.notify();
        });
        run(&workbench, cx, "workbench.actions.view.problems");
        let titles = |cx: &mut gpui::VisualTestContext| {
            workbench.read_with(cx, |workbench, _| match &workbench.context_menu {
                Some(menu) => menu.levels[0].actions.iter().map(|action| match action {
                    MenuAction::Command { title, .. } => title.clone(),
                    _ => "---".into(),
                }).collect::<Vec<_>>(),
                None => Vec::new(),
            })
        };
        let right_click = |selector: &'static str, cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| drop(window.draw(cx)));
            let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
            cx.simulate_mouse_down(bounds.center(), gpui::MouseButton::Right, gpui::Modifiers::none());
            cx.simulate_mouse_up(bounds.center(), gpui::MouseButton::Right, gpui::Modifiers::none());
            cx.run_until_parked();
        };
        right_click("problems-resource-row", cx);
        assert_eq!(titles(cx), ["Copy"]);
        cx.simulate_keystrokes("escape");
        let resource = workbench.read_with(cx, |workbench, _| workbench.editors.active().unwrap().document().uri_string());
        workbench.update(cx, |workbench, _| workbench.problems.selection = vec![Row::Marker(resource.clone(), 0)]);
        right_click("problems-marker-1", cx);
        assert_eq!(titles(cx), ["Copy", "Copy Message"]);
        workbench.read_with(cx, |workbench, _| {
            assert_eq!(workbench.problems.selected, Some(Row::Marker(resource.clone(), 1)), "the right-clicked row takes the focus");
            assert_eq!(workbench.problems.selection, [Row::Marker(resource.clone(), 0)], "the selection stays");
        });
        run(&workbench, cx, "problems.action.copyMessage");
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).unwrap(), "bad 2", "the menu acts on the right-clicked row, not the first");
        cx.simulate_keystrokes("escape");
        // A related information row: no Copy, and its own Copy Message.
        right_click("problems-related-row", cx);
        assert_eq!(titles(cx), ["Copy Message"]);
        assert_eq!(workbench.read_with(cx, |workbench, _| workbench.problems.selected.clone()), Some(Row::Related(resource.clone(), 1, 0)));
        cx.simulate_keystrokes("escape");
        // The table has no tree: Copy is left out.
        workbench.update(cx, |workbench, cx| {
            workbench.problems.table = Some(true);
            cx.notify();
        });
        right_click("problems-table-row-0", cx);
        assert_eq!(titles(cx), ["Copy Message"]);
    }

    /// markersView.ts copy actions act on the markers that were right-clicked, also when diagnostics change while the
    /// menu is open.
    #[gpui::test]
    fn the_context_menu_copies_the_right_clicked_marker_after_a_diagnostics_update(cx: &mut gpui::TestAppContext) {
        use crate::workbench::goto_symbol::tests::{open, run};
        let (workbench, cx, _, _) = open(cx, "problems-menu-update", "one\ntwo\nthree\n");
        let marker = |line: usize| json!({ "severity": ERROR, "message": format!("bad {line}"), "startLineNumber": line, "startColumn": 1, "endLineNumber": line, "endColumn": 2,
            "relatedInformation": [{ "resource": { "scheme": "file", "path": "/w/other.ts" }, "message": format!("declared {line}"), "startLineNumber": 4, "startColumn": 2, "endLineNumber": 4, "endColumn": 5 }] });
        let resource = workbench.update(cx, |workbench, _| workbench.editors.active().unwrap().document().uri_string());
        run(&workbench, cx, "workbench.actions.view.problems");
        // (the row, the keys that pick the item in its menu, what it copies)
        for (selector, keys, copied) in [("problems-marker-0", "down down enter", "bad 2"), ("problems-marker-0", "down enter", "\"message\": \"bad 2\""), ("problems-related-row", "down enter", "declared 2")] {
            workbench.update(cx, |workbench, cx| {
                workbench.diagnostics.service.change_one("test", &resource, &[marker(2)], false);
                cx.notify();
            });
            cx.update(|window, cx| drop(window.draw(cx)));
            let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
            cx.simulate_mouse_down(bounds.center(), gpui::MouseButton::Right, gpui::Modifiers::none());
            cx.simulate_mouse_up(bounds.center(), gpui::MouseButton::Right, gpui::Modifiers::none());
            cx.run_until_parked();
            workbench.update(cx, |workbench, cx| {
                workbench.diagnostics.service.change_one("test", &resource, &[marker(1), marker(2)], false);
                cx.notify();
            });
            cx.simulate_keystrokes(keys);
            let text = cx.read_from_clipboard().and_then(|item| item.text()).unwrap();
            assert!(text.contains(copied) && !text.contains("bad 1\"") && !text.contains("declared 1"), "{selector} {keys}: {text}");
        }
    }

    /// The filter hides related information without renumbering what it keeps: the row copies its own message.
    #[gpui::test]
    fn a_filtered_related_information_row_copies_its_own_message(cx: &mut gpui::TestAppContext) {
        use crate::workbench::goto_symbol::tests::{open, run};
        let (workbench, cx, _, _) = open(cx, "problems-filtered-related", "one\n");
        workbench.update(cx, |workbench, cx| {
            let resource = workbench.editors.active().unwrap().document().uri_string();
            let related = |message: &str| json!({ "resource": { "scheme": "file", "path": "/w/other.ts" }, "message": message, "startLineNumber": 4, "startColumn": 2, "endLineNumber": 4, "endColumn": 5 });
            let marker = json!({ "severity": ERROR, "message": "bad", "startLineNumber": 1, "startColumn": 1, "endLineNumber": 1, "endColumn": 2, "relatedInformation": [related("first location"), related("declared here")] });
            workbench.diagnostics.service.change_one("test", &resource, &[marker], false);
            workbench.problems.text = "declared".into();
            cx.notify();
        });
        run(&workbench, cx, "workbench.actions.view.problems");
        cx.update(|window, cx| drop(window.draw(cx)));
        let bounds = cx.debug_bounds("problems-related-row").expect("the matching row is drawn");
        cx.simulate_mouse_down(bounds.center(), gpui::MouseButton::Right, gpui::Modifiers::none());
        cx.simulate_mouse_up(bounds.center(), gpui::MouseButton::Right, gpui::Modifiers::none());
        cx.run_until_parked();
        run(&workbench, cx, "problems.action.copyRelatedInformationMessage");
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).unwrap(), "declared here");
    }

    /// listWidget.ts `style`: the focused tree outlines its focused row, not the selected ones; abstractTree.ts draws
    /// the indent guides.
    #[gpui::test]
    fn the_focus_outline_follows_the_focused_row_apart_from_the_selection(cx: &mut gpui::TestAppContext) {
        use crate::workbench::goto_symbol::tests::{open, run};
        let (workbench, cx, _, _) = open(cx, "problems-focus", "one\ntwo\n");
        let resource = workbench.update(cx, |workbench, cx| {
            let resource = workbench.editors.active().unwrap().document().uri_string();
            let marker = |line: usize| json!({ "severity": ERROR, "message": format!("bad {line}"), "startLineNumber": line, "startColumn": 1, "endLineNumber": line, "endColumn": 2 });
            workbench.diagnostics.service.change_one("test", &resource, &[marker(1), marker(2)], false);
            cx.notify();
            resource
        });
        run(&workbench, cx, "workbench.actions.view.problems");
        cx.simulate_keystrokes("shift-down");
        workbench.update(cx, |workbench, cx| assert!(workbench.problems_selection_click(&Row::Marker(resource.clone(), 0), crate::workbench::explorer_actions::list_multi_select_key(), cx)));
        cx.run_until_parked();
        assert_eq!(workbench.read_with(cx, |workbench, _| workbench.problems.selection.clone()), [Row::Marker(resource.clone(), 1)]);
        let resource_row = cx.debug_bounds("problems-resource-row").unwrap();
        let outline = cx.debug_bounds("list-focus-outline").expect("the focused row's outline");
        assert_eq!(f32::from(outline.origin.y - resource_row.origin.y), 22., "the unselected first marker has the focus");
        assert!(cx.debug_bounds("tree-guide").is_some());
    }

    #[gpui::test]
    fn the_problems_draw_only_the_rows_in_view(cx: &mut gpui::TestAppContext) {
        use crate::workbench::goto_symbol::tests::{open, run};
        use crate::workbench::list_scroll::ListId;
        let (workbench, cx, _, _) = open(cx, "problems-rows-in-view", &"line\n".repeat(600));
        workbench.update(cx, |workbench, cx| {
            let resource = workbench.editors.active().unwrap().document().uri_string();
            let markers: Vec<Value> = (1..=600).map(|line| json!({ "severity": ERROR, "message": "bad", "startLineNumber": line, "startColumn": 1, "endLineNumber": line, "endColumn": 2 })).collect();
            workbench.diagnostics.service.change_one("test", &resource, &markers, false);
            cx.notify();
        });
        run(&workbench, cx, "workbench.actions.view.problems");
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| drop(window.draw(cx)));
        };
        draw(cx);
        assert!(cx.debug_bounds("problems-marker-0").is_some());
        assert!(cx.debug_bounds("problems-marker-599").is_none(), "a row far below the view is not drawn");

        workbench.update(cx, |workbench, cx| workbench.set_list_scroll(ListId::Scrollable("problems-tree"), gpui::point(0., 1e6), cx));
        draw(cx);
        let list = workbench.read_with(cx, |workbench, _| workbench.scrollable_handle("problems-tree").bounds());
        let last = cx.debug_bounds("problems-marker-599").expect("the last row is drawn");
        assert!(cx.debug_bounds("problems-marker-0").is_none(), "a row scrolled out of view is not drawn");
        assert_eq!(last.bottom(), list.bottom(), "the rows out of view keep their height");
    }

    /// The resource row's name after the twistie (tree.css: 8px indent, 16px wide, 6px after, moved 3px right),
    /// centered on its own line height, not one rounded to device pixels: Chromium's baseline, a device pixel lower.
    #[gpui::test]
    fn the_resource_name_sits_after_the_twistie_at_its_exact_line_height(cx: &mut gpui::TestAppContext) {
        use crate::workbench::goto_symbol::tests::{open, run};
        let (workbench, cx, _, _) = open(cx, "problems-name", "one\n");
        workbench.update(cx, |workbench, cx| {
            let resource = workbench.editors.active().unwrap().document().uri_string();
            let marker = json!({ "severity": ERROR, "message": "bad", "startLineNumber": 1, "startColumn": 1, "endLineNumber": 1, "endColumn": 2 });
            workbench.diagnostics.service.change_one("test", &resource, &[marker], false);
            cx.notify();
        });
        run(&workbench, cx, "workbench.actions.view.problems");
        let row = cx.debug_bounds("problems-resource-row").unwrap();
        let name = cx.debug_bounds("problems-resource-name").unwrap();
        assert_eq!(f32::from(name.origin.x - row.origin.x), 30.);
        assert_eq!(f32::from(name.origin.y - row.origin.y), 0.5);
        let badge = cx.debug_bounds("problems-resource-badge").unwrap();
        assert_eq!(f32::from(badge.origin.x - name.right()), 10.);
        assert_eq!(f32::from(badge.origin.y - row.origin.y), 3.);
        assert_eq!((f32::from(badge.size.width), f32::from(badge.size.height)), (19., 19.));
    }

    /// viewsService.ts `OpenViewAction`: Cmd+Shift+M opens and focuses Problems in a closed panel last on the Debug Console.
    #[gpui::test]
    fn problems_toggle_leaves_the_panel_on_problems(cx: &mut gpui::TestAppContext) {
        use std::path::Path;
        use std::sync::{Arc, Mutex};

        use crate::host_sync::HostSync;
        use crate::languages::Languages;
        use crate::theme::load_theme;
        use crate::workbench::Workbench;
        use config::workspace::Workspace;
        use exthost::scan::scan_extension;
        use storage::Storage;

        let app_root = Path::new(env!("VSCODE_SRC")).to_path_buf();
        let themes = scan_extension(&app_root.join("extensions/theme-defaults"), true).unwrap();
        let theme = load_theme(&[themes], "Dark Modern").unwrap();
        let dir = std::env::temp_dir().join(format!("code-gpui-problems-toggle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        let workspace = Workspace::open(dir.clone());
        let (workbench, cx) = cx.add_window_view(|_, cx| {
            let mut workbench = Workbench::new(theme, app_root.clone(), Some(workspace), Languages::new(&[]), crate::default_settings(), HostSync::new(std::sync::mpsc::channel().0), cx);
            workbench.load_keybindings(crate::keybindings::default_keybindings(&[]), dir.join("keybindings.json"));
            let storage = Arc::new(Mutex::new(Storage::in_memory()));
            workbench.restore_profile_state(storage.clone(), storage);
            workbench
        });
        workbench.update_in(cx, |workbench, window, cx| {
            drop(workbench.execute_command("debug.toggleReplIgnoreFocus", Vec::new(), window, cx));
        });
        cx.run_until_parked();
        workbench.update_in(cx, |workbench, _, _| assert!(workbench.panel_view_visible("workbench.panel.repl"), "the Debug Console opens first"));
        workbench.update(cx, |workbench, cx| workbench.close_debug_console(cx));
        cx.run_until_parked();
        cx.simulate_keystrokes(&crate::keybindings::primary_keys("shift-secondary-m"));
        cx.run_until_parked();
        workbench.update_in(cx, |workbench, window, _cx| {
            assert!(
                workbench.panel_view_visible(crate::workbench::problems_view::MARKERS_CONTAINER_ID),
                "the Problems view is visible"
            );
            assert_eq!(
                workbench.active_container_in(crate::workbench::layout::Part::Panel),
                Some(crate::workbench::problems_view::MARKERS_CONTAINER_ID),
                "the panel shows the Problems tab"
            );
            assert!(workbench.problems_focus.is_focused(window), "the markers tree takes focus");
        });
        // The next key of `port/fixtures/ui-steps/dnd-1.json`.
        cx.simulate_keystrokes(&crate::keybindings::primary_keys("secondary-alt-b"));
        cx.run_until_parked();
        workbench.read_with(cx, |workbench, _| assert!(workbench.panel_view_visible(crate::workbench::problems_view::MARKERS_CONTAINER_ID), "the panel stays on Problems"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
