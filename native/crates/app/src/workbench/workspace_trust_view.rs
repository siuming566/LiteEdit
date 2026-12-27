//! workspace.contribution.ts `WorkspaceTrustUXHandler`: the Restricted Mode status entry and banner of an untrusted
//! window, and the Workspaces trust commands.

use std::path::PathBuf;

use exthost::main_thread::serialized_error;
use futures::channel::oneshot;
use gpui::{Context, Div, ParentElement, Rgba, Stateful, Window};
use serde_json::{Value, json};

use super::Workbench;
use super::banner::BannerItem;
use super::dialog_view::{CustomDialog, DialogButton, DialogResult};
use super::host_requests::uri_parts;
use super::hover::{HoverContent, HoverOptions};
use crate::commands::Outcome;
use crate::main_thread_status_bar::StatusEntry;
use crate::quick_input::path_label;
use crate::uri::Uri;
use crate::workspace_trust::{BANNER_DISMISSED_KEY, STARTUP_PROMPT_SHOWN_KEY, TrustUri};

#[cfg(test)]
mod tests;

pub(super) const MANAGE_TRUST_COMMAND_ID: &str = "workbench.trust.manage";
const CONFIGURE_TRUST_COMMAND_ID: &str = "workbench.trust.configure";
const LIST_UNSUPPORTED_EXTENSIONS_COMMAND_ID: &str = "workbench.extensions.action.listWorkspaceUnsupportedExtensions";
const LEARN_MORE_URL: &str = "https://aka.ms/vscode-workspace-trust";

impl Workbench {
    pub(super) fn register_workspace_trust_commands(&mut self) {
        self.commands.register(CONFIGURE_TRUST_COMMAND_ID, |workbench, _, window, cx| {
            workbench.execute_command("workbench.action.openSettings", vec![json!({ "query": "@tag:workspaceTrust" })], window, cx)
        });
    }

    /// `showModalOnStart`: the startup prompt of an untrusted folder or workspace, per
    /// `security.workspace.trust.startupPrompt`.
    pub(crate) fn show_trust_modal_on_start(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    /// mainThreadWorkspace.ts `$requestWorkspaceTrust`: WorkspaceTrustRequestHandler's modal dialog. Callers
    /// arriving while a request is open share its answer.
    pub(crate) fn request_workspace_trust(&mut self, options: &Value, window: &mut Window, cx: &mut Context<Self>) -> Outcome {
        if self.workspace_trust.is_trusted() {
            return Outcome::Ready(Ok(json!(true)));
        }
        let (sender, receiver) = oneshot::channel();
        self.workspace_trust.requests.push(sender);
        if self.workspace_trust.requests.len() > 1 || self.workspace_trust.startup_prompt_open {
            return Outcome::Pending(receiver);
        }
        let workspace_language = self.workspace().is_none_or(|workspace| workspace.file.is_some());
        let (message, trust_label) = match workspace_language {
            true => (
                crate::nls::localize_key(Some("vs/workbench/contrib/workspace/browser/workspace.contribution#workspaceTrust"), "Do you trust the authors of the files in this workspace?"),
                crate::nls::localize_key(Some("vs/workbench/contrib/workspace/browser/workspace.contribution#grantWorkspaceTrustButton"), "&&Trust Workspace & Continue"),
            ),
            false => (
                crate::nls::localize_key(Some("vs/workbench/contrib/workspace/browser/workspace.contribution#folderTrust"), "Do you trust the authors of the files in this folder?"),
                crate::nls::localize_key(Some("vs/workbench/contrib/workspace/browser/workspace.contribution#grantFolderTrustButton"), "&&Trust Folder & Continue"),
            ),
        };
        let details = options["message"].as_str().map_or_else(
            || {
                crate::nls::localize_key(
                    Some("vs/workbench/contrib/workspace/browser/workspace.contribution#immediateTrustRequestMessage"),
                    "A feature you are trying to use may be a security risk if you do not trust the source of the files or folders you currently have open.",
                )
                .into_owned()
            },
            str::to_owned,
        );
        let dialog = CustomDialog {
            icon: "shield",
            message: message.into(),
            detail: None,
            details: vec![
                details,
                crate::nls::localize_key(
                    Some("vs/workbench/contrib/workspace/browser/workspace.contribution#immediateTrustRequestLearnMore"),
                    "If you don't trust the authors of these files, we do not recommend continuing as the files may be malicious. See [our docs](https://aka.ms/vscode-workspace-trust) to learn more.",
                )
                .into(),
            ],
            inputs: Vec::new(),
            checkbox: None,
            checkbox_checked: false,
            buttons: vec![
                DialogButton { label: trust_label.into(), detail: None },
                DialogButton { label: crate::nls::localize_key(Some("vs/workbench/contrib/workspace/browser/workspace.contribution#manageWorkspaceTrustButton"), "&&Manage").into(), detail: None },
                DialogButton { label: crate::nls::localize_key(Some("vs/workbench/contrib/workspace/browser/workspace.contribution#cancelWorkspaceTrustButton"), "Cancel").into(), detail: None },
            ],
            cancel: Some(2),
        };
        let answer = self.show_custom_dialog(dialog, cx);
        cx.spawn_in(window, async move |workbench, cx| {
            let Ok(DialogResult { button, .. }) = answer.await else { return };
            let _ = workbench.update_in(cx, |workbench, window, cx| match button {
                0 => workbench.complete_workspace_trust_request(window, cx),
                1 => {
                    workbench.resolve_workspace_trust_requests(Value::Null);
                    workbench.execute_command(MANAGE_TRUST_COMMAND_ID, Vec::new(), window, cx);
                }
                _ => workbench.resolve_workspace_trust_requests(Value::Null),
            });
        })
        .detach();
        Outcome::Pending(receiver)
    }

    /// mainThreadWorkspace.ts `$isResourceTrusted`: `getUriTrustInfo` of the revived URI, any scheme.
    pub(crate) fn is_resource_trusted(&self, uri: &Value) -> Outcome {
        if !self.workspace_trust.enabled {
            return Outcome::Ready(Ok(json!(true)));
        }
        // `URI.revive`: a `file` URI's authority is part of its `fsPath` (`//host/..`).
        let revived = uri_parts(uri).and_then(|_| Uri::from_json(uri).map_err(|error| serialized_error(&error)));
        Outcome::Ready(revived.map(|uri| json!(self.workspace_trust.is_uri_trusted(&TrustUri::of(&uri)))))
    }

    /// `completeWorkspaceTrustRequest(true)`; a refused trust cancels the request (`undefined`) and shows the error.
    fn complete_workspace_trust_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let empty_window_trusted = self.setting("security.workspace.trust.emptyWindow") == true;
        let changed = self.workspace_trust.set_workspace_trust(true, &mut self.workspace_storage.lock().unwrap(), empty_window_trusted);
        match changed {
            Ok(changed) => {
                self.resolve_workspace_trust_requests(json!(true));
                if changed {
                    self.workspace_trust_changed(window, cx);
                }
            }
            Err(error) => {
                self.resolve_workspace_trust_requests(Value::Null);
                self.notify_error(crate::nls::localize_key(Some("vs/workbench/services/workspaces/common/workspaceTrust#unresolvedWorkspaceTrustSource"), error));
            }
        }
    }

