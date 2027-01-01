//! A picture of the whole desktop on Windows, with GDI (D126): one `BitBlt`
//! from the screen covers every monitor.

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter};
use std::ops::Deref;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::{ptr, slice};

use image::{DynamicImage, Rgb, RgbImage};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC, ReleaseDC, SRCCOPY, SelectObject,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_TEMPORARY, FILE_FLAG_DELETE_ON_CLOSE};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

use crate::config::ImageFormat;
use crate::displays::RealPixels;
use crate::error::{Error, Result};
use crate::screenshot;

/// Takes a picture of every monitor and writes it to the temp folder as a
/// PNG. The mouse pointer isn't in it.
pub fn grab() -> Result<TempPicture> {
    TempPicture::write(read_desktop()?, &std::env::temp_dir())
}

/// A PNG that is there only as long as this value. Windows deletes it when
/// `_open` is closed, so it goes even if the daemon is killed halfway.
pub struct TempPicture {
    path: PathBuf,
    _open: File,
}

impl TempPicture {
    fn write(img: RgbImage, dir: &Path) -> Result<TempPicture> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("pinakin-{}-{n}.png", std::process::id()));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            // Windows keeps such a file in memory if it can.
            .attributes(FILE_ATTRIBUTE_TEMPORARY)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .open(&path)
            .map_err(|e| Error::io(format!("creating {}", path.display()), e))?;
        let mut out = BufWriter::new(file);
        screenshot::encode(&DynamicImage::ImageRgb8(img), ImageFormat::Png, &mut out)?;
        let open =
            out.into_inner().map_err(|e| Error::io(format!("writing {}", path.display()), e.into_error()))?;
        Ok(TempPicture { path, _open: open })
    }
}

impl Deref for TempPicture {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

/// Reads every monitor into one picture, in physical pixels. Parts of the
/// rectangle around them that no monitor covers are black.
fn read_desktop() -> Result<RgbImage> {
    let _pixels = RealPixels::on_this_thread()?;
    let metrics = [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN];
    // SAFETY: takes no pointers.
    let [x, y, width, height] = metrics.map(|metric| unsafe { GetSystemMetrics(metric) });

    let screen = ScreenDc::open()?;
    // Before `memory`, so dropped after it: a bitmap can't be deleted while
    // it is selected into a DC.
    let bitmap = Bitmap::new(&screen, width, height)?;
    let memory = MemoryDc::new(&screen)?;
    // SAFETY: both handles are open.
    if unsafe { SelectObject(memory.0, bitmap.handle) }.is_null() {
        return Err(Error::io("drawing to a bitmap", io::Error::last_os_error()));
    }
    let how = SRCCOPY | CAPTUREBLT;
    // SAFETY: both DCs are open, and GDI keeps to the size of the bitmap.
    if unsafe { BitBlt(memory.0, 0, 0, width, height, screen.0, x, y, how) } == 0 {
        return Err(Error::NoDisplay(format!(
            "Windows did not let Pinakin read the screen: {}; if the PC is locked or a permission \
             prompt is open, try again when your desktop is back",
            io::Error::last_os_error()
        )));
    }
    // SAFETY: takes no pointers. The pixels are complete only after this.
    unsafe { GdiFlush() };
    to_rgb(bitmap.pixels(), width, height)
}

/// The bytes in a picture with four per pixel. `None` for a size that makes
/// no picture.
fn byte_len(width: i32, height: i32) -> Option<usize> {
    let (width, height) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
    width.checked_mul(height)?.checked_mul(4).filter(|len| *len > 0)
}

/// GDI's pixels are blue, green, red and a byte that means nothing.
fn to_rgb(bgrx: &[u8], width: i32, height: i32) -> Result<RgbImage> {
    if byte_len(width, height) != Some(bgrx.len()) {
        return Err(Error::Image(format!("{} bytes don't make a {width}x{height} picture", bgrx.len())));
    }
    let mut img = RgbImage::new(width as u32, height as u32);
    for (px, [b, g, r, _]) in img.pixels_mut().zip(bgrx.as_chunks::<4>().0) {
        *px = Rgb([*r, *g, *b]);
    }
    Ok(img)
}

/// The screen, all monitors together.
struct ScreenDc(HDC);

impl ScreenDc {
    fn open() -> Result<ScreenDc> {
        // SAFETY: null stands for the whole screen.
        let dc = unsafe { GetDC(ptr::null_mut()) };
        if dc.is_null() {
            return Err(Error::io("opening the screen", io::Error::last_os_error()));
        }
        Ok(ScreenDc(dc))
    }
}

impl Drop for ScreenDc {
    fn drop(&mut self) {
        // SAFETY: from `GetDC` on this thread, and nothing uses it any more.
        unsafe { ReleaseDC(ptr::null_mut(), self.0) };
    }
}

/// Where GDI draws into a [`Bitmap`].
struct MemoryDc(HDC);

impl MemoryDc {
    fn new(screen: &ScreenDc) -> Result<MemoryDc> {
        // SAFETY: the screen is open.
        let dc = unsafe { CreateCompatibleDC(screen.0) };
        if dc.is_null() {
            return Err(Error::io("preparing a bitmap", io::Error::last_os_error()));
        }
        Ok(MemoryDc(dc))
    }
}

impl Drop for MemoryDc {
    fn drop(&mut self) {
        // SAFETY: from `CreateCompatibleDC`, and nothing uses it any more.
        unsafe { DeleteDC(self.0) };
    }
}

/// A bitmap with four bytes per pixel, in memory we can read.
struct Bitmap {
    handle: HBITMAP,
    bits: *const u8,
    len: usize,
}

impl Bitmap {
    fn new(screen: &ScreenDc, width: i32, height: i32) -> Result<Bitmap> {
        let len = byte_len(width, height).ok_or_else(|| {
            Error::NoDisplay(format!("Windows reports a desktop of {width}x{height} pixels"))
        })?;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative, so that the top row comes first.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = ptr::null_mut();
        // SAFETY: the screen is open, `info` describes a bitmap without a
        // colour table, and `bits` takes the address of the pixels.
        let handle =
            unsafe { CreateDIBSection(screen.0, &info, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0) };
        if handle.is_null() {
            return Err(Error::io(format!("making a {width}x{height} bitmap"), io::Error::last_os_error()));
        }
        Ok(Bitmap { handle, bits: bits.cast(), len })
    }

