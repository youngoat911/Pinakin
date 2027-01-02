//! Thumbnails of Library photos and videos, made when the page asks (D140).
//!
//! Every request goes through [`library_file`] first. A thumbnail that a file
//! manager already made is used when it is still right; otherwise the file is
//! decoded here, within limits. The cache is its own folder, with a size
//! limit.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Cursor, Seek};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gtk::glib;
use image::{DynamicImage, ImageDecoder, ImageReader};
use pinakin_core::Config;
use pinakin_library::{MediaKind, kind_of};
use tokio::sync::{Mutex as AsyncMutex, Semaphore};

use crate::error::{Result, UiError};
use crate::library::library_file;
use crate::library_images::{Kind, LibraryImages};
use crate::thumbs::{self, EDGE};

/// How many Library thumbnails are made at once. Each may hold a whole
/// decoded photo, so this is lower than for captures.
pub const JOBS: usize = 2;
/// Where in a video its thumbnail comes from, in seconds.
const VIDEO_AT: [f64; 2] = [0.5, 0.0];
/// A file manager's thumbnail larger than this on a side isn't one.
const MAX_SHARED_EDGE: u32 = 1024;
/// A half-written file this old was left by a crash.
const STALE_TMP: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Images with more pixels than this are refused before decoding.
    pub max_pixels: u64,
    /// So are images that would take more bytes than this once decoded.
    pub max_decoded_bytes: u64,
    /// Images with more pixels than this are decoded one at a time.
    pub large_pixels: u64,
    /// The size of the cache folder.
    pub max_cache_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_pixels: 100_000_000,
            max_decoded_bytes: 400 * 1024 * 1024,
            large_pixels: 24_000_000,
            max_cache_bytes: 256 * 1024 * 1024,
        }
    }
}

pub struct LibraryThumbs {
    dir: PathBuf,
    /// The freedesktop.org thumbnail folder. Only ever read.
    shared: Option<PathBuf>,
    limits: Limits,
    /// Decodes the formats this process can't, such as HEIC and TIFF.
    images: Option<Arc<LibraryImages>>,
    jobs: Semaphore,
    /// Held while a large photo is decoded.
    large: AsyncMutex<()>,
    /// Bytes in `dir`, once it has been counted.
    used: Mutex<Option<u64>>,
}

impl LibraryThumbs {
    pub fn new(dir: PathBuf, shared: Option<PathBuf>, limits: Limits) -> Self {
        keep_heap_small();
        LibraryThumbs {
            dir,
            shared,
            limits,
            images: None,
            jobs: Semaphore::new(JOBS),
            large: AsyncMutex::new(()),
            used: Mutex::new(None),
        }
    }

    /// Makes thumbnails of HEIC, TIFF, JPEG XL and AVIF pictures too, with
    /// the decoder in `images` (D141).
    pub fn with_images(mut self, images: Arc<LibraryImages>) -> Self {
        self.images = Some(images);
        self
    }

    /// The cache under `$XDG_CACHE_HOME`, beside the captures' thumbnails.
    pub fn in_user_cache() -> Option<Self> {
        let shared = dirs::cache_dir().map(|d| d.join("thumbnails"));
        thumbs::default_dir().map(|d| Self::new(d.join("library"), shared, Limits::default()))
    }

    /// The thumbnail of the Library file at `path`. A cached one is returned
    /// at once; making one waits for one of the [`JOBS`] turns.
    pub async fn request(self: Arc<Self>, path: PathBuf, config: Config) -> Result<PathBuf> {
        let internal = |e: String| UiError::new("internal", e);
        let this = self.clone();
        let (file, cached, config) = tokio::task::spawn_blocking(move || {
            this.look_up(&path, &config).map(|(file, cached)| (file, cached, config))
        })
        .await
        .map_err(|e| internal(e.to_string()))??;
        if cached.is_file() {
            return Ok(cached);
        }
        let _turn = self.jobs.acquire().await.map_err(|e| internal(e.to_string()))?;
        let this = self.clone();
        tokio::task::spawn_blocking(move || this.make(&file, &config, cached))
            .await
            .map_err(|e| internal(e.to_string()))?
    }

