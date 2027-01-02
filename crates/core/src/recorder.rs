//! Recording a PipeWire stream to MP4 (H.264) with GStreamer (5.2, R5).
//!
//! Pipeline:
//!
//! ```text
//! source ! queue ! videoconvert ! videocrop ! videorate ! video/x-raw,framerate=F/1
//!        ! videoconvert ! <encoder> ! h264parse ! mp4mux ! filesink
//! ```
//!
//! With sound, a second branch feeds the same muxer (D148):
//!
//! ```text
//! pulsesrc device=@DEFAULT_MONITOR@ ! queue ! S16LE,48000,2 ! audioconvert ! audiorate
//!        ! audioresample ! opusenc ! mp4mux.
//! ```
//!
//! The portal's stream carries no sound, so it is read from PipeWire's (or
//! PulseAudio's) monitor of the default output. A fragmented MP4 starts each
//! track at zero, so both must start at the same moment, the start of the
//! pipeline: `videorate` repeats the first picture back to it, and `audiorate`
//! fills the time before the first sound with silence.
//!
//! A PipeWire source is `pipewiresrc ! glupload ! glcolorconvert ! (NV12) ! gldownload`,
//! so it can take DMA-BUF frames, which niri sends (and nothing else on Intel
//! GPUs). A probe on `pipewiresrc` repairs two niri quirks: chunks that claim
//! to be one byte long, and timestamps that are always 0.
//!
//! The crop is set when the stream's caps arrive, from its real pixel size,
//! and is always trimmed to even dimensions, which H.264 4:2:0 needs.
//! `videorate` turns the compositor's damage-driven frames into a constant
//! frame rate, so the file plays back at the right speed.
//!
//! To finish, EOS is sent into each branch's queue sink pad. That works whether the
//! source is running, has stopped, or has failed (for example when the
//! compositor exits), and lets `mp4mux` write its index so the file plays.

use std::future::Future;
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_allocators as gst_allocators;

use crate::error::{Error, Result};
use crate::geometry::{self, Crop};

/// Encoders in order of preference: VA-API hardware first, then x264, then
/// Cisco's OpenH264, which some distros ship when they leave out x264
/// (5.2, D88). The VA-API encoders named here drive the first GPU only; those
/// of other GPUs come right after them (see `encoder_candidates`).
pub const ENCODERS: [&str; 4] = ["vah264enc", "vah264lpenc", "x264enc", "openh264enc"];

/// How long the pipeline gets to write the end of the file after EOS.
pub const FINALIZE_TIMEOUT: Duration = Duration::from_secs(10);

/// MP4 fragment length. A recording cut off without a clean finish (the
/// daemon killed, a power cut) still plays up to its last full fragment.
const FRAGMENT_MS: u32 = 1000;

/// Bitrate at 30 fps, in kbit/s; scaled linearly with the frame rate.
const BITRATE_AT_30_FPS: u32 = 8000;

/// Opus bitrate for stereo sound, in bit/s.
const AUDIO_BITRATE: i32 = 128_000;

/// The monitor of whatever output is the default, as PulseAudio names it.
const DEFAULT_MONITOR: &str = "@DEFAULT_MONITOR@";

/// Where the sound comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioSource {
    /// What the computer plays: the default output's monitor.
    System,
    /// A generated tone, for tests.
    TestTone,
}

/// Where the frames come from.
pub enum Source {
    /// A ScreenCast portal stream.
    PipeWire { fd: OwnedFd, node_id: u32 },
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
    /// `None` records no sound.
    pub audio: Option<AudioSource>,
}

/// A finished recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Finished {
    pub path: PathBuf,
    /// From the first frame to the stop.
    pub duration_secs: f64,
    pub size_bytes: u64,
    /// Whether any sound went into the file.
    pub audio: bool,
    /// What went wrong with the sound, if it was asked for.
    pub warning: Option<String>,
}

/// Why recording stopped, besides the caller asking.
enum Phase1 {
    /// The caller asked to stop.
    Stop,
    /// The source failed or vanished; finish what was recorded.
    SourceFailed(String),
    /// EOS already reached the sink: the source ended by itself.
    Ended,
    /// The video source ended by itself, but the sound is still running.
    VideoEnded,
}

/// The sound branch of a running recording.
struct AudioBranch {
    bin: gst::Bin,
    /// The queue's sink pad, where EOS is injected.
    entry: gst::Pad,
    /// Set once a buffer has been let through to the file.
    heard: Arc<AtomicBool>,
}

/// A running recording.
pub struct Recorder {
    pipeline: gst::Pipeline,
    source: gst::Element,
    /// The queue's sink pad, where EOS is injected.
    entry: gst::Pad,
    first_frame: Arc<Mutex<Option<Instant>>>,
    /// Signalled when EOS passes `entry`.
    video_eos: Arc<tokio::sync::Notify>,
    audio: Option<AudioBranch>,
    path: PathBuf,
    encoder: &'static str,
    _fd: Option<OwnedFd>,
}

pub(crate) fn init() -> Result<()> {
    static INIT: OnceLock<std::result::Result<(), String>> = OnceLock::new();
    INIT.get_or_init(|| gst::init().map_err(|e| e.to_string()))
        .clone()
        .map_err(|e| Error::RecordingFailed(format!("GStreamer did not initialize: {e}")))
}

