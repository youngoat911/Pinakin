//! Recording a monitor to MP4 (H.264) on Windows (D130).
//!
//! ```text
//! Windows.Graphics.Capture -> crop -> sink writer (NV12 -> H.264 -> fragmented MP4)
//! ```
//!
//! Windows hands out pictures of the monitor as textures on the GPU. Media
//! Foundation's sink writer does the rest: it converts the colours, encodes
//! with the GPU's encoder or else with Windows' own, and writes the file. The
//! test pattern goes the same way, so the tests cover all but the screen.
//!
//! Windows only reports changes. So a frame is written at every step of the
//! clock, with the last picture if there is no new one. Its time is counted
//! from the start and never added up, so a frame that is late or left out
//! doesn't move the others.
//!
//! Capture and encoding have a thread of their own, and COM and Media
//! Foundation are started and stopped on it.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};
use std::{fmt, fs, thread};

use tokio::sync::oneshot;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::Media::MediaFoundation::{
    CODECAPI_AVEncCommonRateControlMode, CODECAPI_AVEncMPVDefaultBPictureCount, CODECAPI_AVEncMPVGOPSize,
    IMFMediaBuffer, IMFMediaType, IMFSinkWriter, IMFSinkWriterEx, IMFTransform,
    MF_MPEG4SINK_MIN_FRAGMENT_DURATION, MF_MT_ALL_SAMPLES_INDEPENDENT, MF_MT_AVG_BITRATE,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
    MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_MT_TRANSFER_FUNCTION,
    MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_VIDEO_PRIMARIES, MF_MT_YUV_MATRIX,
    MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SINK_WRITER_D3D_MANAGER, MF_TRANSCODE_CONTAINERTYPE,
    MF_XVP_DISABLE_FRC, MFMediaType_Video, MFNominalRange, MFNominalRange_0_255, MFNominalRange_16_235,
    MFT_CATEGORY_VIDEO_ENCODER, MFT_CATEGORY_VIDEO_PROCESSOR, MFT_ENUM_HARDWARE_VENDOR_ID_Attribute,
    MFT_FRIENDLY_NAME_Attribute, MFTranscodeContainerType_FMPEG4, MFVideoFormat_H264, MFVideoFormat_RGB32,
    MFVideoInterlace_Progressive, MFVideoPrimaries_BT709, MFVideoTransFunc_709, MFVideoTransferMatrix_BT709,
    eAVEncCommonRateControlMode_UnconstrainedVBR, eAVEncH264VProfile_High,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::{GUID, Interface};

use crate::displays;
use crate::error::{Error, Result};
use crate::gpu::{Gpu, Part};
use crate::mf::{Answer, MediaFoundation, Value, set};
use crate::screen::{self, Screen};
pub use crate::video::{FINALIZE_TIMEOUT, Finished, Margins, RecordOptions, Source, crop_margins};
use crate::video::{FRAGMENT_MS, bitrate_kbps};

/// How long a recording may take to start. Loading the encoder is the slow
/// part.
const START_TIMEOUT: Duration = Duration::from_secs(30);

/// How long to wait for the first picture. Windows sends it at once, also when
/// nothing on the screen changes.
const FIRST_PICTURE: Duration = Duration::from_secs(5);

/// A running recording. If it is dropped, the recording ends too.
pub struct Recorder {
    path: PathBuf,
    encoder: String,
    /// The thread ends the recording as soon as this is gone.
    stop: Sender<()>,
    done: oneshot::Receiver<Result<Finished>>,
}

/// What a recording may use. The tests leave something out, to try the rest.
#[derive(Debug, Clone, Copy)]
struct Allowed {
    gpu: bool,
    hardware_encoder: bool,
}

impl Recorder {
    /// Starts to record, and returns once the first frame is in. Blocking.
    pub fn start(opts: RecordOptions) -> Result<Recorder> {
        Self::start_with(opts, Allowed { gpu: true, hardware_encoder: true })
    }

    fn start_with(opts: RecordOptions, allowed: Allowed) -> Result<Recorder> {
        let path = opts.path.clone();
        let (stop, stopped) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let (finish, done) = oneshot::channel();
        thread::Builder::new()
            .name("pinakin-recorder".into())
            .spawn(move || {
                let path = opts.path.clone();
                let remove = || {
                    let _ = fs::remove_file(&path);
                };
                match Take::start(opts, allowed) {
                    Ok(take) if ready.send(Ok(take.writer.encoder.clone())).is_ok() => {
                        let _ = finish.send(take.record(&stopped));
                    }
                    // It took too long, and nobody waits for it any more.
                    Ok(take) => {
                        drop(take);
                        remove();
                    }
                    Err(e) => {
                        remove();
                        let _ = ready.send(Err(e));
                    }
                }
            })
            .map_err(|e| Error::io("starting the recorder", e))?;
        let encoder = started.recv_timeout(START_TIMEOUT).unwrap_or_else(|_| {
            Err(Error::RecordingFailed(format!("it did not start within {} s", START_TIMEOUT.as_secs())))
        })?;
        Ok(Recorder { path, encoder, stop, done })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn encoder(&self) -> &str {
        &self.encoder
    }

    /// Records until `stop` resolves, the source ends, or a fatal error, then
    /// finishes the file.
    pub async fn run(self, stop: impl Future<Output = ()>) -> Result<Finished> {
        let Recorder { stop: running, mut done, .. } = self;
        let result = tokio::select! {
            result = &mut done => result,
            () = stop => {
                drop(running);
                let Ok(result) = tokio::time::timeout(FINALIZE_TIMEOUT, &mut done).await else {
                    return Err(Error::RecordingFailed(format!(
                        "the file was not finished within {} s",
                        FINALIZE_TIMEOUT.as_secs()
                    )));
                };
                result
            }
        };
        result.unwrap_or_else(|_| Err(Error::RecordingFailed("the recorder crashed".into())))
    }
}

/// When frame `n` is shown, in steps of 100 ns from the start.
fn starts_at(n: u64, fps: u32) -> i64 {
    (n * 10_000_000 / u64::from(fps)) as i64
}

/// The frame that is on, `elapsed` after the start.
fn frame_at(elapsed: Duration, fps: u32) -> u64 {
    (elapsed.as_nanos() * u128::from(fps) / 1_000_000_000) as u64
}

/// The frame to write after frame `n`: the next one, or the one that is on by
/// now. Those in between came too late, and are left out.
fn after(n: u64, elapsed: Duration, fps: u32) -> u64 {
    (n + 1).max(frame_at(elapsed, fps))
}

fn failed(doing: impl fmt::Display) -> impl FnOnce(windows::core::Error) -> Error {
    move |e| Error::RecordingFailed(format!("{doing}: {e}"))
}

/// COM, started on this thread.
pub(crate) struct Com;

impl Com {
    pub(crate) fn start() -> Result<Com> {
        // SAFETY: takes no pointers.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().map_err(failed("starting COM"))?;
        Ok(Com)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: started on this thread, and what used it is gone.
        unsafe { CoUninitialize() };
    }
}

enum Pictures {
    Screen(Screen),
    Pattern(Pattern),
}

/// A recording and all it needs. The fields are dropped from the top down:
/// Media Foundation and COM have to stay until the rest is gone.
struct Take {
    writer: Writer,
    /// The last picture, already cropped.
    picture: Option<IMFMediaBuffer>,
    pictures: Pictures,
    gpu: Gpu,
    mf: MediaFoundation,
    _com: Com,
    part: Part,
    path: PathBuf,
    fps: u32,
    started: Instant,
}

impl Take {
    /// Opens everything and writes the first frame.
    fn start(opts: RecordOptions, allowed: Allowed) -> Result<Take> {
        let RecordOptions { path, fps, crop, source } = opts;
        let com = Com::start()?;
        let mf = MediaFoundation::start()?;
        let open_gpu = |monitor| Gpu::new(monitor, allowed.gpu).map_err(failed("opening the GPU"));
        let (gpu, pictures, (width, height)) = match source {
            Source::Screen { display } => {
                let monitor = HMONITOR(displays::find(&display)?);
                let gpu = open_gpu(Some(monitor))?;
                let screen = Screen::open(monitor, &gpu.device).map_err(|e| {
                    Error::NoDisplay(format!(
                        "Windows did not let Pinakin record {display}: {e}; recording needs Windows 10 \
                         version 1903 or later"
                    ))
                })?;
                let size = screen.size();
                (gpu, Pictures::Screen(screen), size)
            }
            Source::TestPattern { width, height, num_buffers } => {
                let pattern = Pattern { width, height, left: num_buffers, drawn: 0 };
                (open_gpu(None)?, Pictures::Pattern(pattern), (width, height))
            }
        };
        let m = crop_margins(crop.as_ref(), width, height);
        let part = Part {
            left: m.left,
            top: m.top,
            width: width - m.left - m.right,
            height: height - m.top - m.bottom,
        };
        let writer =
            Writer::open(&mf, &gpu, &path, (part.width, part.height), fps, allowed.hardware_encoder)?;
        if let Pictures::Screen(screen) = &pictures {
            // Not before the encoder is ready, or the first picture would be old.
            screen.start().map_err(failed("starting the capture"))?;
        }

        let started = Instant::now();
        let mut take = Take { writer, picture: None, pictures, gpu, mf, _com: com, part, path, fps, started };
        while take.picture.is_none() {
            if let Some(why) = take.look()? {
                return Err(Error::RecordingFailed(format!("no frames were received: {why}")));
            }
            if take.started.elapsed() > FIRST_PICTURE {
                return Err(Error::NoDisplay(
                    "Windows gave no picture of the display; if the PC is locked or the display is off, try \
                     again when your desktop is back"
                        .into(),
                ));
            }
            thread::sleep(Duration::from_millis(2));
        }
        take.started = Instant::now();
        take.write(0)?;
        tracing::info!(path = %take.path.display(), encoder = take.writer.encoder, fps, "recording started");
        Ok(take)
    }

    /// Takes over the newest picture, if there is one. `Some` says why there
    /// will be no more.
    fn look(&mut self) -> Result<Option<&'static str>> {
        let copy = |texture: &ID3D11Texture2D| self.mf.surface_buffer(&self.gpu.cut(texture, self.part)?);
        let picture = match &mut self.pictures {
            Pictures::Screen(screen) => match screen.newest() {
                Err(why) => return Ok(Some(why)),
                // The frame goes back to Windows after the copy.
                Ok(newest) => newest.map(|frame| copy(&screen::texture(&frame)?)),
            },
            Pictures::Pattern(pattern) => match pattern.next() {
                None => return Ok(Some("the test pattern is over")),
                Some(pixels) => {
                    Some(self.gpu.draw(&pixels, pattern.width, pattern.height).and_then(|t| copy(&t)))
                }
            },
        };
        if let Some(picture) = picture {
            self.picture = Some(picture.map_err(failed("copying a picture"))?);
        }
        Ok(None)
    }

    fn write(&mut self, n: u64) -> Result<()> {
        let Some(picture) = &self.picture else { return Ok(()) };
        self.writer.write(&self.mf, picture, n).map_err(failed("encoding a frame"))
    }

    /// Waits until frame `n` is due. False if the recording was stopped.
    fn wait_for(&self, n: u64, stopped: &Receiver<()>) -> bool {
        let due = self.started + Duration::from_nanos(starts_at(n, self.fps) as u64 * 100);
        loop {
            if !matches!(stopped.try_recv(), Err(TryRecvError::Empty)) {
                return false;
            }
            let left = due.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            // Exact to less than a millisecond. Waiting for a message instead
            // would be rounded to 16 ms.
            thread::sleep(left.min(Duration::from_millis(100)));
        }
    }

    /// Records until it is stopped or the pictures end, then finishes the file.
    fn record(mut self, stopped: &Receiver<()>) -> Result<Finished> {
        // The first frame is written already, and every one lasts until the next.
        let (mut n, mut end) = (1, 1);
        while self.wait_for(n, stopped) {
            let over = match self.look() {
                Ok(None) => self.write(n).map(|()| None),
                over => over,
            };
            match over {
                Ok(None) => end = n + 1,
                Ok(Some(why)) => {
                    tracing::info!(why, "the recording ends by itself");
                    break;
                }
                Err(e) => {
                    tracing::warn!(error = %e, "the recording can't go on; finishing the file");
                    break;
                }
            }
            n = after(n, self.started.elapsed(), self.fps);
        }
        // The length of the video. By the clock it could be a little more, and
        // then there would be no frame to extract at its end.
        let duration_secs = starts_at(end, self.fps) as f64 / 1e7;
        let path = self.path.clone();
        let result = self.writer.finish(&self.mf);
        let size_bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        match result {
            Ok(()) => {
                tracing::info!(path = %path.display(), secs = duration_secs, size_bytes, "recording saved");
                Ok(Finished { path, duration_secs, size_bytes })
            }
            // Every full second is on the disk, except for the one that is
            // still being encoded.
            Err(e) if n > 2 * u64::from(self.fps) => Err(Error::RecordingFailed(format!(
                "finishing the file: {e}; what was recorded before that is in {}",
                path.display()
            ))),
            Err(e) => {
                let _ = fs::remove_file(&path);
                Err(failed("finishing the file")(e))
            }
        }
    }
}

/// Bars of known colours under a strip with a white block. The block moves by
/// its own width with every picture, so a test can tell which one it sees.
pub(crate) struct Pattern {
    width: u32,
    height: u32,
    /// How many pictures are left, if they end.
    left: Option<u32>,
    drawn: u32,
}

impl Pattern {
    /// Red, green, blue, white and black.
    pub(crate) const BARS: [[u8; 3]; 5] = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255], [0, 0, 0]];
    pub(crate) const BLOCK: u32 = 16;

    /// The height of the strip with the block.
    fn strip(height: u32) -> u32 {
        height / 4
    }

    /// The pixels of the next picture, or `None` after the last one.
    fn next(&mut self) -> Option<Vec<u8>> {
        if let Some(left) = &mut self.left {
            *left = left.checked_sub(1)?;
        }
        let at = self.drawn % (self.width / Self::BLOCK).max(1) * Self::BLOCK;
        self.drawn += 1;
        let row = |colour: &dyn Fn(u32) -> [u8; 3]| -> Vec<u8> {
            (0..self.width).map(colour).flat_map(|[r, g, b]| [b, g, r, 0]).collect()
        };
        let strip = row(&|x| if (at..at + Self::BLOCK).contains(&x) { [255; 3] } else { [64; 3] });
        let bars = row(&|x| Self::BARS[(x * 5 / self.width) as usize]);
        let above = Self::strip(self.height);
        let mut pixels = strip.repeat(above as usize);
        pixels.extend(bars.repeat((self.height - above) as usize));
        Some(pixels)
    }
}

