//! Monitor layout from Windows (D125).

use std::{io, ptr};

use windows_sys::Win32::Foundation::{LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
    SetThreadDpiAwarenessContext,
};
use windows_sys::core::BOOL;

use crate::error::{Error, Result};
use crate::geometry::{Display, Rect};

/// Lists the monitors: the primary one first, the others by position.
pub fn query() -> Result<Vec<Display>> {
    let mut displays = monitors()?.into_iter().map(|(_, display)| display).collect::<Vec<_>>();
    sort(&mut displays);
    Ok(displays)
}

/// Windows' handle for the monitor that [`query`] calls `name`.
pub(crate) fn find(name: &str) -> Result<HMONITOR> {
    let found = monitors()?.into_iter().find(|(_, display)| display.name == name);
    found.map(|(monitor, _)| monitor).ok_or_else(|| Error::NoDisplay(format!("no display named {name:?}")))
}

fn monitors() -> Result<Vec<(HMONITOR, Display)>> {
    let _pixels = RealPixels::on_this_thread()?;
    let mut monitors: Vec<HMONITOR> = Vec::new();
    // SAFETY: `add_monitor` takes the address of `monitors`, and Windows
    // calls it only before this returns.
    let listed = unsafe {
        EnumDisplayMonitors(ptr::null_mut(), ptr::null(), Some(add_monitor), &raw mut monitors as LPARAM)
    };
    if listed == 0 || monitors.is_empty() {
        return Err(Error::NoDisplay("Windows reported no monitors".into()));
    }
    monitors.into_iter().map(|monitor| Ok((monitor, describe(monitor)?))).collect()
}

/// Makes this thread see physical pixels. `pinakin.exe` doesn't tell Windows
/// that it handles scaling, so it would get scaled sizes and always 96 dpi.
/// Dropping this brings the old setting back: the thread belongs to a pool.
pub(crate) struct RealPixels(DPI_AWARENESS_CONTEXT);

impl RealPixels {
    pub(crate) fn on_this_thread() -> Result<RealPixels> {
        // SAFETY: takes no pointers; a failure gives null, checked below.
        let old = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        if old.is_null() {
            return Err(Error::NoDisplay("Pinakin needs Windows 10 version 1703 or later".into()));
        }
        Ok(RealPixels(old))
    }
}

impl Drop for RealPixels {
    fn drop(&mut self) {
        // SAFETY: Windows gave out this value for this thread.
        unsafe { SetThreadDpiAwarenessContext(self.0) };
    }
}

/// Called by `EnumDisplayMonitors` for each monitor.
unsafe extern "system" fn add_monitor(monitor: HMONITOR, _: HDC, _: *mut RECT, monitors: LPARAM) -> BOOL {
    // SAFETY: `monitors` passed the address of its `Vec`, and doesn't touch it
    // until the last monitor is in.
    unsafe { &mut *(monitors as *mut Vec<HMONITOR>) }.push(monitor);
    1 // Go on to the next one.
}

/// Asks Windows about one monitor. If it is gone by now, the whole list
/// fails: with a monitor missing, a crop could land on another one.
fn describe(monitor: HMONITOR) -> Result<Display> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `cbSize` says that there is room for the name as well.
    if unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) } == 0 {
        let e = io::Error::last_os_error();
        return Err(Error::NoDisplay(format!(
            "the monitors changed while Pinakin read them ({e}); try again"
        )));
    }

    // Windows gives the same number for both directions.
    let (mut dpi, mut dpi_y) = (0, 0);
    // SAFETY: there is room for one number each.
    if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) } != 0 {
        dpi = 0;
    }

    let name = info.szDevice.split(|&unit| unit == 0).next().unwrap_or_default();
    Ok(to_display(&String::from_utf16_lossy(name), &info.monitorInfo.rcMonitor, dpi))
}

