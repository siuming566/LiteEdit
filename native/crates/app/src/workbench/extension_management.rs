//! Installing and uninstalling extensions from the workbench (extensions.contribution.ts): the commands, the
//! notification after a VSIX install, and the contributions the workbench reads again once the host runs the change.

use crate::nls::localize_key;
use std::path::PathBuf;
use std::time::Duration;

use config::configuration::Overrides;
use files::watcher::{Change, Watcher};
use futures::StreamExt;
use futures::channel::mpsc;
use exthost::extension_management::Job;
use anyhow::Context as _;
use exthost::stores::{ExtensionInfo, GalleryVersion, Operation, Stores};
use exthost::scan::ScannedExtension;
use futures::channel::oneshot;
use gpui::{Context, PromptLevel, Task, Window};
use serde_json::Value;

use super::Workbench;
use super::host_requests::uri_parts;
use crate::commands::Outcome;
use crate::file_dialog::FileDialog;
use exthost::main_thread::serialized_error;
use crate::notifications::{Notification, Progress, Severity};
use crate::quick_input::{Entry, Item, Kind, QuickInput};


impl Workbench {


    /// The stores of `extensions.stores`; an entry they leave out is a warning in settings.json.
    pub(super) fn configured_stores(&self) -> Stores {
        Stores::from_configuration(&self.settings.lock().unwrap().configuration, &crate::VERSION).0
    }

    /// `extensions.stores` changed: the stores follow, an update found in a store that is gone or disabled is dropped,
    /// and a store whose signature check was turned off in settings.json says so, as no dialog asked first.
    pub(super) fn stores_changed(&mut self, cx: &mut Context<Self>) {
        let configured = self.configured_stores();
        let previous = std::mem::replace(&mut self.stores, configured);
        let unverified: Vec<String> = self.stores.enabled().filter(|store| store.signing().is_none() && previous.get(&store.id).is_some_and(|before| before.signing().is_some())).map(|store| store.name.clone()).collect();
        for name in unverified {
            self.notify(Notification::new(Severity::Warning, format!("The store '{name}' no longer checks signatures: its extensions install without a signature check.")));
        }
        self.register_store_searches(&previous);
        let stores = &self.stores;
        self.extensions_viewlet.gallery.retain(|_, gallery| stores.get(&gallery.store).is_some_and(|store| store.enabled));
        self.reload_extensions_panes(cx);
        self.refresh_extensions_views(cx);
    }

    /// Where gallery downloads go (`<user data>/CachedExtensionVSIXs`) and whether their signatures are checked.
    fn download_settings(&self) -> (PathBuf, bool) {
        let settings = self.settings.lock().unwrap();
        let downloads = settings.user_home().parent().expect("the user home is <user data>/User").join("CachedExtensionVSIXs");
        let verify_signature = settings.get_value(Some("extensions.verifySignature"), &Overrides::default()) != Some(Value::Bool(false));
        (downloads, verify_signature)
    }


    /// `extensionsWorkbenchService.install(id)`: the gallery lookup and the download run off the UI thread, then the
    /// host installs the VSIX and starts the extension. A built-in cannot be installed from the gallery.
    /// `store` is the store of the row it installs from; `Stores::install_store` decides.
    pub(crate) fn install_from_gallery(&mut self, id: String, version: Option<String>, pre_release: bool, store: Option<String>, cx: &mut Context<Self>) -> Outcome {
        self.install_from_gallery_verifying(id, version, pre_release, store, true, cx)
    }

