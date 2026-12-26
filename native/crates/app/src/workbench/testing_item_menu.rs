//! testExplorerActions.ts's `MenuId.TestItem` actions and testingExplorerView.ts `onContextMenu` with
//! `getActionableElementActions`: a test row's context menu.


use gpui::{Bounds, Context, Pixels, Task, Window};
use serde_json::{Value, json};

use super::Workbench;
use crate::commands::Outcome;
use crate::contextkey::Expr;
use crate::main_thread_quick_open::Owner;
use crate::menus::{Entry, MenuId, MenuItem, Toggled, menu_group_actions};
use crate::quick_input::{Entry as PickEntry, Item, Kind, QuickInput};
use crate::testing::{GROUP_COVERAGE, GROUP_DEBUG, GROUP_RUN, Profile, ResultState, parent_id};

/// marshallingIds.ts `MarshalledId.TestItemContext`.
const TEST_ITEM_CONTEXT_MID: u64 = 16;
/// testTypes.ts `TestRunProfileBitset.HasNonDefaultProfile`.
pub(super) const HAS_NON_DEFAULT_PROFILE: u64 = 1 << 4;
const EXCLUDED_KEY: &str = "excludedTestItems";


/// testingContextKeys.ts `testResultStateToContextValues`.
pub(super) fn result_state_context(state: ResultState) -> &'static str {
    match state {
        ResultState::Unset => "unset",
        ResultState::Queued => "queued",
        ResultState::Running => "running",
        ResultState::Passed => "passed",
        ResultState::Failed => "failed",
        ResultState::Skipped => "skipped",
        ResultState::Errored => "errored",
    }
}

impl Workbench {

    /// testExplorerActions.ts's `MenuId.TestItem` registrations, then the `testing/item/context` contributions.
    pub(super) fn test_item_menus(&self) -> Vec<MenuItem> {
        let mut items = Vec::new();
        let mut add = |id: &str, title: &str, group: &str, order: f64, when: &str, precondition: Option<&str>, toggled: Option<Toggled>| {
            let entry = Entry::Command { id: id.to_owned(), precondition: precondition.and_then(Expr::deserialize), toggled, alt: None };
            items.push(MenuItem { menu: MenuId::TestItem, entry, title: title.to_owned(), group: group.to_owned(), order, when: Expr::deserialize(when) });
        };
        // `ActionOrder`: Run 11, Debug 12, Coverage 13, RunContinuous 14, RunUsing 15, GoToTest 20.
        for group in ["inline", "builtin@1"] {
            add("testing.run", &crate::nls::localize_key(Some("vs/workbench/contrib/testing/browser/testExplorerActions#run test"), "Run Test"), group, 11., "testing.hasRunnableTests", None, None);
            add("testing.debug", &crate::nls::localize_key(Some("vs/workbench/contrib/testing/browser/testExplorerActions#debug test"), "Debug Test"), group, 12., "testing.hasDebuggableTests", None, None);
            add("testing.coverage", &crate::nls::localize_key(Some("vs/workbench/contrib/testing/browser/testExplorerActions#run with cover test"), "Run Test with Coverage"), group, 13., "testing.hasCoverableTests", None, None);
            let off = Toggled { condition: Expr::deserialize("testing.isContinuousModeOn").expect("a valid expression"), title: Some(crate::nls::localize_key(Some("vs/workbench/contrib/testing/browser/testExplorerActions#testing.toggleContinuousRunOff"), "Turn off Continuous Run").into_owned()), icon: None };
            add("testing.toggleContinuousRunForTest", &crate::nls::localize_key(Some("vs/workbench/contrib/testing/browser/testExplorerActions#testing.toggleContinuousRunOn"), "Turn on Continuous Run"), group, f64::from(i32::MAX), "testing.supportsContinuousRun", Some("testing.isContinuousModeOn || !testing.isParentRunningContinuously"), Some(off));
        }
        add("testing.continuousRunUsingForTest", &crate::nls::localize_key(Some("vs/workbench/contrib/testing/browser/testExplorerActions#testing.startContinuousRunUsing"), "Start Continuous Run Using..."), "builtin@2", 14., "testing.supportsContinuousRun && !testing.isContinuousModeOn", None, None);
        add("testing.runUsing", &crate::nls::localize_key(Some("vs/workbench/contrib/testing/browser/testExplorerActions#testing.runUsing"), "Execute Using Profile..."), "builtin@2", 15., "testing.hasNonDefaultProfile", None, None);
        add("testing.editFocusedTest", &crate::nls::localize_key(Some("vs/workbench/contrib/testing/browser/testExplorerActions#testing.editFocusedTest"), "Go to Test"), "builtin@1", 20., "testing.testItemHasUri", None, None);
        add("testing.hideTest", &crate::nls::localize_key(Some("vs/workbench/contrib/testing/browser/testExplorerActions#hideTest"), "Hide Test"), "builtin@2", 0., "testing.testItemIsHidden == false", None, None);
        add("testing.unhideTest", &crate::nls::localize_key(Some("vs/workbench/contrib/testing/browser/testExplorerActions#unhideTest"), "Unhide Test"), "", 21., "testing.testItemIsHidden == true", None, None);
        items.extend(self.menus.iter().filter(|item| item.menu == MenuId::TestItem).cloned());
        items
    }

