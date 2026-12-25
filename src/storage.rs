//! Where the library lives on disk, and how the starter shelf is planted.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::core::Library;
use crate::core::sample;
use crate::theme;

const SEED_ART: [(&str, &[u8]); 4] = [
    (
        "kyoto-dusk.png",
        include_bytes!("../assets/seed/kyoto-dusk.png"),
    ),
    (
        "tidal-garden.png",
        include_bytes!("../assets/seed/tidal-garden.png"),
    ),
    (
        "one-piece-cover.png",
        include_bytes!("../assets/seed/one-piece-cover.png"),
    ),
    (
        "tower-of-god-cover.png",
        include_bytes!("../assets/seed/tower-of-god-cover.png"),
    ),
];

/// Locations used by the app's local library.
#[derive(Debug, Clone)]
pub struct Paths {
    /// The JSON library file.
    pub library: PathBuf,
    /// Saved application preferences.
    pub settings: PathBuf,
    /// Directory where starter artwork is written.
    pub seed_dir: PathBuf,
}

/// User preferences that are not part of the bookmark collection.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Display name of the selected theme.
    pub theme: String,
    /// Whether the sidebar is collapsed to an icon rail.
    pub sidebar_collapsed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: String::from(theme::DEFAULT_NAME),
            sidebar_collapsed: false,
        }
    }
}

/// Resolve the user's data directory for bkmrk.
pub fn paths() -> Paths {
    let base = ProjectDirs::from("dev", "bkmrk", "bkmrk")
        .map(|directories| directories.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".bkmrk"));

    Paths {
        library: base.join("library.json"),
        settings: base.join("settings.json"),
        seed_dir: base.join("sample-art"),
    }
}

/// Load the saved library, planting the starter shelf on first launch.
pub fn load_or_seed(paths: &Paths) -> (Library, Option<String>) {
    match Library::load_from(&paths.library) {
        Ok(Some(library)) => (library, None),
        Ok(None) => match plant_starter(paths) {
            Ok(library) => (library, None),
            Err(error) => (
                sample::starter(&paths.seed_dir),
                Some(format!("Could not save the starter shelf: {error}")),
            ),
        },
        Err(error) => match plant_starter(paths) {
            Ok(library) => (
                library,
                Some(format!(
                    "Couldn't read the saved library ({error}); started from the starter shelf."
                )),
            ),
            Err(seed_error) => (
                sample::starter(&paths.seed_dir),
                Some(format!(
                    "Couldn't read the saved library ({error}) or save a fresh one ({seed_error})."
                )),
            ),
        },
    }
}

/// Read saved preferences. A missing file means defaults.
pub fn load_settings(paths: &Paths) -> io::Result<Settings> {
    if !paths.settings.exists() {
        return Ok(Settings::default());
    }
    let contents = fs::read_to_string(&paths.settings)?;
    serde_json::from_str(&contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))
}

/// Write saved preferences.
pub fn save_settings(paths: &Paths, settings: &Settings) -> io::Result<()> {
    if let Some(parent) = paths.settings.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(settings)
        .map_err(|error| io::Error::other(error.to_string()))?;
    fs::write(&paths.settings, json)
}

/// Delete starter artwork that is no longer referenced by any bookmark.
pub fn cleanup_seed_art(paths: &Paths, library: &Library) {
    for (name, _) in SEED_ART {
        let target = paths.seed_dir.join(name);
        let referenced = library
            .bookmarks
            .iter()
            .filter_map(|bookmark| bookmark.local_image.as_deref())
            .any(|local| Path::new(local) == target);
        if !referenced {
            let _ = fs::remove_file(&target);
        }
    }
    let _ = fs::remove_dir(&paths.seed_dir);
}

fn plant_starter(paths: &Paths) -> io::Result<Library> {
    write_seed_art(&paths.seed_dir)?;
    let library = sample::starter(&paths.seed_dir);
    library.save_to(&paths.library)?;
    Ok(library)
}

fn write_seed_art(seed_dir: &Path) -> io::Result<()> {
    fs::create_dir_all(seed_dir)?;
    for (name, bytes) in SEED_ART {
        let target = seed_dir.join(name);
        if !target.exists() {
            fs::write(target, bytes)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_settings_files_default_the_sidebar_to_expanded() {
        let settings: Settings = serde_json::from_str(r#"{"theme":"Light"}"#).unwrap();
        assert_eq!(settings.theme, "Light");
        assert!(!settings.sidebar_collapsed);
    }
}
