//! The Output view (outputView.ts `OutputViewPane` with output.contribution.ts): the active output channel's text in
//! a read-only editor.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use gpui::{Bounds, Context, Div, FocusHandle, MouseButton, MouseDownEvent, Pixels, Task, Window, canvas, div, prelude::*, px};
use serde_json::{Value, json};

use super::Workbench;
use super::panel::PanelView;
use super::bulk_text_edits::document_end;
use super::input_box_view::{InputId, InputView};
use super::view_filter::ViewFilter;
use crate::editor::decoration_types::{Stickiness, TextDecoration};
use crate::editor::{EditReason, OpenEditor, PANEL_GROUP, TextDocument};
use crate::input_box::InputBox;
use crate::main_thread_status_bar::{StatusEntry, set_or_update_entry};
use crate::output::filter::parse_log_entries;
use crate::output::{Content, OUTPUT_SCHEME};

#[cfg(test)]
mod tests;

/// output.ts `OUTPUT_VIEW_ID`.
pub const OUTPUT_VIEW_ID: &str = "workbench.panel.output";
/// findDecorations.ts `_FIND_MATCH_DECORATION`, the include pattern matches of the filter.
pub(super) const FILTER_MATCH_DECORATION: &str = "findMatch";

/// outputChannelModel.ts `FileContentProvider` polls its file every 500 ms (`ThrottledDelayer(500)`).
const POLL_INTERVAL: Duration = Duration::from_millis(500);

pub struct OutputView {
    /// A task reads the shown channel's file while the view is visible.
    polling: bool,
    /// The channel `$setVisibleChannel` last told the host about.
    visible_channel_sent: Option<String>,
    /// `outputView.scrollLock`: the view stops following the end of the text.
    pub(super) scroll_lock: bool,
    pub(super) filter: InputBox,
    pub(super) filter_view: InputView,
    pub(super) filter_focus: FocusHandle,
    /// The filter text applies 300 ms after the last edit.
    pub(super) filtering: Option<Task<()>>,
    /// The channels with a `workbench.action.output.show.<id>` command.
    pub(super) channel_commands: Vec<String>,
    /// Where the title's dropdowns last painted, to anchor their menus.
    channel_menu_bounds: Rc<Cell<Bounds<Pixels>>>,
    filter_menu_bounds: Rc<Cell<Bounds<Pixels>>>,
    level_menu_bounds: Rc<Cell<Bounds<Pixels>>>,
    more_menu_bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl OutputView {
    pub fn new(cx: &mut gpui::App) -> Self {
        OutputView {
            polling: false,
            visible_channel_sent: None,
            scroll_lock: false,
            filter: InputBox::default(),
            filter_view: InputView::default(),
            filter_focus: cx.focus_handle(),
            filtering: None,
            channel_commands: Vec::new(),
            channel_menu_bounds: Rc::default(),
            filter_menu_bounds: Rc::default(),
            level_menu_bounds: Rc::default(),
            more_menu_bounds: Rc::default(),
        }
    }
}

impl Workbench {
    /// The Output view's code editor, in the panel's group, once a channel was shown.
    pub(super) fn output_editor(&self) -> Option<&OpenEditor> {
        let (editors, _) = self.editors.group_tabs(PANEL_GROUP);
        let in_panel = self.editors.id == PANEL_GROUP || self.editors.group(PANEL_GROUP).is_some();
        editors.first().filter(|editor| in_panel && editor.document().scheme == OUTPUT_SCHEME)
    }

    /// `isViewVisible(OUTPUT_VIEW_ID)`: the panel shows the Output view.
    /// The Output view's editor is the active one, so the links contribution follows its text.
    fn output_editor_active(&self) -> bool {
        self.editors.active().is_some_and(|editor| editor.document().scheme == OUTPUT_SCHEME)
    }

    fn output_links_reset(&mut self, cx: &mut Context<Self>) {
        if self.output_editor_active() {
            self.links_model_changed(cx);
        }
    }

    pub(crate) fn output_view_visible(&self) -> bool {
        self.panel_view_visible(OUTPUT_VIEW_ID)
    }

    /// The Output view's editor has focus.
    pub(super) fn output_focused(&self, window: &Window) -> bool {
        self.output_view_visible() && self.editors.id == PANEL_GROUP && self.editor_focus.is_focused(window)
    }



    /// `viewsService.openView(OUTPUT_VIEW_ID, focus)`: shows the active channel (`OutputViewPane.showChannel`).
    pub(super) fn open_output_view(&mut self, focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.output.active.clone() else { return };
        self.show_output_channel(&id, !focus, window, cx);
    }