    /// `getActionableElementActions`'s overlay over the workbench's keys, with testProfileService.ts's global
    /// `testing.hasNonDefaultProfile`.
    pub(super) fn test_item_context(&self, id: &str, window: &Window) -> crate::contextkey::KeyContext {
        let mut context = self.key_context(window);
        let testing = &self.testing;
        let Some(test) = testing.collection.items.get(id) else { return context };
        let controller = test.controller_id();
        let mut all = 0;
        for profile in &testing.profiles {
            all |= if all & profile.group != 0 { HAS_NON_DEFAULT_PROFILE } else { profile.group };
        }
        let capabilities = self.test_capabilities(id);
        let supports_continuous = testing.profiles.iter().any(|profile| profile.controller_id == controller && profile.supports_continuous_run && profile.can_run(test));
        let refreshable = testing.controllers.get(controller).is_some_and(|controller| controller.capabilities & 2 != 0);
        let state = result_state_context(testing.state_of(id).unwrap_or_default());
        for (key, value) in [
            ("testing.hasNonDefaultProfile", json!(all & HAS_NON_DEFAULT_PROFILE != 0)),
            ("testId", json!(id.rsplit('\0').next())),
            ("controllerId", json!(controller)),
            ("testing.testItemHasUri", json!(!test.item["uri"].is_null())),
            ("testing.hasRunnableTests", json!(capabilities & GROUP_RUN != 0)),
            ("testing.hasDebuggableTests", json!(capabilities & GROUP_DEBUG != 0)),
            ("testing.hasCoverableTests", json!(capabilities & GROUP_COVERAGE != 0)),
            ("view", json!("workbench.view.testing")),
            ("testing.canRefresh", json!(refreshable && id == controller)),
            ("testing.testItemIsHidden", json!(testing.excluded.iter().any(|excluded| excluded == id))),
            ("testing.isContinuousModeOn", json!(supports_continuous && testing.is_continuous_for(id))),
            ("testing.isParentRunningContinuously", json!(supports_continuous && testing.is_continuous_for_a_parent_of(id))),
            ("testing.supportsContinuousRun", json!(supports_continuous)),
            ("testResultOutdated", json!(testing.is_retired(id))),
            ("testResultState", json!(state)),
        ] {
            context.insert(key.to_owned(), value);
        }
        context
    }


    /// testProfileService.ts `capabilitiesForTest` without its continuous run bit.
    pub(super) fn test_capabilities(&self, id: &str) -> u64 {
        let Some(test) = self.testing.collection.items.get(id) else { return 0 };
        let mut capabilities = 0;
        for profile in &self.testing.profiles {
            if profile.controller_id == test.controller_id() && profile.can_run(test) {
                capabilities |= if capabilities & profile.group != 0 { HAS_NON_DEFAULT_PROFILE } else { profile.group };
            }
        }
        capabilities
    }


    pub(super) fn restore_test_exclusions(&mut self) {
        let stored = self.workspace_storage.lock().unwrap().get(EXCLUDED_KEY).and_then(|raw| serde_json::from_str(raw).ok());
        self.testing.excluded = stored.unwrap_or_default();
    }

    /// `TestItemTreeElement.toJSON`, which the host revives as the `TestItem`.
    pub(super) fn test_item_arg(&self, id: &str) -> Value {
        let Some(mut ancestor) = parent_id(id) else { return json!({ "controllerId": id }) };
        let mut chain = vec![id];
        while let Some(next) = parent_id(ancestor) {
            chain.push(ancestor);
            ancestor = next;
        }
        let items = &self.testing.collection.items;
        let tests: Vec<Value> = chain.into_iter().rev().filter_map(|id| items.get(id)).map(|test| json!({ "expand": test.expand as u8, "item": test.item })).collect();
        json!({ "$mid": TEST_ITEM_CONTEXT_MID, "tests": tests })
    }

    /// testingExplorerView.ts `onContextMenu`: `MenuId.TestItem` but its `inline` group.
    pub(super) fn show_test_item_menu(&mut self, id: &str, anchor: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let context = self.test_item_context(id, window);
        let actions = menu_group_actions(&self.test_item_menus(), MenuId::TestItem, &context, |group| group != "inline");
        let args = vec![self.test_item_arg(id)];
        self.show_context_menu_actions(actions, &context, anchor, args, window, cx);
    }

}

#[cfg(test)]
mod tests;