    /// `install_from_gallery` with `donotVerifySignature` as `!verify`.
    fn install_from_gallery_verifying(&mut self, id: String, version: Option<String>, pre_release: bool, store: Option<String>, verify: bool, cx: &mut Context<Self>) -> Outcome {
        let installed = self.extensions_viewlet.installed.iter().chain(&self.extensions).find(|extension| extension.id.eq_ignore_ascii_case(&id));
        let builtin = installed.is_some_and(|extension| extension.description["isBuiltin"] == true);
        let operation = if installed.is_some() { Operation::Update } else { Operation::Install };
        let store = match self.stores.install_store(&id, installed.filter(|_| !builtin), store.as_deref()) {
            Ok(store) => store,
            Err(error) => {
                let error = install_error(&error);
                self.notify_error(error.clone());
                return Outcome::Ready(Err(serialized_error(&error)));
            }
        };
        let (downloads, verify_setting) = self.download_settings();
        let verify_signature = verify_setting && verify;
        let lower = id.to_lowercase();
        if !self.extensions_viewlet.installing.contains(&lower) {
            self.extensions_viewlet.installing.push(lower.clone());
            self.refresh_extensions_views(cx);
        }
        let trusted = self.user_trusted_publishers();
        let stores = self.stores.clone();
        let download_stores = self.stores.clone();
        let installed_extensions = self.extensions.clone();
        let lookup = cx.background_executor().spawn(async move {
            if builtin {
                anyhow::bail!(exthost::stores::vscode::InstallError::NotFound(id, None));
            }
            let extension = stores.installable_extension(&id, version.as_deref(), pre_release, store.as_deref())?;
            // Resolve the complete signed selection before consent, including transitive publishers.
            let (mut selection, others) = if extension.store_kind == exthost::stores::StoreKind::Static {
                (stores.dependencies_and_packs(Some(&extension.store), &extension.id, &extension.dependencies, &extension.extension_pack, &installed_extensions, pre_release)?, Vec::new())
            } else {
                (Vec::new(), super::trusted_publishers::other_untrusted_publishers(&stores, &extension, &trusted))
            };
            selection.push(extension);
            Ok((selection, others, installed_extensions))
        });
        let (sender, receiver) = oneshot::channel();
        cx.spawn(async move |workbench, cx| {
            // `installFromGallery`: `checkForTrustedPublishers` runs before the download.
            let download = async {
                let (mut selection, others, installed_extensions) = lookup.await?;
                let trust = workbench.update(cx, |workbench, cx| workbench.check_trusted_publishers(&selection, others, cx))??;
                if let Some(trust) = trust
                    && !trust.await.unwrap_or(false)
                {
                    anyhow::bail!(super::trusted_publishers::CANCELED);
                }
                let stores = download_stores;
                cx.background_executor()
                    .spawn(async move {
                        // `installExtensions`: the dependencies and pack members install before the extension.
                        let mut jobs = Vec::new();
                        let extension = selection.pop().expect("lookup always includes the requested extension");
                        if extension.store_kind != exthost::stores::StoreKind::Static {
                            selection = stores.dependencies_and_packs(Some(&extension.store), &extension.id, &extension.dependencies, &extension.extension_pack, &installed_extensions, pre_release)?;
                        }
                        for other in selection {
                            jobs.push(Job::InstallGallery(stores.download(&other, Operation::Install, &downloads, verify_signature)?, Box::new(other)));
                        }
                        let publisher = (extension.publisher_trust_key(), extension.publisher_display_name.clone());
                        jobs.push(Job::InstallGallery(stores.download(&extension, operation, &downloads, verify_signature)?, Box::new(extension)));
                        Ok((jobs, publisher))
                    })
                    .await
            };
            let installed = match download.await {
                Ok((jobs, publisher)) => workbench.update(cx, |workbench, cx| {
                    for job in &jobs {
                        if let Job::InstallGallery(_, extension) = job
                            && extension.store_kind == exthost::stores::StoreKind::Static
                            && !workbench.stores.get(&extension.store).is_some_and(|store| store.enabled && store.kind == extension.store_kind && store.publisher_authority() == extension.publisher_authority)
                        {
                            let error = "The registry changed while installing. Select the extension again.";
                            workbench.notify_error(error.to_owned());
                            return Outcome::Ready(Err(serialized_error(error)));
                        }
                    }
                    // `onProfileAwareDidInstallExtensions`: a gallery install trusts its publisher.
                    workbench.trust_publishers(&[publisher]);
                    workbench.run_extension_jobs(jobs, None, cx, |error| error)
                }),
                Err(error) => workbench.update(cx, |workbench, cx| {
                    let error = install_error(&error);
                    if error != super::trusted_publishers::CANCELED {
                        workbench.notify_error(error.clone());
                    }
                    cx.notify();
                    Outcome::Ready(Err(serialized_error(&error)))
                }),
            };
            let result = match installed {
                Ok(Outcome::Ready(result)) => result,
                Ok(Outcome::Pending(pending)) => pending.await.unwrap_or(Ok(Value::Null)),
                Err(_) => Ok(Value::Null),
            };
            let _ = workbench.update(cx, |workbench, cx| {
                workbench.extensions_viewlet.installing.retain(|installing| *installing != lower);
                workbench.refresh_extensions_views(cx);
            });
            let _ = sender.send(result);
        })
        .detach();
        Outcome::Pending(receiver)
    }




