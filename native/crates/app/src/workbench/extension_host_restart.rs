//! `workbench.action.restartExtensionHost` and the restart a profile switch needs (`stopExtensionHosts`, then
//! `startExtensionHosts`): the host is told to terminate, what it registered in the workbench is disposed as each
//! MainThread* `dispose` does, and a new host starts with the window's current extensions, settings and storage. A host
//! that crashes is started again the same way, up to the limit of `CrashTracker`.

use std::time::{Duration, Instant};

use crate::nls::localize_key;
use config::configuration::Overrides;
use exthost::WakingSender;
use exthost::extension_development::ExtensionDevelopment;
use exthost::extension_management::add_user_extensions;
use exthost::scan::ScannedExtension;
use exthost::session::ForwardedRequest;
use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{App, Context, PromptLevel, Task, Window};
use serde_json::Value;

use super::Workbench;
use super::host_requests::uri_parts;
use crate::commands::Outcome;
use crate::markers::ReadOptions;
use crate::notifications::Severity;

/// abstractExtensionService.ts `ExtensionHostCrashTracker`: the recent crashes of the window's extension hosts.
#[derive(Default)]
pub(super) struct CrashTracker {
    recent: Vec<Instant>,
}

impl CrashTracker {

}

impl Workbench {

    /// `stopExtensionHosts` then, unless vetoed, `startExtensionHosts`, with the user extensions of the current profile.
    pub(crate) fn restart_extension_host(&mut self, reason: &str, window: &mut Window, cx: &mut Context<Self>) {
        let stopped = self.stop_extension_hosts(reason, window, cx);
        cx.spawn_in(window, async move |workbench, cx| {
            if stopped.await {
                let _ = workbench.update_in(cx, |workbench, window, cx| workbench.start_extension_hosts(window, cx));
            }
        })
        .detach();
    }

    /// abstractExtensionService.ts `_doStopExtensionHostsWithVeto`: the `onWillStop` listeners veto, a veto asks to
    /// restart anyway; true when the host stopped.
    pub(crate) fn stop_extension_hosts(&mut self, reason: &str, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        let mut vetoes = Vec::new();
        // debugService.ts
        if !self.debug.sessions.is_empty() {
            vetoes.push(localize_key(Some("vs/workbench/contrib/debug/browser/debugService#active debug session"), "A debug session is still running that would terminate.").into_owned());
        }
        // mainThreadCustomEditors.ts `MainThreadCustomEditorModel` of an editable document.
        for document in self.webview_panels.custom_editors.documents.iter().filter(|document| document.editable) {
            let name = uri_parts(&document.resource).ok().and_then(|(_, path)| path.file_name().map(|name| name.to_string_lossy().into_owned())).unwrap_or_default();
            vetoes.push(crate::nls::localize_args("vs/workbench/api/browser/mainThreadCustomEditors#vetoExtHostRestart", "An extension provided editor for '{0}' is still open that would close otherwise.", &[&name]));
        }
        // customTextEditorModel.ts
        for panel in self.webview_panels.panels.iter().filter(|panel| panel.editor.is_some()) {
            vetoes.push(crate::nls::localize_args("vs/workbench/contrib/customEditor/common/customTextEditorModel#vetoExtHostRestart", "An extension provided text editor for '{0}' is still open that would close otherwise.", &[&panel.title]));
        }
        // notebookEditorInput.ts: a dirty notebook vetoes unless it saves.
        let dirty: Vec<String> = self.host.notebooks.models.iter().filter(|model| model.dirty).map(|model| model.uri_string()).collect();
        let mut saves = Vec::new();
        for key in dirty {
            let name = key.rsplit('/').next().unwrap_or_default();
            let veto = crate::nls::localize_args("vs/workbench/contrib/notebook/common/notebookEditorInput#vetoExtHostRestart", "An extension provided notebook for '{0}' could not be saved.", &[name]);
            saves.push((self.save_notebook_editor(&key, cx), veto));
        }
        let reason = reason.to_owned();
        cx.spawn_in(window, async move |workbench, cx| {
            for (saved, veto) in saves {
                if saved.await != Ok(true) {
                    vetoes.push(veto);
                }
            }
            let mut reasons: Vec<String> = Vec::new();
            for veto in vetoes {
                if !reasons.contains(&veto) {
                    reasons.push(veto);
                }
            }
            if !reasons.is_empty() {
                eprintln!("Extension host was not stopped because of veto (stop reason: {reason}, veto reason: {})", reasons.join(", "));
                let detail = reasons.join("\n -");
                let Ok(answer) = workbench.update_in(cx, |_, window, cx| crate::dialog::show_message_box(window, crate::dialog::InTests::Confirm, PromptLevel::Warning, &localize_key(Some("vs/workbench/services/extensions/common/abstractExtensionService#extensionStopVetoMessage"), "Please confirm restart of extensions."), Some(&detail), &[&localize_key(Some("vs/workbench/services/extensions/common/abstractExtensionService#proceedAnyways"), "Restart Anyway"), &localize_key(Some("vs/platform/dialogs/common/dialogs#cancelButton"), "Cancel")], None, cx)) else { return false };
                if !matches!(answer.await, Ok((0, _))) {
                    return false;
                }
            }
            let Ok((start, drain)) = workbench.update(cx, |workbench, cx| (workbench.extension_host_starts, workbench.drain_extension_locks(cx))) else { return false };
            drain.await;
            workbench.update(cx, |workbench, cx| {
                if workbench.extension_host_starts != start {
                    return false;
                }
                workbench.stop_extension_host(cx);
                true
            }).unwrap_or(false)
        })
    }

