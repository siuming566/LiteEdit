//! The main-thread side of `window.show*Message`: workbench/api/browser/mainThreadMessageService.ts.

use futures::channel::oneshot;
use gpui::{Context, PromptLevel, Window};
use serde_json::{Value, json};

use crate::commands::Outcome;
use crate::dialog;
use crate::notifications::{Action, Notification, Run, Severity};
use crate::workbench::Workbench;


impl Workbench {
}