    /// `ExtensionsResource.apply` with a token (userDataProfileImportExport.ts): the gallery extensions of `ids`, one
    /// `requestPublisherTrust` dialog for all their publishers, then `installFromGallery` one at a time with the
    /// progress in a notification. Answers the ids that did not install, each with why.
    pub(crate) fn install_gallery_extensions(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) -> Task<Vec<(String, String)>> {
        let stores = self.stores.clone();
        let infos: Vec<ExtensionInfo> = ids.iter().map(|id| ExtensionInfo { id: id.clone(), ..ExtensionInfo::default() }).collect();
        let lookup = cx.background_executor().spawn(async move { stores.get_extensions(&infos, false) });
        let mut notification = Notification::new(Severity::Info, localize_key(Some("vs/workbench/services/userDataProfile/browser/userDataProfileImportExportService#installing extensions"), "Installing Extensions..."));
        notification.progress = Some(Progress { total: Some(ids.len() as f64), worked: Some(0.), ..Progress::default() });
        let progress = self.notify(notification);
        cx.spawn_in(window, async move |workbench, cx| {
            let mut failed = Vec::new();
            let found = match lookup.await {
                Ok(found) => found,
                Err(error) => {
                    failed.extend(ids.iter().map(|id| (id.clone(), format!("{error:#}"))));
                    Vec::new()
                }
            };
            for id in ids.iter().filter(|id| !found.iter().any(|extension| extension.id == **id)) {
                failed.push((id.clone(), crate::nls::localize_args("vs/workbench/contrib/extensions/browser/extensionsWorkbenchService#not found", "The extension '{0}' cannot be installed because it was not found.", &[id])));
            }
            let trust = workbench.update(cx, |workbench, cx| workbench.check_trusted_publishers(&found, Vec::new(), cx));
            let trusted = match trust {
                Ok(Ok(None)) => Ok(()),
                Ok(Ok(Some(answer))) => match answer.await.unwrap_or(false) {
                    true => Ok(()),
                    false => Err(super::trusted_publishers::CANCELED.to_owned()),
                },
                Ok(Err(error)) => Err(format!("{error:#}")),
                Err(_) => return failed,
            };
            if let Err(error) = trusted {
                failed.extend(found.iter().map(|extension| (extension.id.clone(), error.clone())));
            } else {
                for (index, extension) in found.iter().enumerate() {
                    let installed = workbench.update(cx, |workbench, cx| {
                        if let Some(item) = progress.and_then(|key| workbench.notifications.model.item_mut(key)) {
                            item.update_message(&crate::nls::localize_args("vs/workbench/services/userDataProfile/browser/extensionsResource#installingExtension", "Installing extension {0}...", &[extension.display_name_or_id()]));
                            item.progress = Some(Progress { total: Some(found.len() as f64), worked: Some(index as f64), ..Progress::default() });
                        }
                        workbench.install_from_gallery(extension.id.clone(), None, false, Some(extension.store.clone()), cx)
                    });
                    let result = match installed {
                        Ok(Outcome::Ready(result)) => result,
                        Ok(Outcome::Pending(pending)) => pending.await.unwrap_or(Ok(Value::Null)),
                        Err(_) => return failed,
                    };
                    if let Err(error) = result {
                        failed.push((extension.id.clone(), error["message"].as_str().unwrap_or_default().to_owned()));
                    }
                }
            }
            if let Some(key) = progress {
                let _ = workbench.update_in(cx, |workbench, window, cx| workbench.close_notification(key, window, cx));
            }
            failed
        })
    }


