//! Pictures from a recording at given times, decoded by the Source Reader of
//! Media Foundation (D131).

use std::path::Path;
use std::{ptr, slice};

use image::RgbImage;
use windows::Win32::Foundation::E_UNEXPECTED;
use windows::Win32::Media::MediaFoundation::{
    IMFSample, IMFSourceReader, IMFSourceReaderEx, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE,
    MF_MT_SUBTYPE, MF_PD_DURATION, MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_XVP_DISABLE_FRC, MFMediaType_Video, MFT_CATEGORY_VIDEO_PROCESSOR, MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::{GUID, Interface};

use crate::error::{Error, Result};
use crate::frames::outside;
use crate::mf::{Answer, MediaFoundation, Value, set};
use crate::recorder::Com;

/// Units of 100 ns in a second. Media Foundation counts in them.
const SECOND: f64 = 1e7;

/// The times in a file are rounded, so a frame may start this much later than
/// asked for and still be the one.
const ROUNDING: i64 = 5_000;

const STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// An open video. The fields are dropped from the top, so Media Foundation goes
/// after what was made with it.
pub(crate) struct Video {
    reader: IMFSourceReader,
    /// Windows doesn't know it for a file that was cut off.
    length: Option<i64>,
    _mf: MediaFoundation,
    _com: Com,
}

impl Video {
    pub(crate) fn open(path: &Path) -> Result<Video> {
        let com = Com::start().map_err(media)?;
        let mf = MediaFoundation::start().map_err(media)?;
        let open = || -> Answer<_> {
            // Without this it gives what the decoder makes, and that is never RGB.
            let options = mf.attributes()?;
            set(&options, [(MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, Value::Number(1))])?;
            let reader = mf.source_reader(path, &options)?;
            let rgb = mf.media_type()?;
            set(
                &rgb,
                [
                    (MF_MT_MAJOR_TYPE, Value::Id(MFMediaType_Video)),
                    (MF_MT_SUBTYPE, Value::Id(MFVideoFormat_RGB32)),
                ],
            )?;
            // SAFETY: the pointers are to objects of ours.
            unsafe {
                reader.SetCurrentMediaType(STREAM, None, &rgb)?;
                keep_the_gaps(&reader)?;
                let whole = MF_SOURCE_READER_MEDIASOURCE.0 as u32;
                let length = reader.GetPresentationAttribute(whole, &MF_PD_DURATION);
                let length = length.ok().and_then(|length| i64::try_from(&length).ok());
                Ok((reader, length.filter(|&length| length > 0)))
            }
        };
        let (reader, length) = open()
            .map_err(|e| Error::Media(format!("{} could not be opened as a video: {e}", path.display())))?;
        Ok(Video { reader, length, _mf: mf, _com: com })
    }

    /// The picture that is shown at `secs`. At the very end that is the last
    /// one.
    pub(crate) fn at(&self, secs: f64) -> Result<RgbImage> {
        let target = (secs * SECOND) as i64;
        let length = self.length.unwrap_or(i64::MAX - ROUNDING);
        if !secs.is_finite() || secs < 0.0 || target > length + ROUNDING {
            return Err(outside(secs, self.length.map(|length| length as f64 / SECOND)));
        }
        let failed = |e: windows::core::Error| Error::Media(format!("no frame at {secs} s: {e}"));
        // Windows doesn't go to the very end.
        let target = target.min(length - ROUNDING).max(0);
        // The last frame can end before the video does, if the PC was too busy
        // for another one. Windows finds nothing after it, so look further back.
        let (mut from, mut step) = (target, SECOND as i64);
        loop {
            match self.shown(from, target).map_err(failed)? {
                Some(sample) => return self.rgb(&sample).map_err(failed),
                None if self.length.is_some() && from > 0 => from = (from - step).max(0),
                // Past the end of a video whose length isn't known.
                None => return Err(outside(secs, None)),
            }
            step *= 2;
        }
    }

    /// The last frame that starts by `target`, searched from the key frame
    /// before `from`. `None` if there is nothing left from there on.
    fn shown(&self, from: i64, target: i64) -> Answer<Option<IMFSample>> {
        self.go_to(from)?;
        let mut shown = None;
        while let Some((start, sample)) = self.next()? {
            if shown.is_some() && start > target + ROUNDING {
                break;
            }
            shown = Some(sample);
        }
        Ok(shown)
    }

    /// Goes to the last key frame that starts by `time`.
    fn go_to(&self, time: i64) -> Answer<()> {
        // SAFETY: the pointers are to values of ours. The zero GUID says that
        // the position is a time.
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(time)) }
    }

    /// The next frame, and when it starts. `None` after the last one.
    fn next(&self) -> Answer<Option<(i64, IMFSample)>> {
        loop {
            let (mut flags, mut start, mut sample) = (0, 0, None);
            let (to_flags, to_start, to_sample) =
                (Some(&raw mut flags), Some(&raw mut start), Some(&raw mut sample));
            // SAFETY: the pointers are to variables of ours.
            unsafe { self.reader.ReadSample(STREAM, 0, None, to_flags, to_start, to_sample)? };
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(None);
            }
            if let Some(sample) = sample {
                return Ok(Some((start, sample)));
            }
        }
    }

    fn rgb(&self, sample: &IMFSample) -> Answer<RgbImage> {
        // SAFETY: the pointers are to constants.
        let (size, stride, buffer) = unsafe {
            let picture = self.reader.GetCurrentMediaType(STREAM)?;
            let stride = picture.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(0) as i32;
            (picture.GetUINT64(&MF_MT_FRAME_SIZE)?, stride, sample.ConvertToContiguousBuffer()?)
        };
        let (width, height) = ((size >> 32) as u32, size as u32);
        let at = |x: u32, y: u32| (y as usize * width as usize + x as usize) * 4;
        let (mut start, mut len) = (ptr::null_mut(), 0);
        // SAFETY: both are variables of ours.
        unsafe { buffer.Lock(&mut start, None, Some(&mut len))? };
        // SAFETY: that is what the buffer holds, until it is unlocked.
        let pixels = unsafe { slice::from_raw_parts(start, len as usize) };
        let rgb = (pixels.len() >= at(0, height)).then(|| {
            RgbImage::from_fn(width, height, |x, y| {
                // With a negative stride, the last row comes first.
                let at = at(x, if stride < 0 { height - 1 - y } else { y });
                image::Rgb([pixels[at + 2], pixels[at + 1], pixels[at]])
            })
        });
        // SAFETY: it was locked once, and `pixels` isn't used any more.
        unsafe { buffer.Unlock()? };
        rgb.ok_or_else(|| E_UNEXPECTED.into())
    }
}