    fn pixels(&self) -> &[u8] {
        // SAFETY: Windows allocated `len` bytes here: rows of whole pixels
        // need no padding at four bytes each. They last as long as `self`.
        unsafe { slice::from_raw_parts(self.bits, self.len) }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: from `CreateDIBSection`, and no DC holds it any more.
        unsafe { DeleteObject(self.handle) };
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use windows_sys::Win32::Foundation::GENERIC_ALL;
    use windows_sys::Win32::System::StationsAndDesktops::{
        CloseDesktop, CreateDesktopW, DESKTOP_READOBJECTS, HDESK, OpenInputDesktop, SetThreadDesktop,
    };

    use super::*;

    #[test]
    fn blue_comes_first_in_gdi_pixels() {
        let bgrx = [1, 2, 3, 0, 4, 5, 6, 255, 7, 8, 9, 0, 10, 11, 12, 77];
        let img = to_rgb(&bgrx, 2, 2).unwrap();
        assert_eq!(img.dimensions(), (2, 2));
        assert_eq!(img.into_raw(), [3, 2, 1, 6, 5, 4, 9, 8, 7, 12, 11, 10]);
    }

    #[test]
    fn a_size_that_makes_no_picture_is_refused() {
        assert_eq!(byte_len(2560, 1600), Some(16_384_000));
        for (width, height) in [(0, 1600), (2560, 0), (-2560, 1600), (2560, -1600)] {
            assert_eq!(byte_len(width, height), None, "{width}x{height}");
        }
        for len in [0, 12, 20] {
            assert_eq!(to_rgb(&vec![0; len], 2, 2).unwrap_err().code(), "image_error", "{len} bytes");
        }
    }

    #[test]
    fn the_temporary_picture_never_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let files = || fs::read_dir(tmp.path()).unwrap().count();

        let picture = TempPicture::write(RgbImage::new(3, 2), tmp.path()).unwrap();
        assert_eq!(image::image_dimensions(&*picture).unwrap(), (3, 2));
        assert_eq!(files(), 1);
        drop(picture);
        assert_eq!(files(), 0, "it outlived a shot that failed");

        // Fails once the file is there: a PNG can't be empty.
        assert!(TempPicture::write(RgbImage::new(0, 0), tmp.path()).is_err());
        assert_eq!(files(), 0, "a failed write left a file");
    }

    /// Takes a real picture of the machine that runs the tests.
    #[test]
    fn the_picture_is_as_big_as_all_monitors() {
        // SAFETY: takes no pointers; null means it failed.
        let on_screen = unsafe { OpenInputDesktop(0, 0, DESKTOP_READOBJECTS) };
        if on_screen.is_null() {
            eprintln!("skipped, this session has no desktop to read: {}", io::Error::last_os_error());
            return;
        }
        // SAFETY: just opened, and used for nothing else.
        unsafe { CloseDesktop(on_screen) };

        let picture = grab().unwrap();
        let (width, height) = image::image_dimensions(&*picture).unwrap();
        let _pixels = RealPixels::on_this_thread().unwrap();
        // SAFETY: takes no pointers.
        let screen = [SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|m| unsafe { GetSystemMetrics(m) });
        assert_eq!([width as i32, height as i32], screen);

        let path = picture.to_path_buf();
        drop(picture);
        assert!(!path.exists(), "the picture is still in the temp folder");
    }

    /// On the page for the PIN, the daemon's desktop isn't the one on screen.
    /// This gives a thread such a desktop without locking anything.
    #[test]
    fn a_desktop_that_is_not_on_screen_gives_an_error() {
        let name = format!("pinakin-test-{}", std::process::id());
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let read = std::thread::spawn(move || {
            let none = ptr::null();
            // SAFETY: the name ends in a zero, and the rest may be null.
            let desk =
                unsafe { CreateDesktopW(name.as_ptr(), none, ptr::null(), 0, GENERIC_ALL, ptr::null()) };
            assert!(!desk.is_null(), "{}", io::Error::last_os_error());
            // SAFETY: just created, and closed only after this thread.
            assert_ne!(unsafe { SetThreadDesktop(desk) }, 0, "{}", io::Error::last_os_error());
            (desk as usize, read_desktop())
        });
        let (desk, result) = read.join().unwrap();
        // SAFETY: the only thread that used it is gone.
        unsafe { CloseDesktop(desk as HDESK) };
        let err = result.unwrap_err();
        assert_eq!(err.code(), "no_display", "{err}");
        assert!(err.to_string().contains("if the PC is locked"), "{err}");
    }
}