/// Records a [`Pattern`] with these frames only, as if the PC had been too busy
/// for the others.
#[cfg(test)]
pub(crate) fn record_frames(
    path: &Path,
    (width, height): (u32, u32),
    fps: u32,
    hardware: bool,
    frames: &[u64],
) {
    let _com = Com::start().unwrap();
    let mf = MediaFoundation::start().unwrap();
    let gpu = Gpu::new(None, true).unwrap();
    let mut writer = Writer::open(&mf, &gpu, path, (width, height), fps, hardware).unwrap();
    let mut pattern = Pattern { width, height, left: None, drawn: 0 };
    for &n in frames {
        let texture = gpu.draw(&pattern.next().unwrap(), width, height).unwrap();
        writer.write(&mf, &mf.surface_buffer(&texture).unwrap(), n).unwrap();
    }
    writer.finish(&mf).unwrap();
}

/// The encoder and the file.
struct Writer {
    writer: IMFSinkWriter,
    stream: u32,
    fps: u32,
    encoder: String,
    /// The last frame, with its picture. It is written when the next one comes,
    /// because only then it is known how long it lasts.
    last: Option<(u64, IMFMediaBuffer)>,
}

/// The most that H.264 level 5.2 allows, which is the highest that Windows' own
/// encoder knows: blocks of 16x16 pixels in a frame and in a second.
const MAX_BLOCKS: u32 = 36_864;
const MAX_BLOCKS_PER_SEC: u32 = 2_073_600;

