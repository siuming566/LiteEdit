//! scmHistoryViewPane.ts `HistoryItemRefPicker`: the Graph view's multi-select pick of All, Auto or the provider's
//! refs by category, which sets the repository's history items filter.

use gpui::{Context, Window};
use serde_json::{Value, json};

use super::RefsFilter;
use crate::commands::Outcome;
use crate::main_thread_quick_open::Owner;
use crate::quick_input::{Entry, Event, Item, Kind, QuickInput};
use crate::scm_history::HistoryItemRef;
use crate::workbench::Workbench;

const ALL: i64 = 0;
const AUTO: i64 = 1;

/// The open picker's refs (handle 2 is the first) and its selection before the last change.
pub struct RefPicker {
    refs: Vec<HistoryItemRef>,
    selected: Vec<i64>,
}

impl Workbench {


    pub fn graph_ref_picker_event(&mut self, id: i64, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Owner::GraphRefs(picker)) = self.quick_inputs.owner_mut(id) else { return };
        match event {
            Event::ChangeSelection(handles) => {
                let ids = |handle: i64| match handle {
                    ALL => "all".to_owned(),
                    AUTO => "auto".to_owned(),
                    handle => picker.refs[handle as usize - 2].id.clone(),
                };
                let selection = exclusive_selection(&picker.selected, &handles, ids);
                picker.selected = selection.clone();
                if selection != handles
                    && let Some(input) = self.quick_inputs.get_mut(id)
                {
                    input.set_selected_items(&selection);
                }
            }
            Event::Accept(_) => {
                let filter = accepted_filter(&picker.selected, &picker.refs);
                self.hide_quick_input_by_id(id, window, cx);
                if let Some(filter) = filter {
                    self.set_scm_graph_filter(filter, cx);
                }
            }
            Event::Hide => self.quick_inputs.remove(id),
            _ => {}
        }
    }
}


/// The picker's `onDidChangeSelection`: an added All or Auto (the first added by id) is the only selection, any
/// other added ref unchecks All and Auto.
pub(super) fn exclusive_selection(previous: &[i64], now: &[i64], id: impl Fn(i64) -> String) -> Vec<i64> {
    let first_added = now.iter().copied().filter(|handle| !previous.contains(handle)).min_by_key(|handle| id(*handle));
    match first_added {
        None => now.to_vec(),
        Some(handle @ (ALL | AUTO)) => vec![handle],
        Some(_) => now.iter().copied().filter(|handle| *handle != ALL && *handle != AUTO).collect(),
    }
}

/// `onDidAccept`: nothing picked keeps the filter.
pub(super) fn accepted_filter(selected: &[i64], refs: &[HistoryItemRef]) -> Option<RefsFilter> {
    match selected {
        [] => None,
        [ALL] => Some(RefsFilter::All),
        [AUTO] => Some(RefsFilter::Auto),
        handles => Some(RefsFilter::Refs(handles.iter().filter(|handle| **handle > AUTO).map(|handle| refs[*handle as usize - 2].id.clone()).collect())),
    }
}