    /// Runs the jobs one after another on the host thread, then reads the contributions of the running extensions.
    /// The first failure is shown and rejects the command, as `onUnexpectedError` and the rethrow upstream do.
    pub(super) fn run_extension_jobs(&mut self, jobs: Vec<Job>, done: Option<std::borrow::Cow<'static, str>>, cx: &mut Context<Self>, error_text: impl Fn(String) -> String + 'static) -> Outcome {
        let replies: Vec<_> = jobs.into_iter().map(|job| self.host.run_extensions(job)).collect();
        let (sender, receiver) = oneshot::channel();
        cx.spawn(async move |workbench, cx| {
            let mut result = Ok(Value::Null);
            for reply in replies {
                let reply = reply.await.unwrap_or_else(|_| Err("The extension host is not running.".into()));
                let updated = workbench.update(cx, |workbench, cx| {
                    match reply {
                        Ok(running) => workbench.set_running_extensions(running, cx),
                        Err(error) if result.is_ok() => {
                            let error = error_text(error);
                            workbench.notify_error(error.clone());
                            result = Err(serialized_error(&error));
                        }
                        Err(_) => {}
                    }
                    cx.notify();
                });
                if updated.is_err() {
                    return;
                }
            }
            if let (Ok(_), Some(done)) = (&result, done) {
                let _ = workbench.update(cx, |workbench, cx| {
                    drop(workbench.prompt_notification(Severity::Info, done, &[]));
                    cx.notify();
                });
            }
            let _ = sender.send(result);
        })
        .detach();
        Outcome::Pending(receiver)
    }