/// The longest side of a video, for most encoders.
const MAX_SIDE: u32 = 4096;

/// The shortest side of a video for the GPU's encoder. NVIDIA's takes nothing
/// below 146x50 pixels. The sink writer then finds another one for the GPU,
/// which starts and can't finish the file.
const MIN_HARDWARE_SIDE: u32 = 256;

/// The size for a video of `width`x`height`: smaller if it has more pixels than
/// level 5.2 allows.
fn fit(width: u32, height: u32, fps: u32) -> (u32, u32) {
    let limit = MAX_BLOCKS.min(MAX_BLOCKS_PER_SEC / fps);
    let side = width.max(height);
    if side <= MAX_SIDE && width.div_ceil(16) * height.div_ceil(16) <= limit {
        return (width, height);
    }
    let by_area = (f64::from(limit * 256) / (f64::from(width) * f64::from(height))).sqrt();
    let scale = by_area.min(f64::from(MAX_SIDE) / f64::from(side));
    // Whole blocks, because a part of one counts as one.
    let scaled = |v: u32| (((f64::from(v) * scale + 0.01) as u32) & !15).max(16);
    (scaled(width), scaled(height))
}

impl Writer {
    /// Creates the file and an encoder for it: the GPU's, or else Windows' own.
    /// A video that is too big for them is scaled down, and a small one goes to
    /// Windows' own at once.
    fn open(
        mf: &MediaFoundation,
        gpu: &Gpu,
        path: &Path,
        size: (u32, u32),
        fps: u32,
        hardware: bool,
    ) -> Result<Writer> {
        let manager = gpu.has_video().then(|| mf.device_manager(&gpu.device)).transpose();
        let manager = manager.map_err(failed("handing the GPU to the encoder"))?;
        let fitting = fit(size.0, size.1, fps);
        let hardware = hardware && size.0.min(size.1) >= MIN_HARDWARE_SIDE;
        let mut last = None;
        let mut ways = vec![(size, hardware), (fitting, hardware), (fitting, false)];
        ways.dedup();
        for (video, hardware) in ways {
            let attributes = mf.attributes().and_then(|a| {
                set(
                    &a,
                    [
                        (MF_TRANSCODE_CONTAINERTYPE, Value::Id(MFTranscodeContainerType_FMPEG4)),
                        (MF_MPEG4SINK_MIN_FRAGMENT_DURATION, Value::Number(FRAGMENT_MS * 10_000)),
                        (MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, Value::Number(hardware.into())),
                    ],
                )?;
                if let Some(manager) = &manager {
                    set(&a, [(MF_SINK_WRITER_D3D_MANAGER, Value::Object(&manager.cast()?))])?;
                }
                Ok(a)
            });
            let writer = attributes
                .and_then(|a| mf.sink_writer(path, &a))
                .map_err(failed(format_args!("creating {}", path.display())))?;
            match Writer::encode(mf, writer, size, video, fps) {
                Ok(writer) => return Ok(writer),
                Err(e) => {
                    tracing::debug!(?video, hardware, error = %e, "this encoder can't do it");
                    last = Some(e);
                }
            }
        }
        let why = last.map(|e| e.to_string()).unwrap_or_default();
        Err(Error::EncoderUnavailable(format!("none takes {}x{} pixels at {fps} fps: {why}", size.0, size.1)))
    }

