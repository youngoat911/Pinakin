//! Finding the photos and videos of the Library (D139).
//!
//! [`scan`] walks the chosen folders and reads names and file metadata only:
//! no file is opened. The result is sorted once and then read in pages.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Folders that hold build output or dependencies rather than someone's photos.
const SKIPPED_FOLDERS: [&str; 2] = ["node_modules", "target"];

/// What a Library file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Photo,
    Video,
}

/// The file extensions of the Library, in any case. This is the only list: the
/// scanner and the app's permission check both go through [`kind_of`].
const EXTENSIONS: [(&str, MediaKind); 10] = [
    ("png", MediaKind::Photo),
    ("jpg", MediaKind::Photo),
    ("jpeg", MediaKind::Photo),
    ("heic", MediaKind::Photo),
    ("heif", MediaKind::Photo),
    ("tif", MediaKind::Photo),
    ("tiff", MediaKind::Photo),
    ("jxl", MediaKind::Photo),
    ("avif", MediaKind::Photo),
    ("mp4", MediaKind::Video),
];

/// The kind of `path`, by its name only, or `None` if it isn't a Library file.
pub fn kind_of(path: &Path) -> Option<MediaKind> {
    let extension = path.extension()?;
    EXTENSIONS.iter().find(|(known, _)| extension.eq_ignore_ascii_case(known)).map(|&(_, kind)| kind)
}

/// One photo or video.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Under the chosen folder with its links resolved.
    pub path: PathBuf,
    pub kind: MediaKind,
    /// In bytes.
    pub size: u64,
    pub modified: SystemTime,
}

/// A folder or file that couldn't be read, so is missing from the result.
#[derive(Debug)]
pub struct Unreadable {
    pub path: PathBuf,
    pub error: io::Error,
}

/// The order of a [`Scan`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    /// Newest first, then by path.
    Date,
    /// By folder, then newest first, then by path.
    Folder,
}

/// What [`scan`] found.
#[derive(Debug)]
pub struct Scan {
    entries: Vec<Entry>,
    /// What was skipped, in the order it was met.
    pub unreadable: Vec<Unreadable>,
}

impl Scan {
    /// How many photos and videos were found.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Puts the entries in `order`. The same files always come out the same way.
    pub fn sort(&mut self, order: Sort) {
        match order {
            Sort::Date => self
                .entries
                .sort_unstable_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.path.cmp(&b.path))),
            Sort::Folder => self.entries.sort_unstable_by(|a, b| {
                a.path
                    .parent()
                    .cmp(&b.path.parent())
                    .then_with(|| b.modified.cmp(&a.modified))
                    .then_with(|| a.path.cmp(&b.path))
            }),
        }
    }

    /// Up to `limit` entries from position `offset`; empty past the end.
    pub fn page(&self, offset: usize, limit: usize) -> &[Entry] {
        let start = offset.min(self.entries.len());
        let end = start.saturating_add(limit).min(self.entries.len());
        &self.entries[start..end]
    }
}

fn is_skipped(name: &OsStr) -> bool {
    name.as_encoded_bytes().starts_with(b".") || SKIPPED_FOLDERS.iter().any(|s| name == *s)
}

/// Finds the photos and videos in `folders` and their subfolders, sorted by
/// [`Sort::Date`].
///
/// A chosen folder may be a link, and is scanned whatever its name. Below it,
/// hidden folders, `node_modules`, `target` and all symbolic links are left out. A
/// folder met twice, because chosen folders overlap, is read once.
pub fn scan<P: AsRef<Path>>(folders: &[P]) -> Scan {
    let mut found = Scan { entries: Vec::new(), unreadable: Vec::new() };
    // Every path walked is resolved (the roots are, and links aren't
    // followed), so the same folder always has the same path here.
    let mut seen = HashSet::new();
    let mut pending = Vec::new();
    for folder in folders {
        let folder = folder.as_ref();
        match folder.canonicalize() {
            Ok(real) => pending.push(real),
            Err(error) => found.unreadable.push(Unreadable { path: folder.to_owned(), error }),
        }
    }
    while let Some(folder) = pending.pop() {
        if !seen.insert(folder.clone()) {
            continue;
        }
        if let Err(error) = read_folder(&folder, &mut found, &mut pending) {
            found.unreadable.push(Unreadable { path: folder, error });
        }
    }
    found.sort(Sort::Date);
    found
}

fn read_folder(folder: &Path, found: &mut Scan, pending: &mut Vec<PathBuf>) -> io::Result<()> {
    for item in fs::read_dir(folder)? {
        let item = item?;
        let name = item.file_name();
        // The type of the entry itself: a link is neither a folder nor a file.
        let file_type = match item.file_type() {
            Ok(file_type) => file_type,
            Err(error) => {
                note(found, item.path(), error);
                continue;
            }
        };
        if file_type.is_dir() {
            if !is_skipped(&name) {
                pending.push(item.path());
            }
        } else if file_type.is_file()
            && let Some(kind) = kind_of(Path::new(&name))
        {
            match item.metadata().and_then(|m| Ok((m.len(), m.modified()?))) {
                Ok((size, modified)) => found.entries.push(Entry { path: item.path(), kind, size, modified }),
                Err(error) => note(found, item.path(), error),
            }
        }
    }
    Ok(())
}

/// Records `error`, unless the file was simply removed during the scan.
fn note(found: &mut Scan, path: PathBuf, error: io::Error) {
    if error.kind() != io::ErrorKind::NotFound {
        found.unreadable.push(Unreadable { path, error });
    }
}