    /// The checked file and where its thumbnail belongs. The check comes
    /// before the cache, so a folder that was removed stops serving at once.
    fn look_up(&self, path: &Path, config: &Config) -> Result<(PathBuf, PathBuf)> {
        let file = library_file(path, config)?;
        let cached = thumbs::cache_path(&self.dir, &file)?;
        Ok((file, cached))
    }

    fn make(&self, file: &Path, config: &Config, cached: PathBuf) -> Result<PathBuf> {
        // Another request may have made it while this one waited.
        if cached.is_file() {
            return Ok(cached);
        }
        let small = match self.shared_thumbnail(file) {
            Some(picture) => shrink(picture),
            None if is_video(file) => frame(file)?,
            None => match &self.images {
                Some(images) if Kind::decoded_by_name(file).is_some() => {
                    // It comes back upright, as PNG or JPEG.
                    let picture = images.for_thumbnail(file, config)?;
                    self.photo(file, Cursor::new(picture.bytes))?
                }
                _ => {
                    let open = File::open(file).map_err(|e| failed(file, &e))?;
                    self.photo(file, BufReader::new(open))?
                }
            },
        };
        thumbs::save(&cached, &small)?;
        self.keep_within_limit(&cached);
        Ok(cached)
    }

    /// Shrinks the picture in `source`, which is `file` or a conversion of it.
    fn photo(&self, file: &Path, source: impl BufRead + Seek) -> Result<DynamicImage> {
        let fail = |e: &dyn std::fmt::Display| failed(file, e);
        let mut decoder = ImageReader::new(source)
            .with_guessed_format()
            .map_err(|e| fail(&e))?
            .into_decoder()
            .map_err(|e| fail(&e))?;
        let (width, height) = decoder.dimensions();
        let pixels = u64::from(width).saturating_mul(u64::from(height));
        if pixels > self.limits.max_pixels || decoder.total_bytes() > self.limits.max_decoded_bytes {
            return Err(UiError::new(
                "image_too_large",
                format!(
                    "{}: at {width}×{height} it is too large for a thumbnail. The limit is {} megapixels.",
                    file.display(),
                    self.limits.max_pixels / 1_000_000
                ),
            ));
        }
        let orientation = decoder.orientation().map_err(|e| fail(&e))?;
        // A progressive JPEG of 48 megapixels needs some 450 MB to decode.
        let _alone = (pixels > self.limits.large_pixels).then(|| self.large.blocking_lock());
        let full = DynamicImage::from_decoder(decoder).map_err(|e| fail(&e))?;
        // Turned after shrinking, so only the small picture is copied. The
        // box is square, so the result is the same.
        let mut small = shrink(full);
        small.apply_orientation(orientation);
        Ok(small)
    }

    /// A still-valid thumbnail from the freedesktop.org cache, if there is one
    /// large enough. Anything unexpected means `None`, and decoding.
    fn shared_thumbnail(&self, file: &Path) -> Option<DynamicImage> {
        let root = self.shared.as_ref()?;
        let uri = glib::filename_to_uri(file, None).ok()?;
        let hash = glib::compute_checksum_for_data(glib::ChecksumType::Md5, uri.as_bytes())?;
        let meta = fs::metadata(file).ok()?;
        let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs();
        // "normal" and "large" are smaller than our tiles.
        ["x-large", "xx-large"].iter().find_map(|size| {
            let path = root.join(size).join(format!("{hash}.png"));
            read_shared(&path, &uri, modified, meta.len())
        })
    }

