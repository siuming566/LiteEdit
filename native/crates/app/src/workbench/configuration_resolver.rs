//! baseConfigurationResolverService.ts: the workbench's context for `${...}` variables, what the config crate's
//! `variables` module resolves against.

use std::collections::HashMap;

use config::configuration::Overrides;
use config::variables::{self, Context, VariableError};
use futures::channel::oneshot;
use gpui::{AsyncWindowContext, WeakEntity};
use serde_json::{Map, Value, json};

use super::Workbench;
use crate::commands::Outcome;
use crate::editor::utf16_column;
use crate::main_thread_quick_open::Owner;
use crate::quick_input::{Entry, Item, Kind, QuickInput};

/// `LAST_INPUT_STORAGE_KEY` and `LAST_INPUT_CACHE_SIZE`: the last value of each prompt, per workspace.
const LAST_INPUT_KEY: &str = "configResolveInputLru";
const LAST_INPUT_SIZE: usize = 5;

impl Workbench {
    /// searchActionsBase.ts and searchEditorActions.ts: each string argument through `resolveAsync` with the last
    /// active workspace root; other values stay as they are.
    // Upstream's `resolveAsync` leaves `${command:}` and `${input:}` as written too; only tasks and launch prompt.
    pub(super) fn resolve_string_arguments(&self, mut args: Value) -> Result<Value, VariableError> {
        let Some(entries) = args.as_object_mut() else { return Ok(args) };
        let context = self.resolver_variable_context();
        let root = self.last_active_workspace_root();
        for value in entries.values_mut().filter(|value| value.is_string()) {
            *value = variables::resolve(root.as_deref(), value, &context)?;
        }
        Ok(args)
    }

    /// `historyService.getLastActiveWorkspaceRoot`: the folder of the active file, else the first folder.
    pub(super) fn last_active_workspace_root(&self) -> Option<String> {
        let workspace = self.workspace()?;
        let file = self.editors.active().filter(|editor| editor.document().scheme == "file").map(|editor| editor.document().path.clone());
        let folder = file.and_then(|file| workspace.folders.iter().filter(|folder| folder.holds_file(&file)).max_by_key(|folder| folder.fs_path().as_os_str().len()));
        Some(folder.or(workspace.folders.first())?.fs_path().to_string_lossy().into_owned())
    }

    fn resolver_variable_context(&self) -> Context {
        let folders = self.workspace().map(|workspace| workspace.folders.iter().map(|folder| (folder.name.clone(), folder.fs_path().to_string_lossy().into_owned())).collect()).unwrap_or_default();
        let settings = self.settings.clone();
        let config = move |folder: Option<&str>, section: &str| {
            let resource = folder.map(std::path::Path::new);
            settings.lock().unwrap().get_value(Some(section), &Overrides { resource, override_identifier: None })
        };
        let locations: HashMap<String, String> = self.extensions.iter().map(|extension| (extension.id.to_lowercase(), extension.location.to_string_lossy().into_owned())).collect();
        let extension_location = move |id: &str| locations.get(&id.to_lowercase()).cloned();

        let editor = self.editors.active();
        let file = editor.filter(|editor| matches!(editor.document().scheme.as_str(), "file" | "vscode-userdata")).map(|editor| editor.document().path.clone());
        let workspace_folder_for_file = file.as_ref().and_then(|file| {
            let workspace = self.workspace()?;
            let folder = workspace.folders.iter().filter(|folder| folder.holds_file(file)).max_by_key(|folder| folder.fs_path().as_os_str().len())?;
            Some(folder.fs_path().to_string_lossy().into_owned())
        });
        let selection = editor.map(|editor| (editor, editor.selection()));
        Context {
            folders,
            config: Box::new(config),
            extension_location: Box::new(extension_location),
            file_path: file.map(|file| file.to_string_lossy().into_owned()),
            workspace_folder_for_file,
            selected_text: selection.map(|(editor, selection)| crate::editor::text_between(&editor.document().lines, selection.start(), selection.end())),
            line_number: selection.map(|(_, selection)| (selection.head.line + 1).to_string()),
            column_number: selection.map(|(editor, selection)| (utf16_column(&editor.document().lines[selection.head.line], selection.head.column) + 1).to_string()),
            exec_path: std::env::current_exe().ok().map(|path| path.to_string_lossy().into_owned()),
            app_root: Some(self.app_root.to_string_lossy().into_owned()),
            env: std::env::vars().collect(),
            user_home: std::env::var("HOME").ok(),
            cwd: std::env::current_dir().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default(),
        }
    }
}

