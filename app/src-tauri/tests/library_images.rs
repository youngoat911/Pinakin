//! The Library's converted pictures, with the real helper (`pinakin-app
//! --decode-image`). TIFF decodes everywhere. AVIF, HEIC and JPEG XL depend
//! on installed decoders, so the test accepts either outcome and reports it.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pinakin_app::library_images::{Kind, LibraryImages, Limits};
use pinakin_app::library_thumbs::{self, LibraryThumbs};
use pinakin_core::Config;
use pinakin_core::config::Library;

const HEIC: &[u8] = include_bytes!("../samples/sample.heic");
const TIFF: &[u8] = include_bytes!("../samples/sample.tif");
const JXL: &[u8] = include_bytes!("../samples/sample.jxl");
const AVIF: &[u8] = include_bytes!("../samples/sample.avif");
const APP: &str = env!("CARGO_BIN_EXE_pinakin-app");

struct Fixture {
    photos: PathBuf,
    cache: PathBuf,
    config: Config,
    tmp: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (photos, cache) = (root.join("photos"), root.join("cache"));
        fs::create_dir(&photos).unwrap();
        let config = Config { library: Library { folders: vec![photos.clone()] }, ..Config::default() };
        Fixture { photos, cache, config, tmp }
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.photos.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    fn images(&self, limits: Limits) -> LibraryImages {
        LibraryImages::new(Some(self.cache.clone()), APP.into(), limits)
    }

    /// A helper that runs `script` in place of the decoder.
    fn fake(&self, script: &str, limits: Limits) -> LibraryImages {
        let program = self.tmp.path().join("fake");
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        LibraryImages::new(Some(self.cache.clone()), program, limits)
    }

    fn cached(&self) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(&self.cache) else { return Vec::new() };
        entries.map(|e| e.unwrap().path()).collect()
    }
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn code(images: &LibraryImages, path: &Path, config: &Config) -> String {
    images.converted(path, config).unwrap_err().code
}

#[test]
fn a_tiff_is_converted_once_and_kept_privately() {
    let f = Fixture::new();
    let photo = f.file("scan.TIFF", TIFF);
    let images = f.images(Limits::default());
    let first = images.converted(&photo, &f.config).unwrap();
    assert_eq!(first.kind, Kind::Jpeg);
    let picture = image::load_from_memory(&first.bytes).unwrap();
    assert_eq!((picture.width(), picture.height()), (64, 64));
    let cached = f.cached();
    assert_eq!(cached.len(), 1);
    assert_eq!((mode(&f.cache), mode(&cached[0])), (0o700, 0o600));
    // A second request doesn't decode: a decoder that always fails shows it.
    assert_eq!(f.fake("exit 1", Limits::default()).converted(&photo, &f.config).unwrap().bytes, first.bytes);
}

#[test]
fn a_changed_file_is_converted_again() {
    let f = Fixture::new();
    let photo = f.file("scan.tif", TIFF);
    let images = f.images(Limits::default());
    images.converted(&photo, &f.config).unwrap();
    fs::File::options()
        .write(true)
        .open(&photo)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(10))
        .unwrap();
    images.converted(&photo, &f.config).unwrap();
    assert_eq!(f.cached().len(), 2);
}

#[test]
fn the_cache_stays_within_its_size() {
    let f = Fixture::new();
    let a = f.file("a.tif", TIFF);
    let size = f.images(Limits::default()).converted(&a, &f.config).unwrap().bytes.len() as u64;
    let room_for_one = f.images(Limits { cache: size + 1, ..Limits::default() });
    room_for_one.converted(&f.file("b.tif", TIFF), &f.config).unwrap();
    assert_eq!(f.cached().len(), 1);
    // Larger than the whole cache: shown, not kept.
    let no_room = f.images(Limits { cache: size - 1, ..Limits::default() });
    no_room.converted(&f.file("c.tif", TIFF), &f.config).unwrap();
    assert_eq!(f.cached().len(), 1);
}

#[test]
fn the_folder_list_is_checked_before_the_cache() {
    let mut f = Fixture::new();
    let photo = f.file("scan.tif", TIFF);
    let images = f.images(Limits::default());
    images.converted(&photo, &f.config).unwrap();
    let outside = f.tmp.path().join("secret.tif");
    fs::write(&outside, TIFF).unwrap();
    let link = f.photos.join("link.tif");
    symlink(&outside, &link).unwrap();
    assert_eq!(code(&images, &outside, &f.config), "path_not_allowed");
    assert_eq!(code(&images, &link, &f.config), "path_not_allowed");
    f.config.library.folders.clear();
    assert_eq!(code(&images, &photo, &f.config), "path_not_allowed");
    assert_eq!(images.original(&photo, &f.config).unwrap_err().code, "path_not_allowed");
}

#[test]
fn damaged_and_misnamed_files_are_errors_and_the_next_one_works() {
    let f = Fixture::new();
    let images = f.images(Limits::default());
    let png = b"\x89PNG\r\n\x1a\nxxxx";
    for (name, bytes) in [
        ("empty.tif", &b""[..]),
        ("text.jxl", b"just some words"),
        ("png.heic", png),
        ("tiff.png", TIFF),
        ("jxl.tif", JXL),
        ("avif.heic", AVIF),
        ("heic.avif", HEIC),
    ] {
        let path = f.file(name, bytes);
        assert_eq!(code(&images, &path, &f.config), "not_that_image", "{name}");
    }
    assert_eq!(code(&images, &f.file("short.tif", &TIFF[..40]), &f.config), "image_damaged");
    assert!(f.cached().is_empty());
    assert!(images.converted(&f.file("good.tif", TIFF), &f.config).is_ok());
}

