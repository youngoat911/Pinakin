//! One recording at a time: source, recorder task, start and stop. The source
//! is a portal session on Linux and a monitor on Windows (D130). Elsewhere
//! starting one fails with `unsupported_platform` (D113).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[cfg(any(target_os = "linux", windows))]
use chrono::Local;
#[cfg(any(target_os = "linux", windows))]
use pinakin_core::geometry::Crop;
#[cfg(any(target_os = "linux", windows))]
use pinakin_core::recorder::{RecordOptions, Recorder, Source};
#[cfg(target_os = "linux")]
use pinakin_core::screencast::{self, ANY_DISPLAY, Timeouts, TokenStore};
#[cfg(any(target_os = "linux", windows))]
use pinakin_core::{Config, Display, paths};
#[cfg(target_os = "linux")]
use pinakin_core::{Desktop, Rect};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::protocol::{ActiveRecording, Activity, Client, ErrorReply, RecordArgs, SavedRecording, StopArgs};
#[cfg(any(target_os = "linux", windows))]
use crate::protocol::{ActivityKind, describe_target};
use crate::server::State;
#[cfg(target_os = "linux")]
use crate::server::connect_desktop;

/// Where recorded frames come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoSource {
    /// The screen: the ScreenCast portal's PipeWire stream on Linux, a
    /// monitor on Windows.
    Screen,
    /// A test pattern of the same size, for tests. On Linux the portal flow
    /// still runs. With `num_buffers`, it ends by itself.
    TestPattern { num_buffers: Option<u32> },
}

#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
struct Info {
    id: String,
    path: PathBuf,
    fps: u32,
    started: Instant,
    /// For the indicator.
    activity: Activity,
}

#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
struct Active {
    id: String,
    stop: Option<oneshot::Sender<()>>,
    task: JoinHandle<Result<SavedRecording, ErrorReply>>,
}

#[derive(Default)]
pub(crate) struct Recordings {
    /// Held across start and stop, so they never overlap.
    slot: tokio::sync::Mutex<Option<Active>>,
    /// What `status` reports; cleared by the task when the recording ends.
    info: Arc<Mutex<Option<Info>>>,
}

/// Smallest region side that can be recorded: VA-API H.264 encoders refuse
/// frames under 32 pixels, and Windows' own encoder needs a few more.
pub const MIN_REGION: u32 = if cfg!(windows) { 48 } else { 32 };

#[cfg(any(target_os = "linux", windows))]
fn invalid(message: impl Into<String>) -> ErrorReply {
    ErrorReply::new("invalid_request", message)
}

/// The monitor that a request is for, and the part of it to keep. `None` if
/// it names neither a display nor a region.
#[cfg(any(target_os = "linux", windows))]
fn find_display(
    args: &RecordArgs,
    displays: &[Display],
) -> Result<Option<(Display, Option<Crop>)>, ErrorReply> {
    let known = || displays.iter().map(|d| d.name.as_str()).collect::<Vec<_>>().join(", ");

    if let Some(name) = &args.display {
        let d = displays.iter().find(|d| &d.name == name).ok_or_else(|| {
            ErrorReply::new("no_display", format!("no display named {name:?}; available: {}", known()))
        })?;
        return Ok(Some((d.clone(), None)));
    }

    let Some(region) = args.region else { return Ok(None) };
    if displays.is_empty() {
        return Err(ErrorReply::new("no_display", "the compositor reported no displays"));
    }
    let d = displays.iter().find(|d| d.logical.contains(&region)).ok_or_else(|| {
        ErrorReply::new(
            "invalid_region",
            format!("invalid region: {region} must lie inside one display ({})", known()),
        )
    })?;
    Ok(Some((d.clone(), Some(Crop { target: region, bounds: d.logical }))))
}

#[cfg(any(target_os = "linux", windows))]
async fn displays(state: &State) -> Result<Vec<Display>, ErrorReply> {
    let source = state.opts.displays.clone();
    Ok(tokio::task::spawn_blocking(move || source.displays())
        .await
        .map_err(|e| ErrorReply::new("internal", e.to_string()))??)
}

/// What to record, resolved against the monitor layout.
#[cfg(target_os = "linux")]
struct Plan {
    /// Restore-token key: a display name, or [`ANY_DISPLAY`].
    key: String,
    /// The monitor the stream must show, if one was asked for.
    expected: Option<(String, Rect)>,
    crop: Option<Crop>,
    /// For the indicator.
    target: String,
}

#[cfg(target_os = "linux")]
async fn plan(args: &RecordArgs, state: &State) -> Result<Plan, ErrorReply> {
    let target = describe_target(args.display.as_deref(), args.region.as_ref(), true);
    let any = Plan { key: ANY_DISPLAY.into(), expected: None, crop: None, target };
    if args.display.is_none() && args.region.is_none() {
        return Ok(any);
    }
    Ok(match find_display(args, &displays(state).await?)? {
        None => any,
        Some((d, crop)) => Plan { key: d.name.clone(), expected: Some((d.name, d.logical)), crop, ..any },
    })
}

