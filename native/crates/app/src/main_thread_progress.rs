//! The main-thread side of `window.withProgress`: workbench/api/browser/mainThreadProgress.ts with the notification
//! and window locations of workbench/services/progress/browser/progressService.ts.

use std::time::{Duration, Instant};

use futures::channel::oneshot;
use gpui::{Context, Window};
use serde_json::{Value, json};

use crate::command_palette::strip_icons;
use crate::commands::Outcome;
use crate::main_thread_status_bar::StatusEntry;
use crate::notifications::{Action, Notification, Priority, Progress, Run, Severity};
use crate::workbench::Workbench;

/// `withProgress`: window progress waits this long before its silent notification shows; `withWindowProgress`
/// waits as long before the status entry shows and keeps it at least as long.
const WINDOW_DELAY: Duration = Duration::from_millis(150);

/// A running `$startProgress` task: the `progressStateModel` of `withNotificationProgress`.
pub struct ProgressTask {
    title: Option<String>,
    /// The latest step's message, which `updateNotification` joins to the title.
    step_message: Option<String>,
    /// The latest step message that had one, which the window progress keeps showing.
    window_message: Option<String>,
    source: Option<String>,
    source_id: Option<String>,
    cancellable: Option<String>,
    extension_id: Option<String>,
    priority: Priority,
    delayed: bool,
    started: Instant,
    /// Set once the delayed notification is scheduled; its increment is the step that scheduled it.
    scheduled: bool,
    /// The notification's key once it shows, and when.
    notification: Option<(u64, Instant)>,
    /// Ended, while the window progress status entry stays its minimum time.
    ended: bool,
}

impl ProgressTask {
}

impl Workbench {





    /// `updateWindowProgress`: the newest progress whose notification is neither a toast nor in the open center, as
    /// the `status.progress` entry that shows the notifications on click.
    pub(crate) fn window_progress_entry(&self, now: Instant) -> Option<StatusEntry> {
        let ui = &self.notifications;
        let mut tasks: Vec<_> = ui.progress.values().filter_map(|task| Some((task, task.notification?))).collect();
        tasks.sort_by_key(|(_, (_, shown))| std::cmp::Reverse(*shown));
        let (task, _) = tasks.into_iter().find(|(task, (key, shown))| {
            let open = ui.model.item(*key).is_some();
            let hidden = !open || !(ui.center_visible || ui.toast_shown(*key));
            hidden && now >= *shown + WINDOW_DELAY && (open || task.ended)
        })?;
        let title = task.title.as_deref().map(strip_icons);
        let message = task.window_message.as_deref().map(strip_icons);
        let (text, tooltip) = match (title, message, &task.source) {
            (Some(title), Some(message), source) => {
                let text = crate::nls::localize_args("vs/workbench/services/progress/browser/progressService#progress.text2", "{0}: {1}", &[&title, &message]);
                (
                    text.clone(),
                    source
                        .as_ref()
                        .map_or(text, |source| crate::nls::localize_args("vs/workbench/services/progress/browser/progressService#progress.title3", "[{0}] {1}: {2}", &[source, &title, &message])),
                )
            }
            (Some(text), None, source) | (None, Some(text), source) => (
                text.clone(),
                source.as_ref().map_or(text.clone(), |source| crate::nls::localize_args("vs/workbench/services/progress/browser/progressService#progress.title2", "[{0}]: {1}", &[source, &text])),
            ),
            (None, None, _) => return None,
        };
        Some(StatusEntry {
            entry_id: "status.progress".into(),
            extension_id: None,
            id: "status.progress".into(),
            name: crate::nls::localize_key(Some("vs/workbench/services/progress/browser/progressService#status.progress"), "Progress Message").into(),
            text,
            tooltip: Some(Value::String(strip_icons(&tooltip).trim().to_owned())),
            command: Some(json!("notifications.showList")),
            color: None,
            background_color: None,
            kind: None,
            align_left: true,
            priority: f64::MIN,
            secondary: 0,
            show_progress: true,
        })
    }
}