    /// `OutputService.showChannel`: the channel becomes the active one and the view opens with its text.
    pub fn show_output_channel(&mut self, id: &str, preserve_focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.output_document(id) else { return };
        let path = Path::new(id);
        self.output.active = Some(id.to_owned());
        self.editors.ensure_panel_group();
        self.with_group(PANEL_GROUP, |workbench| match workbench.editors.editors.first() {
            Some(editor) if editor.document().path == path => workbench.editors.activate(0),
            Some(_) => workbench.editors.replace(0, document),
            None => workbench.editors.open(document, false),
        });
        self.filter_output(id);
        self.reveal_output_end();
        self.open_panel_view(OUTPUT_VIEW_ID, cx);
        match preserve_focus {
            true => self.editors_changed(cx),
            false => self.focus_group(PANEL_GROUP, window, cx),
        }
        self.sync_visible_output_channel();
        self.start_output_poll(cx);
    }

    /// `openActiveOutput`, `workbench.action.openLogFile`: `editorService.openEditor({ resource: channel.uri, options:
    /// { pinned: true } })`, a read-only text editor in the editor groups sharing the Output view's model.
    pub(super) fn open_output_resource(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.output_document(id) else { return };
        let path = Path::new(id);
        self.leave_panel_group();
        self.leave_locked_group(OUTPUT_SCHEME, path);
        match self.editors.editors.iter().position(|editor| editor.document().is(OUTPUT_SCHEME, path)) {
            Some(index) => {
                self.editors.activate(index);
                self.editors.pin(index);
            }
            None => self.editors.open(document, false),
        }
        window.focus(&self.editor_focus, cx);
        self.editors_changed(cx);
        self.start_output_poll(cx);
    }

    /// `OutputChannel.uri`'s document; an open model of it is shared by the new editor, so the channel is read only
    /// when there is none (`loadModel`).
    fn output_document(&mut self, id: &str) -> Option<TextDocument> {
        let path = Path::new(id);
        let loaded = self.editors.model(OUTPUT_SCHEME, path).is_some();
        let channel = self.output.channel_mut(id)?;
        let text = if loaded { String::new() } else { channel.read_all() };
        let language = channel.language().to_owned();
        Some(TextDocument::from_text(OUTPUT_SCHEME, path, &text, "utf8".into(), Some(&language), &self.languages, &self.settings.lock().unwrap()))
    }


    /// `_showChannelQuietly`: the prominent `$(output)` entry, at the right end before the notifications bell.
    // shortcut: the entry stays on the right when the bell is on the left; upgrade when status entries take a location.

    /// `viewsService.closeView(OUTPUT_VIEW_ID)`.
    pub(crate) fn close_output_view(&mut self, cx: &mut Context<Self>) {
        self.close_panel_view(OUTPUT_VIEW_ID, cx);
        self.sync_visible_output_channel();
    }

    /// Channels were registered or removed: a removed shown channel gives way to the active one
    /// (outputServices.ts `onDidRemoveChannel`).
    pub(crate) fn output_channels_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_output_channel_commands();
        let Some(editor) = self.output_editor() else { return };
        let shown = editor.document().path.to_string_lossy().into_owned();
        if self.output.channel(&shown).is_some() {
            return;
        }
        match self.output.active.clone() {
            Some(active) if self.output_view_visible() => self.show_output_channel(&active, true, window, cx),
            _ => self.close_output_view(cx),
        }
    }

    /// `IOutputChannel.update`: an append reads what the file gained; a clear or a replace restarts the text at
    /// `till`, or at what was read without it.
    pub(crate) fn update_output_channel(&mut self, id: &str, mode: u64, till: Option<u64>, cx: &mut Context<Self>) {
        let loaded = self.editors.model(OUTPUT_SCHEME, Path::new(id)).is_some();
        let Some(channel) = self.output.channel_mut(id) else { return };
        if mode != 1 {
            channel.reset(till);
        }
        if !loaded {
            return;
        }
        // OutputChannelUpdateMode: 1 Append, 2 Replace, 3 Clear.
        let content = match mode {
            1 => channel.read_appended(),
            2 => Content::Reset(channel.read_all()),
            _ => Content::Reset(String::new()),
        };
        self.apply_output_content(id, content, cx);
    }

    fn output_editor_shows(&self, id: &str) -> bool {
        self.output_editor().is_some_and(|editor| editor.document().path == Path::new(id))
    }

