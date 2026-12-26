//! The main-thread side of output channels and loggers: workbench/api/browser/mainThreadOutputService.ts and
//! mainThreadLogService.ts.

use std::path::PathBuf;

use exthost::session::ForwardedRequest;
use gpui::{Context, Window};
use serde_json::{Value, json};

use crate::commands::Outcome;
use crate::output::logger_from_json;
use crate::workbench::Workbench;


impl Workbench {
}
