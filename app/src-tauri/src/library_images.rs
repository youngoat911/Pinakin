//! Library images the web view can't show by itself, such as HEIC and TIFF,
//! decoded to PNG or JPEG (D141).
//!
//! The system's gdk-pixbuf decodes them in a separate process: this program
//! run with [`DECODE_ARG`], which reads the file from standard input. That
//! keeps a crash or a hang out of the app and limits memory and time. It is
//! not a sandbox: the decoder runs with the user's rights.

use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pinakin_core::Config;

use crate::error::{Result, UiError};
use crate::library::library_file;

/// The first argument that makes `pinakin-app` decode standard input.
pub const DECODE_ARG: &str = "--decode-image";

/// Part of every cache name: raise it when the decoder's output changes.
const CACHE_VERSION: &[u8] = b"2";

/// The helper's exit code for a picture with too many pixels.
const TOO_LARGE: u8 = 3;

/// A small good file of each kind, to tell a missing decoder from a damaged
/// file: the decoders' own error messages don't.
const AVIF_SAMPLE: &[u8] = include_bytes!("../samples/sample.avif");
const HEIF_SAMPLE: &[u8] = include_bytes!("../samples/sample.heic");
const TIFF_SAMPLE: &[u8] = include_bytes!("../samples/sample.tif");
const JXL_SAMPLE: &[u8] = include_bytes!("../samples/sample.jxl");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    Gif,
    Webp,
    Avif,
    Heif,
    Tiff,
    Jxl,
}

impl Kind {
    pub fn mime(self) -> &'static str {
        match self {
            Kind::Png => "image/png",
            Kind::Jpeg => "image/jpeg",
            Kind::Gif => "image/gif",
            Kind::Webp => "image/webp",
            Kind::Avif => "image/avif",
            Kind::Heif => "image/heif",
            Kind::Tiff => "image/tiff",
            Kind::Jxl => "image/jxl",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Png => "PNG",
            Kind::Jpeg => "JPEG",
            Kind::Gif => "GIF",
            Kind::Webp => "WebP",
            Kind::Avif => "AVIF",
            Kind::Heif => "HEIC",
            Kind::Tiff => "TIFF",
            Kind::Jxl => "JPEG XL",
        }
    }

    /// The kinds that may need the system decoder, each with its sample.
    fn sample(self) -> Option<&'static [u8]> {
        match self {
            Kind::Avif => Some(AVIF_SAMPLE),
            Kind::Heif => Some(HEIF_SAMPLE),
            Kind::Tiff => Some(TIFF_SAMPLE),
            Kind::Jxl => Some(JXL_SAMPLE),
            _ => None,
        }
    }

    /// Goes by the first bytes.
    pub fn sniff(head: &[u8]) -> Option<Kind> {
        match head {
            [0x89, b'P', b'N', b'G', ..] => Some(Kind::Png),
            [0xff, 0xd8, 0xff, ..] => Some(Kind::Jpeg),
            [b'G', b'I', b'F', b'8', ..] => Some(Kind::Gif),
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(Kind::Webp),
            [b'I', b'I', 42 | 43, 0, ..] | [b'M', b'M', 0, 42 | 43, ..] => Some(Kind::Tiff),
            [0xff, 0x0a, ..] | [0, 0, 0, 0x0c, b'J', b'X', b'L', b' ', ..] => Some(Kind::Jxl),
            [a, b, c, d, b'f', b't', b'y', b'p', brands @ ..] => {
                // The major brand, a version, then the compatible brands.
                let size = u32::from_be_bytes([*a, *b, *c, *d]) as usize;
                let brands = &brands[..brands.len().min(size.saturating_sub(8))];
                let has = |known: &[&[u8]]| brands.as_chunks::<4>().0.iter().any(|b| known.contains(&&b[..]));
                if has(&[b"avif", b"avis"]) {
                    Some(Kind::Avif)
                } else if has(&[b"heic", b"heix", b"hevc", b"hevx", b"heim", b"heis", b"mif1", b"msf1"]) {
                    Some(Kind::Heif)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// What `path`'s name says, for the kinds [`Kind::sample`] knows.
    pub(crate) fn decoded_by_name(path: &Path) -> Option<Kind> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "avif" => Some(Kind::Avif),
            "heic" | "heif" => Some(Kind::Heif),
            "tif" | "tiff" => Some(Kind::Tiff),
            "jxl" => Some(Kind::Jxl),
            _ => None,
        }
    }
}

/// A picture's bytes and what they are.
#[derive(Debug)]
pub struct Picture {
    pub bytes: Vec<u8>,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub timeout: Duration,
    /// The decoder's address space.
    pub memory: u64,
    /// The largest file read, shown or decoded.
    pub input: u64,
    /// The largest decoded picture, as PNG or JPEG.
    pub output: u64,
    /// The most the converted pictures may take on disk.
    pub cache: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            timeout: Duration::from_secs(20),
            memory: 4 << 30,
            input: 256 << 20,
            output: 128 << 20,
            cache: 512 << 20,
        }
    }
}

