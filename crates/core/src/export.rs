//! Exporting recordings to other formats (GIF first; #133 adds more).
//!
//! Decoding uses GStreamer on Linux (`filesrc ! decodebin ! videoconvert !
//! videorate ! appsink`, R5: no ffmpeg), pulling one sample at a time so the
//! whole recording is never held in memory. Elsewhere [`export_recording`] fails
//! with [`Error::Unsupported`] (D113).

use std::fmt;
use std::fs;
use std::io::{BufWriter, ErrorKind};
use std::path::{Path, PathBuf};
use std::str::FromStr;

#[cfg(target_os = "linux")]
use gstreamer as gst;
#[cfg(target_os = "linux")]
use gstreamer::prelude::*;
#[cfg(target_os = "linux")]
use gstreamer_app as gst_app;
#[cfg(target_os = "linux")]
use gstreamer_video as gst_video;
use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, RgbaImage};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::error::{Error, Result};

/// Default frames per second for GIF exports.
pub const DEFAULT_GIF_FPS: u32 = 12;
/// Default maximum width in pixels for GIF exports.
pub const DEFAULT_GIF_WIDTH: u32 = 800;
/// Minimum and maximum allowed GIF frame rate.
pub const MIN_FPS: u32 = 1;
pub const MAX_FPS: u32 = 60;
/// Minimum and maximum allowed export width.
pub const MIN_WIDTH: u32 = 16;
pub const MAX_WIDTH: u32 = 8192;
/// Highest collision suffix tried before giving up.
const MAX_SUFFIX: u32 = 9999;

/// Output formats for `pinakin export`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    #[default]
    Gif,
}

impl ExportFormat {
    /// File extension without a leading dot.
    pub fn ext(self) -> &'static str {
        match self {
            ExportFormat::Gif => "gif",
        }
    }
}

impl fmt::Display for ExportFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.ext())
    }
}

impl FromStr for ExportFormat {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "gif" => Ok(ExportFormat::Gif),
            _ => Err(format!("unsupported export format {s:?}; expected gif")),
        }
    }
}

/// Options for [`export_recording`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportOptions {
    pub format: ExportFormat,
    pub fps: u32,
    pub width: u32,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self { format: ExportFormat::Gif, fps: DEFAULT_GIF_FPS, width: DEFAULT_GIF_WIDTH }
    }
}

/// Result of exporting a recording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exported {
    pub path: PathBuf,
    pub format: ExportFormat,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub size_bytes: u64,
}

/// Accumulates centisecond (10 ms) remainder so GIF frame delays average out to
/// the exact target `fps` without drift.
#[derive(Debug, Clone, Copy)]
pub struct DelayAccumulator {
    fps: u32,
    rem: u32,
}

impl DelayAccumulator {
    pub fn new(fps: u32) -> Self {
        Self { fps: fps.max(1), rem: 0 }
    }

    /// Next frame delay in milliseconds (always a multiple of 10 ms).
    pub fn next_delay_ms(&mut self) -> u32 {
        let total = 100 + self.rem;
        let cs = (total / self.fps).max(1);
        self.rem = total % self.fps;
        cs * 10
    }
}

/// Scales `img` down proportionally so its width is at most `max_width`.
pub fn fit_width(img: RgbaImage, max_width: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w <= max_width || max_width == 0 {
        return img;
    }
    let scale = f64::from(max_width) / f64::from(w);
    let nh = ((f64::from(h) * scale).round() as u32).max(1);
    image::imageops::resize(&img, max_width, nh, image::imageops::FilterType::Triangle)
}

/// Streams RGBA frames directly into a temporary GIF file, then moves it into
/// place without overwriting any existing file.
pub struct GifStreamWriter {
    temp: NamedTempFile,
    encoder: Option<GifEncoder<BufWriter<fs::File>>>,
    delays: DelayAccumulator,
    max_width: u32,
    dimensions: Option<(u32, u32)>,
    frames: u32,
}

