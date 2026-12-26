//! markersViewActions.ts `QuickFixAction` with markersTreeViewer.ts `MarkersViewModel` and `MarkerViewModel`: a marker
//! row hovered for 300 ms, or selected, asks once for the quick fixes of its range and keeps them while its markers
//! stand; with fixes, the row shows the light bulb in place of the severity icon, and a click lists their titles.
//! Running one opens the marker's file and applies the fix.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{Bounds, Context, Pixels, Task, Window};
use serde_json::json;

use super::Workbench;
use super::code_actions::CodeActionSet;
use crate::commands::Outcome;
use crate::markers::Marker;
use crate::menus::MenuAction;


#[derive(Default)]
pub(super) struct ProblemsQuickFixes {
    /// `markersViewStates`: the markers asked for their fixes, by identity, as upstream keys them by `Marker.id`.
    markers: Vec<MarkerFixes>,
    /// `hoveredMarker` and its `hoverDelayer`.
    hovered: Option<Arc<Marker>>,
    hover: Option<Task<()>>,
    /// The marker whose fixes the menu lists.
    menu: Option<Arc<Marker>>,
    /// The `problems.quickFix.<index>` commands registered so far.
    commands: usize,
}

/// `MarkerViewModel`: `request` is its `codeActionsPromise`, asked once; `set` holds the fixes it found, if any.
struct MarkerFixes {
    marker: Arc<Marker>,
    request: Option<Task<()>>,
    set: Option<Rc<CodeActionSet>>,
}

impl Workbench {



    /// A marker waiting for its model gets its fixes once its model opens.
    pub(super) fn problems_quick_fix_model_opened(&mut self, cx: &mut Context<Self>) {
        let waiting: Vec<Arc<Marker>> = self.problems_quick_fixes.markers.iter().filter(|fixes| fixes.request.is_none()).map(|fixes| fixes.marker.clone()).collect();
        for marker in waiting {
            self.request_problems_quick_fixes(&marker, cx);
        }
    }

    /// markersView.ts `onDidChangeModel`: the markers of a changed resource are new ones, without fixes.
    pub(super) fn problems_quick_fix_markers_changed(&mut self, resources: &[String]) {
        let fixes = &mut self.problems_quick_fixes;
        let (dropped, kept): (Vec<MarkerFixes>, Vec<MarkerFixes>) = std::mem::take(&mut fixes.markers).into_iter().partition(|fixes| resources.contains(&fixes.marker.resource));
        fixes.markers = kept;
        if fixes.hovered.as_ref().is_some_and(|hovered| resources.contains(&hovered.resource)) {
            fixes.hovered = None;
        }
        for set in dropped.into_iter().filter_map(|fixes| fixes.set) {
            self.release_code_action_set(set);
        }
    }

    fn request_problems_quick_fixes(&mut self, marker: &Arc<Marker>, cx: &mut Context<Self>) {
        let Some(index) = self.problems_quick_fixes.markers.iter().position(|fixes| Arc::ptr_eq(&fixes.marker, marker) && fixes.request.is_none()) else { return };
        let Some(editor) = self.editors.all_editors().find(|editor| editor.document().uri_string() == marker.resource) else { return };
        let request = self.request_marker_quick_fixes(editor, marker);
        let marker = marker.clone();
        self.problems_quick_fixes.markers[index].request = Some(cx.spawn(async move |workbench, cx| {
            let set = request.await;
            let _ = workbench.update(cx, |workbench, cx| {
                let fixes = workbench.problems_quick_fixes.markers.iter_mut().find(|fixes| Arc::ptr_eq(&fixes.marker, &marker));
                match fixes {
                    Some(fixes) if !set.valid.is_empty() => fixes.set = Some(Rc::new(set)),
                    _ => workbench.release_code_action_set(Rc::new(set)),
                }
                cx.notify();
            });
        }));
    }




}
