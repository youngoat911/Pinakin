//! Read-only requests: monitors, saved captures, and frames from recordings.

use std::path::Path;

use base64::Engine;
use pinakin_core::Config;
use pinakin_core::captures::{self, CaptureKind};

use crate::protocol::{
    CaptureList, DEFAULT_FRAME_EDGE, DEFAULT_LIST_LIMIT, DisplayList, ErrorReply, FrameData, FrameList,
    FramesArgs, ListArgs, MAX_FRAMES, MAX_LIST_LIMIT,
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

/// `path` with symlinks resolved, if it is then a recording of Pinakin's
/// directly in `dir`: one that `list_captures` would list.
fn recording(path: &Path, dir: &Path) -> Result<std::path::PathBuf, ErrorReply> {
    let not_allowed = || {
        ErrorReply::new(
            "path_not_allowed",
            format!("{} is not a recording in {}", path.display(), dir.display()),
        )
    };
    let dir = dir.canonicalize().map_err(|_| not_allowed())?;
    let path =
        path.canonicalize().map_err(|e| ErrorReply::new("not_found", format!("{}: {e}", path.display())))?;
    let ours =
        path.parent() == Some(dir.as_path()) && captures::kind_of(&path) == Some(CaptureKind::Recording);
    if ours && path.is_file() { Ok(path) } else { Err(not_allowed()) }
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
    let path = recording(&args.path, &config.output.video_dir)?;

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