/// `device` is a name such as `\\.\DISPLAY1`, and `pixels` the monitor's
/// place on the desktop in physical pixels. `dpi` is 96 at 100 percent, and
/// zero when unknown.
fn to_display(device: &str, pixels: &RECT, dpi: u32) -> Display {
    let scale = f64::from(dpi) / 96.0; // Zero if unknown, so scoped screenshots can fail closed.
    let logical = |px: i32| if dpi == 0 { f64::from(px) } else { (f64::from(px) / scale).round() };
    Display {
        name: device.strip_prefix(r"\\.\").unwrap_or(device).to_owned(),
        logical: Rect {
            x: logical(pixels.left) as i32,
            y: logical(pixels.top) as i32,
            width: logical(pixels.right - pixels.left) as u32,
            height: logical(pixels.bottom - pixels.top) as u32,
        },
        scale,
    }
}

/// The primary monitor is the one at 0,0.
fn sort(displays: &mut [Display]) {
    displays.sort_by_key(|d| {
        let (x, y) = (d.logical.x, d.logical.y);
        ((x, y) != (0, 0), x, y)
    });
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::UI::HiDpi::{AreDpiAwarenessContextsEqual, GetThreadDpiAwarenessContext};

    use super::*;
    use crate::geometry::{Target, desktop_bounds, resolve_target, to_pixels};

    fn pixels((x, y): (i32, i32), (width, height): (i32, i32)) -> RECT {
        RECT { left: x, top: y, right: x + width, bottom: y + height }
    }

    fn display(name: &str, at: (i32, i32), size: (i32, i32), dpi: u32) -> Display {
        to_display(&format!(r"\\.\{name}"), &pixels(at, size), dpi)
    }

    #[test]
    fn logical_size_is_pixels_over_scale() {
        let cases = [(96, 1.0, (2560, 1600)), (120, 1.25, (2048, 1280)), (144, 1.5, (1707, 1067))];
        for (dpi, scale, (width, height)) in cases {
            let d = display("DISPLAY1", (0, 0), (2560, 1600), dpi);
            assert_eq!(d.name, "DISPLAY1");
            assert_eq!(d.logical, Rect { x: 0, y: 0, width, height });
            assert_eq!(d.scale, scale);
        }
    }

    #[test]
    fn a_monitor_left_of_the_primary_is_at_a_negative_position() {
        let d = display("DISPLAY2", (-1920, -135), (1920, 1080), 120);
        assert_eq!(d.logical, Rect { x: -1536, y: -108, width: 1536, height: 864 });
    }

    /// So on paper the second monitor can be away from the first, or inside it.
    #[test]
    fn with_different_scales_each_monitor_is_divided_by_its_own() {
        // To the right of 2560x1600 at 125 percent, which ends at 2048.
        let d = display("DISPLAY2", (2560, 0), (1920, 1080), 96);
        assert_eq!(d.logical, Rect { x: 2560, y: 0, width: 1920, height: 1080 });
        // To the right of 1920x1080 at 100 percent.
        let d = display("DISPLAY2", (1920, 0), (2560, 1440), 144);
        assert_eq!(d.logical, Rect { x: 1280, y: 0, width: 1707, height: 960 });
    }

    #[test]
    fn a_name_without_the_prefix_is_kept() {
        assert_eq!(to_display("Monitor 1", &pixels((0, 0), (800, 600)), 96).name, "Monitor 1");
    }

    #[test]
    fn unknown_dpi_keeps_pixels_and_gives_scale_zero() {
        let d = display("DISPLAY1", (0, 0), (1920, 1080), 0);
        assert_eq!(d.logical, Rect { x: 0, y: 0, width: 1920, height: 1080 });
        assert_eq!(d.scale, 0.0);
        assert!(resolve_target(&Target::Display("DISPLAY1".into()), &[d]).is_err());
    }

    #[test]
    fn the_primary_comes_first_and_the_rest_by_position() {
        let size = (1920, 1080);
        let mut displays = [
            display("DISPLAY1", (1920, 0), size, 96),
            display("DISPLAY2", (-1920, 0), size, 96),
            display("DISPLAY3", (0, 1080), size, 96),
            display("DISPLAY4", (0, 0), size, 96),
        ];
        sort(&mut displays);
        assert_eq!(displays.map(|d| d.name), ["DISPLAY4", "DISPLAY2", "DISPLAY3", "DISPLAY1"]);
    }

    /// Two monitors of one scale: every pair of common sizes, the second one on
    /// each side of the first.
    fn each_pair(check: impl Fn([RECT; 2], [Display; 2])) {
        const SIZES: [(i32, i32); 5] = [(1366, 768), (1920, 1080), (2560, 1440), (2560, 1600), (3840, 2160)];
        for dpi in [96, 120, 144, 168, 192, 216] {
            for (w, h) in SIZES {
                for (w2, h2) in SIZES {
                    for at in [(w, 0), (-w2, 0), (0, h), (0, -h2)] {
                        let first = display("DISPLAY1", (0, 0), (w, h), dpi);
                        let second = display("DISPLAY2", at, (w2, h2), dpi);
                        check([pixels((0, 0), (w, h)), pixels(at, (w2, h2))], [first, second]);
                    }
                }
            }
        }
    }

    #[test]
    fn monitors_of_one_scale_still_touch() {
        each_pair(|_, displays| {
            let bounds = desktop_bounds(&displays).unwrap();
            let [a, b] = displays.each_ref().map(|d| d.logical);
            let touch = bounds.width == a.width + b.width || bounds.height == a.height + b.height;
            assert!(touch, "{displays:?}");
        });
    }

    #[test]
    fn a_crop_is_the_monitors_own_part_of_the_image() {
        each_pair(|[a, b], displays| {
            // The image of the whole desktop is in physical pixels.
            let (left, top) = (a.left.min(b.left), a.top.min(b.top));
            let (img_w, img_h) = (a.right.max(b.right) - left, a.bottom.max(b.bottom) - top);
            // Exact for two monitors of one size, otherwise up to one pixel off.
            let one_size = (a.right, a.bottom) == (b.right - b.left, b.bottom - b.top);
            let off = if one_size { 0 } else { 1 };

            for (d, own) in displays.iter().zip([a, b]) {
                let crop = resolve_target(&Target::Display(d.name.clone()), &displays).unwrap().unwrap();
                let px = to_pixels(&crop, img_w as u32, img_h as u32).unwrap();
                let edges = [px.x, px.y, px.x + px.width, px.y + px.height].map(|edge| edge as i32);
                let own = [own.left - left, own.top - top, own.right - left, own.bottom - top];
                assert!(edges[2] <= img_w && edges[3] <= img_h, "{px:?} is outside, {displays:?}");
                let near = edges.iter().zip(own).all(|(edge, own)| (edge - own).abs() <= off);
                assert!(near, "{px:?} is not at {own:?}, {displays:?}");
            }
        });
    }

    #[test]
    fn a_monitor_that_is_gone_fails_the_list() {
        let err = describe(ptr::null_mut()).unwrap_err();
        assert_eq!(err.code(), "no_display", "{err}");
    }

    #[test]
    fn the_thread_sees_physical_pixels_until_the_guard_is_dropped() {
        // SAFETY: takes nothing.
        let setting = || unsafe { GetThreadDpiAwarenessContext() };
        // SAFETY: both values are ones that Windows defined or gave out.
        let same = |a, b| unsafe { AreDpiAwarenessContextsEqual(a, b) } != 0;

        let before = setting();
        let guard = RealPixels::on_this_thread().unwrap();
        assert!(same(setting(), DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2));
        drop(guard);
        assert!(same(setting(), before));
    }

    /// Asks the real Windows, so it needs a monitor. A virtual one will do.
    #[test]
    fn lists_the_monitors_of_this_pc() {
        let displays = query().unwrap();
        assert_eq!((displays[0].logical.x, displays[0].logical.y), (0, 0), "{displays:?}");
        for d in &displays {
            assert!(!d.name.is_empty() && !d.name.contains('\\'), "{d:?}");
            assert!(d.logical.width > 0 && d.logical.height > 0 && d.scale > 0.0, "{d:?}");
        }
    }
}
