//! testingExplorerView.ts `getRunGroupDropdown`: the view title's run and debug dropdowns, with the profile pickers
//! of testingConfigurationUi.ts and testProfileService.ts's default profiles the user picks.

use gpui::{Bounds, Context, Pixels, Task, Window};
use serde_json::{Map, Value, json};

use super::Workbench;
use crate::commands::Outcome;
use crate::main_thread_quick_open::Owner;
use crate::menus::{MenuAction, MenuId, menu_actions};
use crate::quick_input::{Entry, Item, Kind, QuickInput};
use crate::testing::{GROUP_COVERAGE, GROUP_DEBUG, GROUP_RUN, Profile};




fn group_context(group: u64) -> Option<&'static str> {
    match group {
        GROUP_RUN => Some("run"),
        GROUP_DEBUG => Some("debug"),
        GROUP_COVERAGE => Some("coverage"),
        _ => None,
    }
}

impl super::testing_service::TestingService {
    /// `all()`: the profiles of each controller in the order they were published, sorted as `sorter`: defaults
    /// first, then by label.
    fn profiles_by_controller(&self) -> Vec<Vec<Profile>> {
        let mut controllers: Vec<Vec<Profile>> = Vec::new();
        for profile in &self.profiles {
            match controllers.iter_mut().find(|profiles| profiles[0].controller_id == profile.controller_id) {
                Some(profiles) => profiles.push(profile.clone()),
                None => controllers.push(vec![profile.clone()]),
            }
        }
        for profiles in &mut controllers {
            profiles.sort_by(|a, b| b.is_default.cmp(&a.is_default).then_with(|| crate::command_palette::locale_compare(&a.label, &b.label)));
        }
        controllers
    }

    /// `getGroupDefaultProfiles`: the group's default profiles, else its first one.
    fn group_default_profiles(&self, group: u64) -> Vec<Profile> {
        let all: Vec<Profile> = self.profiles_by_controller().into_iter().flatten().collect();
        let defaults: Vec<Profile> = all.iter().filter(|profile| profile.group == group && profile.is_default).cloned().collect();
        if !defaults.is_empty() {
            return defaults;
        }
        all.into_iter().filter(|profile| profile.group == group).take(1).collect()
    }

    pub(super) fn group_profile_count(&self, group: u64) -> usize {
        self.profiles.iter().filter(|profile| profile.group == group).count()
    }

}

impl Workbench {



    /// `getTestConfigGroupActions`: each controller's profiles of the group under its disabled label, then the
    /// `testing/profiles/context` actions, then Select Default Profile and Configure Test Profiles.
    pub(super) fn show_run_group_dropdown(&mut self, group: u64, anchor: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let defaults = self.testing.group_default_profiles(group);
        let mut profile_actions = Vec::new();
        let mut participating = 0;
        let mut has_configurable = false;
        for controller in self.testing.profiles_by_controller() {
            let in_group: Vec<Profile> = controller.into_iter().filter(|profile| profile.group == group).collect();
            let Some(first) = in_group.first() else { continue };
            let label = self.testing.controllers.get(&first.controller_id).map(|controller| controller.label.clone()).unwrap_or_default();
            profile_actions.push(MenuAction::Command { id: String::new(), title: label.into(), enabled: false, checked: false, alt: None });
            for profile in in_group {
                has_configurable |= profile.has_configuration_handler;
                participating += 1;
                let is_default = defaults.iter().any(|default| default.controller_id == profile.controller_id && default.profile_id == profile.profile_id);
                let title = if is_default { crate::nls::localize_args("vs/workbench/contrib/testing/browser/testingExplorerView#defaultTestProfile", "{0} (Default)", &[&profile.label]) } else { profile.label.clone() };
                // The menu runs commands: one per profile stands in for the dropdown's plain actions.
                let id = format!("_testing.runUsingProfile.{}.{}", profile.controller_id, profile.profile_id);
                self.commands.unregister(&id);
                self.commands.register(id.clone(), move |workbench, _, window, cx| {
                    workbench.run_tests_with_profile(&profile, window, cx);
                    Outcome::done()
                });
                profile_actions.push(MenuAction::Command { id, title: title.into(), enabled: true, checked: false, alt: None });
            }
        }
        let mut context = self.key_context(window);
        if let Some(name) = group_context(group) {
            context.insert("testing.profile.context.group".into(), json!(name));
        }
        let menu = menu_actions(&self.menus, MenuId::TestProfilesContext, &context);
        let mut post_actions = Vec::new();
        if participating > 1 {
            post_actions.push(self.group_command_action("testing.selectDefaultTestProfiles", &crate::nls::localize_key(Some("vs/workbench/contrib/testing/browser/testingExplorerView#selectDefaultConfigs"), "Select Default Profile"), group));
        }
        if has_configurable {
            post_actions.push(self.group_command_action("testing.configureProfile", &crate::nls::localize_key(Some("vs/workbench/contrib/testing/browser/testingExplorerView#configureTestProfiles"), "Configure Test Profiles"), group));
        }
        let mut actions = Vec::new();
        for part in [profile_actions, menu, post_actions] {
            if part.is_empty() {
                continue;
            }
            if !actions.is_empty() {
                actions.push(MenuAction::Separator);
            }
            actions.extend(part);
        }
        self.show_context_menu_actions(actions, &context, anchor, Vec::new(), window, cx);
    }

    /// An action running `command` with the group as its argument.
    fn group_command_action(&mut self, command: &'static str, title: &str, group: u64) -> MenuAction {
        let id = format!("_{command}.{group}");
        self.commands.unregister(&id);
        self.commands.register(id.clone(), move |workbench, _, window, cx| workbench.execute_command(command, vec![json!(group)], window, cx));
        MenuAction::Command { id, title: title.into(), enabled: true, checked: false, alt: None }
    }

    /// A dropdown profile's run: `getTreeIncludeExclude(profile)` over the roots the profile can run.
    fn run_tests_with_profile(&mut self, profile: &Profile, window: &mut Window, cx: &mut Context<Self>) {
        let roots: Vec<String> = self.testing.collection.roots.iter().filter(|root| **root == profile.controller_id).cloned().collect();
        let (include, exclude) = self.testing_include_exclude(profile.group, Some(&roots));
        let request = json!({ "exclude": exclude, "group": profile.group, "targets": [{ "profileId": profile.profile_id, "controllerId": profile.controller_id, "testIds": include }] });
        self.run_resolved_tests(request, window, cx);
    }
}

#[cfg(test)]
mod tests;
