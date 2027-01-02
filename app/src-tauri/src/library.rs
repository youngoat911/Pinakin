//! The Library: the user's own photos and videos, in the folders chosen in
//! `[library] folders`. It is separate from the gallery, which holds
//! Pinakin's captures, and agents can't reach it.

use std::path::{Component, Path, PathBuf};

use pinakin_core::Config;
use pinakin_library::kind_of;

use crate::error::{Result, UiError};
use crate::library_thumbs::LibraryThumbs;

/// `path` with links resolved, if it is then a photo or video inside one of
/// the Library folders. Act on the path returned, not on `path`.
pub fn library_file(path: &Path, config: &Config) -> Result<PathBuf> {
    let refuse = || {
        UiError::new("path_not_allowed", format!("{} is not a photo or video in the Library", path.display()))
    };
    // `..` is refused even where it would lead back into a folder.
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(refuse());
    }
    let real = path.canonicalize().map_err(|e| UiError::io(path.display(), e))?;
    // A folder that can't be resolved holds nothing. `starts_with` compares
    // whole names, so `/a/photos-old` isn't inside `/a/photos`.
    let inside = config
        .library
        .folders
        .iter()
        .filter_map(|d| d.canonicalize().ok())
        .any(|d| d.is_dir() && real.starts_with(d));
    if inside && real.is_file() && kind_of(&real).is_some() { Ok(real) } else { Err(refuse()) }
}

/// Move a photo or video to the desktop Trash. A failed move leaves the file
/// alone, including on volumes where the desktop has no Trash. Once it has
/// moved, its thumbnail in `thumbs` is removed.
pub fn trash_file(path: &Path, config: &Config, thumbs: Option<&LibraryThumbs>) -> Result<()> {
    use gtk::gio::prelude::FileExt;

    trash_with(path, config, thumbs, |file| gtk::gio::File::for_path(file).trash(gtk::gio::Cancellable::NONE))
}