/// Whether `name` is the H.264 encoder of a GPU other than the first.
/// GStreamer puts the render node in the name, as in `varenderD129h264enc`.
fn is_other_gpu_encoder(name: &str) -> bool {
    name.strip_prefix("varender")
        .and_then(|rest| rest.strip_suffix("h264enc").or_else(|| rest.strip_suffix("h264lpenc")))
        .is_some_and(|node| {
            node.strip_prefix('D').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// The encoders to try, in order, given the installed element names: on a
/// laptop with two GPUs, the one that can encode is often not the first.
fn encoder_candidates(installed: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut other: Vec<String> = installed.into_iter().filter(|n| is_other_gpu_encoder(n)).collect();
    // Full encoders before low-power ones, as for the first GPU.
    other.sort_by_key(|n| (n.ends_with("lpenc"), n.clone()));
    let mut names: Vec<String> = ENCODERS.iter().map(|n| (*n).to_owned()).collect();
    let software = names.iter().position(|n| !n.starts_with("va")).unwrap_or(names.len());
    names.splice(software..software, other);
    names
}

/// The first encoder that is installed and can encode a few
/// frames. Cached for the life of the process. Blocking.
pub fn select_encoder() -> Result<&'static str> {
    init()?;
    static CHOSEN: OnceLock<Option<String>> = OnceLock::new();
    let chosen = CHOSEN.get_or_init(|| {
        let installed = gst::Registry::get()
            .features(gst::ElementFactory::static_type())
            .into_iter()
            .map(|f| f.name().to_string());
        let found = encoder_candidates(installed).into_iter().find(|name| probe_encoder(name));
        match &found {
            Some(name) => tracing::info!(encoder = name, "selected H.264 encoder"),
            None => tracing::warn!("no working H.264 encoder found"),
        }
        found
    });
    chosen.as_deref().ok_or_else(|| {
        let os_release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
        Error::EncoderUnavailable(format!(
            "none of {} works; {}",
            ENCODERS.join(", "),
            encoder_hint(&os_release)
        ))
    })
}

/// The distro family named by `/etc/os-release`'s `ID` and `ID_LIKE`.
fn distro_family(os_release: &str) -> Option<&'static str> {
    let ids = os_release
        .lines()
        .filter_map(|l| l.strip_prefix("ID=").or_else(|| l.strip_prefix("ID_LIKE=")))
        .flat_map(|v| v.trim_matches('"').split_whitespace().collect::<Vec<_>>());
    for id in ids {
        let family = match id {
            "fedora" | "rhel" | "centos" => "fedora",
            "arch" | "cachyos" | "endeavouros" | "manjaro" => "arch",
            "debian" | "ubuntu" | "pop" | "linuxmint" => "debian",
            id if id.starts_with("opensuse") || id == "suse" || id == "sles" => "suse",
            _ => continue,
        };
        return Some(family);
    }
    None
}

/// What to install for an H.264 encoder on this distro (D89). Package names
/// were checked in each distro's repositories.
pub fn encoder_hint(os_release: &str) -> String {
    match distro_family(os_release) {
        Some("fedora") => "install gstreamer1-plugin-openh264 (sudo dnf install \
                           gstreamer1-plugin-openh264), or gstreamer1-plugins-ugly from RPM Fusion \
                           for x264enc"
            .into(),
        Some("arch") => "install gst-plugins-ugly (sudo pacman -S gst-plugins-ugly) for x264enc".into(),
        Some("debian") => "install gstreamer1.0-plugins-ugly (sudo apt install \
                           gstreamer1.0-plugins-ugly) for x264enc"
            .into(),
        Some("suse") => "install libopenh264-8 from openSUSE's openh264 repository (sudo zypper \
                         install libopenh264-8) for openh264enc, or gstreamer-plugins-ugly-codecs from \
                         Packman for x264enc"
            .into(),
        _ => "install the GStreamer plugin with x264enc (usually gst-plugins-ugly) or openh264enc".into(),
    }
}

fn probe_encoder(name: &str) -> bool {
    if gst::ElementFactory::find(name).is_none() {
        tracing::debug!(encoder = name, "not installed");
        return false;
    }
    let desc = format!(
        "videotestsrc num-buffers=3 ! video/x-raw,width=320,height=240,framerate=30/1 \
         ! videoconvert ! {name} ! fakesink"
    );
    let Ok(pipeline) = gst::parse::launch(&desc) else { return false };
    let ok = pipeline.set_state(gst::State::Playing).is_ok()
        && pipeline.bus().is_some_and(|bus| {
            bus.timed_pop_filtered(
                gst::ClockTime::from_seconds(5),
                &[gst::MessageType::Eos, gst::MessageType::Error],
            )
            .is_some_and(|m| m.type_() == gst::MessageType::Eos)
        });
    let _ = pipeline.set_state(gst::State::Null);
    tracing::debug!(encoder = name, ok, "encoder probe");
    ok
}

/// Checks that the computer's sound can be recorded, so that a recording
/// which asked for it is refused rather than saved silent. Blocking.
pub fn check_system_audio() -> Result<()> {
    init()?;
    for element in ["pulsesrc", "audiorate", "opusenc"] {
        if gst::ElementFactory::find(element).is_none() {
            return Err(Error::AudioUnavailable(format!(
                "GStreamer element {element} is not installed; it comes with the base and good plugins"
            )));
        }
    }
    let failed = |why: String| Error::AudioUnavailable(why);
    let src = make("pulsesrc")?;
    src.set_property("device", DEFAULT_MONITOR);
    src.set_property("num-buffers", 1i32);
    let sink = make("fakesink")?;
    let pipeline = gst::Pipeline::new();
    pipeline.add_many([&src, &sink]).map_err(|e| failed(e.to_string()))?;
    src.link(&sink).map_err(|e| failed(e.to_string()))?;
    let _ = pipeline.set_state(gst::State::Playing);
    let message = pipeline.bus().and_then(|bus| {
        bus.timed_pop_filtered(
            gst::ClockTime::from_seconds(5),
            &[gst::MessageType::Eos, gst::MessageType::Error],
        )
    });
    // Readable only while the device is open.
    let device = src.property::<Option<String>>("current-device");
    let _ = pipeline.set_state(gst::State::Null);
    match message.as_ref().map(|m| m.view()) {
        Some(gst::MessageView::Eos(_)) => check_monitor(device.as_deref()),
        Some(gst::MessageView::Error(e)) => Err(failed(format!(
            "the default output could not be opened ({}); check that an output device exists and that \
             PipeWire's PulseAudio service (pipewire-pulse) or PulseAudio is running",
            e.error()
        ))),
        _ => Err(failed("the default output sent no sound data within 5 s".into())),
    }
}

/// Refuses the silent stand-in that sound servers add when there is no
/// output device.
fn check_monitor(device: Option<&str>) -> Result<()> {
    if device.is_some_and(|d| d.starts_with("auto_null")) {
        return Err(Error::AudioUnavailable("there is no audio output device".into()));
    }
    Ok(())
}

/// The format asked of the sound source, so that [`push_silence`] knows it.
fn audio_caps() -> gst::Caps {
    gst::Caps::builder("audio/x-raw")
        .field("format", "S16LE")
        .field("layout", "interleaved")
        .field("rate", 48_000i32)
        .field("channels", 2i32)
        .field("channel-mask", gst::Bitmask::new(0b11))
        .build()
}

/// Puts 10 ms of silence into `pad`, a sink pad of the sound branch that is
/// about to see EOS without ever having had a buffer. `mp4mux` writes a file
/// that nothing can read if a track stays empty, which happens when the sound
/// server dies, or the recording stops, before the first sound arrives.
fn push_silence(pad: &gst::Pad) {
    if pad.sticky_event::<gst::event::StreamStart>(0).is_none() {
        pad.send_event(gst::event::StreamStart::new("pinakin-silence"));
    }
    if pad.current_caps().is_none() {
        pad.send_event(gst::event::Caps::new(&audio_caps()));
    }
    if pad.sticky_event::<gst::event::Segment>(0).is_none() {
        pad.send_event(gst::event::Segment::new(&gst::FormattedSegment::<gst::ClockTime>::new()));
    }
    let mut buffer = gst::Buffer::from_mut_slice(vec![0u8; 480 * 4]);
    if let Some(b) = buffer.get_mut() {
        b.set_pts(gst::ClockTime::ZERO);
        b.set_duration(gst::ClockTime::from_mseconds(10));
    }
    let _ = pad.chain(buffer);
}

/// The sound branch, ending in Opus.
fn make_audio(source: AudioSource) -> Result<AudioBranch> {
    let src = match source {
        AudioSource::System => {
            let src = make("pulsesrc")?;
            src.set_property("device", DEFAULT_MONITOR);
            src.set_property("client-name", "Pinakin");
            // Keep the clock the video branch has without sound; the sound
            // follows it.
            src.set_property("provide-clock", false);
            src
        }
        AudioSource::TestTone => {
            let src = make("audiotestsrc")?;
            src.set_property("is-live", true);
            src.set_property("samplesperbuffer", 480i32);
            src
        }
    };
    src.set_property("name", "sound-source");
    let queue = make("queue")?;
    queue.set_property("max-size-buffers", 0u32);
    queue.set_property("max-size-bytes", 0u32);
    queue.set_property("max-size-time", 5 * gst::ClockTime::SECOND.nseconds());
    let format = make("capsfilter")?;
    format.set_property("caps", audio_caps());
    let convert = make("audioconvert")?;
    // Silence for the time before the first sound, and for any gap, so the
    // track keeps step with the picture.
    let fill = make("audiorate")?;
    let resample = make("audioresample")?;
    let enc = make("opusenc")?;
    enc.set_property("bitrate", AUDIO_BITRATE);

    let failed = || Error::RecordingFailed("building the sound branch".into());
    let bin = gst::Bin::with_name("audio");
    let chain = [&src, &queue, &format, &convert, &fill, &resample, &enc];
    bin.add_many(chain).map_err(|_| failed())?;
    gst::Element::link_many(chain).map_err(|_| failed())?;
    let out = enc.static_pad("src").ok_or_else(failed)?;
    bin.add_pad(&gst::GhostPad::with_target(&out).map_err(|_| failed())?).map_err(|_| failed())?;

    let heard = Arc::new(AtomicBool::new(false));
    let seen = heard.clone();
    src.static_pad("src").ok_or_else(failed)?.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
        seen.store(true, Ordering::Relaxed);
        gst::PadProbeReturn::Ok
    });

    // After the queue, so that one thread sees the sound and its end.
    let got = AtomicBool::new(false);
    convert.static_pad("sink").ok_or_else(failed)?.add_probe(
        gst::PadProbeType::BUFFER | gst::PadProbeType::EVENT_DOWNSTREAM,
        move |pad, info| {
            match &info.data {
                Some(gst::PadProbeData::Buffer(_)) => got.store(true, Ordering::Relaxed),
                Some(gst::PadProbeData::Event(ev))
                    if ev.type_() == gst::EventType::Eos && !got.swap(true, Ordering::Relaxed) =>
                {
                    push_silence(pad);
                }
                _ => {}
            }
            gst::PadProbeReturn::Ok
        },
    );

    let entry = queue.static_pad("sink").ok_or_else(failed)?;
    Ok(AudioBranch { bin, entry, heard })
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

