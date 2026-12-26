//! platform/update/electron-main/unattendedRestartScheduler.ts: restarts to apply a downloaded update once the screen
//! has been locked for a minute, while every window can be restored exactly as it is. The caller owns the timers and
//! the OS: it passes the power events in, evaluates when a step asks, and keeps the machine awake while
//! `keep_awake_until` is ahead. No telemetry is sent (port/notes.md Privacy), so with `update.restartWhenIdle` off
//! nothing runs, as upstream's does at telemetry level NONE, and the outcomes upstream reports are not kept.

use std::time::{Duration, Instant};

use crate::workbench::unattended_restart::Readiness;


/// What the caller does next.
#[derive(Debug, PartialEq)]
pub enum Step {
    Nothing,
    EvaluateAt(Instant),
    /// `quitAndInstall({ unattended: true, relaunchInBackground })`, then `restart_returned`.
    Restart { in_background: bool },
}

/// What an evaluation reads: the windows' readiness with the app's own blockers, and the system state.
pub struct Checks {
    pub readiness: Readiness,
    /// `getSystemIdleState`, which reports the lock only shortly after the lock event.
    pub idle_state: &'static str,
    pub on_battery: bool,
    pub thermal_state: &'static str,
}

#[derive(Default)]
pub struct Scheduler {
    locked_since: Option<Instant>,
    active_when_locked: bool,
    last_window_blur: Option<Instant>,
    last_blockers: Option<Vec<&'static str>>,
    checked_since_lock: bool,
    done: bool,
    /// `pendingRestart.toVersion`: the update an unattended restart is under way for. While it is set, the windows
    /// are restored exactly on the next start (`restoreExactlyOnNextStartup`).
    pub pending: Option<String>,
    keep_awake_since: Option<Instant>,
    /// An update the last unattended restart did not install.
    failed_update_version: Option<String>,
}


impl Scheduler {















}

#[cfg(test)]
mod tests;
