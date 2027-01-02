//! Screenshots through the Screenshot portal, cropped and encoded as asked.
//! The portal is Linux-only; the image work after it is not (D113).

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Local;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::webp::WebPEncoder;
use image::{DynamicImage, ImageDecoder};
use serde::{Deserialize, Serialize};

use crate::config::ImageFormat;
use crate::desktop::Desktop;
use crate::error::{Error, Result};
use crate::geometry::{self, Crop, PixelRect};
use crate::paths;

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const JPEG_QUALITY: u8 = 90;
/// Longest side that the WebP format allows, in pixels.
const WEBP_MAX_SIDE: u32 = 16_384;

/// Portal timeout used by the daemon (R8).
pub const PORTAL_TIMEOUT: Duration = Duration::from_secs(30);

/// Options for [`take_screenshot`].
#[derive(Debug, Clone)]
pub struct ShotOptions {
    pub dir: PathBuf,
    pub format: ImageFormat,
    /// `None` keeps the whole desktop.
    pub crop: Option<Crop>,
    pub timeout: Duration,
}

/// A saved screenshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capture {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub format: ImageFormat,
}

/// Asks the desktop for a screenshot and returns the file it wrote: on
/// Linux, the Screenshot portal on the session bus.
async fn grab(desktop: &Desktop, timeout: Duration) -> Result<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let uri = crate::portal::screenshot_uri(desktop.bus(), timeout).await?;
        tracing::debug!(%uri, "portal wrote screenshot");
        file_uri_to_path(&uri)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (desktop, timeout);
        Err(Error::Unsupported("taking screenshots"))
    }
}

/// Takes a screenshot of the desktop, then crops and saves it.
pub async fn take_screenshot(desktop: &Desktop, opts: &ShotOptions) -> Result<Capture> {
    let source = grab(desktop, opts.timeout).await?;
    let (dir, format, crop) = (opts.dir.clone(), opts.format, opts.crop);
    tokio::task::spawn_blocking(move || finish(&source, &dir, format, crop.as_ref()))
        .await
        .map_err(|e| Error::Image(format!("image task failed: {e}")))?
}

/// Takes the frozen screenshot a selection is drawn on (D98): the whole
/// desktop, as a PNG in `dir`. Unlike [`take_screenshot`], the portal's own
/// file is removed even when this fails: a frozen frame is never worth
/// keeping, so no full-screen image is left behind.
pub async fn freeze(desktop: &Desktop, dir: &Path, timeout: Duration) -> Result<Capture> {
    let source = grab(desktop, timeout).await?;
    let dir = dir.to_owned();
    tokio::task::spawn_blocking(move || adopt(&source, &dir))
        .await
        .map_err(|e| Error::Image(format!("image task failed: {e}")))?
}

/// Moves the portal's image at `source` into `dir` as a PNG, and removes
/// `source` whether or not that worked.
pub fn adopt(source: &Path, dir: &Path) -> Result<Capture> {
    let result = finish(source, dir, ImageFormat::Png, None);
    if result.is_err() {
        match fs::remove_file(source) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => tracing::warn!(path = %source.display(), error = %e, "could not remove portal's copy"),
        }
    }
    result
}

/// Saves the pixels `px` of the image at `source` into `dir`, encoded as
/// `format`. `source` is left alone. On error nothing is left in `dir`.
pub fn save_area(source: &Path, dir: &Path, format: ImageFormat, px: PixelRect) -> Result<Capture> {
    reencode_with(source, dir, format, |w, h| {
        check_inside(&px, w, h)?;
        Ok(Some(px))
    })
}