fn make(factory: &str) -> Result<gst::Element> {
    gst::ElementFactory::make(factory)
        .build()
        .map_err(|_| Error::RecordingFailed(format!("GStreamer element {factory} is not installed")))
}

fn bitrate_kbps(fps: u32) -> u32 {
    (BITRATE_AT_30_FPS.saturating_mul(fps) / 30).clamp(2000, 50_000)
}

fn make_encoder(name: &'static str, fps: u32) -> Result<gst::Element> {
    if name == "openh264enc" {
        // OpenH264 counts in bit/s and calls the keyframe interval a GOP.
        let enc = make(name)?;
        enc.set_property("bitrate", bitrate_kbps(fps).saturating_mul(1000));
        enc.set_property("gop-size", fps.saturating_mul(2));
        enc.set_property_from_str("rate-control", "bitrate");
        enc.set_property_from_str("usage-type", "screen");
        enc.set_property_from_str("complexity", "low");
        return Ok(enc);
    }
    let enc = make(name)?;
    enc.set_property("bitrate", bitrate_kbps(fps));
    enc.set_property("key-int-max", fps.saturating_mul(2));
    if name == "x264enc" {
        enc.set_property_from_str("speed-preset", "veryfast");
        enc.set_property_from_str("tune", "zerolatency");
    }
    Ok(enc)
}