    /// Lets `writer` turn pictures of `size` into a video of the size `video`.
    fn encode(
        mf: &MediaFoundation,
        writer: IMFSinkWriter,
        size: (u32, u32),
        video: (u32, u32),
        fps: u32,
    ) -> Answer<Writer> {
        let output = media_type(mf, MFVideoFormat_H264, video, fps, MFNominalRange_16_235)?;
        set(
            &output,
            [
                (MF_MT_AVG_BITRATE, Value::Number(bitrate_kbps(fps) * 1000)),
                (MF_MT_MPEG2_PROFILE, Value::Number(eAVEncH264VProfile_High.0 as u32)),
            ],
        )?;
        let input = media_type(mf, MFVideoFormat_RGB32, size, fps, MFNominalRange_0_255)?;
        set(
            &input,
            [
                // Positive: the top row comes first.
                (MF_MT_DEFAULT_STRIDE, Value::Number(size.0 * 4)),
                (MF_MT_ALL_SAMPLES_INDEPENDENT, Value::Number(1)),
            ],
        )?;
        let settings = mf.attributes()?;
        set(
            &settings,
            [
                (CODECAPI_AVEncMPVGOPSize, Value::Number(fps * 2)),
                // B-frames would start the video one frame late.
                (CODECAPI_AVEncMPVDefaultBPictureCount, Value::Number(0)),
                // At a constant rate, a still screen would take as much room
                // as a film.
                (
                    CODECAPI_AVEncCommonRateControlMode,
                    Value::Number(eAVEncCommonRateControlMode_UnconstrainedVBR.0 as u32),
                ),
            ],
        )?;
        // SAFETY: takes no pointers of ours, and keeps what it is given.
        let stream = unsafe { writer.AddStream(&output)? };
        // SAFETY: the same.
        unsafe { writer.SetInputMediaType(stream, &input, &settings)? };
        let mut encoder = None;
        for (kind, transform) in transforms(&writer, stream)? {
            if kind == MFT_CATEGORY_VIDEO_ENCODER {
                encoder = Some(name_of(&transform));
            } else if kind == MFT_CATEGORY_VIDEO_PROCESSOR {
                // The step between the two types above. Without this, Windows
                // takes the colours of BT.601 for a small video.
                // SAFETY: takes no pointers of ours.
                let encoded = unsafe { transform.GetOutputCurrentType(0)? };
                set(&encoded, bt709(MFNominalRange_16_235))?;
                // SAFETY: the same type as before, except for the colours.
                unsafe { transform.SetOutputType(0, &encoded, 0)? };
                // It would fill a gap with frames of its own, and give an
                // encoder that is too slow even more to do.
                // SAFETY: takes no pointers of ours.
                set(&unsafe { transform.GetAttributes()? }, [(MF_XVP_DISABLE_FRC, Value::Number(1))])?;
            }
        }
        // SAFETY: takes no pointers.
        unsafe { writer.BeginWriting()? };
        let encoder = encoder.unwrap_or_else(|| "unknown".into());
        Ok(Writer { writer, stream, fps, encoder, last: None })
    }

