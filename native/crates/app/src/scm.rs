//! The SCM model of mainThreadSCM.ts (`MainThreadSCMProvider`, `MainThreadSCMResourceGroup`,
//! `MainThreadSCMResource`) and the input of scmService.ts, built from the extension host's calls. The view is
//! `workbench/scm_view.rs`.

use serde_json::Value;

/// A source control (`ISCMProvider` with its `ISCMRepository` input).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Provider {
    pub handle: u64,
    pub id: String,
    pub label: String,
    /// `parentHandle`: the repository this one nests under (`parentId`).
    pub parent: Option<u64>,
    /// `iconPath` when it is a `ThemeIcon`: its codicon id.
    pub icon: Option<String>,
    /// `rootUri` as `UriComponents`.
    pub root_uri: Value,
    pub input: Input,
    /// `SCMProviderFeatures`, merged as `$updateSourceControl` sends them.
    pub count: Option<u64>,
    pub commit_template: Option<String>,
    pub accept_input_command: Option<Value>,
    pub action_button: Option<Value>,
    pub status_bar_commands: Vec<Value>,
    pub context_value: Option<String>,
    pub has_quick_diff_provider: bool,
    pub has_secondary_quick_diff_provider: bool,
    pub quick_diff_label: Option<String>,
    pub secondary_quick_diff_label: Option<String>,
    pub has_history_provider: bool,
    pub has_artifact_provider: bool,
    pub groups: Vec<Group>,
    /// `$onDidChangeHistoryProviderCurrentHistoryItemRefs`: the current, remote and base refs.
    pub history_item_ref: Option<Value>,
    pub history_item_remote_ref: Option<Value>,
    pub history_item_base_ref: Option<Value>,
}

/// `ISCMInput`.
#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    pub value: String,
    pub placeholder: String,
    pub enabled: bool,
    pub visible: bool,
    /// `$showValidationMessage`: the message (string or markdown value) and `InputValidationType` (0 error, 1 warning, 2 information).
    pub validation: Option<(String, u64)>,
    pub validation_provider: bool,
}

impl Default for Input {
    fn default() -> Self {
        Input { value: String::new(), placeholder: String::new(), enabled: true, visible: true, validation: None, validation_provider: false }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub handle: u64,
    pub id: String,
    pub label: String,
    pub hide_when_empty: bool,
    pub context_value: Option<String>,
    pub resources: Vec<Resource>,
    /// Names the current `resources`: it is new for each group and after each change to them, and never repeats, so a
    /// view can reuse what it derived from the resources while it stays the same.
    pub revision: u64,
}


/// `SCMRawResource`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resource {
    pub handle: u64,
    pub uri: Value,
    /// The light and dark icons: a `ThemeIcon` (`{id}`) or a `UriComponents`.
    pub icons: [Value; 2],
    pub tooltip: String,
    pub strike_through: bool,
    pub faded: bool,
    pub context_value: Option<String>,
    pub command: Option<Value>,
    pub multi_diff_original: Option<Value>,
    pub multi_diff_modified: Option<Value>,
}

/// `SCMArtifactGroupDto` (artifact.ts `ISCMArtifactGroup`).
#[derive(Clone, Debug, PartialEq)]
pub struct ArtifactGroup {
    pub id: String,
    pub name: String,
    /// The icon when it is a `ThemeIcon`: its codicon id; the view draws no other icon.
    pub icon: Option<String>,
    pub supports_folders: bool,
    pub dto: Value,
}

/// `SCMArtifactDto` (artifact.ts `ISCMArtifact`); the DTOs are the arguments their menu actions get.
#[derive(Clone, Debug, PartialEq)]
pub struct Artifact {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub timestamp: Option<i64>,
    pub command: Option<Value>,
    pub dto: Value,
}

impl ArtifactGroup {
    pub fn from_dto(dto: &Value) -> Option<Self> {
        Some(ArtifactGroup { id: dto["id"].as_str()?.to_string(), name: dto["name"].as_str()?.to_string(), icon: theme_icon(&dto["icon"]), supports_folders: dto["supportsFolders"] == true, dto: dto.clone() })
    }
}

impl Artifact {
    pub fn from_dto(dto: &Value) -> Option<Self> {
        Some(Artifact {
            id: dto["id"].as_str()?.to_string(),
            name: dto["name"].as_str()?.to_string(),
            description: dto["description"].as_str().map(str::to_string),
            icon: theme_icon(&dto["icon"]),
            timestamp: dto["timestamp"].as_f64().map(|timestamp| timestamp as i64),
            command: Some(dto["command"].clone()).filter(|command| !command.is_null()),
            dto: dto.clone(),
        })
    }
}