impl GifStreamWriter {
    /// Creates a temporary file in `dir` and initializes the GIF encoder.
    pub fn new(dir: &Path, fps: u32, max_width: u32) -> Result<Self> {
        let temp = NamedTempFile::new_in(dir)
            .map_err(|e| Error::io(format!("creating temporary file in {}", dir.display()), e))?;
        let file = temp.as_file().try_clone().map_err(|e| Error::io("cloning temporary file handle", e))?;
        let writer = BufWriter::new(file);
        let mut encoder = GifEncoder::new_with_speed(writer, 10);
        encoder.set_repeat(Repeat::Infinite).map_err(|e| Error::Image(e.to_string()))?;
        Ok(Self {
            temp,
            encoder: Some(encoder),
            delays: DelayAccumulator::new(fps),
            max_width,
            dimensions: None,
            frames: 0,
        })
    }

    /// Resizes and encodes one frame.
    pub fn push_frame(&mut self, img: RgbaImage) -> Result<()> {
        let img = fit_width(img, self.max_width);
        let (w, h) = img.dimensions();
        if self.dimensions.is_none() {
            self.dimensions = Some((w, h));
        }
        let delay_ms = self.delays.next_delay_ms();
        let frame = Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(delay_ms, 1));
        self.encoder
            .as_mut()
            .ok_or_else(|| Error::Image("GIF encoder already finished".into()))?
            .encode_frame(frame)
            .map_err(|e| Error::Image(e.to_string()))?;
        self.frames += 1;
        Ok(())
    }

    /// Flushes the GIF trailer and atomically places the file next to `source`
    /// without overwriting an existing file.
    pub fn finish(mut self, source: &Path, ext: &str) -> Result<Exported> {
        let (width, height) = self.dimensions.ok_or_else(|| Error::Media("no video frames found".into()))?;
        // Dropping the encoder flushes BufWriter and writes the GIF trailer.
        drop(self.encoder.take());

        let dir = source.parent().unwrap_or_else(|| Path::new("."));
        let stem =
            source.file_stem().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).unwrap_or("pinakin-export");

        let mut temp = self.temp;
        for n in std::iter::once(0).chain(2..=MAX_SUFFIX) {
            let name = if n == 0 { format!("{stem}.{ext}") } else { format!("{stem}-{n}.{ext}") };
            let candidate = dir.join(name);
            match temp.persist_noclobber(&candidate) {
                Ok(file) => {
                    let size_bytes = file.metadata().map(|m| m.len()).unwrap_or(0);
                    return Ok(Exported {
                        path: candidate,
                        format: ExportFormat::Gif,
                        width,
                        height,
                        frames: self.frames,
                        size_bytes,
                    });
                }
                Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {
                    temp = e.file;
                    continue;
                }
                Err(e) => {
                    return Err(Error::io(format!("saving {}", candidate.display()), e.error));
                }
            }
        }
        Err(Error::io(format!("no free file name in {}", dir.display()), ErrorKind::AlreadyExists.into()))
    }
}

#[cfg(target_os = "linux")]
fn media(e: impl fmt::Display) -> Error {
    Error::Media(e.to_string())
}

#[cfg(target_os = "linux")]
fn settle(pipeline: &gst::Pipeline) -> Result<()> {
    let wait = gst::ClockTime::from_seconds(10);
    let (result, _, _) = pipeline.state(wait);
    if result.is_ok() {
        return Ok(());
    }
    let detail = pipeline
        .bus()
        .and_then(|bus| bus.pop_filtered(&[gst::MessageType::Error]))
        .and_then(|msg| match msg.view() {
            gst::MessageView::Error(err) => Some(err.error().to_string()),
            _ => None,
        })
        .unwrap_or_else(|| "the file could not be decoded".into());
    Err(Error::Media(detail))
}