fn trash_with<E: std::fmt::Display>(
    path: &Path,
    config: &Config,
    thumbs: Option<&LibraryThumbs>,
    trash: impl FnOnce(&Path) -> std::result::Result<(), E>,
) -> Result<()> {
    let file = library_file(path, config)?;
    // Its name in the cache comes from the file, so it is found before the move.
    let thumbnail = thumbs.and_then(|thumbs| thumbs.cached_path(&file));
    trash(&file).map_err(|error| {
        UiError::new("trash_failed", format!("Could not move {} to the Trash: {error}", file.display()))
    })?;
    if let Some(thumbnail) = thumbnail {
        // There may be none. The file is in the Trash either way.
        let _ = std::fs::remove_file(thumbnail);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use pinakin_core::config::{Library, Output};

    use super::*;
    use crate::gallery;

    /// A Library of `photos` and `videos`, and an `outside` folder beside them.
    struct Fixture {
        photos: PathBuf,
        videos: PathBuf,
        outside: PathBuf,
        config: Config,
        _tmp: tempfile::TempDir,
    }

    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        // Resolved, so that the paths returned can be compared with these.
        let root = tmp.path().canonicalize().unwrap();
        let (photos, videos, outside) = (root.join("photos"), root.join("videos"), root.join("outside"));
        for dir in [&photos, &videos, &outside] {
            fs::create_dir(dir).unwrap();
        }
        let config = library(vec![photos.clone(), videos.clone()]);
        Fixture { photos, videos, outside, config, _tmp: tmp }
    }

    fn library(folders: Vec<PathBuf>) -> Config {
        Config { library: Library { folders }, ..Config::default() }
    }

    fn file(path: PathBuf) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"x").unwrap();
        path
    }

    fn refused(path: &Path, config: &Config) {
        match library_file(path, config) {
            Ok(real) => panic!("{} was accepted as {}", path.display(), real.display()),
            Err(e) => assert!(["path_not_allowed", "io"].contains(&e.code.as_str()), "{e:?}"),
        }
    }

    #[test]
    fn trash_never_calls_the_desktop_for_an_outside_file() {
        let f = fixture();
        let outside = file(f.outside.join("keep.png"));
        let link = f.photos.join("escape.png");
        symlink(&outside, &link).unwrap();
        for path in [&outside, &link] {
            let error = trash_with::<&str>(path, &f.config, None, |_| panic!("outside file reached Trash"))
                .unwrap_err();
            assert_eq!(error.code, "path_not_allowed");
        }
        assert!(outside.exists());
    }

    #[test]
    fn a_failed_trash_move_has_no_delete_fallback() {
        let f = fixture();
        let photo = file(f.photos.join("keep.png"));
        let error = trash_with(&photo, &f.config, None, |path| {
            assert_eq!(path, photo);
            Err("no Trash on this volume")
        })
        .unwrap_err();
        assert_eq!(error.code, "trash_failed");
        assert_eq!(fs::read(photo).unwrap(), b"x");
    }

    #[test]
    fn trash_uses_the_resolved_library_path() {
        let f = fixture();
        let photo = file(f.photos.join("keep.png"));
        let link = f.videos.join("alias.png");
        symlink(&photo, &link).unwrap();
        trash_with::<&str>(&link, &f.config, None, |path| {
            assert_eq!(path, photo);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn the_thumbnail_goes_only_once_the_file_has_moved() {
        let f = fixture();
        let photo = file(f.photos.join("keep.png"));
        let cache = f.outside.join("cache");
        let thumbs = LibraryThumbs::new(cache, None, Default::default());
        let thumbnail = file(thumbs.cached_path(&photo).unwrap());

        trash_with(&photo, &f.config, Some(&thumbs), |_| Err("no Trash")).unwrap_err();
        assert!(thumbnail.exists());

        trash_with::<&str>(&photo, &f.config, Some(&thumbs), |path| {
            fs::remove_file(path).unwrap();
            Ok(())
        })
        .unwrap();
        assert!(!thumbnail.exists());
    }

    #[test]
    fn photos_and_videos_in_the_folders_are_accepted() {
        let f = fixture();
        for path in [
            f.photos.join("holiday.png"),
            f.photos.join("IMG_0001.JPG"),
            f.photos.join("2026/december/snow.jpeg"),
            f.videos.join("party.mp4"),
        ] {
            let path = file(path);
            assert_eq!(library_file(&path, &f.config).unwrap(), path);
        }
    }

    #[test]
    fn the_path_returned_has_its_links_resolved() {
        let f = fixture();
        let photo = file(f.videos.join("real.png"));
        let link = f.photos.join("link.png");
        symlink(&photo, &link).unwrap();
        assert_eq!(library_file(&link, &f.config).unwrap(), photo);

        // A chosen folder may itself be a link.
        let chosen = f.outside.join("chosen");
        symlink(&f.videos, &chosen).unwrap();
        assert_eq!(library_file(&chosen.join("real.png"), &library(vec![chosen])).unwrap(), photo);
    }

    #[test]
    fn files_outside_the_folders_are_refused() {
        let f = fixture();
        refused(&file(f.outside.join("private.png")), &f.config);
        // The same start of a name, but another folder.
        refused(&file(f.photos.with_file_name("photos-old").join("a.png")), &f.config);
    }

    #[test]
    fn links_that_lead_outside_are_refused() {
        let f = fixture();
        let secret = file(f.outside.join("secret.png"));
        let link = f.photos.join("link.png");
        symlink(&secret, &link).unwrap();
        refused(&link, &f.config);

        let chain = f.photos.join("chain.png");
        symlink(&link, &chain).unwrap();
        refused(&chain, &f.config);

        let folder = f.photos.join("folder");
        symlink(&f.outside, &folder).unwrap();
        refused(&folder.join("secret.png"), &f.config);

        let broken = f.photos.join("broken.png");
        symlink(f.photos.join("gone.png"), &broken).unwrap();
        refused(&broken, &f.config);
    }

    #[test]
    fn dot_dot_and_relative_paths_are_refused() {
        let f = fixture();
        file(f.photos.join("a.png"));
        file(f.outside.join("secret.png"));
        fs::create_dir(f.photos.join("sub")).unwrap();
        refused(&f.photos.join("../outside/secret.png"), &f.config);
        // Even though it ends up inside.
        refused(&f.photos.join("sub/../a.png"), &f.config);
        refused(Path::new("photos/a.png"), &f.config);
    }

    #[test]
    fn only_photo_and_video_files_are_accepted() {
        let f = fixture();
        let notes = file(f.photos.join("notes.txt"));
        refused(&notes, &f.config);
        refused(&file(f.photos.join("png")), &f.config);
        refused(&f.photos.join("missing.png"), &f.config);
        fs::create_dir(f.photos.join("album.png")).unwrap();
        refused(&f.photos.join("album.png"), &f.config);
        // The target's name counts, not the link's.
        let link = f.photos.join("notes.png");
        symlink(&notes, &link).unwrap();
        refused(&link, &f.config);
    }

    #[test]
    fn only_folders_that_are_chosen_and_there_let_files_in() {
        let f = fixture();
        let photo = file(f.photos.join("a.png"));
        refused(&photo, &library(Vec::new()));
        refused(&photo, &library(vec![f.outside.join("unplugged")]));
        refused(&photo, &library(vec![photo.clone()]));
        let one_gone = library(vec![f.outside.join("unplugged"), f.photos.clone()]);
        assert_eq!(library_file(&photo, &one_gone).unwrap(), photo);
    }

    #[test]
    fn a_library_photo_is_not_a_capture() {
        let f = fixture();
        let config = Config {
            output: Output {
                screenshot_dir: f.photos.clone(),
                video_dir: f.videos.clone(),
                ..Output::default()
            },
            ..f.config.clone()
        };
        let photo = file(f.photos.join("holiday.png"));
        assert!(library_file(&photo, &config).is_ok());
        assert!(gallery::owned(&photo, &config).is_err());
        assert!(gallery::delete(&photo, &config).is_err());
        assert!(photo.exists());
    }
}
