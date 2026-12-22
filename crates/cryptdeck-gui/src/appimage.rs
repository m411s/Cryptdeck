//! Find the `.AppImage` file this copy runs from.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The `.AppImage` file Cryptdeck was started from, if any.
pub fn current() -> Option<PathBuf> {
    from_env(
        std::env::var_os("APPIMAGE"),
        std::env::var_os("APPDIR"),
        &std::env::current_exe().ok()?,
    )
}

/// Programs started from an AppImage inherit its `APPIMAGE` and `APPDIR`. So
/// the variables only count when `exe` really is inside `APPDIR`; otherwise
/// Cryptdeck would update or autostart some other app's file.
fn from_env(appimage: Option<OsString>, appdir: Option<OsString>, exe: &Path) -> Option<PathBuf> {
    let appimage = appimage.filter(|p| !p.is_empty())?;
    let appdir = appdir.filter(|p| !p.is_empty())?;
    let appdir = Path::new(&appdir).canonicalize().ok()?;
    let inside = exe.canonicalize().ok()?.starts_with(appdir);
    inside.then(|| appimage.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_our_own_appimage_counts() {
        let base = std::env::temp_dir().join(format!("cryptdeck-appimage-{}", std::process::id()));
        let ours = base.join("ours");
        let other = base.join("other");
        fs::create_dir_all(ours.join("usr/bin")).unwrap();
        fs::create_dir_all(&other).unwrap();
        let exe = ours.join("usr/bin/cryptdeck");
        fs::write(&exe, "").unwrap();

        let find = |appimage: &str, appdir: Option<&Path>| {
            from_env(Some(appimage.into()), appdir.map(Into::into), &exe)
        };
        let own = find("/apps/Cryptdeck.AppImage", Some(&ours));
        let inherited = find("/apps/Editor.AppImage", Some(&other));
        let missing_dir = find("/apps/Editor.AppImage", None);
        let empty_dir = find("/apps/Editor.AppImage", Some(Path::new("")));
        let gone_dir = find("/apps/Editor.AppImage", Some(&base.join("gone")));
        let empty = find("", Some(&ours));
        let unset = from_env(None, Some(ours.clone().into()), &exe);
        fs::remove_dir_all(&base).unwrap();

        assert_eq!(own, Some(PathBuf::from("/apps/Cryptdeck.AppImage")));
        for none in [inherited, missing_dir, empty_dir, gone_dir, empty, unset] {
            assert_eq!(none, None);
        }
    }
}
