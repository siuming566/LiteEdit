//! debugMemory.ts `DebugMemoryFileSystemProvider` over debugModel.ts `MemoryRegion`, which the extension host's
//! `workspace.fs` reaches through `main_thread_files.rs`, and variablesView.ts VIEW_MEMORY_ID, which opens a
//! variable's memory in the hex editor.

use std::sync::LazyLock;

use base64::Engine;
use exthost::main_thread_files::DEBUG_MEMORY_SCHEME;
use futures::channel::oneshot;
use gpui::{Context, Window};
use regex::Regex;
use serde_json::{Value, json};

use super::Workbench;
use super::debug_service::{answer, on_workbench};
use crate::commands::Outcome;
use crate::debug::session::State;


/// The most bytes one read or write moves: the hex editor asks for 4 KB pages, a larger range comes from no adapter.
const MAX_RANGE: u64 = 1 << 24;
/// `Number.MAX_SAFE_INTEGER`: the DAP offset is a JavaScript number.
const MAX_OFFSET: u64 = (1 << 53) - 1;

static RANGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"range=([0-9]+):([0-9]+)").unwrap());

/// A `vscode-debug-memory` resource: its session, memory reference and `range=from:to` query.
#[derive(Debug, PartialEq)]
struct MemoryResource {
    session_id: String,
    memory_reference: String,
    range: Option<(u64, u64)>,
}


/// debugMemory.ts `parseUri`. The range comes from an extension: it must be in order, a JavaScript integer, and at most
/// `MAX_RANGE` long.
fn parse_memory_uri(uri: &Value) -> Result<MemoryResource, Value> {
    let scheme = uri["scheme"].as_str().unwrap_or_default();
    if scheme != DEBUG_MEMORY_SCHEME {
        return Err(provider_error(files::FILE_NOT_FOUND, format!("Cannot open file with scheme {scheme}")));
    }
    let memory_reference = uri["path"].as_str().unwrap_or_default().split('/').nth(1).map(crate::uri::percent_decode).unwrap_or_default();
    if memory_reference.is_empty() {
        return Err(provider_error(files::FILE_NOT_FOUND, "Memory reference not found"));
    }
    let range = match RANGE.captures(uri["query"].as_str().unwrap_or_default()) {
        None => None,
        Some(captures) => {
            let (from, to) = (captures[1].parse::<u64>(), captures[2].parse::<u64>());
            match (from, to) {
                (Ok(from), Ok(to)) if from <= to && to <= MAX_OFFSET && to - from <= MAX_RANGE => Some((from, to)),
                _ => return Err(provider_error(files::FILE_NOT_FOUND, format!("Invalid memory range {}", &captures[0]))),
            }
        }
    };
    Ok(MemoryResource { session_id: uri["authority"].as_str().unwrap_or_default().to_owned(), memory_reference, range })
}

fn provider_error(code: &str, message: impl Into<String>) -> Value {
    let error = files::provider_error(code, message);
    json!({ "name": error.name, "message": error.message })
}


impl Workbench {




    /// debugMemory.ts `watch`: the session's memory resources are deleted once it runs or ends (the hex editor closes
    /// them), and changed when a `memory` event invalidates their reference.
    pub(super) fn debug_memory_session_changed(&mut self, session_id: &str, invalidated_reference: Option<&str>) {
        let focused_thread = self.debug.focus.thread.filter(|_| self.debug.focus.session.as_deref() == Some(session_id));
        let state = self.debug.session(session_id).map_or(State::Inactive, |session| session.state(focused_thread));
        let ran = matches!(state, State::Running | State::Inactive) && invalidated_reference.is_none();
        let mut touched = Vec::new();
        for resource in &self.debug.memory_resources {
            let Ok(memory) = parse_memory_uri(resource) else { continue };
            if memory.session_id == session_id && (ran || invalidated_reference == Some(memory.memory_reference.as_str())) {
                touched.push(resource.clone());
            }
        }
        if touched.is_empty() {
            return;
        }
        let event = match ran {
            true => {
                self.debug.memory_resources.retain(|resource| !touched.contains(resource));
                json!({ "created": [], "changed": [], "deleted": touched })
            }
            false => json!({ "created": [], "changed": touched, "deleted": [] }),
        };
        drop(self.host.call("ExtHostFileSystemEventService", "$onFileEvent", vec![event]));
    }
}


#[cfg(test)]
mod tests;