    fn apply_output_content(&mut self, id: &str, content: Content, cx: &mut Context<Self>) {
        let path = Path::new(id);
        match content {
            Content::Append(text) if text.is_empty() => return,
            Content::Append(text) => {
                let model = self.editors.model_mut(OUTPUT_SCHEME, path).expect("the output editor shows the channel");
                let end = document_end(&model.document().lines);
                let change = model.execute_edits(vec![(end, end, text, false)], None, EditReason::ApplyEdits);
                model.mark_saved();
                if let Some(change) = change {
                    self.model_content_changed(Some(change), crate::workbench::model_events::Cursor::model_change(), cx);
                }
            }
            Content::Reset(text) => {
                self.replace_model_text(OUTPUT_SCHEME, path, text, true, cx);
                self.output_links_reset(cx);
            }
        }
        if self.output_editor_shows(id) {
            self.filter_output(id);
            if !self.output_view.scroll_lock {
                self.reveal_output_end();
            }
        }
        cx.notify();
    }

    /// `FilterController.filter` on `filters.onDidChange`.
    pub(super) fn output_filters_changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(id) = self.output.active.clone().filter(|id| self.output_editor_shows(id)) else { return };
        self.filter_output(&id);
        if !self.output_view.scroll_lock {
            self.reveal_output_end();
        }
    }

    /// `FilterController.filter`: the lines the filters hide are the Output view editor's hidden areas.
    fn filter_output(&mut self, id: &str) {
        self.with_group(PANEL_GROUP, |workbench| {
            let filters = &workbench.output.filters;
            let filtered = !filters.include.is_empty() || !filters.exclude.is_empty() || filters.more_filters(Some(id));
            let editor = &mut workbench.editors.editors[0];
            let (hidden, matches) = match filtered {
                true => {
                    let lines = &editor.document().lines;
                    filters.compute(lines, &parse_log_entries(lines), id)
                }
                false => Default::default(),
            };
            editor.folding.set_hidden_areas(hidden);
            // findDecorations.ts `_FIND_MATCH_DECORATION`: `NeverGrowsWhenTypingAtEdges`.
            let decorations = matches.into_iter().map(|range| TextDecoration { stickiness: Stickiness::NeverGrowsWhenTypingAtEdges, ..TextDecoration::new(FILTER_MATCH_DECORATION, range.start, range.end) }).collect();
            editor.replace_decorations(FILTER_MATCH_DECORATION, decorations);
        });
    }






    /// `OutputViewPane.onDidChangeContent`: the view follows the end of the text.
    fn reveal_output_end(&mut self) {
        if self.output_editor().is_none() {
            return;
        }
        self.with_group(PANEL_GROUP, |workbench| {
            let viewport = workbench.editors.viewport;
            let editor = &mut workbench.editors.editors[0];
            let end = document_end(&editor.document().lines);
            editor.reveal_range(end, end, crate::editor::VerticalReveal::Simple, viewport);
        });
    }

    fn start_output_poll(&mut self, cx: &mut Context<Self>) {
        if self.output_view.polling {
            return;
        }
        self.output_view.polling = true;
        cx.spawn(async move |workbench, cx| {
            loop {
                cx.background_executor().timer(POLL_INTERVAL).await;
                let visible = workbench.update(cx, |workbench, cx| workbench.poll_output(cx));
                if !matches!(visible, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// One `FileContentProvider.doWatch` of the channels with a model: the one the visible view shows and those of
    /// editors in the editor groups; false once there is none, which ends the poll.
    fn poll_output(&mut self, cx: &mut Context<Self>) -> bool {
        self.sync_visible_output_channel();
        let mut ids = Vec::new();
        for group in self.editors.group_ids_mru() {
            let (editors, _) = self.editors.group_tabs(group);
            ids.extend(editors.iter().filter(|editor| editor.document().scheme == OUTPUT_SCHEME).map(|editor| editor.document().path.to_string_lossy().into_owned()));
        }
        if let Some(active) = self.output.active.clone().filter(|id| self.output_view_visible() && self.output_editor_shows(id)) {
            ids.push(active);
        }
        if ids.is_empty() && !self.output_view_visible() {
            self.output_view.polling = false;
            return false;
        }
        ids.sort();
        ids.dedup();
        for id in ids {
            let Some(channel) = self.output.channel_mut(&id) else { continue };
            let content = channel.read_appended();
            self.apply_output_content(&id, content, cx);
        }
        true
    }

    /// mainThreadOutputService.ts `setVisibleChannel`: the host flushes a visible channel on every write.
    fn sync_visible_output_channel(&mut self) {
        let visible = self.output.active.clone().filter(|_| self.output_view_visible());
        if visible == self.output_view.visible_channel_sent {
            return;
        }
        self.host.send("ExtHostOutputService", "$setVisibleChannel", vec![visible.clone().map_or(Value::Null, |id| json!(id))]);
        self.output_view.visible_channel_sent = visible;
    }
}

/// Records where its parent painted.
pub(super) fn bounds_tracker(bounds: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    canvas(move |painted, _, _| bounds.set(painted), |_, _, _, _| {}).absolute().size_full()
}