/// What to record, resolved against the monitor layout.
#[cfg(windows)]
struct Plan {
    display: Display,
    crop: Option<Crop>,
    /// For the indicator.
    target: String,
}

/// Windows has no dialog to choose a monitor in. Without a display or a region
/// it is the main one, which comes first in the list (D125).
#[cfg(windows)]
async fn plan(args: &RecordArgs, state: &State) -> Result<Plan, ErrorReply> {
    let displays = displays(state).await?;
    let found = find_display(args, &displays)?.or_else(|| Some((displays.first()?.clone(), None)));
    let (display, crop) = found.ok_or_else(|| ErrorReply::new("no_display", "there is no display"))?;
    let named = args.region.is_none().then_some(display.name.as_str());
    let target = describe_target(named, args.region.as_ref(), true);
    Ok(Plan { display, crop, target })
}

/// What stays open while a recording runs.
#[cfg(target_os = "linux")]
struct Share {
    session: screencast::Session,
    _desktop: Desktop,
}

#[cfg(target_os = "linux")]
impl Share {
    /// Returns when the portal ends the session.
    async fn closed(&mut self) {
        self.session.closed().await;
        tracing::info!("the portal closed the screencast session");
    }

    async fn close(self) {
        self.session.close().await;
    }
}

#[cfg(target_os = "linux")]
async fn open(plan: &Plan, state: &State) -> Result<(Share, Source), ErrorReply> {
    let opts = &state.opts;
    let tokens = opts.restore_tokens.as_ref().map(|p| TokenStore::new(p.clone()));
    let restore = tokens.as_ref().and_then(|t| t.get(&plan.key));
    let desktop = connect_desktop(opts.bus_address.as_deref()).await?;
    let timeouts = Timeouts { request: opts.portal_timeout, picker: opts.picker_timeout };
    let started = screencast::start(desktop.bus(), restore.as_deref(), timeouts).await?;
    // Private mode may have come on while the picker was open.
    if state.private_mode() {
        started.session.close().await;
        return Err(crate::consent::private_mode_error());
    }

    if let Some((name, _)) = &plan.expected
        && (started.stream.position.is_none() || started.stream.size.is_none())
    {
        started.session.close().await;
        return Err(ErrorReply::new(
            "source_unverified",
            format!("the portal did not report the position and size needed to verify display {name}"),
        ));
    }
    if let Some((name, rect)) = &plan.expected
        && !started.stream.matches(rect)
    {
        started.session.close().await;
        if let Some(t) = &tokens {
            t.set(&plan.key, None);
        }
        return Err(ErrorReply::new(
            "wrong_source",
            format!(
                "the portal shared a different monitor than {name}; choose {name} in the dialog and try again"
            ),
        ));
    }
    if let (Some(t), Some(token)) = (&tokens, &started.restore_token) {
        t.set(&plan.key, Some(token));
    }

    let fd = match started.session.open_pipewire_remote(opts.portal_timeout).await {
        Ok(fd) => fd,
        Err(e) => {
            started.session.close().await;
            return Err(e.into());
        }
    };
    let source = match opts.video_source {
        VideoSource::Screen => Source::PipeWire { fd, node_id: started.stream.node_id },
        VideoSource::TestPattern { num_buffers } => {
            let (w, h) = started.stream.size.unwrap_or((640, 480));
            Source::TestPattern { width: w.max(2) as u32, height: h.max(2) as u32, num_buffers }
        }
    };
    Ok((Share { session: started.session, _desktop: desktop }, source))
}

/// What stays open while a recording runs: nothing, on Windows.
#[cfg(windows)]
struct Share;

#[cfg(windows)]
impl Share {
    async fn closed(&mut self) {
        std::future::pending().await
    }

    async fn close(self) {}
}

#[cfg(windows)]
async fn open(plan: &Plan, state: &State) -> Result<(Share, Source), ErrorReply> {
    // Private mode may have come on while this request waited.
    if state.private_mode() {
        return Err(crate::consent::private_mode_error());
    }
    let Display { name, logical, scale } = &plan.display;
    let source = match state.opts.video_source {
        VideoSource::Screen => Source::Screen { display: name.clone() },
        VideoSource::TestPattern { num_buffers } => {
            let pixels = |side: u32| (f64::from(side) * scale).round() as u32;
            Source::TestPattern { width: pixels(logical.width), height: pixels(logical.height), num_buffers }
        }
    };
    Ok((Share, source))
}

#[cfg(any(target_os = "linux", windows))]
pub(crate) fn validate_args(args: &RecordArgs) -> Result<(), ErrorReply> {
    if args.display.is_some() && args.region.is_some() {
        return Err(invalid("pass either a display or a region, not both"));
    }
    if let Some(dir) = &args.dir
        && !dir.is_absolute()
    {
        return Err(invalid("dir must be an absolute path"));
    }
    if let Some(fps) = args.fps {
        pinakin_core::config::check_fps(fps).map_err(invalid)?;
    }
    if let Some(region) = args.region
        && (region.width < MIN_REGION || region.height < MIN_REGION)
    {
        return Err(ErrorReply::new(
            "invalid_region",
            format!(
                "invalid region: {region} is too small to record; use at least {MIN_REGION}x{MIN_REGION}"
            ),
        ));
    }
    Ok(())
}