#[cfg(target_os = "linux")]
fn sample_to_rgba(sample: &gst::Sample) -> Result<RgbaImage> {
    let caps = sample.caps().ok_or_else(|| media("frame has no caps"))?;
    let info = gst_video::VideoInfo::from_caps(caps).map_err(media)?;
    let buffer = sample.buffer().ok_or_else(|| media("frame has no data"))?;
    let map = buffer.map_readable().map_err(media)?;
    let (w, h) = (info.width(), info.height());
    let stride = info.stride()[0] as usize;
    let row = w as usize * 4;
    let mut pixels = Vec::with_capacity(row * h as usize);
    for y in 0..h as usize {
        let start = y * stride;
        let line = map.get(start..start + row).ok_or_else(|| media("frame is too short"))?;
        pixels.extend_from_slice(line);
    }
    RgbaImage::from_raw(w, h, pixels).ok_or_else(|| media("bad frame size"))
}

/// Exports the recording at `path` to a new file next to it. Blocking.
#[cfg(target_os = "linux")]
pub fn export_recording(path: &Path, opts: ExportOptions) -> Result<Exported> {
    crate::recorder::init()?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut writer = GifStreamWriter::new(dir, opts.fps, opts.width)?;

    let make = |name: &str| {
        gst::ElementFactory::make(name)
            .build()
            .map_err(|_| Error::Media(format!("GStreamer element {name} is not installed")))
    };
    let src = make("filesrc")?;
    src.set_property("location", path.to_string_lossy().as_ref());
    let decode = make("decodebin")?;
    let convert = make("videoconvert")?;
    let rate = make("videorate")?;
    let rate_caps = make("capsfilter")?;
    rate_caps.set_property(
        "caps",
        gst::Caps::builder("video/x-raw").field("framerate", gst::Fraction::new(opts.fps as i32, 1)).build(),
    );
    let sink = gst_app::AppSink::builder()
        .caps(&gst::Caps::builder("video/x-raw").field("format", "RGBA").build())
        .max_buffers(2)
        .drop(false)
        .sync(false)
        .build();

    let pipeline = gst::Pipeline::with_name("pinakin-export");
    pipeline.add_many([&src, &decode, &convert, &rate, &rate_caps, sink.upcast_ref()]).map_err(media)?;
    src.link(&decode).map_err(media)?;
    gst::Element::link_many([&convert, &rate, &rate_caps, sink.upcast_ref()]).map_err(media)?;

    let convert_sink = convert.static_pad("sink").ok_or_else(|| media("no videoconvert pad"))?;
    decode.connect_pad_added(move |_, pad| {
        let is_video = pad
            .current_caps()
            .and_then(|c| c.structure(0).map(|s| s.name().starts_with("video/")))
            .unwrap_or(false);
        if is_video && !convert_sink.is_linked() {
            let _ = pad.link(&convert_sink);
        }
    });

    let result = (|| {
        pipeline
            .set_state(gst::State::Playing)
            .map_err(|_| Error::Media(format!("{} could not be opened as a video", path.display())))?;
        settle(&pipeline)?;

        while let Ok(sample) = sink.pull_sample() {
            let img = sample_to_rgba(&sample)?;
            writer.push_frame(img)?;
        }

        if let Some(bus) = pipeline.bus()
            && let Some(msg) = bus.pop_filtered(&[gst::MessageType::Error])
            && let gst::MessageView::Error(err) = msg.view()
        {
            return Err(Error::Media(err.error().to_string()));
        }

        writer.finish(path, opts.format.ext())
    })();
    let _ = pipeline.set_state(gst::State::Null);
    result
}