/// Where frames are missing, the step that makes RGB would fill the gap with
/// frames of its own, and which ones depends on where the reading began.
fn keep_the_gaps(reader: &IMFSourceReader) -> Answer<()> {
    let reader: IMFSourceReaderEx = reader.cast()?;
    for step in 0.. {
        let (mut kind, mut transform) = (GUID::zeroed(), None);
        // SAFETY: both pointers are to variables of ours. Past the last one it
        // fails.
        let found = unsafe { reader.GetTransformForStream(STREAM, step, Some(&mut kind), &mut transform) };
        let Some(transform) = transform.filter(|_| found.is_ok()) else { break };
        if kind == MFT_CATEGORY_VIDEO_PROCESSOR {
            // SAFETY: takes no pointers of ours.
            set(&unsafe { transform.GetAttributes()? }, [(MF_XVP_DISABLE_FRC, Value::Number(1))])?;
        }
    }
    Ok(())
}

fn media(e: Error) -> Error {
    match e {
        Error::EncoderUnavailable(why) | Error::RecordingFailed(why) => Error::Media(why),
        e => e,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use super::*;
    use crate::frames::extract;
    use crate::recorder::{Pattern, Recorder, record_frames};
    use crate::video::{RecordOptions, Source};

    const SIZE: (u32, u32) = (640, 360);

    /// Windows Server and the N editions can come without it.
    fn no_media_foundation() -> bool {
        MediaFoundation::start().err().inspect(|e| eprintln!("skipped: {e}")).is_some()
    }

    async fn record(path: &Path, (width, height): (u32, u32), fps: u32, frames: u32) {
        let source = Source::TestPattern { width, height, num_buffers: Some(frames) };
        let opts = RecordOptions { path: path.to_owned(), fps, crop: None, source };
        Recorder::start(opts).unwrap().run(std::future::pending()).await.unwrap();
    }

    /// Which picture of the pattern this is, up to a multiple of the blocks in
    /// its strip.
    fn number(picture: &RgbImage) -> u32 {
        let lit = |n: &u32| picture.get_pixel(n * Pattern::BLOCK + 8, 8)[0] > 200;
        let lit: Vec<u32> = (0..picture.width() / Pattern::BLOCK).filter(lit).collect();
        assert_eq!(lit.len(), 1, "{lit:?} are lit");
        lit[0]
    }

    /// When each frame starts and which picture it is, one after the other.
    fn all(video: &Video) -> Vec<(i64, u32)> {
        video.go_to(0).unwrap();
        let mut frames = Vec::new();
        while let Some((start, sample)) = video.next().unwrap() {
            frames.push((start, number(&video.rgb(&sample).unwrap())));
        }
        frames
    }

    fn check_bars(picture: &RgbImage) {
        let (width, height) = picture.dimensions();
        for (n, colour) in (0..).zip(Pattern::BARS) {
            let got = picture.get_pixel(width * (2 * n + 1) / 10, height * 5 / 8).0;
            let near = got.iter().zip(colour).all(|(&got, want)| got.abs_diff(want) <= 6);
            assert!(near, "{colour:?} is {got:?} in a video of {width}x{height}");
        }
    }

    /// Also where the PC was too busy for some frames: then the one before stays
    /// on. The gaps are not the same on two machines, so they are given here.
    #[test]
    fn the_frame_that_is_shown_at_a_time() {
        if no_media_foundation() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let gaps = [3..4, 7..9, 31..38, 59..61, 90..91, 92..93, 94..98];
        let written: Vec<u64> = (0..100).filter(|n| !gaps.iter().any(|gap| gap.contains(n))).collect();
        for (fps, hardware) in [(30, true), (24, false)] {
            let path = tmp.path().join(format!("100% #{fps}.mp4"));
            record_frames(&path, SIZE, fps, hardware, &written);
            // As the daemon has it, with `\\?\` in front.
            let video = Video::open(&path.canonicalize().unwrap()).unwrap();
            let blocks = (SIZE.0 / Pattern::BLOCK) as usize;
            let on = |n: u64| ((written.partition_point(|&w| w <= n) - 1) % blocks) as u32;
            let starts = |n: u64| n as f64 / f64::from(fps);
            let frames: Vec<_> = written.iter().map(|&n| (starts(n), on(n))).collect();
            let read: Vec<_> =
                all(&video).iter().map(|&(start, number)| (start as f64 / SECOND, number)).collect();
            assert_eq!(read.len(), frames.len(), "{read:?}");
            for (read, want) in read.iter().zip(&frames) {
                assert!((read.0 - want.0).abs() < 0.001 && read.1 == want.1, "{read:?} is not {want:?}");
            }
            // Every step, in an order that goes back and forth. Just before the next one
            // starts there is still the same picture.
            for n in (0..100).map(|i: u64| i * 37 % 100) {
                for secs in [starts(n), starts(n + 1) - 0.002] {
                    assert_eq!(number(&video.at(secs).unwrap()), on(n), "at {secs} s and {fps} fps");
                }
            }
            let end = starts(100);
            for secs in [end, end + 0.0004] {
                assert_eq!(number(&video.at(secs).unwrap()), on(99), "at the very end");
            }
            for secs in [end + 0.01, -0.01, f64::NAN, f64::INFINITY] {
                let e = video.at(secs).unwrap_err();
                assert_eq!(e.code(), "invalid_timestamp", "{secs}: {e}");
            }
        }
    }

    /// The decoder works in blocks of 16x16 pixels, so its pictures can be
    /// bigger. And small videos could be taken for BT.601.
    #[tokio::test(flavor = "multi_thread")]
    async fn size_and_colours() {
        if no_media_foundation() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        for size in [(64, 64), (330, 250), SIZE, (1920, 1080)] {
            let path = tmp.path().join(format!("{}.mp4", size.0));
            record(&path, size, 30, 3).await;
            let picture = Video::open(&path).unwrap().at(0.05).unwrap();
            assert_eq!(picture.dimensions(), size);
            check_bars(&picture);
        }
        let path = tmp.path().join("1920.mp4");
        let frames = extract(&path, &[0.0, 0.05], 480).unwrap();
        assert_eq!(frames.iter().map(|f| f.timestamp_secs).collect::<Vec<_>>(), [0.0, 0.05]);
        for frame in frames {
            assert_eq!((frame.width, frame.height), (480, 270));
            let png = image::load_from_memory(&frame.png).unwrap().into_rgb8();
            assert_eq!(png.dimensions(), (480, 270));
            check_bars(&png);
        }
    }

    /// On a busy PC the encoder can leave out the last frames. The video still
    /// says how long it was recorded.
    #[test]
    fn the_last_frame_stays_until_the_end() {
        if no_media_foundation() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("busy.mp4");
        record_frames(&path, SIZE, 30, true, &(0..45).collect::<Vec<_>>());
        let mut bytes = fs::read(&path).unwrap();
        // The movie header has two dates, the units in a second and the length.
        let header = bytes.windows(4).position(|kind| kind == b"mvhd").unwrap();
        let units = u32::from_be_bytes(bytes[header + 24..header + 28].try_into().unwrap());
        bytes[header + 28..header + 36].copy_from_slice(&u64::from(5 * units).to_be_bytes());
        fs::write(&path, bytes).unwrap();

        let video = Video::open(&path).unwrap();
        assert_eq!(video.length, Some(50_000_000));
        for (secs, want) in [(1.45, 43), (1.6, 44), (3.2, 44), (5.0, 44)] {
            assert_eq!(number(&video.at(secs).unwrap()), want % (SIZE.0 / Pattern::BLOCK), "at {secs} s");
        }
    }

    /// The file is copied while it is written: a daemon that is killed leaves
    /// the same, without a length.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_recording_that_was_cut_off() {
        if no_media_foundation() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let (path, cut) = (tmp.path().join("whole.mp4"), tmp.path().join("cut.mp4"));
        let source = Source::TestPattern { width: SIZE.0, height: SIZE.1, num_buffers: None };
        let opts = RecordOptions { path: path.clone(), fps: 30, crop: None, source };
        // Until the third fragment has begun. Each has about a second.
        let halfway = async {
            loop {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let bytes = fs::read(&path).unwrap();
                if bytes.windows(4).filter(|kind| kind == b"moof").count() >= 3 {
                    fs::write(&cut, bytes).unwrap();
                    // It can also be read while it is written.
                    return drop(Video::open(&path).unwrap().at(0.5).unwrap());
                }
            }
        };
        let recorder = Recorder::start(opts).unwrap();
        tokio::time::timeout(Duration::from_secs(20), recorder.run(halfway)).await.unwrap().unwrap();

        let video = Video::open(&cut).unwrap();
        assert_eq!(video.length, None);
        let whole = Video::open(&path).unwrap();
        for secs in [0.0, 1.51, 0.34, 1.75] {
            assert_eq!(number(&video.at(secs).unwrap()), number(&whole.at(secs).unwrap()), "at {secs} s");
        }
        // Two of the fragments are whole, and nothing comes after the last frame. It
        // lasts until the one that is missing here.
        let frames = all(&video);
        let (last, picture) = *frames.last().unwrap();
        assert!(last >= 15_000_000, "only up to {last}");
        assert_eq!(number(&video.at(last as f64 / SECOND).unwrap()), picture);
        let end = all(&whole).iter().find(|frame| frame.0 > last).unwrap().0;
        for secs in [end as f64 / SECOND + 0.02, 6.0, 1000.0] {
            let e = video.at(secs).unwrap_err();
            assert_eq!(e.code(), "invalid_timestamp", "{e}");
        }
        // An earlier one still works after an error.
        assert_eq!(number(&video.at(0.0).unwrap()), frames[0].1);
    }

    #[test]
    fn what_is_no_video() {
        if no_media_foundation() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let text = tmp.path().join("text.mp4");
        fs::write(&text, "no video").unwrap();
        for path in [text, tmp.path().join("missing.mp4")] {
            let e = Video::open(&path).err().expect("opened it");
            assert_eq!(e.code(), "media_error", "{e}");
        }
    }
}
