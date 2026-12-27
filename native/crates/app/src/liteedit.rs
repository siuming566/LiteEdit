//! Product boundaries shared by the command registry, palette and menus.
use crate::menus::{Entry, MenuId};

pub(crate) fn enabled(id: &str) -> bool {
    const REMOVED: &[&str] = &[
        "workbench.view.scm", "workbench.view.debug", "workbench.view.extensions",
        "workbench.view.testing", "workbench.action.debug", "workbench.debug.",
        "workbench.action.terminal", "workbench.action.tasks", "workbench.action.task.",
        "workbench.extensions.", "workbench.action.extension", "workbench.action.openExtension",
        "workbench.action.showExtension", "workbench.panel.terminal", "workbench.panel.repl",
        "workbench.action.chat", "workbench.action.remote", "workbench.action.openRemote",
        "workbench.action.configureRuntimeArguments", "workbench.action.openProcessExplorer",
        "workbench.action.openIssueReporter", "workbench.action.openSettingsSync",
        "git.", "git-base.", "scm.", "debug.", "testing.", "extension.", "extensions.",
        "terminal.", "tasks.", "update.", "chat.", "remote.", "settingsSync.",
    ];
    !REMOVED.iter().any(|prefix| id.starts_with(prefix))
}

pub(crate) fn menu_entry(entry: &Entry) -> bool {
    match entry {
        Entry::Command { id, .. } => enabled(id),
        Entry::Submenu { submenu, .. } => !matches!(submenu, MenuId::MenubarDebugMenu | MenuId::MenubarTerminalMenu),
    }
}

pub fn uri_from_string(uri: &str) -> serde_json::Value {
    match crate::editor_history::file_path(uri) {
        Some(path) => exthost::scan::file_uri(std::path::Path::new(&path)),
        None => {
            let (scheme, path) = uri.split_once(':').unwrap_or(("file", uri));
            serde_json::json!({ "$mid": 1, "scheme": scheme, "authority": "", "path": path, "query": "", "fragment": "" })
        }
    }
}

pub fn uri_string(uri: &serde_json::Value) -> String {
    let part = |key: &str| uri[key].as_str().unwrap_or_default();
    let mut text = crate::editor::uri_string(part("scheme"), std::path::Path::new(part("path")));
    if !part("authority").is_empty() {
        text = text.replacen(':', &format!("://{}", part("authority")), 1);
    }
    if !part("query").is_empty() {
        text.push('?');
        text.push_str(part("query"));
    }
    if !part("fragment").is_empty() {
        text.push('#');
        text.push_str(part("fragment"));
    }
    text
}

pub fn generate_uuid() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the OS random source is readable");
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

pub(crate) fn format_size(size: u64) -> String {
    const KB: f64 = 1024.;
    let size = size as f64;
    match size {
        size if size < KB => crate::nls::localize_args("vs/platform/files/common/files#sizeB", "{0}B", &[&size.to_string()]),
        size if size < KB * KB => crate::nls::localize_args("vs/platform/files/common/files#sizeKB", "{0}KB", &[&format!("{:.2}", size / KB)]),
        size if size < KB * KB * KB => crate::nls::localize_args("vs/platform/files/common/files#sizeMB", "{0}MB", &[&format!("{:.2}", size / KB / KB)]),
        size if size < KB * KB * KB * KB => crate::nls::localize_args("vs/platform/files/common/files#sizeGB", "{0}GB", &[&format!("{:.2}", size / KB / KB / KB)]),
        size => crate::nls::localize_args("vs/platform/files/common/files#sizeTB", "{0}TB", &[&format!("{:.2}", size / KB / KB / KB / KB)]),
    }
}

pub fn uri_path(location: &std::path::Path) -> String {
    crate::uri::Uri::file(&location.to_string_lossy()).path
}

pub fn join_path(root: &std::path::Path, relative: &str) -> std::path::PathBuf {
    let mut location = root.to_path_buf();
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                location.pop();
            }
            segment => location.push(segment),
        }
    }
    location
}