/// The helper refuses pictures with more pixels than this.
const MAX_PIXELS: i64 = 100_000_000;

pub struct LibraryImages {
    /// Where converted pictures are kept; without one they aren't.
    cache: Option<PathBuf>,
    /// The program that has the decoder: `pinakin-app`.
    program: PathBuf,
    limits: Limits,
    /// One decode at a time, which bounds the memory all of them take.
    decoding: Mutex<()>,
}

pub fn default_dir() -> Option<PathBuf> {
    dirs::cache_dir().map(|d| d.join("pinakin/converted"))
}

impl LibraryImages {
    pub fn new(cache: Option<PathBuf>, program: PathBuf, limits: Limits) -> Self {
        LibraryImages { cache, program, limits, decoding: Mutex::new(()) }
    }

    /// The file as it is, for the web view to try first.
    pub fn original(&self, path: &Path, config: &Config) -> Result<Picture> {
        let (real, mut file, kind) = self.open(path, config)?;
        let mut bytes = Vec::new();
        (&mut file)
            .take(self.limits.input)
            .read_to_end(&mut bytes)
            .map_err(|e| UiError::io(real.display(), e))?;
        Ok(Picture { bytes, kind })
    }

    /// The file decoded to PNG or JPEG, from the cache when it was before.
    pub fn converted(&self, path: &Path, config: &Config) -> Result<Picture> {
        self.convert(path, config, true)
    }

    /// As [`LibraryImages::converted`], but a new copy isn't kept: a thumbnail
    /// has its own cache, and scrolling would fill this one.
    pub(crate) fn for_thumbnail(&self, path: &Path, config: &Config) -> Result<Picture> {
        self.convert(path, config, false)
    }

    fn convert(&self, path: &Path, config: &Config, keep: bool) -> Result<Picture> {
        let (real, file, kind) = self.open(path, config)?;
        let sample = kind.sample().ok_or_else(|| {
            UiError::new("image_unreadable", format!("This {} image could not be shown.", kind.name()))
        })?;
        let key = self.cache_key(&real, &file)?;
        if let Some(hit) = self.cached(&key) {
            return Ok(hit);
        }
        let _turn = self.decoding.lock().unwrap_or_else(PoisonError::into_inner);
        // Another request may have made it while this one waited.
        if let Some(hit) = self.cached(&key) {
            return Ok(hit);
        }
        match self.decode(Stdio::from(file), None) {
            Ok(picture) => {
                if keep {
                    self.keep(&key, &picture);
                }
                Ok(picture)
            }
            Err(failure) => Err(self.explain(kind, sample, failure)),
        }
    }

