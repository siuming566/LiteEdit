//! extensionBisect.ts: `ExtensionBisectService` with its state in the application storage across reloads, the
//! `ExtensionBisectUi` prompt of a window that starts while a bisect runs, and the Start, Continue and Stop
//! Extension Bisect commands.

use crate::nls::localize_key;
use gpui::{Context, PromptLevel, Window};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use storage::Storage;

use super::Workbench;
use crate::commands::Outcome;
use crate::dialog::{self, InTests};
use crate::extension_enablement::{Enablement, EnablementState, Identifier};
use crate::notifications::{Action, Notification, Priority, Run, Severity};

const STORAGE_KEY: &str = "extensionBisectState";

/// `BisectState`: the user extensions at the start; the ones from `mid` up to `high` are disabled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BisectState {
    pub extensions: Vec<String>,
    pub low: usize,
    pub high: usize,
    pub mid: usize,
}

impl BisectState {

    /// `BisectState.fromJSON` of the stored state; a state that does not parse is no bisect.
    pub fn read(storage: &Storage) -> Option<BisectState> {
        serde_json::from_str(storage.get(STORAGE_KEY)?).ok()
    }

    /// `isDisabledByBisect` for an extension that is not under development.
    pub fn is_disabled(&self, id: &str) -> bool {
        self.extensions.iter().enumerate().any(|(index, extension)| extension == id && index >= self.mid && index < self.high)
    }

}







impl Workbench {




}

#[cfg(test)]
mod tests;
