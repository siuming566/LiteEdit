//! Session flags and startup delay shared by window restoration and timing.
use std::time::Duration;

pub(super) const EVENTUALLY: Duration = Duration::from_millis(2500);
pub(crate) const SESSION_ARGUMENTS: [&str; 9] = ["disable-extensions", "disable-extension", "disable-layout-restore", "enable-proposed-api", "inspect-extensions", "inspect-brk-extensions", "profile", "profile-temp", "use-inmemory-secretstorage"];