    /// The only way to a file: it must be in the Library now, be the file
    /// that was checked, and hold the kind of picture its name says.
    fn open(&self, path: &Path, config: &Config) -> Result<(PathBuf, File, Kind)> {
        let real = library_file(path, config)?;
        let fail = |e: io::Error| UiError::io(real.display(), e);
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&real)
            .map_err(fail)?;
        // A folder on the way may have become a link since the check.
        let opened = fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).map_err(fail)?;
        let meta = file.metadata().map_err(fail)?;
        if opened != real || !meta.is_file() {
            return Err(UiError::new(
                "path_not_allowed",
                format!("{} changed while opening", path.display()),
            ));
        }
        if meta.len() > self.limits.input {
            return Err(UiError::new("image_too_large", format!("{} is too large to open", path.display())));
        }
        let mut head = Vec::new();
        (&mut file).take(64).read_to_end(&mut head).map_err(fail)?;
        io::Seek::rewind(&mut file).map_err(fail)?;
        let kind = Kind::sniff(&head);
        let named = Kind::decoded_by_name(&real);
        match kind {
            Some(kind) if named == kind.sample().map(|_| kind) => Ok((real, file, kind)),
            _ => Err(UiError::new(
                "not_that_image",
                format!("{} is damaged or isn't what its name says.", path.display()),
            )),
        }
    }

    fn cache_key(&self, real: &Path, file: &File) -> Result<String> {
        let meta = file.metadata().map_err(|e| UiError::io(real.display(), e))?;
        let modified =
            meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).unwrap_or_default();
        let key = crate::thumbs::fnv(&[
            CACHE_VERSION,
            real.as_os_str().as_bytes(),
            &meta.len().to_le_bytes(),
            &modified.as_nanos().to_le_bytes(),
        ]);
        Ok(format!("{key:016x}"))
    }

    fn cached(&self, key: &str) -> Option<Picture> {
        let path = self.cache.as_ref()?.join(key);
        let mut file = File::open(path).ok()?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).ok()?;
        // Eviction goes by the last use.
        let _ = file.set_modified(SystemTime::now());
        let kind = Kind::sniff(&bytes)?;
        Some(Picture { bytes, kind })
    }

    /// Best effort: a picture that can't be kept is still shown.
    fn keep(&self, key: &str, picture: &Picture) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let Some(dir) = &self.cache else { return };
        if picture.bytes.len() as u64 > self.limits.cache {
            return;
        }
        let temporary =
            dir.join(format!(".{key}.{}.{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let written = || -> io::Result<()> {
            DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
            fs::set_permissions(dir, Permissions::from_mode(0o700))?;
            let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)?;
            file.write_all(&picture.bytes)?;
            fs::rename(&temporary, dir.join(key))
        }();
        match written {
            Ok(()) => trim(dir, self.limits.cache),
            Err(e) => {
                tracing::debug!(error = %e, "couldn't cache a converted picture");
                let _ = fs::remove_file(&temporary);
            }
        }
    }

    /// Runs the helper on `input`, or on `bytes` through a pipe.
    fn decode(&self, input: Stdio, bytes: Option<&[u8]>) -> std::result::Result<Picture, Failure> {
        let Limits { timeout, memory, output, .. } = self.limits;
        let mut command = Command::new(&self.program);
        command.arg(DECODE_ARG).stdin(input).stdout(Stdio::piped()).stderr(Stdio::null()).process_group(0);
        let cpu = timeout.as_secs().max(1);
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            command.pre_exec(move || {
                for (resource, limit) in [(libc::RLIMIT_AS, memory), (libc::RLIMIT_CPU, cpu)] {
                    let limit = libc::rlimit { rlim_cur: limit, rlim_max: limit };
                    if libc::setrlimit(resource, &limit) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
        let mut child = command.spawn().map_err(|_| Failure::Failed)?;
        if let (Some(bytes), Some(mut stdin)) = (bytes, child.stdin.take()) {
            // The samples are smaller than a pipe's buffer, so this returns.
            let _ = stdin.write_all(bytes);
        }
        let Some(stdout) = child.stdout.take() else { return Err(Failure::Failed) };
        let (send, receive) = mpsc::channel();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let read = stdout.take(output + 1).read_to_end(&mut bytes);
            let _ = send.send(read.map(|_| bytes));
        });
        let received = receive.recv_timeout(timeout);
        let complete = matches!(&received, Ok(Ok(bytes)) if bytes.len() as u64 <= output);
        if !complete {
            // The whole group, so that a loader the decoder started goes too.
            // SAFETY: the child isn't reaped yet, so the group is still its own.
            unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
        }
        let status = child.wait().map_err(|_| Failure::Failed)?;
        match received {
            Err(_) => Err(Failure::TimedOut),
            Ok(_) if status.code() == Some(i32::from(TOO_LARGE)) => Err(Failure::TooLarge),
            Ok(Ok(bytes)) if complete && status.success() => {
                let kind = Kind::sniff(&bytes).ok_or(Failure::Failed)?;
                Ok(Picture { bytes, kind })
            }
            Ok(_) => Err(Failure::Failed),
        }
    }

    fn explain(&self, kind: Kind, sample: &[u8], failure: Failure) -> UiError {
        let name = kind.name();
        match failure {
            Failure::TooLarge => {
                UiError::new("image_too_large", format!("This {name} image has too many pixels to open."))
            }
            Failure::TimedOut => {
                UiError::new("decode_timeout", format!("This {name} image took too long to decode."))
            }
            Failure::Failed if self.decode(Stdio::piped(), Some(sample)).is_ok() => {
                UiError::new("image_damaged", format!("This {name} image could not be decoded."))
            }
            Failure::Failed => UiError::new(
                "decoder_missing",
                format!("The {name} decoder is not installed. docs/install.md names the package."),
            ),
        }
    }
}