impl Recordings {
    pub(crate) fn status(&self) -> Vec<ActiveRecording> {
        let info = self.info.lock().unwrap();
        info.iter()
            .map(|i| ActiveRecording {
                id: i.id.clone(),
                path: i.path.clone(),
                fps: i.fps,
                elapsed_secs: i.started.elapsed().as_secs_f64(),
            })
            .collect()
    }

    /// The recording in progress, as the indicator shows it.
    pub(crate) fn activity(&self) -> Option<Activity> {
        self.info.lock().unwrap().as_ref().map(|i| i.activity.clone())
    }

    /// Fails with `unsupported_platform`: there is no recorder here yet.
    #[cfg(not(any(target_os = "linux", windows)))]
    pub(crate) async fn start(
        &self,
        args: RecordArgs,
        client: &Client,
        state: &State,
    ) -> Result<ActiveRecording, ErrorReply> {
        let _ = (args, client, state);
        Err(pinakin_core::Error::Unsupported("recording the screen").into())
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(crate) async fn start(
        &self,
        args: RecordArgs,
        client: &Client,
        state: &State,
    ) -> Result<ActiveRecording, ErrorReply> {
        validate_args(&args)?;
        let config = Config::load(&state.opts.config_path)?;
        let fps = args.fps.unwrap_or(config.recording.fps);
        let dir = args.dir.clone().unwrap_or(config.output.video_dir);
        let plan = plan(&args, state).await?;

        let mut slot = self.slot.lock().await;
        if let Some(active) = slot.take() {
            if !active.task.is_finished() {
                let id = active.id.clone();
                *slot = Some(active);
                return Err(ErrorReply::new(
                    "already_recording",
                    format!("recording {id} is already running"),
                ));
            }
            match active.task.await {
                Ok(Ok(saved)) => tracing::info!(path = %saved.path.display(), "earlier recording had ended"),
                Ok(Err(e)) => tracing::warn!(code = %e.code, "earlier recording had failed"),
                Err(e) => tracing::warn!(error = %e, "earlier recording task failed"),
            }
        }

        let (mut share, source) = open(&plan, state).await?;
        let path = match paths::create_unique_file(&dir, &Local::now(), "mp4") {
            Ok((path, _file)) => path,
            Err(e) => {
                share.close().await;
                return Err(e.into());
            }
        };
        let record = RecordOptions { path: path.clone(), fps, crop: plan.crop, source };
        let recorder = match tokio::task::spawn_blocking(move || Recorder::start(record)).await {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => {
                share.close().await;
                let _ = std::fs::remove_file(&path);
                return Err(e.into());
            }
            Err(e) => {
                share.close().await;
                let _ = std::fs::remove_file(&path);
                return Err(ErrorReply::new("internal", e.to_string()));
            }
        };

        let id = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let activity =
            Activity { kind: ActivityKind::Recording, client: client.clone(), target: plan.target };
        *self.info.lock().unwrap() =
            Some(Info { id: id.clone(), path: path.clone(), fps, started: Instant::now(), activity });

        let (stop_tx, stop_rx) = oneshot::channel::<()>();
        let info = self.info.clone();
        let task_id = id.clone();
        let task = tokio::spawn(async move {
            let stop = async {
                tokio::select! {
                    _ = stop_rx => {}
                    () = share.closed() => {}
                }
            };
            let result = recorder.run(stop).await;
            share.close().await;
            info.lock().unwrap().take();
            result
                .map(|f| SavedRecording {
                    id: task_id,
                    path: f.path,
                    duration_secs: f.duration_secs,
                    size_bytes: f.size_bytes,
                })
                .map_err(ErrorReply::from)
        });
        *slot = Some(Active { id: id.clone(), stop: Some(stop_tx), task });

        Ok(ActiveRecording { id, path, fps, elapsed_secs: 0.0 })
    }

    pub(crate) async fn stop(&self, args: StopArgs) -> Result<SavedRecording, ErrorReply> {
        let mut slot = self.slot.lock().await;
        let Some(mut active) = slot.take() else {
            return Err(ErrorReply::new("not_recording", "no recording is running"));
        };
        if let Some(id) = &args.id
            && *id != active.id
        {
            let current = active.id.clone();
            *slot = Some(active);
            return Err(ErrorReply::new(
                "unknown_recording",
                format!("no recording with id {id:?}; the active one is {current:?}"),
            ));
        }
        if let Some(stop) = active.stop.take() {
            let _ = stop.send(());
        }
        active.task.await.map_err(|e| ErrorReply::new("internal", format!("recording task failed: {e}")))?
    }

    /// Stops and finishes any recording, for daemon shutdown.
    pub(crate) async fn shutdown(&self) {
        match self.stop(StopArgs::default()).await {
            Ok(saved) => tracing::info!(path = %saved.path.display(), "recording finished at shutdown"),
            Err(e) if e.code == "not_recording" => {}
            Err(e) => tracing::warn!(code = %e.code, message = %e.message, "recording failed at shutdown"),
        }
    }
}