fn theme_icon(icon: &Value) -> Option<String> {
    icon.get("id").and_then(Value::as_str).map(str::to_string)
}

impl Provider {
    /// `MainThreadSCMProvider.count`: the features' count, else the resources of every group.
    pub fn count(&self) -> u64 {
        self.count.unwrap_or_else(|| self.groups.iter().map(|group| group.resources.len() as u64).sum())
    }

}

/// The source controls of the window, in registration order (`ISCMService.repositories`).
#[derive(Default, Debug)]
pub struct Scm {
    pub providers: Vec<Provider>,
}

/// What a `MainThreadSCM` call changed, for the view and the extension host.
#[derive(Debug, PartialEq)]
pub enum ScmChange {
    None,
    /// A source control was added: the host learns of the selection and of an input value set before.
    Registered(u64),
    Changed,
}

impl Scm {
    pub fn provider(&self, handle: u64) -> Option<&Provider> {
        self.providers.iter().find(|provider| provider.handle == handle)
    }

    pub fn provider_mut(&mut self, handle: u64) -> Option<&mut Provider> {
        self.providers.iter_mut().find(|provider| provider.handle == handle)
    }

}




#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn raw(handle: u64, path: &str) -> Value {
        json!([handle, { "scheme": "file", "path": path }, [{ "id": "diff-modified" }, null], "Modified", false, false, "", null, null, null])
    }

    #[test]
    fn groups_and_splices_build_the_resource_lists() {
        let mut scm = Scm::default();
        assert_eq!(scm.apply("$registerSourceControl", &[json!(0), json!(null), json!("git"), json!("Git"), json!({ "scheme": "file", "path": "/r" })]), ScmChange::Registered(0));
        scm.apply("$registerGroups", &[json!(0), json!([[1, "index", "Staged Changes", { "hideWhenEmpty": true }, false], [2, "workingTree", "Changes", {}, false]]), json!([[2, [[0, 0, [raw(1, "/r/a"), raw(2, "/r/c")]]]]])]);
        // Two splices of one group: applied from the last, so both indices refer to the old list.
        scm.apply("$spliceResourceStates", &[json!(0), json!([[2, [[1, 0, [raw(3, "/r/b")]], [2, 0, [raw(4, "/r/d")]]]]])]);
        let provider = scm.provider(0).unwrap();
        let paths: Vec<&str> = provider.groups[1].resources.iter().map(|resource| resource.uri["path"].as_str().unwrap()).collect();
        assert_eq!(paths, ["/r/a", "/r/b", "/r/c", "/r/d"]);
        assert!(provider.groups[0].hide_when_empty);
        assert_eq!(provider.count(), 4);
        scm.apply("$updateSourceControl", &[json!(0), json!({ "count": 7, "statusBarCommands": [{ "id": "git.checkout", "title": "$(git-branch) main" }] })]);
        assert_eq!(scm.provider(0).unwrap().count(), 7);
        assert_eq!(scm.provider(0).unwrap().status_bar_commands.len(), 1);
        scm.apply("$spliceResourceStates", &[json!(0), json!([[2, [[0, 4, []]]]])]);
        assert!(scm.provider(0).unwrap().groups[1].resources.is_empty());
        scm.apply("$unregisterSourceControl", &[json!(0)]);
        assert!(scm.providers.is_empty());
    }

    #[test]
    fn short_calls_do_not_panic_after_a_provider_is_registered() {
        // Once a provider is registered, the match arms index args[1]/args[2]. A buggy or hostile extension can send
        // any of these with just the handle; a missing argument must read as null, not abort the window (#816).
        let mut scm = Scm::default();
        scm.apply("$registerSourceControl", &[json!(0), json!(null), json!("git"), json!("Git"), json!({ "scheme": "file", "path": "/r" })]);
        for method in ["$updateSourceControl", "$registerGroups", "$updateGroup", "$updateGroupLabel", "$unregisterGroup", "$spliceResourceStates", "$setInputBoxValue", "$setInputBoxEnablement", "$showValidationMessage"] {
            scm.apply(method, &[json!(0)]);
        }
        assert!(scm.provider(0).is_some());
    }
}
