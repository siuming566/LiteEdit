//! Settings import (port feature, Artur; no upstream counterpart): settings, keybindings, snippets and the extension
//! list of a VS Code (Stable or Insiders), Cursor or VSCodium user data folder, written into the current profile. Settings and
//! extensions of what the port removed by decision (AI, sign-in, Microsoft services, telemetry, remote) are left out.

use std::path::{Path, PathBuf};

use config::configuration::Configuration;
use config::json::{self, ParseOptions, Segment};
use config::json_edit::{apply_edits, set_property};
use config::service::{formatting_options, write_user_data_file};
use serde_json::{Map, Value};

/// An editor whose user data can be imported.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub name: &'static str,
    /// `<user data>/User`.
    pub user_dir: PathBuf,
    /// The extensions folder with its `extensions.json`.
    pub extensions_dir: PathBuf,
    /// `~/<sharedDataFolderName>` of its product.json, with the shared storage.
    pub shared_dir: PathBuf,
}



/// What one source holds that the port takes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Import {
    pub settings: Map<String, Value>,
    /// The `keybindings.json` entries.
    pub keybindings: Vec<Value>,
    /// `keybindings.json` as written, comments included.
    pub keybindings_text: String,
    /// Snippet files by their name in the snippets folder.
    pub snippets: Vec<(String, PathBuf)>,
    /// Gallery extension ids, lowercased.
    pub extensions: Vec<String>,
    /// The ones of `extensions` disabled there.
    pub disabled_extensions: Vec<String>,
    /// The global storage entries a profile export carries as its UI state (view locations, pinned and hidden views).
    pub ui_state: Map<String, Value>,
    /// The `history.recentlyOpenedPathsList` entries: folders, workspaces and files.
    pub recently_opened: Vec<Value>,
}










/// What `write` changed, for the report.
#[derive(Debug, Default, PartialEq)]
pub struct Written {
    pub settings: usize,
    pub keybindings: usize,
    pub snippets: usize,
}

/// The profile files the import writes.
pub struct Target<'a> {
    pub settings: &'a Path,
    pub keybindings: &'a Path,
    pub snippets_home: &'a Path,
}






#[cfg(test)]
mod tests;