/// Fails with [`Error::Unsupported`]: there is no video decoder here yet.
#[cfg(not(target_os = "linux"))]
pub fn export_recording(path: &Path, opts: ExportOptions) -> Result<Exported> {
    let _ = (path, opts);
    Err(Error::Unsupported("exporting a recording"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::AnimationDecoder;
    use std::io::BufReader;

    #[test]
    fn delay_accumulator_averages_to_target_fps() {
        for fps in [12u32, 24, 30, 60] {
            let mut acc = DelayAccumulator::new(fps);
            let sum: u32 = (0..fps).map(|_| acc.next_delay_ms()).sum();
            assert_eq!(sum, 1000, "1 second at {fps} fps must sum to 1000 ms");
        }
        let mut acc12 = DelayAccumulator::new(12);
        let first_three = [acc12.next_delay_ms(), acc12.next_delay_ms(), acc12.next_delay_ms()];
        assert_eq!(first_three, [80, 80, 90]);
    }

    #[test]
    fn fit_width_scales_proportionally_and_never_upscales() {
        let small = RgbaImage::new(320, 240);
        assert_eq!(fit_width(small, 800).dimensions(), (320, 240));
        let wide = RgbaImage::new(1600, 900);
        assert_eq!(fit_width(wide, 800).dimensions(), (800, 450));
    }

    #[test]
    fn gif_writer_creates_looping_gif_and_never_overwrites() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("pinakin-2026-12-28_12-00-00.mp4");
        fs::write(&source, b"fake mp4").unwrap();

        let make_gif = || {
            let mut w = GifStreamWriter::new(tmp.path(), 12, 80).unwrap();
            for c in [0u8, 120, 240] {
                let img = RgbaImage::from_pixel(160, 80, image::Rgba([c, 50, 100, 255]));
                w.push_frame(img).unwrap();
            }
            w.finish(&source, "gif").unwrap()
        };

        let first = make_gif();
        assert_eq!(first.path, tmp.path().join("pinakin-2026-12-28_12-00-00.gif"));
        assert_eq!((first.width, first.height, first.frames), (80, 40, 3));
        assert!(first.size_bytes > 0);

        let file = fs::File::open(&first.path).unwrap();
        let decoder = image::codecs::gif::GifDecoder::new(BufReader::new(file)).unwrap();
        let frames: Vec<_> = decoder.into_frames().collect::<std::result::Result<_, _>>().unwrap();
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0].buffer().dimensions(), (80, 40));

        let original_bytes = fs::read(&first.path).unwrap();
        let second = make_gif();
        assert_eq!(second.path, tmp.path().join("pinakin-2026-12-28_12-00-00-2.gif"));
        assert_eq!(fs::read(&first.path).unwrap(), original_bytes, "first file must never be overwritten");
        assert_eq!(fs::read(&source).unwrap(), b"fake mp4", "original recording must never change");
    }

    #[test]
    fn gif_writer_failure_leaves_no_file() {
        let tmp = tempfile::tempdir().unwrap();
        let mut w = GifStreamWriter::new(tmp.path(), 12, 800).unwrap();
        w.push_frame(RgbaImage::new(100, 100)).unwrap();
        drop(w);

        let entries: Vec<_> = fs::read_dir(tmp.path()).unwrap().collect();
        assert!(entries.is_empty(), "aborted export must leave no half-written file");
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread")]
    async fn test_pattern_exports_to_gif() {
        use crate::recorder::{RecordOptions, Recorder, Source};

        let tmp = tempfile::tempdir().unwrap();
        let mp4 = tmp.path().join("pinakin-test.mp4");
        let rec_path = mp4.clone();
        let rec = tokio::task::spawn_blocking(move || {
            Recorder::start(RecordOptions {
                path: rec_path,
                fps: 30,
                crop: None,
                source: Source::TestPattern { width: 160, height: 120, num_buffers: Some(30) },
            })
        })
        .await
        .unwrap()
        .unwrap();
        let _finished = rec.run(std::future::pending::<()>()).await.unwrap();

        let export_path = mp4.clone();
        let exported = tokio::task::spawn_blocking(move || {
            export_recording(&export_path, ExportOptions { format: ExportFormat::Gif, fps: 12, width: 80 })
        })
        .await
        .unwrap()
        .unwrap();
        assert_eq!(exported.path, tmp.path().join("pinakin-test.gif"));
        assert_eq!((exported.width, exported.height), (80, 60));
        assert!(exported.frames > 0);
        assert!(exported.size_bytes > 0);
        assert!(mp4.is_file());
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn exporting_is_unsupported_here() {
        let err = export_recording(Path::new("pinakin-x.mp4"), ExportOptions::default()).unwrap_err();
        assert_eq!(err.code(), "unsupported_platform");
    }
}
