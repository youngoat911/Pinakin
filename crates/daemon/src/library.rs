//! Read-only requests: monitors, saved captures, and frames from recordings.

use std::path::Path;

use base64::Engine;
use pinakin_core::export::{
    DEFAULT_GIF_FPS, DEFAULT_GIF_WIDTH, ExportOptions, MAX_FPS, MAX_WIDTH, MIN_FPS, MIN_WIDTH,
};
use pinakin_core::{Config, Exported, captures};

use crate::protocol::{
    CaptureList, DEFAULT_FRAME_EDGE, DEFAULT_LIST_LIMIT, DisplayList, ErrorReply, ExportArgs, FrameData,
    FrameList, FramesArgs, ListArgs, MAX_FRAMES, MAX_LIST_LIMIT,
};
use crate::server::State;

fn invalid(message: impl Into<String>) -> ErrorReply {
    ErrorReply::new("invalid_request", message)
}

fn internal(e: impl std::fmt::Display) -> ErrorReply {
    ErrorReply::new("internal", e.to_string())
}

pub(crate) async fn displays(state: &State) -> Result<DisplayList, ErrorReply> {
    let source = state.opts.displays.clone();
    let displays = tokio::task::spawn_blocking(move || source.displays()).await.map_err(internal)??;
    Ok(DisplayList { displays })
}

pub(crate) fn validate_list_args(args: &ListArgs) -> Result<usize, ErrorReply> {
    let limit = args.limit.unwrap_or(DEFAULT_LIST_LIMIT);
    if !(1..=MAX_LIST_LIMIT).contains(&limit) {
        return Err(invalid(format!("limit must be between 1 and {MAX_LIST_LIMIT}")));
    }
    Ok(limit)
}

pub(crate) async fn list_captures(args: ListArgs, state: &State) -> Result<CaptureList, ErrorReply> {
    let limit = validate_list_args(&args)?;
    let config = Config::load(&state.opts.config_path)?;
    let captures = tokio::task::spawn_blocking(move || {
        let dirs = [config.output.screenshot_dir.as_path(), config.output.video_dir.as_path()];
        captures::list(&dirs, args.kind, limit)
    })
    .await
    .map_err(internal)??;
    Ok(CaptureList { captures })
}

/// `path` with symlinks resolved, if it lies inside `dir`.
fn inside(path: &Path, dir: &Path) -> Result<std::path::PathBuf, ErrorReply> {
    let not_allowed = || {
        ErrorReply::new(
            "path_not_allowed",
            format!("{} is not a recording in {}", path.display(), dir.display()),
        )
    };
    let dir = dir.canonicalize().map_err(|_| not_allowed())?;
    let path =
        path.canonicalize().map_err(|e| ErrorReply::new("not_found", format!("{}: {e}", path.display())))?;
    if path.starts_with(&dir) && path.is_file() { Ok(path) } else { Err(not_allowed()) }
}

pub(crate) fn validate_frame_args(args: &FramesArgs) -> Result<u32, ErrorReply> {
    if args.timestamps.is_empty() || args.timestamps.len() > MAX_FRAMES {
        return Err(invalid(format!("pass 1 to {MAX_FRAMES} timestamps")));
    }
    let max_edge = args.max_edge.unwrap_or(DEFAULT_FRAME_EDGE);
    if !(16..=8192).contains(&max_edge) {
        return Err(invalid("max_edge must be between 16 and 8192"));
    }
    Ok(max_edge)
}

pub(crate) async fn extract_frames(args: FramesArgs, state: &State) -> Result<FrameList, ErrorReply> {
    let max_edge = validate_frame_args(&args)?;
    let config = Config::load(&state.opts.config_path)?;
    // Agents may only read Pinakin's recordings, not any file the user can.
    let path = inside(&args.path, &config.output.video_dir)?;

    let timestamps = args.timestamps;
    let frames =
        tokio::task::spawn_blocking(move || pinakin_core::frames::extract(&path, &timestamps, max_edge))
            .await
            .map_err(internal)??;
    let engine = base64::engine::general_purpose::STANDARD;
    Ok(FrameList {
        frames: frames
            .into_iter()
            .map(|f| FrameData {
                timestamp_secs: f.timestamp_secs,
                width: f.width,
                height: f.height,
                png_base64: engine.encode(&f.png),
            })
            .collect(),
    })
}

pub(crate) fn validate_export_args(args: &ExportArgs) -> Result<ExportOptions, ErrorReply> {
    let fps = args.fps.unwrap_or(DEFAULT_GIF_FPS);
    if !(MIN_FPS..=MAX_FPS).contains(&fps) {
        return Err(invalid(format!("fps must be between {MIN_FPS} and {MAX_FPS}")));
    }
    let width = args.width.unwrap_or(DEFAULT_GIF_WIDTH);
    if !(MIN_WIDTH..=MAX_WIDTH).contains(&width) {
        return Err(invalid(format!("width must be between {MIN_WIDTH} and {MAX_WIDTH}")));
    }
    Ok(ExportOptions { format: args.format, fps, width })
}

pub(crate) async fn export(args: ExportArgs, state: &State) -> Result<Exported, ErrorReply> {
    let opts = validate_export_args(&args)?;
    let config = Config::load(&state.opts.config_path)?;
    let path = inside(&args.path, &config.output.video_dir)?;

    let exported = tokio::task::spawn_blocking(move || pinakin_core::export::export_recording(&path, opts))
        .await
        .map_err(internal)??;
    Ok(exported)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn export_validation_checks_fps_and_width() {
        let valid = ExportArgs { path: "a.mp4".into(), ..Default::default() };
        assert_eq!(
            validate_export_args(&valid).unwrap(),
            ExportOptions { format: Default::default(), fps: 12, width: 800 }
        );

        let zero_fps = ExportArgs { fps: Some(0), ..valid.clone() };
        assert_eq!(validate_export_args(&zero_fps).unwrap_err().code, "invalid_request");

        let huge_fps = ExportArgs { fps: Some(61), ..valid.clone() };
        assert_eq!(validate_export_args(&huge_fps).unwrap_err().code, "invalid_request");

        let tiny_width = ExportArgs { width: Some(8), ..valid.clone() };
        assert_eq!(validate_export_args(&tiny_width).unwrap_err().code, "invalid_request");

        let huge_width = ExportArgs { width: Some(10000), ..valid };
        assert_eq!(validate_export_args(&huge_width).unwrap_err().code, "invalid_request");
    }

    #[test]
    fn export_rejects_path_outside_video_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let videos = tmp.path().join("videos");
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&videos).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let file = outside.join("pinakin-x.mp4");
        fs::write(&file, b"mp4").unwrap();

        assert_eq!(inside(&file, &videos).unwrap_err().code, "path_not_allowed");
    }
}
