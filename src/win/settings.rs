//! Where the settings file lives. What is in it is decided in `shell`.

use std::fs;
use std::path::PathBuf;

use crate::shell::{parse_settings, settings_text, Settings};

/// `%APPDATA%\clawdpet\settings.ini`.
fn path() -> Option<PathBuf> {
    let folder = std::env::var_os("APPDATA").filter(|folder| !folder.is_empty())?;
    Some(PathBuf::from(folder).join("clawdpet").join("settings.ini"))
}

/// The saved settings, or the defaults when there are none to read.
pub fn load() -> Settings {
    path()
        .and_then(|path| fs::read_to_string(path).ok())
        .map(|text| parse_settings(&text))
        .unwrap_or_default()
}

/// A failed save is not worth bothering the user: the pet just forgets.
pub fn save(settings: &Settings) {
    let Some(path) = path() else {
        return;
    };
    if let Some(folder) = path.parent() {
        let _ = fs::create_dir_all(folder);
    }
    let _ = fs::write(path, settings_text(settings));
}