    /// extensionsWatcher.ts: the profile's `extensions.json` changes when the CLI or another window installs or
    /// uninstalls; this window then starts and stops those extensions.
    #[cfg(test)]
    pub fn start_extensions_watcher(&mut self, cx: &mut Context<Self>) {
        let (sender, mut receiver) = mpsc::unbounded::<Vec<Change>>();
        let watcher = match Watcher::new(move |changes| drop(sender.unbounded_send(changes))) {
            Ok(watcher) => watcher,
            Err(error) => return eprintln!("[extensions] Error while initializing Extensions Watcher: {error}"),
        };
        self.extensions_viewlet.profile_watcher = Some(watcher);
        self.watch_profile_extensions();
        cx.spawn(async move |workbench, cx| {
            while let Some(changes) = receiver.next().await {
                if workbench.update(cx, |workbench, cx| workbench.profile_extensions_changed(&changes, cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// `onDidChangeProfiles`: the folder of the current profile's `extensions.json`; a profile switch watches the new one.
    pub(super) fn watch_profile_extensions(&mut self) {
        let viewlet = &mut self.extensions_viewlet;
        let (Some(watcher), Some(user)) = (viewlet.profile_watcher.as_mut(), &viewlet.user) else { return };
        watcher.unwatch(0);
        let folder = user.extensions_file.parent().expect("extensions.json has a folder");
        if let Err(error) = watcher.watch(0, folder, false, &[]) {
            eprintln!("[extensions] {}: {error}", folder.display());
        }
    }



    /// The extension points the workbench reads, after `_doHandleExtensionPoints` with the running extensions.
    pub(super) fn set_running_extensions(&mut self, mut running: Vec<ScannedExtension>, cx: &mut Context<Self>) {
        exthost::zed_manifest::resolve_language_ids(&mut running, &[]);
        self.languages = crate::languages::Languages::new(&running);
        if self.extensions.iter().chain(&running).any(|extension| extension.description.get(exthost::zed_manifest::MANIFEST_KEY).is_some()) {
            self.refresh_tokenizations(cx);
        }
        self.menus = crate::menus::workbench_menus();
        self.menus.extend(crate::menus::extension_menus(&running));
        self.command_icons = crate::menus::command_icons(&running);
        self.submenu_icons = crate::menus::submenu_icons(&running);
        self.submenu_ids = crate::menus::submenu_ids(&running);
        self.set_default_keybindings(crate::keybindings::default_keybindings(&running));
        if let Some(file) = self.keybindings.user_file.clone() {
            self.set_user_keybindings(crate::keybindings::user_keybindings(&file));
        }
        self.set_command_palette_menu(crate::command_palette::menu(&running));
        // The rebuild above drops the items `profiles_changed` adds on top of the core and extension
        // contributions: the Profiles menus, each profile's palette item and the settings import item.
        self.profiles_changed(cx);
        match crate::theme::color_themes(&running) {
            Ok(themes) => self.color_themes = themes,
            Err(error) => eprintln!("[extensions] reading color themes: {error:#}"),
        }
        self.theme.set_extension_colors(&running);
        self.set_tree_views(&running, cx);
        crate::extension_point_messages::report(&running);
        self.extensions = running;
        // workbenchThemeService.ts: a theme registry change restores the themes the settings name, which an install may have brought.
        let previous_theme = self.theme.settings_id.clone();
        self.restore_color_theme(cx);
        if self.theme.settings_id == previous_theme {
            self.customize_theme(cx);
        }
        self.restore_file_icon_theme();
        self.restore_product_icon_theme();
        self.refresh_extensions_views(cx);
        cx.notify();
    }
}


/// The `versionKind` of `downloadVSIX`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum VersionKind {
    Release,
    Prerelease,
    Any,
}




/// Keep gallery errors structured until the UI can format them in the active display language.
fn install_error(error: &anyhow::Error) -> String {
    use exthost::stores::vscode::InstallError;
    match error.downcast_ref::<InstallError>() {
        Some(InstallError::NotFound(id, None)) => crate::nls::localize_args("vs/workbench/contrib/extensions/browser/extensionsWorkbenchService#not found", "The extension '{0}' cannot be installed because it was not found.", &[id]),
        Some(InstallError::NotFound(id, Some(version))) => crate::nls::localize_args("vs/workbench/contrib/extensions/browser/extensionsWorkbenchService#not found version", "The extension '{0}' cannot be installed because the requested version '{1}' was not found.", &[id, version]),
        Some(InstallError::Blocked) => localize_key(Some("vs/platform/extensionManagement/common/extensionManagementUtil#blocked by marketplace"), "This extension has been blocked by the Extension Marketplace and must not be used.").into_owned(),
        Some(InstallError::Platform(id, platform)) => crate::nls::localize_args("vs/platform/extensionManagement/common/abstractExtensionManagementService#incompatible platform", "The '{0}' extension is not available in {1} for the {2} platform.", &[id, exthost::product_name(), platform]),
        Some(InstallError::NoRelease(name)) => crate::nls::localize_args("vs/platform/extensionManagement/common/abstractExtensionManagementService#notFoundReleaseExtension", "Can't install release version of '{0}' extension because it has no release version.", &[name]),
        Some(InstallError::Incompatible(id, version)) => crate::nls::localize_args("vs/platform/extensionManagement/common/abstractExtensionManagementService#notFoundCompatibleDependency", "Can't install '{0}' extension because it is not compatible with the current version of {1} (version {2}).", &[id, exthost::product_name(), version]),
        Some(InstallError::Signature(code)) => crate::nls::localize_args("vs/platform/extensionManagement/node/extensionManagementService#signature verification failed", "Signature verification failed with '{0}' error.", &[code]),
        None => format!("{error:#}"),
    }
}



#[cfg(test)]
#[test]
fn install_prompt_names_the_justification_action() {
    let uri = serde_json::json!({ "reason": "This extension wants to open a URI:\ncode-oss://a.b/c", "action": "Open URI" });
    let (message, detail, label) = install_prompt("B", "A", &uri);
    assert_eq!(message, "Would you like to install 'B' extension from 'A'?");
    assert_eq!(detail, "This extension wants to open a URI:\ncode-oss://a.b/c");
    assert_eq!(label, "&&Install Extension and Open URI");
    assert_eq!(install_prompt("B", "A", &Value::from("why")).2, "&&Install Extension");
}

#[cfg(test)]
#[test]
fn id_and_version_splits_a_version_suffix() {
    assert_eq!(id_and_version("RedHat.vscode-yaml"), ("redhat.vscode-yaml".into(), None));
    assert_eq!(id_and_version("redhat.vscode-yaml@2.0.0"), ("redhat.vscode-yaml".into(), Some("2.0.0".into())));
    assert_eq!(id_and_version("redhat.vscode-yaml@2.0.0-next.1"), ("redhat.vscode-yaml".into(), Some("2.0.0-next.1".into())));
    assert_eq!(id_and_version("redhat.vscode-yaml@prerelease"), ("redhat.vscode-yaml".into(), Some("prerelease".into())));
    assert_eq!(id_and_version("redhat.vscode-yaml@latest"), ("redhat.vscode-yaml@latest".into(), None));
}

#[cfg(test)]
mod tests;