    /// Counts `written` in, and removes the oldest thumbnails if the folder
    /// is now too big.
    fn keep_within_limit(&self, written: &Path) {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        let added = fs::metadata(written).map(|m| m.len()).unwrap_or(0);
        let total = match *used {
            Some(before) => before + added,
            None => self.listing().iter().map(|f| f.1).sum(),
        };
        *used = Some(if total > self.limits.max_cache_bytes { self.trim(written) } else { total });
    }

    /// The cached thumbnails as `(made, size, path)`.
    fn listing(&self) -> Vec<(SystemTime, u64, PathBuf)> {
        let Ok(items) = fs::read_dir(&self.dir) else { return Vec::new() };
        items
            .filter_map(|item| {
                let item = item.ok()?;
                let (path, meta) = (item.path(), item.metadata().ok()?);
                let made = meta.modified().ok()?;
                if path.extension().is_some_and(|e| e == "tmp") {
                    if made.elapsed().is_ok_and(|age| age > STALE_TMP) {
                        let _ = fs::remove_file(&path);
                    }
                    return None;
                }
                meta.is_file().then_some((made, meta.len(), path))
            })
            .collect()
    }

    /// Removes the oldest until a tenth of the limit is free, so that not
    /// every new thumbnail has to do this. Returns the bytes left.
    fn trim(&self, keep: &Path) -> u64 {
        let mut files = self.listing();
        files.sort();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        let target = self.limits.max_cache_bytes / 10 * 9;
        for (_, size, path) in files {
            if total <= target {
                break;
            }
            if path != keep && fs::remove_file(&path).is_ok() {
                total -= size;
            }
        }
        total
    }
}

fn failed(file: &Path, why: &dyn std::fmt::Display) -> UiError {
    UiError::new("thumbnail_failed", format!("{}: {why}", file.display()))
}

fn is_video(file: &Path) -> bool {
    kind_of(file) == Some(MediaKind::Video)
}

/// Makes glibc give large buffers back when they are freed. By default it
/// raises this threshold as it goes and keeps them in per-thread arenas, which
/// came to hundreds of megabytes after a folder of large photos.
fn keep_heap_small() {
    #[cfg(target_env = "gnu")]
    // SAFETY: `mallopt` only changes an allocator setting, under its own lock.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
    }
}

/// Fits `full` into the thumbnail's box, without enlarging it.
fn shrink(full: DynamicImage) -> DynamicImage {
    if full.width() > EDGE || full.height() > EDGE { full.thumbnail(EDGE, EDGE) } else { full }
}

fn frame(file: &Path) -> Result<DynamicImage> {
    let mut last = String::from("no frame");
    for at in VIDEO_AT {
        match pinakin_core::frames::extract(file, &[at], EDGE) {
            Ok(frames) if !frames.is_empty() => {
                return image::load_from_memory(&frames[0].png).map_err(|e| failed(file, &e));
            }
            Ok(_) => {}
            Err(e) => last = e.to_string(),
        }
    }
    Err(failed(file, &last))
}

/// The thumbnail at `path`, if its `Thumb::` entries say it shows the file at
/// `uri` as it is now.
fn read_shared(path: &Path, uri: &str, modified: u64, size: u64) -> Option<DynamicImage> {
    let reader = png::Decoder::new(BufReader::new(File::open(path).ok()?)).read_info().ok()?;
    let info = reader.info();
    let text =
        |key: &str| info.uncompressed_latin1_text.iter().find(|t| t.keyword == key).map(|t| t.text.as_str());
    if info.width > MAX_SHARED_EDGE
        || info.height > MAX_SHARED_EDGE
        || text("Thumb::URI") != Some(uri)
        || text("Thumb::MTime")?.parse() != Ok(modified)
        // Optional in the standard.
        || text("Thumb::Size").is_some_and(|s| s.parse() != Ok(size))
    {
        return None;
    }
    ImageReader::with_format(BufReader::new(File::open(path).ok()?), image::ImageFormat::Png).decode().ok()
}

#[cfg(test)]
mod tests;