#[derive(Debug)]
enum Failure {
    Failed,
    TimedOut,
    TooLarge,
}

/// Deletes the least recently used files until `dir` holds at most `max` bytes.
fn trim(dir: &Path, max: u64) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut files: Vec<_> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let meta = entry.metadata().ok()?;
            meta.is_file().then(|| (meta.modified().unwrap_or(UNIX_EPOCH), meta.len(), entry.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, size, path) in files {
        if total <= max {
            break;
        }
        if fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}

/// The helper's whole program: a picture on standard input, PNG or JPEG on
/// standard output.
pub fn decode_stdin() -> ExitCode {
    use gtk::gdk_pixbuf::PixbufLoader;
    use gtk::gdk_pixbuf::prelude::PixbufLoaderExt;

    let run = || -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut data = Vec::new();
        io::stdin().take(Limits::default().input).read_to_end(&mut data)?;
        let loader = PixbufLoader::new();
        loader.connect_size_prepared(|_, width, height| {
            if i64::from(width) * i64::from(height) > MAX_PIXELS {
                // Before the pixels are allocated; this process has nothing to save.
                std::process::exit(i32::from(TOO_LARGE));
            }
        });
        loader.write(&data)?;
        loader.close()?;
        let decoded = loader.pixbuf().ok_or("no picture")?;
        let upright = decoded.apply_embedded_orientation().ok_or("can't turn the picture")?;
        // TIFF comes with an alpha channel even when nothing shows through, and
        // a scanned page as PNG is many times the size.
        let see_through = upright.has_alpha() && {
            let pixels = upright.read_pixel_bytes();
            let row = upright.width() as usize * 4;
            pixels
                .chunks(upright.rowstride() as usize)
                .any(|line| line[..row].iter().skip(3).step_by(4).any(|a| *a < 255))
        };
        // Orientation can drop the original pixbuf's options. Keep the source
        // profile so the web view can display wide-gamut photos correctly.
        let profile = decoded.option("icc-profile");
        let bytes = if see_through {
            // Some gdk-pixbuf versions reject an RGB profile when saving PNG.
            use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
            let mut png = Vec::new();
            let mut encoder = PngEncoder::new(&mut png);
            if let Some(icc) = profile {
                encoder.set_icc_profile(gtk::glib::base64_decode(&icc))?;
            }
            // A rotated pixbuf can have padding at the end of each row.
            let pixels = upright.read_pixel_bytes();
            let row = upright.width() as usize * 4;
            let mut rgba = Vec::with_capacity(row * upright.height() as usize);
            for line in pixels.chunks(upright.rowstride() as usize) {
                rgba.extend_from_slice(&line[..row]);
            }
            encoder.write_image(
                &rgba,
                upright.width() as u32,
                upright.height() as u32,
                ExtendedColorType::Rgba8,
            )?;
            png
        } else {
            let mut options = vec![("quality", "92")];
            if let Some(icc) = profile.as_deref() {
                options.push(("icc-profile", icc));
            }
            upright.save_to_bufferv("jpeg", &options)?
        };
        io::stdout().write_all(&bytes)?;
        Ok(())
    };
    if run().is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