    fn set_parent_folder_trust(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let empty_window_trusted = self.setting("security.workspace.trust.emptyWindow") == true;
        let changed = self.workspace_trust.set_parent_folder_trust(true, &mut self.workspace_storage.lock().unwrap(), empty_window_trusted);
        self.resolve_workspace_trust_requests(json!(self.workspace_trust.is_trusted()));
        if changed {
            self.workspace_trust_changed(window, cx);
        }
    }

    /// `setWorkspaceTrust` from the Workspace Trust editor's Trust and Don't Trust buttons.
    pub(super) fn set_workspace_trust(&mut self, trusted: bool, window: &mut Window, cx: &mut Context<Self>) {
        let empty_window_trusted = self.setting("security.workspace.trust.emptyWindow") == true;
        let changed = self.workspace_trust.set_workspace_trust(trusted, &mut self.workspace_storage.lock().unwrap(), empty_window_trusted);
        match changed {
            Ok(true) => self.workspace_trust_changed(window, cx),
            Ok(false) => {}
            Err(error) => self.notify_error(crate::nls::localize_key(Some("vs/workbench/services/workspaces/common/workspaceTrust#unresolvedWorkspaceTrustSource"), error)),
        }
    }

    /// `setUrisTrust` from the Workspace Trust editor's trusted folders table.
    pub(super) fn set_trusted_folders(&mut self, paths: &[PathBuf], trusted: bool, window: &mut Window, cx: &mut Context<Self>) {
        let empty_window_trusted = self.setting("security.workspace.trust.emptyWindow") == true;
        let uris: Vec<TrustUri> = paths.iter().cloned().map(TrustUri::File).collect();
        if self.workspace_trust.set_uris_trust(&uris, trusted, &mut self.workspace_storage.lock().unwrap(), empty_window_trusted) == Ok(true) {
            self.workspace_trust_changed(window, cx);
        }
        cx.notify();
    }

    fn resolve_workspace_trust_requests(&mut self, answer: Value) {
        for request in self.workspace_trust.requests.drain(..) {
            let _ = request.send(Ok(answer.clone()));
        }
    }

    /// Reapply workspace settings without starting or restarting extension services.
    fn workspace_trust_changed(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let trusted = self.workspace_trust.is_trusted();
        let before = self.model_creation_options();
        let change = self.settings.lock().unwrap().update_workspace_trust(trusted);
        self.configuration_changed(&change, before, cx);
        self.schedule_unsupported_settings_markers(cx);
        cx.notify();
    }

    /// `WorkbenchState`'s word in the Restricted Mode texts: window, folder or workspace.
    pub(super) fn trust_target(&self) -> &'static str {
        match self.workspace() {
            None => "window",
            Some(workspace) if workspace.file.is_some() => "workspace",
            Some(_) => "folder",
        }
    }

    /// `getRestrictedModeStatusbarEntry`, added at `status.host` with priority Infinity: the first left item, as the
    /// remote indicator is removed.
    pub(super) fn restricted_mode_status_item(&self, _foreground: Rgba, _cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        None
    }

    /// `getBannerItem`: while the window is untrusted, unless `security.workspace.trust.banner` hides it or it was
    /// closed with `untilDismissed`.
    pub(super) fn restricted_mode_banner(&self) -> Option<BannerItem> {
        None
    }

    /// The banner's `onClose`: dismissed for this workspace in Restricted Mode.
    fn close_restricted_mode_banner(&mut self, cx: &mut Context<Self>) {
        self.workspace_storage.lock().unwrap().set(BANNER_DISMISSED_KEY, "true".into());
        cx.notify();
    }
}
