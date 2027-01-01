//! Output and Library folders, and timestamped file names.

use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};

use crate::error::{Error, Result};

const FILE_PREFIX: &str = "pinakin";
const APP_DIR: &str = "Pinakin";

/// Highest collision suffix tried before giving up.
const MAX_SUFFIX: u32 = 9999;

/// Default folder for screenshots: `$XDG_PICTURES_DIR/Pinakin`, falling back
/// to `~/Pictures/Pinakin`.
pub fn default_screenshot_dir() -> Result<PathBuf> {
    if let Some(pictures) = dirs::picture_dir() {
        return Ok(pictures.join(APP_DIR));
    }
    dirs::home_dir().map(|home| home.join("Pictures").join(APP_DIR)).ok_or(Error::NoOutputDir)
}

/// Default folder for recordings: `$XDG_VIDEOS_DIR/Pinakin`, falling back to
/// `~/Videos/Pinakin`.
pub fn default_video_dir() -> Result<PathBuf> {
    if let Some(videos) = dirs::video_dir() {
        return Ok(videos.join(APP_DIR));
    }
    dirs::home_dir().map(|home| home.join("Videos").join(APP_DIR)).ok_or(Error::NoOutputDir)
}

/// The Library's default folders: the system's Pictures, Videos and Downloads
/// folders, in that order, as far as they exist. The system names them, so
/// they can be in any language. None is created.
pub fn default_library_dirs() -> Vec<PathBuf> {
    let found = [dirs::picture_dir(), dirs::video_dir(), dirs::download_dir()];
    library_dirs(found, dirs::home_dir().as_deref())
}

/// Keeps the folders that exist, once each. `home` is left out: a system
/// folder that points there would put every file in the Library.
fn library_dirs(found: [Option<PathBuf>; 3], home: Option<&Path>) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    for dir in found.into_iter().flatten() {
        if dir.is_dir() && Some(dir.as_path()) != home && !folders.contains(&dir) {
            folders.push(dir);
        }
    }
    folders
}

/// Pinakin's state folder, for the audit log, approvals and restore tokens:
/// `$XDG_STATE_HOME/pinakin` on Linux; on Windows and macOS, `pinakin` in
/// the local data folder (`%LOCALAPPDATA%`, `~/Library/Application Support`),
/// as they have no state folder of their own (D113).
pub fn state_dir() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    let base = dirs::state_dir();
    #[cfg(not(target_os = "linux"))]
    let base = dirs::data_local_dir();
    base.map(|d| d.join("pinakin"))
}

/// Expands a leading `~` or `~/` to the home directory.
pub fn expand_tilde(raw: &str) -> Result<PathBuf> {
    let rest = match raw.strip_prefix('~') {
        None => return Ok(PathBuf::from(raw)),
        Some("") => "",
        Some(rest) => match rest.strip_prefix('/') {
            Some(rest) => rest,
            // `~user/...` is not supported.
            None => return Ok(PathBuf::from(raw)),
        },
    };
    let home = dirs::home_dir().ok_or(Error::NoOutputDir)?;
    Ok(if rest.is_empty() { home } else { home.join(rest) })
}

/// File name for a capture taken at `ts`, e.g. `pinakin-2026-12-15_15-45-03.png`.
///
/// `n` is the collision counter: 0 gives the plain name, 2 and up append `-n`.
pub fn timestamped_name(ts: &DateTime<Local>, ext: &str, n: u32) -> String {
    let stamp = ts.format("%Y-%m-%d_%H-%M-%S");
    if n == 0 { format!("{FILE_PREFIX}-{stamp}.{ext}") } else { format!("{FILE_PREFIX}-{stamp}-{n}.{ext}") }
}