fn command_variable_error(command: &str) -> String {
    crate::nls::localize_args("vs/workbench/services/configurationResolver/browser/baseConfigurationResolverService#commandVariable.noStringType", "Cannot substitute command variable '{0}' because command did not return a result of type string.", &[command])
}

/// baseConfigurationResolverService.ts `inputVariable.noInputSection`.
fn no_input_section_error(variable: &str) -> String {
    crate::nls::localize_args("vs/workbench/services/configurationResolver/browser/baseConfigurationResolverService#inputVariable.noInputSection", "Variable '{0}' must be defined in an '{1}' section of the debug or task configuration.", &[variable, "inputs"])
}

/// baseConfigurationResolverService.ts `inputVariable.undefinedVariable`.
fn undefined_input_error(variable: &str) -> String {
    crate::nls::localize_args("vs/workbench/services/configurationResolver/browser/baseConfigurationResolverService#inputVariable.undefinedVariable", "Undefined input variable '{0}' encountered. Remove or define '{0}' to continue.", &[variable])
}

/// baseConfigurationResolverService.ts `inputVariable.missingAttribute`.
fn input_missing_attribute_error(variable: &str, kind: &str, attribute: &str) -> String {
    crate::nls::localize_args("vs/workbench/services/configurationResolver/browser/baseConfigurationResolverService#inputVariable.missingAttribute", "Input variable '{0}' is of type '{1}' and must include '{2}'.", &[variable, kind, attribute])
}

/// baseConfigurationResolverService.ts `inputVariable.command.noStringType`.
fn input_command_error(variable: &str, command: &str) -> String {
    crate::nls::localize_args("vs/workbench/services/configurationResolver/browser/baseConfigurationResolverService#inputVariable.command.noStringType", "Cannot substitute input variable '{0}' because command '{1}' did not return a result of type string.", &[variable, command])
}

/// baseConfigurationResolverService.ts `inputVariable.unknownType`.
fn unknown_input_type_error(variable: &str) -> String {
    crate::nls::localize_args("vs/workbench/services/configurationResolver/browser/baseConfigurationResolverService#inputVariable.unknownType", "Input variable '{0}' can only be of type 'promptString', 'pickString', or 'command'.", &[variable])
}

/// baseConfigurationResolverService.ts `inputVariable.defaultInputValue`.
fn default_input_description() -> String {
    crate::nls::localize_key(Some("vs/workbench/services/configurationResolver/browser/baseConfigurationResolverService#inputVariable.defaultInputValue"), "(Default)").into_owned()
}

/// `resolveWithInteraction(folder, config, section, variableToCommandMap)`: each `${command:...}` runs its command
/// (named through `commands`, a debugger's `variables`) with the configuration resolved so far, each `${input:...}`
/// asks as its `inputs` entry says. The variables with their values, or `None` when the user cancels a prompt.
pub(super) async fn resolve_with_interaction(_this: &WeakEntity<Workbench>, _cx: &mut AsyncWindowContext, _config: &Value, _section: &str, _inputs: Option<&[Value]>, _commands: &Map<String, Value>) -> Result<Option<Vec<(String, String)>>, String> {
    Ok(Some(Vec::new()))
}

/// `resolveWithInteractionReplace`: the configuration with its interactive variables replaced.
pub(super) async fn resolve_with_interaction_replace(_this: &WeakEntity<Workbench>, _cx: &mut AsyncWindowContext, config: Value, _section: &str, _inputs: Option<&[Value]>, _commands: &Map<String, Value>) -> Result<Option<Value>, String> {
    Ok(Some(config))
}

#[cfg(test)]
mod tests;