    /// Takes frame `n`, and writes the one before.
    fn write(&mut self, mf: &MediaFoundation, picture: &IMFMediaBuffer, n: u64) -> Answer<()> {
        match self.last.replace((n, picture.clone())) {
            Some((before, picture)) => self.encode_frame(mf, &picture, before, n),
            None => Ok(()),
        }
    }

    /// Writes frame `n`, which lasts until frame `next`. Without that, a gap at
    /// the end of a fragment would close, and every frame after it would be
    /// early.
    fn encode_frame(&self, mf: &MediaFoundation, picture: &IMFMediaBuffer, n: u64, next: u64) -> Answer<()> {
        let sample = mf.sample()?;
        let at = starts_at(n, self.fps);
        // SAFETY: takes no pointers of ours, and the sample keeps the picture.
        unsafe { sample.AddBuffer(picture)? };
        // SAFETY: takes no pointers.
        unsafe { sample.SetSampleTime(at)? };
        // SAFETY: the same.
        unsafe { sample.SetSampleDuration(starts_at(next, self.fps) - at)? };
        // SAFETY: the sink writer keeps the sample as long as it needs it.
        unsafe { self.writer.WriteSample(self.stream, &sample) }
    }

    /// Encodes what is left, writes the end of the file and closes it.
    fn finish(mut self, mf: &MediaFoundation) -> Answer<()> {
        if let Some((n, picture)) = self.last.take() {
            let written = self.encode_frame(mf, &picture, n, n + 1);
            // The others are still good.
            let _ = written.inspect_err(|e| tracing::warn!(error = %e, "the last frame is missing"));
        }
        // SAFETY: takes no pointers.
        unsafe { self.writer.Finalize() }
    }
}

/// The colours of a type of video.
fn bt709<'a>(range: MFNominalRange) -> [(GUID, Value<'a>); 4] {
    [
        (MF_MT_VIDEO_PRIMARIES, Value::Number(MFVideoPrimaries_BT709.0 as u32)),
        (MF_MT_TRANSFER_FUNCTION, Value::Number(MFVideoTransFunc_709.0 as u32)),
        (MF_MT_YUV_MATRIX, Value::Number(MFVideoTransferMatrix_BT709.0 as u32)),
        (MF_MT_VIDEO_NOMINAL_RANGE, Value::Number(range.0 as u32)),
    ]
}

/// A type of video with BT.709 colours.
fn media_type(
    mf: &MediaFoundation,
    format: GUID,
    (width, height): (u32, u32),
    fps: u32,
    range: MFNominalRange,
) -> Answer<IMFMediaType> {
    let video = mf.media_type()?;
    set(
        &video,
        [
            (MF_MT_MAJOR_TYPE, Value::Id(MFMediaType_Video)),
            (MF_MT_SUBTYPE, Value::Id(format)),
            (MF_MT_FRAME_SIZE, Value::Pair(width, height)),
            (MF_MT_FRAME_RATE, Value::Pair(fps, 1)),
            (MF_MT_PIXEL_ASPECT_RATIO, Value::Pair(1, 1)),
            (MF_MT_INTERLACE_MODE, Value::Number(MFVideoInterlace_Progressive.0 as u32)),
        ],
    )?;
    set(&video, bt709(range))?;
    Ok(video)
}

/// What the sink writer has put between the pictures and the file, and which
/// kind each of them is.
fn transforms(writer: &IMFSinkWriter, stream: u32) -> Answer<Vec<(GUID, IMFTransform)>> {
    let writer: IMFSinkWriterEx = writer.cast()?;
    let mut all = Vec::new();
    loop {
        let (mut kind, mut transform) = (GUID::zeroed(), None);
        // SAFETY: both pointers are to variables of ours. Past the last one it
        // fails.
        let found = unsafe {
            writer.GetTransformForStream(stream, all.len() as u32, Some(&mut kind), &mut transform)
        };
        match transform {
            Some(transform) if found.is_ok() => all.push((kind, transform)),
            _ => return Ok(all),
        }
    }
}

/// An encoder for the log: its name, or else who made it. Windows' own has
/// neither.
fn name_of(encoder: &IMFTransform) -> String {
    let text = |key: &GUID| {
        // SAFETY: takes no pointers of ours.
        let attributes = unsafe { encoder.GetAttributes() }.ok()?;
        let (mut text, mut len) = ([0; 128], 0);
        // SAFETY: both are variables of ours, and Windows gets the size.
        unsafe { attributes.GetString(key, &mut text, Some(&mut len)) }.ok()?;
        Some(String::from_utf16_lossy(&text[..len as usize]))
    };
    text(&MFT_FRIENDLY_NAME_Attribute)
        .or_else(|| text(&MFT_ENUM_HARDWARE_VENDOR_ID_Attribute).map(|vendor| format!("hardware, {vendor}")))
        .unwrap_or_else(|| "software".into())
}

#[cfg(test)]
mod tests {
    use std::{ptr, slice};

    use windows::Win32::Media::MediaFoundation::{
        MF_PD_DURATION, MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE,
        MF_SOURCE_READERF_ENDOFSTREAM, MFVideoFormat_NV12,
    };

    use super::*;
    use crate::geometry::{Crop, Rect};