/// Creates `dir` if needed, then atomically creates a new, empty file in it
/// with a timestamped name that does not collide with an existing file.
pub fn create_unique_file(dir: &Path, ts: &DateTime<Local>, ext: &str) -> Result<(PathBuf, File)> {
    fs::create_dir_all(dir).map_err(|e| Error::io(format!("creating {}", dir.display()), e))?;

    for n in std::iter::once(0).chain(2..=MAX_SUFFIX) {
        let path = dir.join(timestamped_name(ts, ext, n));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Error::io(format!("creating {}", path.display()), e)),
        }
    }
    Err(Error::io(format!("no free file name in {}", dir.display()), ErrorKind::AlreadyExists.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn ts() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 5, 9, 4, 3).unwrap()
    }

    #[test]
    fn name_is_zero_padded_and_sortable() {
        assert_eq!(timestamped_name(&ts(), "png", 0), "pinakin-2026-12-05_09-04-03.png");
    }

    #[test]
    fn name_with_collision_suffix() {
        assert_eq!(timestamped_name(&ts(), "jpg", 3), "pinakin-2026-12-05_09-04-03-3.jpg");
    }

    #[test]
    fn create_unique_file_creates_missing_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("a/b");
        let (path, _) = create_unique_file(&dir, &ts(), "png").unwrap();
        assert_eq!(path, dir.join("pinakin-2026-12-05_09-04-03.png"));
        assert!(path.is_file());
    }

    #[test]
    fn create_unique_file_never_overwrites() {
        let tmp = tempfile::tempdir().unwrap();
        let first = tmp.path().join("pinakin-2026-12-05_09-04-03.png");
        fs::write(&first, b"keep").unwrap();

        let (second, _) = create_unique_file(tmp.path(), &ts(), "png").unwrap();
        let (third, _) = create_unique_file(tmp.path(), &ts(), "png").unwrap();

        assert_eq!(second, tmp.path().join("pinakin-2026-12-05_09-04-03-2.png"));
        assert_eq!(third, tmp.path().join("pinakin-2026-12-05_09-04-03-3.png"));
        assert_eq!(fs::read(&first).unwrap(), b"keep");
    }

    #[test]
    fn tilde_expands_to_home() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(expand_tilde("~").unwrap(), home);
        assert_eq!(expand_tilde("~/Pictures/Pinakin").unwrap(), home.join("Pictures/Pinakin"));
        assert_eq!(expand_tilde("/abs/~/x").unwrap(), PathBuf::from("/abs/~/x"));
        assert_eq!(expand_tilde("~other/x").unwrap(), PathBuf::from("~other/x"));
    }

    #[test]
    fn library_dirs_keep_existing_folders_in_order() {
        let tmp = tempfile::tempdir().unwrap();
        let (pictures, videos) = (tmp.path().join("Bilder"), tmp.path().join("Vidéos"));
        fs::create_dir(&pictures).unwrap();
        fs::create_dir(&videos).unwrap();

        let found = [Some(videos.clone()), None, Some(pictures.clone())];
        assert_eq!(library_dirs(found, None), [videos, pictures]);
    }

    #[test]
    fn library_dirs_leave_out_what_is_not_a_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("missing");
        let file = tmp.path().join("file");
        fs::write(&file, b"").unwrap();

        let found = [Some(missing.clone()), Some(file), None];
        assert!(library_dirs(found, None).is_empty());
        assert!(!missing.exists(), "a missing folder is not created");
    }

    #[test]
    fn library_dirs_leave_out_home_and_repeats() {
        let home = tempfile::tempdir().unwrap();
        let shared = home.path().join("shared");
        fs::create_dir(&shared).unwrap();

        let found = [Some(home.path().to_owned()), Some(shared.clone()), Some(shared.clone())];
        assert_eq!(library_dirs(found, Some(home.path())), [shared]);
    }

    #[test]
    fn default_dir_ends_with_app_dir() {
        // Depends on the environment, but must always end in our folder when it resolves.
        if let Ok(dir) = default_screenshot_dir() {
            assert!(dir.ends_with(APP_DIR));
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod macos_tests {
    use super::*;

    #[test]
    fn folders_are_in_the_macos_places() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(state_dir().unwrap(), home.join("Library/Application Support/pinakin"));
        assert_eq!(default_screenshot_dir().unwrap(), home.join("Pictures/Pinakin"));
        assert_eq!(default_video_dir().unwrap(), home.join("Movies/Pinakin"));
    }
}
