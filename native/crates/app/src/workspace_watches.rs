use std::path::{Path, PathBuf};
use config::configuration::Overrides;
use config::service::Settings;
use config::workspace::WorkspaceFolder;
use crate::workbench::command_line::normalize_path;
use crate::workspace_trust::is_equal_or_parent_path;

/// workspaceWatcher.ts `watchWorkspace`: each folder and its `files.watcherInclude` paths, with its
/// `files.watcherExclude` patterns set to true. The watch goes through `IFileService.watch`, which routes by scheme
/// (fileService.ts `withProvider`), so a folder of another scheme is never watched on the disk.
pub(crate) fn workspace_watches(folders: &[WorkspaceFolder], settings: &Settings) -> Vec<(PathBuf, Vec<String>)> {
    let mut watched = Vec::new();
    for folder in folders.iter().filter_map(WorkspaceFolder::local_path) {
        let excludes = settings.get_value(Some("files.watcherExclude"), &Overrides { resource: Some(folder), ..Overrides::default() });
        let excludes: Vec<String> = excludes.as_ref().and_then(|excludes| excludes.as_object()).into_iter().flatten().filter(|(_, on)| **on == true).map(|(pattern, _)| pattern.clone()).collect();
        let includes = settings.get_value(Some("files.watcherInclude"), &Overrides { resource: Some(folder), ..Overrides::default() });
        let includes = includes.as_ref().and_then(|includes| includes.as_array()).into_iter().flatten().filter_map(|include| include.as_str()).filter(|include| !include.is_empty());
        let included = includes.filter(|include| !Path::new(include).has_root() || is_equal_or_parent_path(Path::new(include), folder)).map(|include| normalize_path(&folder.join(include)));
        for path in std::iter::once(folder.to_path_buf()).chain(included) {
            let request = (path, excludes.clone());
            if !watched.contains(&request) {
                watched.push(request);
            }
        }
    }
    watched
}
