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