    const SIZE: (u32, u32) = (640, 360);
    const ALL: Allowed = Allowed { gpu: true, hardware_encoder: true };

    /// A frame as Windows' own players get it, in NV12.
    struct Frame {
        secs: f64,
        pixels: Vec<u8>,
        /// Of the decoder's picture, which can be bigger than the video.
        width: usize,
        height: usize,
    }

    impl Frame {
        /// Y, Cb and Cr of a pixel.
        fn at(&self, x: u32, y: u32) -> [f64; 3] {
            let (x, y) = (x as usize, y as usize);
            let colour = self.width * (self.height + y / 2) + x / 2 * 2;
            [y * self.width + x, colour, colour + 1].map(|i| f64::from(self.pixels[i]))
        }

        /// Which picture of a [`Pattern`] this is, up to a multiple of the
        /// blocks in its strip.
        fn number(&self, width: u32) -> u32 {
            let lit: Vec<u32> =
                (0..width / Pattern::BLOCK).filter(|n| self.at(n * 16 + 8, 8)[0] > 150.0).collect();
            assert_eq!(lit.len(), 1, "{lit:?} are lit");
            lit[0]
        }

        fn check_bars(&self, (width, height): (u32, u32)) {
            for (n, colour) in (0..).zip(Pattern::BARS) {
                let got = self.at(width * (2 * n + 1) / 10, (Pattern::strip(height) + height) / 2);
                let want = ycbcr(colour);
                let near = got.iter().zip(want).all(|(got, want)| (got - want).abs() <= 3.0);
                assert!(near, "{colour:?} is {got:?}, not {want:?}");
            }
        }
    }

    /// Y, Cb and Cr of a colour in BT.709 with the limited range.
    fn ycbcr(colour: [u8; 3]) -> [f64; 3] {
        let [r, g, b] = colour.map(|v| f64::from(v) / 255.0);
        let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        [16.0 + 219.0 * y, 128.0 + 224.0 * (b - y) / 1.8556, 128.0 + 224.0 * (r - y) / 1.5748]
    }

    struct Movie {
        size: (u32, u32),
        /// Windows doesn't know it for a file that is cut off.
        secs: Option<f64>,
        frames: Vec<Frame>,
    }