/// Some compositors (niri among them) mark each DMA-BUF chunk as one byte
/// long. GStreamer then cannot import the buffer, and a fallback copy reads
/// past its end. Rewrap such memory at the buffer's real size, keeping the
/// original buffer alive until the frame is done with.
fn fix_dmabuf_sizes(
    buf: &mut gst::Buffer,
    allocator: &gst_allocators::DmaBufAllocator,
    pts: Option<gst::ClockTime>,
) {
    use gst_allocators::prelude::*;
    use std::io::{Seek, SeekFrom};
    use std::mem::ManuallyDrop;
    use std::os::fd::FromRawFd;

    let mut fixes = Vec::new();
    for i in 0..buf.n_memory() {
        let mem = buf.peek_memory(i);
        let Some(fd_mem) = mem.downcast_memory_ref::<gst_allocators::FdMemory>() else { continue };
        let fd = fd_mem.fd();
        // SAFETY: the file is never closed (ManuallyDrop); only its length is read.
        let mut file = ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
        let Ok(real) = file.seek(SeekFrom::End(0)) else { continue };
        let real = real as usize;
        if real > mem.size() + mem.offset() {
            fixes.push((i, fd, real));
        }
    }
    if fixes.is_empty() && pts.is_none() {
        return;
    }
    // A copy would let PipeWire reuse the frame while it is still read, so
    // the copy holds on to the original.
    let parent = (!buf.is_writable()).then(|| buf.clone());
    let b = buf.make_mut();
    if let Some(parent) = &parent {
        gst::ParentBufferMeta::add(b, parent);
    }
    if pts.is_some() {
        b.set_pts(pts);
        b.set_dts(gst::ClockTime::NONE);
    }
    for (i, fd, real) in fixes {
        // SAFETY: DONT_CLOSE leaves the fd to PipeWire; the parent meta keeps
        // the original buffer, and so the fd, alive as long as this memory.
        let mem =
            unsafe { allocator.alloc_dmabuf_with_flags(fd, real, gst_allocators::FdMemoryFlags::DONT_CLOSE) };
        if let Ok(mem) = mem {
            b.replace_memory(i, mem);
        }
    }
}

fn make_source(source: &Source) -> Result<gst::Element> {
    match source {
        Source::PipeWire { fd, node_id } => {
            let src = make("pipewiresrc")?;
            src.set_property("fd", fd.as_raw_fd());
            src.set_property("path", node_id.to_string());
            src.set_property("do-timestamp", true);
            // Resend the last frame each second while the screen is still,
            // so videorate can fill the gap with the right timestamps.
            src.set_property("keepalive-time", 1000i32);
            if let Some(pad) = src.static_pad("src") {
                let allocator = gst_allocators::DmaBufAllocator::new();
                pad.add_probe(gst::PadProbeType::BUFFER, move |pad, info| {
                    // Some compositors stamp every frame 0; use arrival time.
                    let pts = pad.parent_element().and_then(|el| {
                        let now = el.clock()?.time();
                        now.checked_sub(el.base_time()?)
                    });
                    if let Some(gst::PadProbeData::Buffer(buf)) = &mut info.data {
                        fix_dmabuf_sizes(buf, &allocator, pts);
                    }
                    gst::PadProbeReturn::Ok
                });
            }
            if gst::ElementFactory::find("glupload").is_none() {
                // Without GL, only shared-memory streams can be read.
                return Ok(src);
            }
            let failed = || Error::RecordingFailed("building the source".into());
            let caps = make("capsfilter")?;
            caps.set_property(
                "caps",
                "video/x-raw(memory:DMABuf),format=DMA_DRM; video/x-raw"
                    .parse::<gst::Caps>()
                    .map_err(|_| failed())?,
            );
            let upload = make("glupload")?;
            let glconvert = make("glcolorconvert")?;
            // Convert to the encoders' NV12 on the GPU: half the bytes to
            // download, and no conversion on the CPU.
            let nv12 = make("capsfilter")?;
            nv12.set_property(
                "caps",
                "video/x-raw(memory:GLMemory),format=NV12".parse::<gst::Caps>().map_err(|_| failed())?,
            );
            let download = make("gldownload")?;
            let bin = gst::Bin::with_name("pw-source");
            let chain = [&src, &caps, &upload, &glconvert, &nv12, &download];
            bin.add_many(chain).map_err(|_| failed())?;
            gst::Element::link_many(chain).map_err(|_| failed())?;
            let pad = download.static_pad("src").ok_or_else(failed)?;
            let ghost = gst::GhostPad::with_target(&pad).map_err(|_| failed())?;
            bin.add_pad(&ghost).map_err(|_| failed())?;
            Ok(bin.upcast())
        }
        Source::TestPattern { width, height, num_buffers } => {
            let test = make("videotestsrc")?;
            test.set_property("is-live", true);
            test.set_property_from_str("pattern", "ball");
            if let Some(n) = num_buffers {
                test.set_property("num-buffers", *n as i32);
            }
            let caps = make("capsfilter")?;
            caps.set_property(
                "caps",
                gst::Caps::builder("video/x-raw")
                    .field("width", *width as i32)
                    .field("height", *height as i32)
                    .field("framerate", gst::Fraction::new(60, 1))
                    .build(),
            );
            let bin = gst::Bin::with_name("test-source");
            let failed = || Error::RecordingFailed("building the test source".into());
            bin.add_many([&test, &caps]).map_err(|_| failed())?;
            test.link(&caps).map_err(|_| failed())?;
            let pad = caps.static_pad("src").ok_or_else(failed)?;
            let ghost = gst::GhostPad::with_target(&pad).map_err(|_| failed())?;
            bin.add_pad(&ghost).map_err(|_| failed())?;
            Ok(bin.upcast())
        }
    }
}