/// The image at `source` with `ink` over it, cut to `crop`. `ink` is a PNG of
/// the same size, transparent where nothing was drawn, so the pixels nobody
/// drew on stay exactly as captured.
pub fn draw_on(source: &Path, ink: Option<&[u8]>, crop: Option<PixelRect>) -> Result<DynamicImage> {
    let img = open_image(source)?;
    let (w, h) = (img.width(), img.height());
    if let Some(px) = &crop {
        check_inside(px, w, h)?;
    }
    let img = match ink {
        None => img,
        Some(png) => {
            let ink = image::load_from_memory_with_format(png, image::ImageFormat::Png)
                .map_err(|e| Error::Image(format!("decoding the drawing: {e}")))?;
            if (ink.width(), ink.height()) != (w, h) {
                return Err(Error::Image(format!(
                    "the drawing is {}x{}, but the image is {w}x{h}",
                    ink.width(),
                    ink.height()
                )));
            }
            let opaque = !img.color().has_alpha();
            let mut out = img.into_rgba8();
            image::imageops::overlay(&mut out, &ink.into_rgba8(), 0, 0);
            let out = DynamicImage::ImageRgba8(out);
            if opaque { DynamicImage::ImageRgb8(out.into_rgb8()) } else { out }
        }
    };
    Ok(match crop {
        Some(px) => img.crop_imm(px.x, px.y, px.width, px.height),
        None => img,
    })
}

/// Saves `img` into `dir` as a new capture, encoded as `format`.
pub fn save_image(img: &DynamicImage, dir: &Path, format: ImageFormat) -> Result<Capture> {
    write_new(dir, format, |out| encode(img, format, out))?.with(img.width(), img.height(), format)
}

/// Fails unless `px` has a size and lies inside a `w` by `h` image.
fn check_inside(px: &PixelRect, w: u32, h: u32) -> Result<()> {
    if px.x.saturating_add(px.width) > w
        || px.y.saturating_add(px.height) > h
        || px.width == 0
        || px.height == 0
    {
        return Err(Error::InvalidRegion(format!("{px:?} is outside the {w}x{h} image")));
    }
    Ok(())
}

/// Converts a `file://` URI (possibly percent-encoded) to a local path.
pub fn file_uri_to_path(uri: &str) -> Result<PathBuf> {
    let parsed = url::Url::parse(uri).map_err(|_| Error::UnsupportedUri(uri.to_owned()))?;
    if parsed.scheme() != "file" {
        return Err(Error::UnsupportedUri(uri.to_owned()));
    }
    parsed.to_file_path().map_err(|()| Error::UnsupportedUri(uri.to_owned()))
}

/// Saves the portal's image at `source` into `dir` under a timestamped name,
/// cropped to `crop` and encoded as `format`, then removes `source`.
///
/// An uncropped PNG is copied byte for byte; anything else is re-encoded.
/// The destination is created exclusively, so no file is ever overwritten.
/// On error nothing is left in `dir` and `source` is kept.
pub fn finish(source: &Path, dir: &Path, format: ImageFormat, crop: Option<&Crop>) -> Result<Capture> {
    let passthrough = crop.is_none() && format == ImageFormat::Png && is_png(source)?;
    let capture = if passthrough { copy_png(source, dir)? } else { reencode(source, dir, format, crop)? };
    if let Err(e) = fs::remove_file(source) {
        tracing::warn!(path = %source.display(), error = %e, "could not remove portal's copy");
    }
    Ok(capture)
}

fn copy_png(source: &Path, dir: &Path) -> Result<Capture> {
    let (width, height) = image::image_dimensions(source)
        .map_err(|e| Error::Image(format!("reading {}: {e}", source.display())))?;
    let mut src = File::open(source).map_err(|e| Error::io(format!("opening {}", source.display()), e))?;
    write_new(dir, ImageFormat::Png, |out| {
        io::copy(&mut src, out).map(|_| ()).map_err(|e| Error::io("copying screenshot", e))
    })?
    .with(width, height, ImageFormat::Png)
}

fn reencode(source: &Path, dir: &Path, format: ImageFormat, crop: Option<&Crop>) -> Result<Capture> {
    reencode_with(source, dir, format, |w, h| crop.map(|c| geometry::to_pixels(c, w, h)).transpose())
}