#[test]
fn web_formats_are_given_as_they_are_and_never_converted() {
    let f = Fixture::new();
    let images = f.images(Limits::default());
    let bytes = b"\x89PNG\r\n\x1a\nxxxx";
    let png = f.file("a.png", bytes);
    let original = images.original(&png, &f.config).unwrap();
    assert_eq!((original.kind, original.bytes.as_slice()), (Kind::Png, &bytes[..]));
    assert_eq!(code(&images, &png, &f.config), "image_unreadable");
}

#[test]
fn a_missing_decoder_is_named() {
    let f = Fixture::new();
    let images = f.fake("exit 1", Limits::default());
    for (name, bytes, format) in [
        ("a.avif", AVIF, "AVIF"),
        ("a.heic", HEIC, "HEIC"),
        ("a.jxl", JXL, "JPEG XL"),
        ("a.tif", TIFF, "TIFF"),
    ] {
        let error = images.converted(&f.file(name, bytes), &f.config).unwrap_err();
        assert_eq!(error.code, "decoder_missing");
        assert!(error.message.contains(format), "{}", error.message);
    }
    assert!(f.cached().is_empty());
}

#[test]
fn a_decoder_that_hangs_floods_or_refuses_the_size_is_stopped() {
    let f = Fixture::new();
    let photo = f.file("a.tif", TIFF);
    let quick = Limits { timeout: Duration::from_millis(500), ..Limits::default() };
    // The sleep is a child of the shell, so the whole group has to go.
    let started = std::time::Instant::now();
    assert_eq!(code(&f.fake("sleep 30; echo", quick), &photo, &f.config), "decode_timeout");
    assert!(started.elapsed() < Duration::from_secs(10));
    let small = Limits { output: 1000, ..Limits::default() };
    assert_eq!(code(&f.fake("exec head -c 5000 /dev/zero", small), &photo, &f.config), "decoder_missing");
    assert_eq!(code(&f.fake("exit 3", Limits::default()), &photo, &f.config), "image_too_large");
    assert!(f.cached().is_empty());
}

#[test]
fn optional_formats_open_or_say_the_decoder_is_missing() {
    let f = Fixture::new();
    let images = f.images(Limits::default());
    for (name, bytes) in [("a.heic", HEIC), ("a.jxl", JXL), ("a.avif", AVIF)] {
        match images.converted(&f.file(name, bytes), &f.config) {
            Ok(picture) => {
                assert_eq!(picture.kind, Kind::Jpeg);
                eprintln!("{name}: decoded");
            }
            Err(e) => {
                assert_eq!(e.code, "decoder_missing");
                eprintln!("{name}: no decoder here");
            }
        }
    }
}

#[test]
fn avif_is_offered_to_the_web_view_before_conversion() {
    let f = Fixture::new();
    let images = f.fake("exit 1", Limits::default());
    let original = images.original(&f.file("photo.AVIF", AVIF), &f.config).unwrap();
    assert_eq!(original.kind, Kind::Avif);
    assert_eq!(original.bytes, AVIF);
    assert!(f.cached().is_empty());
}

#[test]
fn both_converted_formats_keep_the_colour_profile() {
    use gtk::gdk_pixbuf::{Colorspace, Pixbuf};
    use image::ImageDecoder;

    // A small RGB profile header with a D50 white point and no tags.
    let mut profile = [0u8; 132];
    profile[3] = 132;
    profile[8] = 2;
    profile[12..24].copy_from_slice(b"mntrRGB XYZ ");
    profile[36..40].copy_from_slice(b"acsp");
    profile[68..80].copy_from_slice(&[0, 0, 246, 214, 0, 1, 0, 0, 0, 0, 211, 45]);
    let encoded = gtk::glib::base64_encode(&profile);
    let f = Fixture::new();
    let images = f.images(Limits::default());
    for (name, colour, kind) in
        [("opaque.tif", 0x4488ccff, Kind::Jpeg), ("transparent.tif", 0x4488cc80, Kind::Png)]
    {
        let photo = Pixbuf::new(Colorspace::Rgb, true, 8, 4, 3).unwrap();
        photo.fill(colour);
        let tiff = photo.save_to_bufferv("tiff", &[("icc-profile", &encoded)]).unwrap();
        let picture = images.converted(&f.file(name, &tiff), &f.config).unwrap();
        assert_eq!(picture.kind, kind);
        let mut decoder = image::ImageReader::new(std::io::Cursor::new(picture.bytes))
            .with_guessed_format()
            .unwrap()
            .into_decoder()
            .unwrap();
        assert_eq!(decoder.icc_profile().unwrap().as_deref(), Some(&profile[..]));
    }
}

#[tokio::test]
async fn a_picture_the_app_cannot_decode_gets_a_thumbnail_from_the_helper() {
    let mut f = Fixture::new();
    let photo = f.file("scan.tif", TIFF);
    let thumbs = |name: &str, images: LibraryImages| {
        let dir = f.tmp.path().join(name);
        Arc::new(
            LibraryThumbs::new(dir, None, library_thumbs::Limits::default()).with_images(Arc::new(images)),
        )
    };
    let real = thumbs("thumbs", f.images(Limits::default()));
    let made = real.clone().request(photo.clone(), f.config.clone()).await.unwrap();
    let picture = image::open(&made).unwrap();
    assert_eq!((picture.width(), picture.height()), (64, 64));
    assert!(f.cached().is_empty(), "no converted copy is kept for a thumbnail");

    let broken = thumbs("none", f.fake("exit 1", Limits::default()));
    let error = broken.request(photo.clone(), f.config.clone()).await.unwrap_err();
    assert_eq!(error.code, "decoder_missing");

    f.config.library.folders.clear();
    let error = real.request(photo, f.config.clone()).await.unwrap_err();
    assert_eq!(error.code, "path_not_allowed");
}