impl Recorder {
    /// Builds the pipeline and starts it. Blocking.
    pub fn start(opts: RecordOptions) -> Result<Recorder> {
        init()?;
        let encoder = select_encoder()?;
        Self::start_with(opts, encoder)
    }

    /// [`Recorder::start`] with a given encoder from [`ENCODERS`].
    fn start_with(opts: RecordOptions, encoder: &'static str) -> Result<Recorder> {
        let fps = opts.fps;
        let recorder = Self::build(opts, encoder)?;
        recorder.play()?;
        tracing::info!(path = %recorder.path.display(), encoder, fps, audio = recorder.audio.is_some(), "recording started");
        Ok(recorder)
    }

    /// Puts the pipeline together without starting it.
    fn build(opts: RecordOptions, encoder: &'static str) -> Result<Recorder> {
        let RecordOptions { path, fps, crop, source, audio } = opts;

        let src = make_source(&source)?;
        let queue = make("queue")?;
        queue.set_property("max-size-buffers", 8u32);
        queue.set_property("max-size-bytes", 0u32);
        queue.set_property("max-size-time", 0u64);
        queue.set_property_from_str("leaky", "downstream");
        let convert = make("videoconvert")?;
        let videocrop = make("videocrop")?;
        let rate = make("videorate")?;
        let rate_caps = make("capsfilter")?;
        rate_caps.set_property(
            "caps",
            gst::Caps::builder("video/x-raw").field("framerate", gst::Fraction::new(fps as i32, 1)).build(),
        );
        let convert2 = make("videoconvert")?;
        let enc = make_encoder(encoder, fps)?;
        let parse = make("h264parse")?;
        let mux = make("mp4mux")?;
        mux.set_property("fragment-duration", FRAGMENT_MS);
        let sink = make("filesink")?;
        sink.set_property("location", path.to_string_lossy().as_ref());

        let pipeline = gst::Pipeline::with_name("pinakin-recorder");
        let chain =
            [&src, &queue, &convert, &videocrop, &rate, &rate_caps, &convert2, &enc, &parse, &mux, &sink];
        let failed = |what: &str| Error::RecordingFailed(format!("building the pipeline: {what}"));
        pipeline.add_many(chain).map_err(|_| failed("adding elements"))?;
        gst::Element::link_many(chain).map_err(|_| failed("linking elements"))?;

        let crop_sink = videocrop.static_pad("sink").ok_or_else(|| failed("videocrop pad"))?;
        let cropper = videocrop.clone();
        crop_sink.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
            if let Some(gst::PadProbeData::Event(ev)) = &info.data
                && let gst::EventView::Caps(c) = ev.view()
                && let Some(s) = c.caps().structure(0)
                && let (Ok(w), Ok(h)) = (s.get::<i32>("width"), s.get::<i32>("height"))
            {
                let m = crop_margins(crop.as_ref(), w.max(0) as u32, h.max(0) as u32);
                tracing::debug!(width = w, height = h, ?m, "stream caps; setting crop");
                cropper.set_property("left", m.left as i32);
                cropper.set_property("right", m.right as i32);
                cropper.set_property("top", m.top as i32);
                cropper.set_property("bottom", m.bottom as i32);
            }
            gst::PadProbeReturn::Ok
        });

        let entry = queue.static_pad("sink").ok_or_else(|| failed("queue pad"))?;
        let first_frame = Arc::new(Mutex::new(None));
        let seen = first_frame.clone();
        entry.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
            let mut first = seen.lock().unwrap();
            if first.is_none() {
                *first = Some(Instant::now());
            }
            gst::PadProbeReturn::Ok
        });

        let video_eos = Arc::new(tokio::sync::Notify::new());
        let ended = video_eos.clone();
        entry.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
            if let Some(gst::PadProbeData::Event(ev)) = &info.data
                && ev.type_() == gst::EventType::Eos
            {
                ended.notify_one();
            }
            gst::PadProbeReturn::Ok
        });

        // Linked after the video, so the picture is the first track.
        let audio = match audio {
            Some(source) => {
                let branch = make_audio(source)?;
                // A sink that waits for its first buffer holds up the start of
                // the pipeline. A sound server that dies in that time would
                // then leave it stuck, and the file unfinished.
                sink.set_property("async", false);
                pipeline.add(&branch.bin).map_err(|_| failed("adding the sound"))?;
                branch.bin.link(&mux).map_err(|_| failed("linking the sound"))?;
                Some(branch)
            }
            None => None,
        };

        let fd = match source {
            Source::PipeWire { fd, .. } => Some(fd),
            Source::TestPattern { .. } => None,
        };
        Ok(Recorder { pipeline, source: src, entry, first_frame, video_eos, audio, path, encoder, _fd: fd })
    }

    fn play(&self) -> Result<()> {
        if let Err(e) = self.pipeline.set_state(gst::State::Playing) {
            let _ = self.pipeline.set_state(gst::State::Null);
            // filesink has already created the file; don't leave it empty.
            let _ = std::fs::remove_file(&self.path);
            return Err(Error::RecordingFailed(format!("the pipeline did not start: {e}")));
        }
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn encoder(&self) -> &'static str {
        self.encoder
    }

    fn is_from_source(&self, msg: &gst::Message) -> bool {
        let Some(origin) = msg.src() else { return false };
        origin == self.source.upcast_ref::<gst::Object>() || origin.has_as_ancestor(&self.source)
    }

    fn is_from_audio(&self, msg: &gst::Message) -> bool {
        let Some((audio, origin)) = self.audio.as_ref().zip(msg.src()) else { return false };
        origin.has_as_ancestor(&audio.bin)
    }

    fn send_eos(&self) {
        let audio = self.audio.as_ref().map(|a| &a.entry);
        for entry in std::iter::once(&self.entry).chain(audio) {
            if !entry.send_event(gst::event::Eos::new()) {
                tracing::debug!("EOS was not accepted (the stream may already be over)");
            }
        }
    }

    /// The sound failed: end its track and let the picture carry on.
    fn lose_audio(&self, why: &gst::message::Error, lost: &mut Option<String>) {
        if lost.is_none() {
            tracing::warn!(why = %why.error(), "the sound stopped; recording the picture only");
            *lost = Some(why.error().to_string());
        }
        if let Some(audio) = &self.audio {
            let _ = audio.entry.send_event(gst::event::Eos::new());
        }
    }

    /// Records until `stop` resolves, the source ends, or a fatal error, then
    /// finishes the file. On failure the file is removed.
    pub async fn run(self, stop: impl Future<Output = ()>) -> Result<Finished> {
        let result = self.record(stop).await;
        let _ = self.pipeline.set_state(gst::State::Null);
        let first = *self.first_frame.lock().unwrap();
        let result = result.and_then(|(ended, lost)| match first {
            Some(first) => Ok((ended.saturating_duration_since(first), lost)),
            None => Err(Error::RecordingFailed("no frames were received".into())),
        });
        match result {
            Ok((duration, lost)) => {
                let audio = self.audio.as_ref().is_some_and(|a| a.heard.load(Ordering::Relaxed));
                let warning = match lost {
                    Some(why) if audio => Some(format!("the sound stopped before the end: {why}")),
                    Some(why) => Some(format!("the recording has no sound: {why}")),
                    None if self.audio.is_some() && !audio => {
                        Some("the recording has no sound: none arrived from the audio device".into())
                    }
                    None => None,
                };
                let size_bytes = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
                tracing::info!(path = %self.path.display(), secs = duration.as_secs_f64(), size_bytes, "recording saved");
                Ok(Finished {
                    path: self.path.clone(),
                    duration_secs: duration.as_secs_f64(),
                    size_bytes,
                    audio,
                    warning,
                })
            }
            Err(e) => {
                tracing::warn!(error = %e, path = %self.path.display(), "recording failed; removing file");
                let _ = std::fs::remove_file(&self.path);
                Err(e)
            }
        }
    }

    /// Returns when the recording ended, and why the sound stopped if it did.
    async fn record(&self, stop: impl Future<Output = ()>) -> Result<(Instant, Option<String>)> {
        let bus = self.pipeline.bus().expect("pipelines have a bus");
        let mut messages = bus.stream();
        tokio::pin!(stop);
        let mut lost = None;

        let phase1 = loop {
            tokio::select! {
                () = &mut stop => break Phase1::Stop,
                // Without sound, the bus EOS says the same.
                () = self.video_eos.notified(), if self.audio.is_some() => break Phase1::VideoEnded,
                msg = messages.next() => {
                    let Some(msg) = msg else {
                        return Err(Error::RecordingFailed("the pipeline bus closed".into()));
                    };
                    match msg.view() {
                        gst::MessageView::Eos(_) => break Phase1::Ended,
                        gst::MessageView::Error(err) if self.is_from_source(&msg) => {
                            break Phase1::SourceFailed(err.error().to_string());
                        }
                        gst::MessageView::Error(err) if self.is_from_audio(&msg) => {
                            self.lose_audio(err, &mut lost);
                        }
                        gst::MessageView::Error(err) => return Err(fatal(err)),
                        _ => {}
                    }
                }
            }
        };
        let ended = Instant::now();
        match phase1 {
            Phase1::Ended => {
                tracing::info!("the stream ended; recording finished");
                return Ok((ended, lost));
            }
            Phase1::VideoEnded => tracing::info!("the stream ended; finishing the file"),
            Phase1::Stop => tracing::debug!("stop requested; finishing the file"),
            Phase1::SourceFailed(why) => {
                tracing::warn!(%why, "the stream stopped; finishing the file");
            }
        }

        self.send_eos();
        let finish = async {
            while let Some(msg) = messages.next().await {
                match msg.view() {
                    gst::MessageView::Eos(_) => return Ok(()),
                    gst::MessageView::Error(_) if self.is_from_source(&msg) => {}
                    gst::MessageView::Error(err) if self.is_from_audio(&msg) => {
                        self.lose_audio(err, &mut lost);
                    }
                    gst::MessageView::Error(err) => return Err(fatal(err)),
                    _ => {}
                }
            }
            Err(Error::RecordingFailed("the pipeline bus closed".into()))
        };
        match tokio::time::timeout(FINALIZE_TIMEOUT, finish).await {
            Ok(Ok(())) => Ok((ended, lost)),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(Error::RecordingFailed(format!(
                "the file was not finished within {} s",
                FINALIZE_TIMEOUT.as_secs()
            ))),
        }
    }
}

