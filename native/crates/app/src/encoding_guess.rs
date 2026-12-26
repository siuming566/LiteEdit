//! Native encoding detection. Explicit encoding choices are handled by the file service.
use std::path::Path;
use config::service::Settings;

pub fn detect(bytes: &[u8], _settings: &Settings, _path: Option<&Path>, _auto_guess: bool) -> Option<String> {
    files::encoding::detect(bytes).encoding.map(str::to_owned)
}
