//! The workbench's side of mainThreadConsole.ts, mainThreadErrors.ts and the activation errors of
//! mainThreadExtensionService.ts. The session prints each call to the port log (stderr, the window's console) and
//! answers it; the workbench gets a copy (`OBSERVED_REQ`) for the Window log and notifications.

use std::time::Instant;

use exthost::stores::{ExtensionInfo, GalleryExtension};
use exthost::session::ForwardedRequest;
use gpui::Context;
use serde_json::{Value, json};

use crate::commands::Outcome;
use crate::extension_enablement::EnablementState;
use crate::extensions_model::Extension;
use crate::notifications::{Action, Notification, Run, Severity};
use crate::output::logger::{console_log_line, to_error_message};
use crate::workbench::Workbench;


impl Workbench {





}



#[cfg(test)]
mod tests;