fn fatal(err: &gst::message::Error) -> Error {
    let origin = err.src().map(|s| s.path_string().to_string()).unwrap_or_default();
    Error::RecordingFailed(format!("{origin}: {}", err.error()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }

    #[test]
    fn other_gpus_encoders_are_tried_before_software() {
        let installed = [
            "varenderD130h264lpenc",
            "varenderD129h264enc",
            "varenderD129h265enc",
            "varenderD129h264dec",
            "vah264enc",
            "x264enc",
        ];
        assert_eq!(
            encoder_candidates(installed.map(String::from)),
            [
                "vah264enc",
                "vah264lpenc",
                "varenderD129h264enc",
                "varenderD130h264lpenc",
                "x264enc",
                "openh264enc"
            ]
        );
        assert_eq!(encoder_candidates([]), ENCODERS);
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

    /// O9: a recording that is never finished (the daemon killed) still
    /// plays up to its last fragment. Needs `ffprobe` (R15).
    #[tokio::test(flavor = "multi_thread")]
    async fn unfinished_recording_still_plays() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("cut.mp4");
        let opts = RecordOptions {
            path: path.clone(),
            fps: 30,
            crop: None,
            source: Source::TestPattern { width: 320, height: 200, num_buffers: None },
            audio: None,
        };
        let recorder = tokio::task::spawn_blocking(move || Recorder::start(opts)).await.unwrap().unwrap();
        tokio::time::sleep(Duration::from_millis(2600)).await;
        // No EOS: the muxer never writes its end, as with SIGKILL.
        let _ = recorder.pipeline.set_state(gst::State::Null);

        let out = std::process::Command::new("ffprobe")
            .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
            .arg(&path)
            .output()
            .expect("ffprobe must be installed to run recording tests (R15)");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let secs: f64 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
        assert!((1.5..=2.7).contains(&secs), "kept {secs} s of a 2.6 s recording");
    }

    /// D88: OpenH264, the last fallback, makes a file that plays at the
    /// right speed. Skipped when the plugin isn't installed. Needs `ffprobe`.
    #[tokio::test(flavor = "multi_thread")]
    async fn openh264_records_a_playable_file() {
        init().unwrap();
        if !probe_encoder("openh264enc") {
            eprintln!("skipped: openh264enc is not installed or doesn't work");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("openh264.mp4");
        let opts = RecordOptions {
            path: path.clone(),
            fps: 30,
            crop: None,
            source: Source::TestPattern { width: 640, height: 360, num_buffers: None },
            audio: None,
        };
        let recorder = tokio::task::spawn_blocking(move || Recorder::start_with(opts, "openh264enc"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(recorder.encoder(), "openh264enc");
        let finished = recorder.run(tokio::time::sleep(Duration::from_secs(2))).await.unwrap();

        let out = std::process::Command::new("ffprobe")
            .args(["-v", "error", "-count_frames", "-select_streams", "v:0"])
            .args(["-show_entries", "stream=codec_name,nb_read_frames", "-of", "csv=p=0"])
            .arg(&finished.path)
            .output()
            .expect("ffprobe must be installed to run recording tests (R15)");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let text = String::from_utf8_lossy(&out.stdout);
        let (codec, frames) = text.trim().split_once(',').unwrap();
        assert_eq!(codec, "h264");
        let frames: u32 = frames.parse().unwrap();
        assert!((50..=70).contains(&frames), "{frames} frames in 2 s at 30 fps");
    }

    /// The type, start and length in seconds of each stream. Needs `ffprobe`.
    fn streams(path: &Path) -> Vec<(String, f64, f64)> {
        let out = std::process::Command::new("ffprobe")
            .args(["-v", "error", "-show_entries", "stream=codec_name,start_time,duration"])
            .args(["-of", "csv=p=0"])
            .arg(path)
            .output()
            .expect("ffprobe must be installed to run recording tests (R15)");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|line| {
                let mut f = line.split(',');
                let codec = f.next().unwrap().to_owned();
                (codec, f.next().unwrap().parse().unwrap(), f.next().unwrap().parse().unwrap())
            })
            .collect()
    }

    fn with_tone(path: PathBuf, num_buffers: Option<u32>) -> RecordOptions {
        RecordOptions {
            path,
            fps: 30,
            crop: None,
            source: Source::TestPattern { width: 320, height: 200, num_buffers },
            audio: Some(AudioSource::TestTone),
        }
    }

    /// The tone is in the file, as long as the picture, and it is not silence.
    #[tokio::test(flavor = "multi_thread")]
    async fn records_a_test_tone_with_the_picture() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("tone.mp4");
        let opts = with_tone(path.clone(), None);
        let recorder = tokio::task::spawn_blocking(move || Recorder::start(opts)).await.unwrap().unwrap();
        let finished = recorder.run(tokio::time::sleep(Duration::from_secs(3))).await.unwrap();
        assert!(finished.audio);
        assert_eq!(finished.warning, None);

        let s = streams(&path);
        assert_eq!((s[0].0.as_str(), s[1].0.as_str()), ("h264", "opus"), "{s:?}");
        assert!((s[0].2 - s[1].2).abs() < 0.25, "{s:?}");

        let pcm = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&path)
            .args(["-vn", "-f", "s16le", "-"])
            .output()
            .expect("ffmpeg must be installed to run recording tests (R15)");
        let loud = pcm.stdout.as_chunks::<2>().0.iter().any(|c| i16::from_le_bytes(*c).unsigned_abs() > 1000);
        assert!(loud, "the sound is silent");
    }

    /// A fragmented MP4 starts every track at zero, so a source that starts
    /// late must not have its track moved to the front.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_late_source_keeps_both_tracks_in_step() {
        init().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let encoder = select_encoder().unwrap();
        for late_sound in [false, true] {
            let path = tmp.path().join(format!("late-{late_sound}.mp4"));
            let recorder = Recorder::build(with_tone(path.clone(), None), encoder).unwrap();
            // The first picture, or the first sound, comes after one second.
            let source = if late_sound {
                recorder.audio.as_ref().unwrap().bin.by_name("sound-source").unwrap()
            } else {
                recorder.source.clone()
            };
            source.static_pad("src").unwrap().add_probe(gst::PadProbeType::BUFFER, |_, info| {
                match &info.data {
                    Some(gst::PadProbeData::Buffer(b)) if b.pts() < Some(gst::ClockTime::SECOND) => {
                        gst::PadProbeReturn::Drop
                    }
                    _ => gst::PadProbeReturn::Ok,
                }
            });
            recorder.play().unwrap();
            recorder.run(tokio::time::sleep(Duration::from_secs(3))).await.unwrap();

            let s = streams(&path);
            assert!(s.iter().all(|(_, _, secs)| (2.7..=3.3).contains(secs)), "{late_sound}: {s:?}");
        }
    }

    /// A stream that goes away ends the recording, though the sound goes on.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_video_ending_ends_a_recording_with_sound() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("ended.mp4");
        let opts = with_tone(path.clone(), Some(60));
        let recorder = tokio::task::spawn_blocking(move || Recorder::start(opts)).await.unwrap().unwrap();
        let run = recorder.run(std::future::pending());
        let finished = tokio::time::timeout(Duration::from_secs(8), run).await.unwrap().unwrap();
        assert!(finished.audio);
        assert_eq!(streams(&path).len(), 2);
    }

    /// A recording with sound that is cut off still plays, both tracks.
    #[tokio::test(flavor = "multi_thread")]
    async fn unfinished_recording_with_sound_still_plays() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("cut.mp4");
        let opts = with_tone(path.clone(), None);
        let recorder = tokio::task::spawn_blocking(move || Recorder::start(opts)).await.unwrap().unwrap();
        tokio::time::sleep(Duration::from_millis(3600)).await;
        let _ = recorder.pipeline.set_state(gst::State::Null);

        let s = streams(&path);
        assert_eq!(s.len(), 2, "{s:?}");
        assert!(s.iter().all(|(_, _, secs)| *secs >= 1.5), "{s:?}");
    }

    /// A sound source that gives nothing before the end, because it died or
    /// the recording was short, must not leave an unreadable file.
    #[tokio::test(flavor = "multi_thread")]
    async fn no_sound_at_all_still_gives_a_playable_file() {
        init().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("mute.mp4");
        let encoder = select_encoder().unwrap();
        let recorder = Recorder::build(with_tone(path.clone(), None), encoder).unwrap();
        let source = recorder.audio.as_ref().unwrap().bin.by_name("sound-source").unwrap();
        // Not a single buffer gets past the source's own pad.
        let pad = source.static_pad("src").unwrap();
        pad.add_probe(gst::PadProbeType::BUFFER, |_, _| gst::PadProbeReturn::Drop);
        recorder.play().unwrap();
        recorder.run(tokio::time::sleep(Duration::from_secs(2))).await.unwrap();

        let s = streams(&path);
        assert_eq!(s.len(), 2, "{s:?}");
        assert!((1.7..=2.3).contains(&s[0].2), "{s:?}");
    }

    #[test]
    fn the_dummy_output_counts_as_no_device() {
        assert_eq!(check_monitor(Some("auto_null.monitor")).unwrap_err().code(), "audio_unavailable");
        check_monitor(Some("alsa_output.pci-0000_00_1f.3.analog-stereo.monitor")).unwrap();
        check_monitor(None).unwrap();
    }

    #[test]
    fn encoder_hint_names_the_distro_package() {
        let hint = |os: &str| encoder_hint(os);
        assert!(hint("ID=fedora\nVERSION_ID=44\n").contains("gstreamer1-plugin-openh264"));
        assert!(hint("ID=cachyos\nID_LIKE=arch\n").contains("gst-plugins-ugly"));
        assert!(hint("ID=pop\nID_LIKE=\"ubuntu debian\"\n").contains("gstreamer1.0-plugins-ugly"));
        assert!(hint("ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n").contains("libopenh264-8"));
        assert!(hint("ID=nixos\n").contains("x264enc"));
        assert!(hint("").contains("openh264enc"));
    }

    /// niri's DMA-BUF chunks claim one byte; the probe rewraps them at the
    /// real size, keeps the original alive, and stamps the arrival time.
    #[test]
    fn short_dmabuf_chunks_are_rewrapped_and_stamped() {
        use gst_allocators::prelude::*;
        use std::io::Write;
        init().unwrap();
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&[7u8; 4096]).unwrap();
        let alloc = gst_allocators::DmaBufAllocator::new();
        let mem = unsafe {
            alloc.alloc_dmabuf_with_flags(file.as_raw_fd(), 1, gst_allocators::FdMemoryFlags::DONT_CLOSE)
        }
        .unwrap();
        let mut buf = gst::Buffer::new();
        buf.get_mut().unwrap().append_memory(mem);
        let original = buf.clone();

        fix_dmabuf_sizes(&mut buf, &alloc, Some(gst::ClockTime::from_mseconds(5)));
        assert_eq!(buf.size(), 4096);
        assert_eq!(buf.pts(), Some(gst::ClockTime::from_mseconds(5)));
        assert!(buf.meta::<gst::ParentBufferMeta>().is_some(), "the original stays alive");
        assert_eq!(original.size(), 1, "the original is untouched");

        let mut whole = gst::Buffer::from_slice(vec![0u8; 16]);
        fix_dmabuf_sizes(&mut whole, &alloc, None);
        assert_eq!(whole.size(), 16);
        assert!(whole.meta::<gst::ParentBufferMeta>().is_none(), "nothing to repair");
    }

    #[test]
    fn bitrate_scales_with_fps_within_bounds() {
        assert_eq!(bitrate_kbps(30), 8000);
        assert_eq!(bitrate_kbps(60), 16000);
        assert_eq!(bitrate_kbps(1), 2000);
        assert_eq!(bitrate_kbps(1000), 50_000);
    }
}
