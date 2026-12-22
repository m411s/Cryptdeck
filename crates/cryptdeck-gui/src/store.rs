//! What Cryptdeck remembers between runs: the volumes the user has added
//! (`volumes.json`) and their settings (`settings.json`).
//!
//! Only paths are stored, never passwords, PIMs or keyfiles. The files live
//! in the platform's config folder (e.g. `~/.config/cryptdeck` on Linux), or
//! in `$CRYPTDECK_CONFIG_DIR` if that is set. On Unix only their owner can
//! read them: the list shows which files are encrypted volumes.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "volumes.json";
const SETTINGS_FILE: &str = "settings.json";
const VERSION: u32 = 1;

/// User settings. Missing fields (e.g. from an older version) take their
/// defaults.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    pub lock_on_sleep: bool,
    pub lock_on_screen_lock: bool,
    /// Start Cryptdeck (in the tray) when the user logs in.
    pub start_at_login: bool,
    /// Light, dark, or follow the system.
    pub theme: crate::style::ThemePref,
    /// Look for new releases on GitHub now and then.
    pub check_for_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lock_on_sleep: true,
            lock_on_screen_lock: false,
            start_at_login: false,
            theme: crate::style::ThemePref::System,
            check_for_updates: true,
        }
    }
}

pub fn load_settings() -> Settings {
    config_dir()
        .and_then(|dir| fs::read(dir.join(SETTINGS_FILE)).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save_settings(settings: &Settings) -> io::Result<()> {
    let dir =
        config_dir().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no config folder"))?;
    write_atomic(
        &dir.join(SETTINGS_FILE),
        &serde_json::to_vec_pretty(settings)?,
    )
}

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    volumes: Vec<PathBuf>,
}

pub fn config_dir() -> Option<PathBuf> {
    std::env::var_os("CRYPTDECK_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| dirs::config_dir().map(|d| d.join("cryptdeck")))
}

/// Load the saved volumes. A missing or unreadable file means an empty list:
/// losing the list is an inconvenience, not a reason to refuse to start.
pub fn load() -> Vec<PathBuf> {
    config_dir()
        .and_then(|dir| load_from(&dir.join(FILE_NAME)).ok())
        .unwrap_or_default()
}

pub fn save(volumes: &[PathBuf]) -> io::Result<()> {
    let dir =
        config_dir().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no config folder"))?;
    save_to(&dir.join(FILE_NAME), volumes)
}

fn load_from(path: &Path) -> io::Result<Vec<PathBuf>> {
    let file: File = serde_json::from_slice(&fs::read(path)?)?;
    Ok(file.volumes)
}

fn save_to(path: &Path, volumes: &[PathBuf]) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(&File {
        version: VERSION,
        volumes: volumes.to_vec(),
    })?;
    write_atomic(path, &json)
}

/// Write via a temporary file and rename, so a crash mid-write can't leave
/// a truncated file behind.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        create_private_dir(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut file = open_private(&tmp, fs::OpenOptions::new().write(true).truncate(true))?;
    file.write_all(bytes)?;
    drop(file);
    fs::rename(&tmp, path)
}

/// Create a folder, and any missing parents, that only the user can open.
/// An existing folder is left alone.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// Open a file for writing, creating it if needed, that only the user can
/// read. An existing file is tightened before anything is written to it.
pub fn open_private(path: &Path, options: &mut fs::OpenOptions) -> io::Result<fs::File> {
    options.create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    let file = options.open(path)?;
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    Ok(file)
}

/// Tighten what earlier versions wrote with the system's default
/// permissions. Problems are ignored: they are no reason to refuse to start.
#[cfg(unix)]
pub fn tighten_permissions() {
    // A folder picked with CRYPTDECK_CONFIG_DIR may hold other things that
    // are shared on purpose, so only its Cryptdeck files are changed.
    let own_folder = std::env::var_os("CRYPTDECK_CONFIG_DIR").is_none();
    if let Some(dir) = config_dir() {
        tighten(&dir, own_folder);
    }
}

#[cfg(unix)]
fn tighten(dir: &Path, own_folder: bool) {
    use std::os::unix::fs::PermissionsExt;

    if own_folder && dir.is_dir() {
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    for name in [
        FILE_NAME,
        SETTINGS_FILE,
        crate::update::LOG_FILE,
        crate::update::OLD_LOG_FILE,
    ] {
        let _ = fs::set_permissions(dir.join(name), fs::Permissions::from_mode(0o600));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let dir = std::env::temp_dir().join(format!("cryptdeck-store-{}", std::process::id()));
        let path = dir.join(FILE_NAME);
        let volumes = vec![PathBuf::from("/a/one.hc"), PathBuf::from("/b/two words.hc")];

        save_to(&path, &volumes).unwrap();
        assert_eq!(load_from(&path).unwrap(), volumes);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    #[cfg(unix)]
    fn saved_files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("cryptdeck-private-{}", std::process::id()));
        let path = dir.join(FILE_NAME);
        save_to(&path, &[PathBuf::from("/a.hc")]).unwrap();
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&path), 0o600);

        // Neither a readable old file nor a leftover temporary one matters.
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, "leftover, longer than what is saved next".repeat(9)).unwrap();
        for p in [&path, &tmp] {
            fs::set_permissions(p, fs::Permissions::from_mode(0o644)).unwrap();
        }
        save_to(&path, &[PathBuf::from("/b.hc")]).unwrap();
        assert_eq!(mode(&path), 0o600);
        assert_eq!(load_from(&path).unwrap(), [PathBuf::from("/b.hc")]);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn tightens_files_from_earlier_versions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("cryptdeck-tighten-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        let names = [
            "volumes.json",
            "settings.json",
            "update.log",
            "update.log.old",
        ];
        for name in names.into_iter().chain(["other.txt"]) {
            fs::write(dir.join(name), "").unwrap();
            fs::set_permissions(dir.join(name), fs::Permissions::from_mode(0o644)).unwrap();
        }

        tighten(&dir, false);
        assert_eq!(mode(&dir), 0o755);
        for name in names {
            assert_eq!(mode(&dir.join(name)), 0o600, "{name}");
        }
        assert_eq!(mode(&dir.join("other.txt")), 0o644);

        tighten(&dir, true);
        assert_eq!(mode(&dir), 0o700);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn settings_default_and_fill_missing_fields() {
        assert!(Settings::default().lock_on_sleep);
        assert!(!Settings::default().lock_on_screen_lock);
        let partial: Settings = serde_json::from_str(r#"{"lock_on_screen_lock": true}"#).unwrap();
        assert_eq!(
            partial,
            Settings {
                lock_on_sleep: true,
                lock_on_screen_lock: true,
                start_at_login: false,
                theme: crate::style::ThemePref::System,
                check_for_updates: true,
            }
        );
    }

    #[test]
    fn missing_file_is_an_error_not_a_panic() {
        assert!(load_from(Path::new("/definitely/not/here.json")).is_err());
    }
}