/// Decodes `source`, crops it to the pixels `cut` picks for its size, and
/// writes it to `dir` as `format`.
fn reencode_with(
    source: &Path,
    dir: &Path,
    format: ImageFormat,
    cut: impl FnOnce(u32, u32) -> Result<Option<PixelRect>>,
) -> Result<Capture> {
    let img = open_image(source)?;
    let img = match cut(img.width(), img.height())? {
        Some(px) => img.crop_imm(px.x, px.y, px.width, px.height),
        None => img,
    };
    let (width, height) = (img.width(), img.height());
    write_new(dir, format, |out| encode(&img, format, out))?.with(width, height, format)
}

/// Decodes the image at `source`, whatever its extension says, and applies any
/// EXIF orientation so the returned pixels are upright.
pub fn open_image(source: &Path) -> Result<DynamicImage> {
    let reader = image::ImageReader::open(source)
        .map_err(|e| Error::io(format!("opening {}", source.display()), e))?
        .with_guessed_format()
        .map_err(|e| Error::io(format!("reading {}", source.display()), e))?;
    let mut decoder =
        reader.into_decoder().map_err(|e| Error::Image(format!("decoding {}: {e}", source.display())))?;
    let mut limits = image::Limits::default();
    limits
        .reserve(decoder.total_bytes())
        .map_err(|e| Error::Image(format!("decoding {}: {e}", source.display())))?;
    decoder.set_limits(limits).map_err(|e| Error::Image(format!("decoding {}: {e}", source.display())))?;
    let orientation =
        decoder.orientation().map_err(|e| Error::Image(format!("decoding {}: {e}", source.display())))?;
    let mut img = DynamicImage::from_decoder(decoder)
        .map_err(|e| Error::Image(format!("decoding {}: {e}", source.display())))?;
    img.apply_orientation(orientation);
    Ok(img)
}

fn encode(img: &DynamicImage, format: ImageFormat, out: &mut BufWriter<File>) -> Result<()> {
    let result = match format {
        ImageFormat::Png => img.write_to(out, image::ImageFormat::Png),
        ImageFormat::Jpeg => {
            let rgb = img.to_rgb8();
            JpegEncoder::new_with_quality(out, JPEG_QUALITY).encode_image(&rgb)
        }
        ImageFormat::Webp if img.width().max(img.height()) > WEBP_MAX_SIDE => {
            return Err(Error::Image(format!(
                "a WebP image can be at most {WEBP_MAX_SIDE} pixels wide and high, and this one is {}x{}; \
                 save it as png",
                img.width(),
                img.height()
            )));
        }
        // It takes 8 bits per channel only.
        ImageFormat::Webp if img.color().has_alpha() => {
            img.to_rgba8().write_with_encoder(WebPEncoder::new_lossless(out))
        }
        ImageFormat::Webp => img.to_rgb8().write_with_encoder(WebPEncoder::new_lossless(out)),
    };
    result.map_err(|e| Error::Image(format!("encoding {format:?}: {e}")))
}

struct Written(PathBuf);

impl Written {
    fn with(self, width: u32, height: u32, format: ImageFormat) -> Result<Capture> {
        Ok(Capture { path: self.0, width, height, format })
    }
}

/// Creates a new timestamped file in `dir` and fills it with `write`. On
/// failure the partial file is removed.
fn write_new(
    dir: &Path,
    format: ImageFormat,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<()>,
) -> Result<Written> {
    let (dest, file) = paths::create_unique_file(dir, &Local::now(), format.extension())?;
    let mut out = BufWriter::new(file);
    let result = write(&mut out).and_then(|()| {
        out.flush()
            .and_then(|()| out.get_ref().sync_all())
            .map_err(|e| Error::io(format!("writing {}", dest.display()), e))
    });
    match result {
        Ok(()) => Ok(Written(dest)),
        Err(e) => {
            let _ = fs::remove_file(&dest);
            Err(e)
        }
    }
}

