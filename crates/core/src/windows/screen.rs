//! Pictures of a monitor from Windows.Graphics.Capture (D130). They stay on
//! the GPU, have the pointer in them, and come only when something changed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{io, ptr};

use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{Interface, factory};
use windows_sys::Win32::System::StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_IO};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::core::BOOL;

use crate::mf::Answer;

/// A capture of one monitor. Dropping it ends the capture.
pub(crate) struct Screen {
    session: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
    /// Tells when the monitor is gone, as long as it lives.
    _item: GraphicsCaptureItem,
    size: SizeInt32,
    gone: Arc<AtomicBool>,
    /// The newest picture, until it is handed out.
    waiting: Option<Direct3D11CaptureFrame>,
}

impl Screen {
    /// Prepares to capture `monitor` with `device`, which may be on any GPU.
    pub(crate) fn open(monitor: HMONITOR, device: &ID3D11Device) -> Answer<Screen> {
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        // SAFETY: takes no pointers; for a monitor that is gone it fails.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForMonitor(monitor)? };
        let gone = Arc::new(AtomicBool::new(false));
        let tell = gone.clone();
        item.Closed(&TypedEventHandler::new(move |_, _| {
            tell.store(true, Ordering::Relaxed);
            Ok(())
        }))?;

        // SAFETY: takes no pointers of ours.
        let device = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)? };
        let (device, size) = (device.cast::<IDirect3DDevice>()?, item.Size()?);
        let format = DirectXPixelFormat::B8G8R8A8UIntNormalized;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, format, 2, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        // Windows draws a yellow border around the monitor. Windows 11 leaves
        // it out when asked to; Windows 10 can't, and then this fails.
        let _ = session.SetIsBorderRequired(false);
        Ok(Screen { session, pool, _item: item, size, gone, waiting: None })
    }

    pub(crate) fn start(&self) -> Answer<()> {
        self.session.StartCapture()
    }

    /// Width and height in physical pixels.
    pub(crate) fn size(&self) -> (u32, u32) {
        (self.size.Width as u32, self.size.Height as u32)
    }

    /// The newest picture that was not handed out yet. `Err` says why there
    /// will be no more.
    ///
    /// Behind the page for the PIN or a UAC prompt, Windows goes on to send
    /// pictures of the desktop. The newest of them waits until that is on the
    /// screen again.
    pub(crate) fn newest(&mut self) -> Result<Option<Direct3D11CaptureFrame>, &'static str> {
        if self.gone.load(Ordering::Relaxed) {
            return Err("the display is gone");
        }
        // With none left this fails. The older ones go back to Windows.
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            self.waiting = Some(frame);
        }
        // The size of the video can't change halfway.
        if self.waiting.as_ref().is_some_and(|f| f.ContentSize().is_ok_and(|size| size != self.size)) {
            return Err("the display has another resolution now");
        }
        Ok(if on_screen() { self.waiting.take() } else { None })
    }
}

/// Whether the desktop of this thread is the one on the screen. The page for
/// the PIN and a UAC prompt have a desktop of their own. The lock screen before
/// that page has none.
fn on_screen() -> bool {
    let (mut shown, size): (BOOL, _) = (0, size_of::<BOOL>() as u32);
    // SAFETY: takes no pointers. The handle doesn't have to be closed.
    let desktop = unsafe { GetThreadDesktop(GetCurrentThreadId()) };
    // SAFETY: there is room for the answer, and null means that nobody asks
    // for its size.
    let asked =
        unsafe { GetUserObjectInformationW(desktop, UOI_IO, (&raw mut shown).cast(), size, ptr::null_mut()) };
    if asked == 0 {
        tracing::debug!(error = %io::Error::last_os_error(), "can't tell which desktop is on the screen");
    }
    shown != 0
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// The texture of `frame`. It is Windows' own, and only good as long as
/// `frame` is there.
pub(crate) fn texture(frame: &Direct3D11CaptureFrame) -> Answer<ID3D11Texture2D> {
    let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
    // SAFETY: asks for an interface, and gives an error if there is none.
    unsafe { access.GetInterface() }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::GENERIC_ALL;
    use windows_sys::Win32::System::StationsAndDesktops::{
        CloseDesktop, CreateDesktopW, HDESK, SetThreadDesktop,
    };

    use super::*;
    use crate::displays;
    use crate::gpu::Gpu;

    /// Looks at the main monitor of the machine that runs the tests. The
    /// picture stays on the GPU, and only its size is read. This thread doesn't
    /// see physical pixels, but the capture has to.
    #[test]
    fn a_picture_is_as_big_as_the_monitor() {
        let main = displays::query().unwrap().remove(0);
        let monitor = HMONITOR(displays::find(&main.name).unwrap());
        let gpu = Gpu::new(Some(monitor), true).unwrap();
        let opened = Screen::open(monitor, &gpu.device).and_then(|screen| screen.start().map(|()| screen));
        let mut screen = match opened {
            Ok(screen) => screen,
            Err(e) => return eprintln!("skipped, Windows can't capture here: {e}"),
        };
        let (width, height) = screen.size();
        let near = |pixels: u32, logical: u32| {
            (f64::from(pixels) - f64::from(logical) * main.scale).abs() <= main.scale
        };
        assert!(near(width, main.logical.width) && near(height, main.logical.height), "{width}x{height}");

        let deadline = Instant::now() + Duration::from_secs(5);
        let frame = loop {
            if let Some(frame) = screen.newest().unwrap() {
                break frame;
            }
            if Instant::now() > deadline {
                return eprintln!("skipped, the monitor shows nothing");
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let mut desc = Default::default();
        // SAFETY: the pointer is to a variable of ours.
        unsafe { texture(&frame).unwrap().GetDesc(&mut desc) };
        assert_eq!((desc.Width, desc.Height), (width, height));
    }

    /// A thread on a desktop that isn't shown is where the recorder is while
    /// Windows asks for the PIN. Windows sends pictures there too.
    #[test]
    fn a_desktop_that_is_not_on_screen_is_not_recorded() {
        let name = format!("pinakin-recorder-test-{}", std::process::id());
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let look = std::thread::spawn(move || {
            let none = ptr::null();
            // SAFETY: the name ends in a zero, and the rest may be null.
            let desk =
                unsafe { CreateDesktopW(name.as_ptr(), none, ptr::null(), 0, GENERIC_ALL, ptr::null()) };
            // SAFETY: just created, and closed only after this thread.
            assert_ne!(unsafe { SetThreadDesktop(desk) }, 0, "{}", io::Error::last_os_error());
            assert!(!on_screen());

            let monitor = HMONITOR(displays::find(&displays::query().unwrap()[0].name).unwrap());
            let gpu = Gpu::new(Some(monitor), true).unwrap();
            let Ok(mut screen) = Screen::open(monitor, &gpu.device) else {
                eprintln!("skipped, Windows can't capture here");
                return desk as usize;
            };
            screen.start().unwrap();
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(1) {
                assert!(screen.newest().unwrap().is_none(), "it looked behind the page for the PIN");
                std::thread::sleep(Duration::from_millis(20));
            }
            if screen.waiting.is_none() {
                eprintln!("skipped, Windows sent no picture");
            }
            desk as usize
        });
        // SAFETY: the only thread that used it is gone.
        unsafe { CloseDesktop(look.join().unwrap() as HDESK) };
    }
}