    /// `startExtensionHosts`: a new host with the window's extensions to run.
    pub(super) fn start_extension_hosts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let extensions = self.extensions_to_run();
        self.set_running_extensions_after_restart(extensions, cx);
    }

    /// The language feature providers of the workbench itself (the editor worker's words and links, the output's
    /// links), which no extension host owns: they outlive a host's stop.
    pub(super) fn register_builtin_providers(&mut self) {
        self.register_link_providers();
        self.register_word_based_provider();
    }

    pub(super) fn stop_extension_host(&mut self, cx: &mut Context<Self>) {
        self.extension_locks.dispose(cx);
        self.host.stop_extension_host();
        if let Some(host) = &self.lifecycle.host_shutdown {
            host.close();
        }
        self.host.started = false;
        self.host.folder_locations_requested = false;
        // `_doStopExtensionHosts` disposes the host's manager, so its exit is no longer heard (`extension_host_exited`).
        self.extension_host_stopped = Some(self.extension_host_starts);
        // MainThreadCommands: the commands the host registered.
        for (id, registration) in std::mem::take(&mut self.extension_commands) {
            self.commands.dispose(&id, registration);
        }
        // MainThreadLanguageFeatures, MainThreadSCM, MainThreadWebview*, MainThreadUrls, MainThreadUriOpeners.
        self.language_features = Default::default();
        self.register_builtin_providers();
        self.folding_providers = Default::default();
        self.scm_extension_host_stopping();
        self.scm.model = Default::default();
        self.sync_scm_repository_menus();
        self.refresh_scm_status_entries();
        self.update_scm_graph(cx);
        self.dispose_webview_views();
        self.urls.handlers.clear();
        self.urls.openers.clear();
        // MainThreadDiagnostics: `changeAll(owner, [])` for each owner the host used.
        let host_markers = self.diagnostics.service.read(ReadOptions::default());
        let mut owners: Vec<String> = host_markers.iter().filter(|marker| marker.origin.as_deref() == Some(super::diagnostics::EXT_HOST_ID)).map(|marker| marker.owner.clone()).collect();
        owners.dedup();
        for owner in owners {
            self.clear_markers(&owner, cx);
        }
        self.trigger_folding_model_changed(cx);
    }

    /// The installed extensions less those disabled in the profile or workspace and those an untrusted workspace
    /// turns off, as main.rs picks them at startup.
    pub(super) fn extensions_to_run(&mut self) -> Vec<ScannedExtension> {
        let viewlet = &self.extensions_viewlet;
        let mut installed = viewlet.builtins.clone();
        match viewlet.user.as_ref().map(|user| user.scan()).transpose() {
            Ok(user) => add_user_extensions(&mut installed, user.unwrap_or_default()),
            Err(error) => eprintln!("[extensions] scanning the user extensions: {error:#}"),
        }
        let development = self.development_without_tests();
        if let Some(development) = &development
            && let Err(error) = development.add_extension(&mut installed)
        {
            eprintln!("[extensions] {error:#}");
        }
        self.proposed_api.update_enabled_api_proposals(&mut installed);
        let developed = viewlet.development.clone();
        let virtual_workspace = self.virtual_workspace_configuration();
        let disabled = {
            let mut profile = self.profile_storage.lock().unwrap();
            let mut workspace = self.workspace_storage.lock().unwrap();
            super::extensions_view::disabled_at_startup(
                &installed,
                &mut profile,
                self.folder.is_some().then_some(&mut *workspace),
                &self.extensions_viewlet.disabled_in_env,
                self.extensions_viewlet.disable_all_in_env,
                &developed,
                self.extensions_viewlet.bisect.as_ref(),
                virtual_workspace.as_ref(),
            )
        };
        installed.retain(|extension| !disabled.contains(&extension.id));
        if !self.workspace_trust.is_trusted() {
            let configured = self.settings.lock().unwrap().get_value(Some("extensions.supportUntrustedWorkspaces"), &Overrides::default()).unwrap_or_default();
            let workspace = self.workspace().cloned();
            installed.retain(|extension| !crate::workspace_trust::disabled_when_untrusted(extension, workspace.as_ref(), &configured));
        }
        installed
    }

    fn set_running_extensions_after_restart(&mut self, extensions: Vec<ScannedExtension>, cx: &mut Context<Self>) {
        let described: Vec<(&str, &Value)> = extensions.iter().map(|extension| (extension.id.as_str(), &*extension.description)).collect();
        let before = self.model_creation_options();
        let change = self.settings.lock().unwrap().set_registry(config::registry::Registry::with_extensions(&described));
        self.observe_relaunch_settings();
        self.status_entries = crate::main_thread_status_bar::static_entries(&extensions);
        self.set_running_extensions(extensions, cx);
        self.configuration_changed(&change, before, cx);
    }
}

impl Workbench {

    /// Whether the host of `start` is the window's running one: neither replaced by a restart nor stopped, whose
    /// manager upstream disposed with its listeners.
    pub(crate) fn is_current_host(&self, start: u32) -> bool {
        start == self.extension_host_starts && self.extension_host_stopped != Some(start)
    }



    /// The extension under development without its tests: a restarted host does not run them again.
    fn development_without_tests(&self) -> Option<ExtensionDevelopment> {
        let development = self.development.clone()?;
        Some(ExtensionDevelopment { tests_path: None, ..development })
    }
}



#[cfg(test)]
mod tests;


