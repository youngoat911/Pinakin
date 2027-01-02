//! A scan snapshot shared by successive pages from the Library window.

use chrono::{DateTime, Utc};
use pinakin_library::{MediaKind, Scan};
use serde::Serialize;

use crate::error::{Result, UiError};

#[derive(Default)]
pub struct LibraryCatalog {
    generation: u64,
    scan: Option<Scan>,
}

const PAGE_SIZE: usize = 500;

#[derive(Serialize)]
pub struct CatalogInfo {
    pub generation: u64,
    pub count: usize,
    pub page_size: usize,
    pub unreadable: Vec<String>,
}

#[derive(Serialize)]
pub struct FileInfo {
    path: String,
    name: String,
    folder: String,
    kind: &'static str,
    modified: i64,
    size: u64,
}

impl LibraryCatalog {
    pub fn start(&mut self) -> u64 {
        self.generation += 1;
        self.scan = None;
        self.generation
    }

    pub fn finish(&mut self, generation: u64, scan: Scan) -> Result<CatalogInfo> {
        self.check_generation(generation)?;
        let info = CatalogInfo {
            generation,
            count: scan.len(),
            page_size: PAGE_SIZE,
            unreadable: scan
                .unreadable
                .iter()
                .map(|issue| format!("{}: {}", issue.path.display(), issue.error))
                .collect(),
        };
        self.scan = Some(scan);
        Ok(info)
    }

    pub fn page(&self, generation: u64, offset: usize) -> Result<Vec<FileInfo>> {
        self.check_generation(generation)?;
        let scan = self
            .scan
            .as_ref()
            .ok_or_else(|| UiError::new("library_scan_pending", "The Library scan is still running"))?;
        Ok(scan
            .page(offset, PAGE_SIZE)
            .iter()
            .filter_map(|entry| {
                // JSON strings cannot round-trip Linux paths with invalid UTF-8.
                let path = entry.path.to_str()?.to_owned();
                Some(FileInfo {
                    path,
                    name: entry.path.file_name()?.to_str()?.to_owned(),
                    folder: entry.path.parent()?.to_str()?.to_owned(),
                    kind: match entry.kind {
                        MediaKind::Photo => "photo",
                        MediaKind::Video => "video",
                    },
                    modified: DateTime::<Utc>::from(entry.modified).timestamp_millis(),
                    size: entry.size,
                })
            })
            .collect())
    }

    fn check_generation(&self, generation: u64) -> Result<()> {
        if self.generation == generation {
            Ok(())
        } else {
            Err(UiError::new("library_scan_expired", "A newer Library scan has started"))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn pages_are_bounded_and_a_new_scan_invalidates_old_requests() {
        let folder = tempfile::tempdir().unwrap();
        for n in 0..501 {
            fs::write(folder.path().join(format!("{n}.png")), []).unwrap();
        }
        let mut catalog = LibraryCatalog::default();
        let first = catalog.start();
        let scan = pinakin_library::scan(&[folder.path()]);
        assert_eq!(catalog.finish(first, scan).unwrap().count, 501);
        assert_eq!(catalog.page(first, 0).unwrap().len(), 500);
        assert_eq!(catalog.page(first, 500).unwrap().len(), 1);
        catalog.start();
        assert!(catalog.page(first, 0).is_err());
        assert!(catalog.finish(first, pinakin_library::scan(&[folder.path()])).is_err());
    }
}
