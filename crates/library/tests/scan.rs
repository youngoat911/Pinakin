use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use pinakin_library::{MediaKind, Scan, Sort, kind_of, scan};

/// A temporary folder, with its links resolved so paths can be compared.
fn root() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    (tmp, root)
}

/// Makes `path` with a modification time `seconds` after 1970.
fn file(path: PathBuf, seconds: u64) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"x").unwrap();
    let time = UNIX_EPOCH + Duration::from_secs(seconds);
    File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
    path
}

/// The paths found, relative to `root`, in the scan's order.
fn names(scan: &Scan, root: &Path) -> Vec<String> {
    scan.page(0, usize::MAX)
        .iter()
        .map(|e| e.path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"))
        .collect()
}

#[test]
fn photos_and_videos_in_subfolders_are_found_with_their_metadata() {
    let (_tmp, root) = root();
    file(root.join("a.png"), 40);
    file(root.join("2026/b.JPG"), 30);
    file(root.join("2026/12/c.jpeg"), 20);
    let video = file(root.join("2026/12/d.Mp4"), 10);
    file(root.join("notes.txt"), 50);
    file(root.join("png"), 50);
    fs::create_dir(root.join("album.png")).unwrap();

    let found = scan(&[&root]);
    assert_eq!(names(&found, &root), ["a.png", "2026/b.JPG", "2026/12/c.jpeg", "2026/12/d.Mp4"]);
    assert!(found.unreadable.is_empty());
    let entry = &found.page(3, 1)[0];
    assert_eq!((entry.path.as_path(), entry.kind, entry.size), (video.as_path(), MediaKind::Video, 1));
    assert_eq!(entry.modified, UNIX_EPOCH + Duration::from_secs(10));
    assert_eq!(found.page(0, 1)[0].kind, MediaKind::Photo);
}

#[test]
fn hidden_and_build_folders_are_skipped_below_the_chosen_one() {
    let (_tmp, root) = root();
    for dir in [".cache", "node_modules", "target", "code/target", "code/node_modules/pkg"] {
        file(root.join(dir).join("no.png"), 1);
    }
    file(root.join("targets/yes.png"), 1);
    assert_eq!(names(&scan(&[&root]), &root), ["targets/yes.png"]);

    // Choosing such a folder is asking for it.
    let chosen = root.join(".cache");
    assert_eq!(names(&scan(&[&chosen]), &root), [".cache/no.png"]);
}

#[test]
fn a_folder_in_two_chosen_folders_is_listed_once() {
    let (_tmp, root) = root();
    file(root.join("a.png"), 2);
    file(root.join("trip/b.png"), 1);
    let trip = root.join("trip");
    for folders in [[&root, &trip], [&trip, &root], [&root, &root]] {
        assert_eq!(names(&scan(&folders), &root), ["a.png", "trip/b.png"]);
    }
}

#[cfg(unix)]
#[test]
fn links_below_a_chosen_folder_are_not_followed() {
    use std::os::unix::fs::symlink;

    let (_tmp, root) = root();
    let (photos, outside) = (root.join("photos"), root.join("outside"));
    let secret = file(outside.join("secret.png"), 1);
    let real = file(photos.join("real.png"), 1);
    symlink(&outside, photos.join("folder")).unwrap();
    symlink(&photos, photos.join("loop")).unwrap();
    symlink(&secret, photos.join("secret.png")).unwrap();
    // A link to a file that is listed anyway would list it twice.
    symlink(&real, photos.join("again.png")).unwrap();
    symlink(photos.join("gone.png"), photos.join("broken.png")).unwrap();

    let found = scan(&[&photos]);
    assert_eq!(names(&found, &root), ["photos/real.png"]);
    assert!(found.unreadable.is_empty());

    // A chosen folder may itself be a link, and overlaps with its target.
    let chosen = root.join("chosen");
    symlink(&photos, &chosen).unwrap();
    assert_eq!(names(&scan(&[&chosen, &photos]), &root), ["photos/real.png"]);
}

#[cfg(unix)]
#[test]
fn an_unreadable_folder_is_reported_and_the_scan_goes_on() {
    use std::os::unix::fs::PermissionsExt;

    let (_tmp, root) = root();
    file(root.join("a.png"), 1);
    let locked = root.join("locked");
    file(locked.join("b.png"), 1);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    // Root can read it anyway, and then there is nothing to test.
    let readable = fs::read_dir(&locked).is_ok();
    let found = scan(&[&root]);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    if readable {
        return;
    }
    assert_eq!(names(&found, &root), ["a.png"]);
    assert_eq!(found.unreadable.len(), 1);
    assert_eq!(found.unreadable[0].path, locked);
    assert_eq!(found.unreadable[0].error.kind(), std::io::ErrorKind::PermissionDenied);
}

#[test]
fn a_chosen_folder_that_is_not_there_is_reported() {
    let (_tmp, root) = root();
    file(root.join("a.png"), 1);
    let gone = root.join("unplugged");
    let not_a_folder = root.join("a.png");

    let found = scan(&[&gone, &root]);
    assert_eq!(names(&found, &root), ["a.png"]);
    assert_eq!(found.unreadable[0].path, gone);
    let found = scan(&[&not_a_folder]);
    assert!(found.is_empty());
    assert_eq!(found.unreadable.len(), 1);
}

#[test]
fn no_folders_means_an_empty_library() {
    let found = scan::<PathBuf>(&[]);
    assert!(found.is_empty() && found.unreadable.is_empty());
    assert!(found.page(0, 10).is_empty());
}

#[test]
fn entries_sort_by_date_or_by_folder_with_the_path_breaking_ties() {
    let (_tmp, root) = root();
    file(root.join("b/new.png"), 30);
    file(root.join("b/tie2.png"), 10);
    file(root.join("b/tie1.png"), 10);
    file(root.join("a/old.png"), 5);
    file(root.join("a/sub/mid.png"), 20);
    file(root.join("top.png"), 1);

    let mut found = scan(&[&root]);
    let by_date = ["b/new.png", "a/sub/mid.png", "b/tie1.png", "b/tie2.png", "a/old.png", "top.png"];
    assert_eq!(names(&found, &root), by_date);
    found.sort(Sort::Folder);
    assert_eq!(
        names(&found, &root),
        ["top.png", "a/old.png", "a/sub/mid.png", "b/new.png", "b/tie1.png", "b/tie2.png"]
    );
    found.sort(Sort::Date);
    assert_eq!(names(&found, &root), by_date);
}

#[test]
fn pages_cover_every_entry_once_and_end_empty() {
    let (_tmp, root) = root();
    for i in 0..7 {
        file(root.join(format!("{i}.png")), i);
    }
    let found = scan(&[&root]);
    let pages: Vec<usize> = (0..4).map(|p| found.page(p * 3, 3).len()).collect();
    assert_eq!(pages, [3, 3, 1, 0]);
    let joined: Vec<_> = (0..3).flat_map(|p| found.page(p * 3, 3).to_vec()).collect();
    assert_eq!(joined, found.page(0, usize::MAX));
    assert!(found.page(7, 3).is_empty());
    assert!(found.page(usize::MAX, usize::MAX).is_empty());
    assert!(found.page(0, 0).is_empty());
}

#[test]
fn kinds_go_by_the_extension_in_any_case() {
    for (name, kind) in [
        ("a.png", Some(MediaKind::Photo)),
        ("a.JPEG", Some(MediaKind::Photo)),
        ("a.mP4", Some(MediaKind::Video)),
        ("a.HEIC", Some(MediaKind::Photo)),
        ("a.heif", Some(MediaKind::Photo)),
        ("a.tif", Some(MediaKind::Photo)),
        ("a.tiff", Some(MediaKind::Photo)),
        ("a.jxl", Some(MediaKind::Photo)),
        ("a.avif", Some(MediaKind::Photo)),
        ("a.gif", None),
        ("a.png.txt", None),
        (".png", None),
        ("png", None),
    ] {
        assert_eq!(kind_of(Path::new(name)), kind, "{name}");
    }
}
