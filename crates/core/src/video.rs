//! What the recorders on Linux and Windows share: what to record, how big and
//! at which bitrate, and what comes out.

#[cfg(target_os = "linux")]
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::time::Duration;

use crate::geometry::{self, Crop};

/// How long the end of the file may take after the stop.
pub const FINALIZE_TIMEOUT: Duration = Duration::from_secs(10);

/// MP4 fragment length. A recording cut off without a clean finish (the
/// daemon killed, a power cut) still plays up to its last full fragment.
pub(crate) const FRAGMENT_MS: u32 = 1000;

/// Bitrate at 30 fps, in kbit/s; scaled linearly with the frame rate.
const BITRATE_AT_30_FPS: u32 = 8000;

/// Where the frames come from.
pub enum Source {
    /// A ScreenCast portal stream.
    #[cfg(target_os = "linux")]
    PipeWire { fd: OwnedFd, node_id: u32 },
    /// A monitor, by the name [`displays::query`](crate::displays::query)
    /// gives it.
    #[cfg(windows)]
    Screen { display: String },
    /// A moving test pattern, for tests. With `num_buffers`, the source ends
    /// by itself after that many frames, like a stream that goes away.
    TestPattern { width: u32, height: u32, num_buffers: Option<u32> },
}

pub struct RecordOptions {
    /// The output file. It is overwritten.
    pub path: PathBuf,
    pub fps: u32,
    /// `target` within `bounds`, both in logical coordinates of the shared
    /// monitor. `None` keeps the whole stream.
    pub crop: Option<Crop>,
    pub source: Source,
}

/// A finished recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Finished {
    pub path: PathBuf,
    /// From the first frame to the stop.
    pub duration_secs: f64,
    pub size_bytes: u64,
}

/// Pixels to remove from each edge of a `width`x`height` frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Margins {
    pub left: u32,
    pub right: u32,
    pub top: u32,
    pub bottom: u32,
}

/// The margins that crop a frame to `crop`, trimmed to even dimensions.
pub fn crop_margins(crop: Option<&Crop>, width: u32, height: u32) -> Margins {
    let full = geometry::PixelRect { x: 0, y: 0, width, height };
    let px = match crop {
        Some(c) => geometry::to_pixels(c, width, height).unwrap_or(full),
        None => full,
    };
    let even = |v: u32| if v >= 2 { v & !1 } else { v };
    let (w, h) = (even(px.width), even(px.height));
    Margins {
        left: px.x,
        top: px.y,
        right: width.saturating_sub(px.x + w),
        bottom: height.saturating_sub(px.y + h),
    }
}

pub(crate) fn bitrate_kbps(fps: u32) -> u32 {
    (BITRATE_AT_30_FPS.saturating_mul(fps) / 30).clamp(2000, 50_000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }

    #[test]
    fn no_crop_keeps_even_frames_whole() {
        assert_eq!(crop_margins(None, 1920, 1080), Margins { left: 0, right: 0, top: 0, bottom: 0 });
    }

    #[test]
    fn odd_frames_lose_one_pixel() {
        assert_eq!(crop_margins(None, 1921, 1081), Margins { left: 0, right: 1, top: 0, bottom: 1 });
    }

    #[test]
    fn region_maps_through_the_stream_scale() {
        // A 2x stream of a 1280x720 logical monitor at (1920, 0).
        let crop = Crop { target: rect(2020, 100, 400, 300), bounds: rect(1920, 0, 1280, 720) };
        assert_eq!(
            crop_margins(Some(&crop), 2560, 1440),
            Margins { left: 200, right: 2560 - 200 - 800, top: 200, bottom: 1440 - 200 - 600 }
        );
    }

    #[test]
    fn odd_region_is_trimmed_to_even() {
        let crop = Crop { target: rect(1, 1, 101, 51), bounds: rect(0, 0, 200, 100) };
        let m = crop_margins(Some(&crop), 200, 100);
        assert_eq!((m.left, m.top), (1, 1));
        assert_eq!(200 - m.left - m.right, 100);
        assert_eq!(100 - m.top - m.bottom, 50);
    }

    #[test]
    fn bitrate_scales_with_fps_within_bounds() {
        assert_eq!(bitrate_kbps(30), 8000);
        assert_eq!(bitrate_kbps(60), 16000);
        assert_eq!(bitrate_kbps(1), 2000);
        assert_eq!(bitrate_kbps(1000), 50_000);
    }
}