fn is_png(path: &Path) -> Result<bool> {
    let mut file = File::open(path).map_err(|e| Error::io(format!("opening {}", path.display()), e))?;
    let mut header = [0u8; 8];
    match file.read_exact(&mut header) {
        Ok(()) => Ok(&header == PNG_MAGIC),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(Error::io(format!("reading {}", path.display()), e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;
    use image::{GenericImageView, Rgb, RgbImage};

    /// A `w`x`h` PNG whose pixel at (x, y) encodes x and y, so crops are checkable.
    fn write_png(path: &Path, w: u32, h: u32) {
        let img = RgbImage::from_fn(w, h, |x, y| Rgb([x as u8, y as u8, 0]));
        img.save_with_format(path, image::ImageFormat::Png).unwrap();
    }

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }

    #[test]
    fn adopt_moves_the_portal_image_and_removes_it_on_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("frozen");
        let source = tmp.path().join("portal.png");
        write_png(&source, 40, 20);
        let cap = adopt(&source, &out).unwrap();
        assert!(!source.exists(), "the portal's copy is removed");
        assert_eq!((cap.width, cap.height), (40, 20));

        // Not an image: the portal's copy goes too, and nothing is written.
        let broken = tmp.path().join("broken.png");
        fs::write(&broken, b"not an image").unwrap();
        assert!(adopt(&broken, &out).is_err());
        assert!(!broken.exists(), "a failed freeze leaves no portal copy");
        assert_eq!(fs::read_dir(&out).unwrap().count(), 1);
    }

    #[test]
    fn save_area_cuts_exact_pixels_and_keeps_the_source() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("frozen.png");
        write_png(&source, 64, 32);
        let out = tmp.path().join("out");
        let px = PixelRect { x: 5, y: 7, width: 9, height: 3 };
        let cap = save_area(&source, &out, ImageFormat::Png, px).unwrap();
        assert!(source.exists());
        let img = image::open(&cap.path).unwrap();
        assert_eq!(img.dimensions(), (9, 3));
        assert_eq!(img.get_pixel(0, 0).0[..2], [5, 7]);
        assert_eq!(img.get_pixel(8, 2).0[..2], [13, 9]);

        let outside = PixelRect { x: 60, y: 0, width: 9, height: 3 };
        let err = save_area(&source, &out, ImageFormat::Png, outside).unwrap_err();
        assert_eq!(err.code(), "invalid_region");
        assert_eq!(fs::read_dir(&out).unwrap().count(), 1, "a failed save writes nothing");
    }

    /// A transparent `w`x`h` PNG with one opaque red pixel at (x, y).
    fn ink(w: u32, h: u32, x: u32, y: u32) -> Vec<u8> {
        let mut img = image::RgbaImage::new(w, h);
        img.put_pixel(x, y, image::Rgba([255, 0, 0, 255]));
        let mut out = io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn a_drawing_goes_over_the_image_and_leaves_the_rest_as_captured() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("shot.png");
        write_png(&source, 40, 20);
        let before = fs::read(&source).unwrap();

        let img = draw_on(&source, Some(&ink(40, 20, 12, 7)), None).unwrap();
        assert_eq!(img.dimensions(), (40, 20));
        assert!(!img.color().has_alpha(), "an opaque screenshot stays opaque");
        let rgb = img.to_rgb8();
        assert_eq!(rgb.get_pixel(12, 7), &Rgb([255, 0, 0]));
        assert_eq!(rgb.get_pixel(13, 7), &Rgb([13, 7, 0]));

        // The crop is in the image's own pixels, and takes the ink with it.
        let crop = PixelRect { x: 10, y: 5, width: 8, height: 6 };
        let cut = draw_on(&source, Some(&ink(40, 20, 12, 7)), Some(crop)).unwrap();
        assert_eq!(cut.dimensions(), (8, 6));
        assert_eq!(cut.to_rgb8().get_pixel(2, 2), &Rgb([255, 0, 0]));

        let out = tmp.path().join("out");
        let saved = save_image(&cut, &out, ImageFormat::Png).unwrap();
        assert_eq!((saved.width, saved.height), (8, 6));
        assert_eq!(image::open(&saved.path).unwrap().dimensions(), (8, 6));
        assert_eq!(fs::read(&source).unwrap(), before, "the original is left alone");
    }

    #[test]
    fn a_drawing_that_does_not_fit_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("shot.png");
        write_png(&source, 40, 20);
        assert_eq!(draw_on(&source, Some(&ink(20, 20, 1, 1)), None).unwrap_err().code(), "image_error");
        assert_eq!(draw_on(&source, Some(b"no png"), None).unwrap_err().code(), "image_error");
        let outside = PixelRect { x: 39, y: 0, width: 2, height: 2 };
        assert_eq!(draw_on(&source, None, Some(outside)).unwrap_err().code(), "invalid_region");
    }

    #[test]
    fn file_uri_is_percent_decoded() {
        #[cfg(not(windows))]
        let (uri, path) = ("file:///home/u/Pictures/Screen%20Shot.png", "/home/u/Pictures/Screen Shot.png");
        #[cfg(windows)]
        let (uri, path) =
            ("file:///C:/Users/u/Pictures/Screen%20Shot.png", r"C:\Users\u\Pictures\Screen Shot.png");
        assert_eq!(file_uri_to_path(uri).unwrap(), PathBuf::from(path));
    }

    #[test]
    fn non_file_uri_is_rejected() {
        let err = file_uri_to_path("https://example.com/a.png").unwrap_err();
        assert_eq!(err.code(), "unsupported_uri");
        let err = file_uri_to_path("not a uri").unwrap_err();
        assert_eq!(err.code(), "unsupported_uri");
    }

    #[test]
    fn uncropped_png_is_copied_unchanged() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("portal.png");
        write_png(&source, 64, 32);
        let original = fs::read(&source).unwrap();
        let out = tmp.path().join("out");

        let cap = finish(&source, &out, ImageFormat::Png, None).unwrap();

        assert_eq!(cap.path.parent().unwrap(), out);
        let name = cap.path.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("pinakin-") && name.ends_with(".png"), "{name}");
        assert_eq!((cap.width, cap.height, cap.format), (64, 32, ImageFormat::Png));
        assert_eq!(fs::read(&cap.path).unwrap(), original);
        assert!(!source.exists(), "portal copy should be removed");
    }

    #[test]
    fn crop_selects_the_right_pixels() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("portal.png");
        write_png(&source, 100, 50);
        let crop = Crop { target: rect(10, 5, 20, 15), bounds: rect(0, 0, 100, 50) };

        let cap = finish(&source, tmp.path(), ImageFormat::Png, Some(&crop)).unwrap();

        assert_eq!((cap.width, cap.height), (20, 15));
        let img = image::open(&cap.path).unwrap();
        assert_eq!(img.dimensions(), (20, 15));
        assert_eq!(img.to_rgb8().get_pixel(0, 0), &Rgb([10, 5, 0]));
        assert_eq!(img.to_rgb8().get_pixel(19, 14), &Rgb([29, 19, 0]));
    }

    #[test]
    fn webp_output_has_exactly_the_pixels_of_the_png() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("shot.png");
        let see_through = image::RgbaImage::from_fn(64, 32, |x, y| {
            image::Rgba([(x * 4) as u8, (y * 8) as u8, (x * y) as u8, 255 - (x * 2) as u8])
        });
        for (original, crop) in [
            (DynamicImage::ImageRgba8(see_through.clone()), None),
            (
                DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(see_through).into_rgb8()),
                Some((8, 4, 32, 16)),
            ),
        ] {
            original.save(&source).unwrap();
            let (x, y, w, h) = crop.unwrap_or((0, 0, 64, 32));
            let px = PixelRect { x, y, width: w, height: h };
            let cap = save_area(&source, tmp.path(), ImageFormat::Webp, px).unwrap();

            assert_eq!(cap.path.extension().unwrap(), "webp");
            assert_eq!((cap.width, cap.height, cap.format), (w, h, ImageFormat::Webp));
            assert_eq!(&std::fs::read(&cap.path).unwrap()[8..12], b"WEBP");
            let saved = image::open(&cap.path).unwrap();
            assert_eq!(saved.color(), original.color());
            assert_eq!(saved.as_bytes(), original.crop_imm(x, y, w, h).as_bytes());
        }
    }

    #[test]
    fn an_image_that_webp_cannot_hold_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        for (width, ok) in [(WEBP_MAX_SIDE, true), (WEBP_MAX_SIDE + 1, false)] {
            let out = tmp.path().join(width.to_string());
            let img = DynamicImage::ImageRgb8(image::RgbImage::new(width, 1));
            match save_image(&img, &out, ImageFormat::Webp) {
                Ok(_) => assert!(ok, "{width}"),
                Err(e) => assert!(!ok && e.code() == "image_error" && e.to_string().contains("png"), "{e}"),
            }
            assert_eq!(std::fs::read_dir(&out).unwrap().count(), usize::from(ok), "nothing is left behind");
        }
    }

    #[test]
    fn jpeg_output_is_a_jpeg_with_jpg_extension() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("portal.png");
        write_png(&source, 40, 30);

        let cap = finish(&source, tmp.path(), ImageFormat::Jpeg, None).unwrap();

        assert_eq!(cap.path.extension().unwrap(), "jpg");
        assert_eq!(cap.format, ImageFormat::Jpeg);
        let bytes = fs::read(&cap.path).unwrap();
        assert_eq!(&bytes[..3], b"\xff\xd8\xff");
        assert_eq!(image::image_dimensions(&cap.path).unwrap(), (40, 30));
    }

    #[test]
    fn undecodable_image_leaves_no_output_and_keeps_source() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("portal.png");
        fs::write(&source, b"definitely not an image").unwrap();
        let out = tmp.path().join("out");

        let err = finish(&source, &out, ImageFormat::Png, None).unwrap_err();

        assert_eq!(err.code(), "image_error");
        assert!(source.exists());
        assert_eq!(fs::read_dir(&out).map(|d| d.count()).unwrap_or(0), 0);
    }

    #[test]
    fn missing_source_is_io_error() {
        let tmp = tempfile::tempdir().unwrap();
        let err = finish(&tmp.path().join("missing.png"), tmp.path(), ImageFormat::Png, None).unwrap_err();
        assert_eq!(err.code(), "io");
    }

    /// Encodes `img` as JPEG and inserts an EXIF APP1 segment with `orientation` (1..=8).
    fn write_jpeg_with_exif_orientation(path: &Path, img: &DynamicImage, orientation: u16) {
        let mut raw = Vec::new();
        JpegEncoder::new_with_quality(&mut raw, 100).encode_image(&img.to_rgb8()).unwrap();
        assert_eq!(&raw[..2], b"\xff\xd8");

        let mut app1 = Vec::with_capacity(36);
        app1.extend_from_slice(&[0xff, 0xe1, 0x00, 0x22]); // APP1, length 34
        app1.extend_from_slice(b"Exif\0\0");
        app1.extend_from_slice(b"II\x2a\x00\x08\x00\x00\x00"); // TIFF little-endian, IFD0 at 8
        app1.extend_from_slice(&1u16.to_le_bytes()); // 1 entry
        app1.extend_from_slice(&0x0112u16.to_le_bytes()); // Orientation tag
        app1.extend_from_slice(&3u16.to_le_bytes()); // SHORT
        app1.extend_from_slice(&1u32.to_le_bytes()); // count = 1
        app1.extend_from_slice(&orientation.to_le_bytes());
        app1.extend_from_slice(&[0x00, 0x00]); // pad value to 4 bytes
        app1.extend_from_slice(&0u32.to_le_bytes()); // next IFD = 0

        let mut out = Vec::with_capacity(raw.len() + app1.len());
        out.extend_from_slice(&raw[..2]);
        out.extend_from_slice(&app1);
        out.extend_from_slice(&raw[2..]);
        fs::write(path, out).unwrap();
    }

    /// A `w`x`h` image with four colored quadrants: TL=red, TR=green, BL=blue, BR=white.
    fn quadrant_image(w: u32, h: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(w, h, |x, y| match (x < w / 2, y < h / 2) {
            (true, true) => Rgb([255, 0, 0]),
            (false, true) => Rgb([0, 255, 0]),
            (true, false) => Rgb([0, 0, 255]),
            (false, false) => Rgb([255, 255, 255]),
        }))
    }

    #[test]
    fn open_image_applies_all_eight_exif_orientations() {
        let tmp = tempfile::tempdir().unwrap();
        let upright = quadrant_image(32, 16);

        for orientation in 1u16..=8 {
            let stored = match orientation {
                1 => upright.clone(),
                2 => upright.fliph(),
                3 => upright.rotate180(),
                4 => upright.flipv(),
                5 => upright.fliph().rotate270(),
                6 => upright.rotate270(),
                7 => upright.fliph().rotate90(),
                8 => upright.rotate90(),
                _ => unreachable!(),
            };
            let path = tmp.path().join(format!("orient-{orientation}.jpg"));
            write_jpeg_with_exif_orientation(&path, &stored, orientation);

            let decoded = open_image(&path).unwrap();
            assert_eq!(decoded.dimensions(), (32, 16), "orientation {orientation}");
            let rgb = decoded.to_rgb8();
            let tl = rgb.get_pixel(4, 4);
            let tr = rgb.get_pixel(27, 4);
            let bl = rgb.get_pixel(4, 11);
            let br = rgb.get_pixel(27, 11);
            assert!(tl[0] > 200 && tl[1] < 50 && tl[2] < 50, "orientation {orientation} TL={tl:?}");
            assert!(tr[0] < 50 && tr[1] > 200 && tr[2] < 50, "orientation {orientation} TR={tr:?}");
            assert!(bl[0] < 50 && bl[1] < 50 && bl[2] > 200, "orientation {orientation} BL={bl:?}");
            assert!(br[0] > 200 && br[1] > 200 && br[2] > 200, "orientation {orientation} BR={br:?}");
        }
    }

    #[test]
    fn draw_on_and_crop_work_on_exif_rotated_photo_without_double_rotation() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("phone.jpg");
        // Upright is 40x20; store rotated 270 deg with EXIF orientation 6 (Rotate90).
        let upright = quadrant_image(40, 20);
        write_jpeg_with_exif_orientation(&source, &upright.rotate270(), 6);

        let crop = PixelRect { x: 10, y: 5, width: 8, height: 6 };
        let cut = draw_on(&source, Some(&ink(40, 20, 12, 7)), Some(crop)).unwrap();
        assert_eq!(cut.dimensions(), (8, 6));
        assert_eq!(cut.to_rgb8().get_pixel(2, 2), &Rgb([255, 0, 0]));

        let out = tmp.path().join("out");
        let saved = save_image(&cut, &out, ImageFormat::Jpeg).unwrap();
        assert_eq!((saved.width, saved.height), (8, 6));

        let reopened = open_image(&saved.path).unwrap();
        assert_eq!(reopened.dimensions(), (8, 6));
        let px = reopened.to_rgb8().get_pixel(2, 2).0;
        assert!(px[0] > 200 && px[1] < 50 && px[2] < 50, "saved pixel={px:?}");
    }
}