    /// Reads and decodes a file the way Windows' own players do.
    fn watch(path: &Path) -> Movie {
        let _com = Com::start().unwrap();
        let mf = MediaFoundation::start().unwrap();
        let reader = mf.source_reader(path, &mf.attributes().unwrap()).unwrap();
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let nv12 = mf.media_type().unwrap();
        set(
            &nv12,
            [
                (MF_MT_MAJOR_TYPE, Value::Id(MFMediaType_Video)),
                (MF_MT_SUBTYPE, Value::Id(MFVideoFormat_NV12)),
            ],
        )
        .unwrap();
        let mut frames = Vec::new();
        // SAFETY: every pointer is to a variable of ours, and the pixels are
        // copied before the buffer is unlocked.
        unsafe {
            let native = reader.GetNativeMediaType(stream, 0).unwrap();
            let pair = |value: u64| ((value >> 32) as u32, value as u32);
            let whole = MF_SOURCE_READER_MEDIASOURCE.0 as u32;
            let length = reader.GetPresentationAttribute(whole, &MF_PD_DURATION).ok();
            reader.SetCurrentMediaType(stream, None, &nv12).unwrap();
            loop {
                let (mut flags, mut time, mut sample) = (0, 0, None);
                reader
                    .ReadSample(stream, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))
                    .unwrap();
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
                let Some(sample) = sample else { continue };
                let now = reader.GetCurrentMediaType(stream).unwrap();
                let (width, height) = pair(now.GetUINT64(&MF_MT_FRAME_SIZE).unwrap());
                let buffer = sample.ConvertToContiguousBuffer().unwrap();
                let (mut start, mut len) = (ptr::null_mut(), 0);
                buffer.Lock(&mut start, None, Some(&mut len)).unwrap();
                let pixels = slice::from_raw_parts(start, len as usize).to_vec();
                buffer.Unlock().unwrap();
                frames.push(Frame {
                    secs: time as f64 / 1e7,
                    pixels,
                    width: width as usize,
                    height: height as usize,
                });
            }
            Movie {
                size: pair(native.GetUINT64(&MF_MT_FRAME_SIZE).unwrap()),
                secs: length.map(|length| length.Anonymous.Anonymous.Anonymous.uhVal as f64 / 1e7),
                frames,
            }
        }
    }

    /// Windows Server and the N editions can come without it.
    fn no_media_foundation() -> bool {
        MediaFoundation::start().err().inspect(|e| eprintln!("skipped: {e}")).is_some()
    }

    fn options(path: &Path, (width, height): (u32, u32), num_buffers: Option<u32>) -> RecordOptions {
        let source = Source::TestPattern { width, height, num_buffers };
        RecordOptions { path: path.to_owned(), fps: 30, crop: None, source }
    }

    async fn forever() {
        std::future::pending().await
    }

    #[test]
    fn frames_are_counted_from_the_start() {
        for fps in 1..=crate::config::MAX_FPS {
            for n in [0, 1, 2, 3, 100, 101, 10_000_000] {
                let (start, end) = (starts_at(n, fps), starts_at(n + 1, fps));
                let exact = n as f64 * 1e7 / f64::from(fps);
                assert!((start as f64 - exact).abs() < 1.0, "frame {n} at {fps} fps starts at {start}");
                let at = |time: i64| frame_at(Duration::from_nanos(time as u64 * 100), fps);
                assert_eq!(at(start + 1), n, "just after frame {n} at {fps} fps");
                assert_eq!(at(end - 1), n, "just before the end of frame {n} at {fps} fps");
            }
        }
    }

    #[test]
    fn frames_that_came_too_late_are_left_out() {
        let at = |frames: f64| Duration::from_secs_f64(frames / 30.0);
        assert_eq!(after(7, at(7.1), 30), 8, "in time");
        assert_eq!(after(7, at(8.0), 30), 8, "just in time");
        assert_eq!(after(7, at(8.9), 30), 8, "late, but still on");
        assert_eq!(after(7, at(19.5), 30), 19, "9 to 18 are over");
    }

    #[test]
    fn a_video_fits_into_what_h264_allows() {
        for (size, fps) in [((2560, 1600), 120), ((3840, 2160), 60), ((4096, 2304), 30), ((32, 32), 1)] {
            assert_eq!(fit(size.0, size.1, fps), size, "at {fps} fps");
        }
        assert_eq!(fit(5120, 2880, 30), (4096, 2304));
        assert_eq!(fit(5120, 1440, 60), (4096, 1152));
        assert_eq!(fit(2880, 5120, 30), (2304, 4096));
        for (width, height) in [(3840, 2560), (6016, 3384), (7680, 4320), (16_384, 100), (4098, 2)] {
            for fps in [1, 30, 60, 120] {
                let (w, h) = fit(width, height, fps);
                assert!(w <= 4096 && h <= 4096 && w % 2 == 0 && h % 2 == 0, "{w}x{h}");
                let blocks = w.div_ceil(16) * h.div_ceil(16);
                assert!(blocks <= 36_864 && blocks * fps <= 2_073_600, "{w}x{h} at {fps} fps");
                assert!(w <= width && h <= height.max(16), "{width}x{height} grew to {w}x{h}");
            }
        }
    }

    /// With the GPU and its encoder, with Windows' own encoder, and without a
    /// GPU. The folder has a name that could be read as part of a link.
    #[tokio::test(flavor = "multi_thread")]
    async fn thirty_frames_play_for_a_second_in_the_right_colours() {
        if no_media_foundation() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("a #1 %20 é नमस्ते");
        fs::create_dir(&dir).unwrap();
        for (gpu, hardware_encoder) in [(true, true), (true, false), (false, false)] {
            let path = dir.join(format!("{gpu}-{hardware_encoder}.mp4"));
            fs::write(&path, "the daemon makes an empty file first").unwrap();
            let opts = options(&path, SIZE, Some(30));
            let recorder = Recorder::start_with(opts, Allowed { gpu, hardware_encoder }).unwrap();
            let encoder = recorder.encoder().to_owned();
            assert_eq!(recorder.path(), path);
            let finished = recorder.run(forever()).await.unwrap();
            assert_eq!(finished.path, path);
            assert_eq!(finished.size_bytes, fs::metadata(&path).unwrap().len());

            let movie = watch(&path);
            assert_eq!(movie.size, SIZE, "{encoder}");
            assert_eq!(movie.frames.len(), 30, "{encoder}");
            let secs = movie.secs.unwrap();
            assert!((secs - finished.duration_secs).abs() < 0.001, "{encoder}: {secs} s, {finished:?}");
            // Longer if the machine was too busy for all of them.
            assert!((0.99..10.0).contains(&secs), "{encoder}: {secs} s");
            let mut before = -1.0;
            for (n, frame) in (0..).zip(&movie.frames) {
                assert_eq!(frame.number(SIZE.0), n, "{encoder}");
                let step = frame.secs * 30.0;
                assert!((step - step.round()).abs() < 0.01 && step > before + 0.5, "{encoder}: {step}");
                before = step;
                frame.check_bars(SIZE);
            }
            assert_eq!(movie.frames[0].secs, 0.0);
            eprintln!("{encoder}: {secs:.3} s, {} bytes", finished.size_bytes);
        }
    }

    /// Nothing fills a gap, and nothing moves up to close it: inside of a
    /// fragment, over the end of one every second, and before the last frame.
    #[test]
    fn a_late_frame_keeps_its_time() {
        if no_media_foundation() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let gaps = [3..5, 28..33, 57..64, 85..90, 95..99];
        let frames: Vec<u64> = (0..100).filter(|n| !gaps.iter().any(|gap| gap.contains(n))).collect();
        for hardware in [true, false] {
            let path = tmp.path().join(format!("{hardware}.mp4"));
            record_frames(&path, SIZE, 30, hardware, &frames);
            let movie = watch(&path);
            let seen: Vec<_> = movie.frames.iter().map(|f| (f.number(SIZE.0), f.secs * 30.0)).collect();
            assert_eq!(seen.len(), frames.len(), "{seen:?}");
            for (n, (seen, &want)) in (0..).zip(seen.iter().zip(&frames)) {
                let number = n % (SIZE.0 / Pattern::BLOCK);
                let near = (seen.1 - want as f64).abs() < 0.01;
                assert!(seen.0 == number && near, "{seen:?} is not ({number}, {want})");
            }
            assert!((movie.secs.unwrap() - 100.0 / 30.0).abs() < 0.01, "{:?} s", movie.secs);
        }
    }

    /// The file is copied while it is written: a daemon that is killed or a PC
    /// without power would leave the same.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_recording_that_is_cut_off_still_plays() {
        if no_media_foundation() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        for hardware_encoder in [true, false] {
            let path = tmp.path().join(format!("{hardware_encoder}.mp4"));
            let allowed = Allowed { gpu: true, hardware_encoder };
            let recorder = Recorder::start_with(options(&path, SIZE, None), allowed).unwrap();
            let encoder = recorder.encoder().to_owned();
            let cut = tmp.path().join("cut.mp4");
            let begun = Instant::now();
            // Until the third fragment has begun: two of them are whole.
            let halfway = async {
                loop {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    let bytes = fs::read(&path).unwrap();
                    if bytes.windows(4).filter(|kind| kind == b"moof").count() >= 3 {
                        return fs::write(&cut, bytes).unwrap();
                    }
                    assert!(begun.elapsed() < Duration::from_secs(9), "{encoder}: no fragments");
                }
            };
            let finished = recorder.run(halfway).await.unwrap();

            let movie = watch(&cut);
            let end = movie.frames.last().unwrap().secs;
            // If the last frames before the cut came late, it's less than 2 s.
            assert!((1.5..3.1).contains(&end), "{encoder}: kept {end} s");
            movie.frames.last().unwrap().check_bars(SIZE);
            let secs = watch(&path).secs.unwrap();
            assert!((secs - finished.duration_secs).abs() < 0.001, "{encoder}: {secs} s, {finished:?}");
            eprintln!("{encoder}: kept {end:.2} s of {:.2} s", finished.duration_secs);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn without_a_frame_there_is_no_file() {
        if no_media_foundation() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("none.mp4");
        let e = Recorder::start(options(&path, SIZE, Some(0))).err().expect("it recorded nothing");
        assert_eq!(e.code(), "recording_failed", "{e}");
        assert!(e.to_string().contains("no frames were received"), "{e}");
        assert!(!path.exists(), "an empty file is left");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_stop_right_after_the_start_leaves_a_whole_file() {
        if no_media_foundation() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        // One after the other: each starts and stops Media Foundation.
        for n in 0..3 {
            let path = tmp.path().join(format!("{n}.mp4"));
            let recorder = Recorder::start(options(&path, SIZE, None)).unwrap();
            let asked = Instant::now();
            let finished = recorder.run(async {}).await.unwrap();
            assert!(asked.elapsed() < Duration::from_secs(2), "took {:?}", asked.elapsed());
            let movie = watch(&path);
            assert!((1..=15).contains(&movie.frames.len()), "{} frames", movie.frames.len());
            assert!(finished.duration_secs < 0.5, "{}", finished.duration_secs);
        }
    }

    /// Whoever drops it can't stop it any more, so it has to stop by itself.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dropped_recorder_stops() {
        if no_media_foundation() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("dropped.mp4");
        drop(Recorder::start(options(&path, SIZE, None)).unwrap());
        // The last part of a finished file.
        let whole = || fs::read(&path).is_ok_and(|bytes| bytes.windows(4).any(|kind| kind == b"mfra"));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !whole() {
            assert!(Instant::now() < deadline, "it goes on");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_crop_is_exact_and_even() {
        if no_media_foundation() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let record = async |crop, name: &str| {
            let path = tmp.path().join(name);
            let opts = RecordOptions { crop, ..options(&path, (641, 361), Some(5)) };
            Recorder::start(opts).unwrap().run(forever()).await.unwrap();
            watch(&path)
        };
        let whole = record(None, "odd.mp4").await;
        assert_eq!(whole.size, (640, 360));

        let rect = |x, y, width, height| Rect { x, y, width, height };
        let crop = Crop { target: rect(-1664, 80, 201, 121), bounds: rect(-1920, 0, 641, 361) };
        let part = record(Some(crop), "part.mp4").await;
        assert_eq!(part.size, (200, 120));
        // The strip ends at row 90, and blue turns white at column 385.
        let frame = part.frames.last().unwrap();
        let y = |x, y| frame.at(x, y)[0];
        assert!(y(64, 8) > 55.0 && y(64, 11) < 50.0, "{} above, {} below", y(64, 8), y(64, 11));
        assert!(y(127, 60) < 80.0 && y(130, 60) > 180.0, "{} left, {} right", y(127, 60), y(130, 60));
    }

    /// Down to the smallest region that the daemon allows.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_small_region_is_recorded_too() {
        if no_media_foundation() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        for size in [(48, 48), (144, 144), (400, 48), (48, 400), (256, 256)] {
            let path = tmp.path().join(format!("{}x{}.mp4", size.0, size.1));
            let recorder = Recorder::start_with(options(&path, size, Some(3)), ALL).unwrap();
            let encoder = recorder.encoder().to_owned();
            recorder.run(forever()).await.unwrap_or_else(|e| panic!("{size:?} with {encoder}: {e}"));
            let movie = watch(&path);
            assert_eq!((movie.size, movie.frames.len()), (size, 3), "{encoder}");
        }
    }

    /// No encoder that was tried takes 5120x2880, so it is scaled down.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_picture_that_is_too_big_is_scaled_down() {
        if no_media_foundation() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("big.mp4");
        let opts = RecordOptions { fps: 5, ..options(&path, (5120, 2880), Some(2)) };
        Recorder::start_with(opts, ALL).unwrap().run(forever()).await.unwrap();
        let movie = watch(&path);
        assert!([(5120, 2880), (4096, 2304)].contains(&movie.size), "{:?}", movie.size);
        movie.frames.last().unwrap().check_bars(movie.size);
    }

    #[tokio::test]
    async fn an_unknown_display_is_an_error() {
        if no_media_foundation() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("x.mp4");
        let source = Source::Screen { display: "DISPLAY99".into() };
        let e = Recorder::start(RecordOptions { path: path.clone(), fps: 30, crop: None, source });
        assert_eq!(e.err().expect("no such display").code(), "no_display");
        assert!(!path.exists());
    }
}
