//! The daemon: a Unix socket server (a named pipe on Windows) that owns all
//! portal access.

use std::fs::{self, File};
use std::future::Future;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use pinakin_core::geometry::resolve_target;
use pinakin_core::screenshot::PORTAL_TIMEOUT;
use pinakin_core::{Config, Desktop, Display, ShotOptions, Target, take_screenshot};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;

use crate::approval::Approvals;
use crate::audit::{self, AuditLog};
use crate::protocol::{
    Activity, ActivityKind, Client, Envelope, ErrorReply, MAX_REQUEST_BYTES, PrivateArgs, PrivateState,
    Reply, Request, Response, ScreenshotArgs, Status, StopArgs, describe_target,
};
use crate::recording::{Recordings, VideoSource};
use crate::transport::{self, Listener, ServerStream};
use crate::{consent, library, select};

/// Source of the monitor layout. Real daemons ask the system; tests use a fixed list.
pub trait DisplaySource: Send + Sync + 'static {
    fn displays(&self) -> pinakin_core::Result<Vec<Display>>;
}

/// Reads the layout on every call, from the Wayland compositor or from Windows.
pub struct SystemDisplays;

impl DisplaySource for SystemDisplays {
    fn displays(&self) -> pinakin_core::Result<Vec<Display>> {
        pinakin_core::displays::query()
    }
}

impl DisplaySource for Vec<Display> {
    fn displays(&self) -> pinakin_core::Result<Vec<Display>> {
        Ok(self.clone())
    }
}

/// Daemon settings.
pub struct Options {
    /// Directory for the socket, lock file and PID file, e.g. `$XDG_RUNTIME_DIR/pinakin`.
    pub runtime_dir: PathBuf,
    pub config_path: PathBuf,
    /// D-Bus address for portal calls on Linux; `None` means the session bus.
    pub bus_address: Option<String>,
    pub portal_timeout: Duration,
    /// Timeout for the ScreenCast picker step (O6).
    pub picker_timeout: Duration,
    pub displays: Arc<dyn DisplaySource>,
    /// Where recordings get their frames.
    pub video_source: VideoSource,
    /// File for ScreenCast restore tokens; `None` keeps none.
    pub restore_tokens: Option<PathBuf>,
    /// The audit log; `None` keeps none.
    pub audit_log: Option<PathBuf>,
    /// Agents allowed under `ask-once`; `None` remembers none.
    pub approvals: Option<PathBuf>,
    /// How long an approval prompt waits for the user.
    pub approval_timeout: Duration,
    /// How long a frozen frame for a selection lives unsaved (D98).
    pub frozen_ttl: Duration,
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("{}", crate::NO_RUNTIME_DIR)]
    NoRuntimeDir,
    #[error("no config directory (HOME and XDG_CONFIG_HOME are unset)")]
    NoConfigDir,
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: io::Error,
    },
}

fn io_err(context: impl Into<String>) -> impl FnOnce(io::Error) -> StartError {
    let context = context.into();
    move |source| StartError::Io { context, source }
}

impl Options {
    /// Settings for a real daemon, from the environment.
    pub fn from_env() -> Result<Options, StartError> {
        Ok(Options {
            runtime_dir: crate::runtime_dir().ok_or(StartError::NoRuntimeDir)?,
            config_path: Config::default_path().ok_or(StartError::NoConfigDir)?,
            bus_address: None,
            portal_timeout: PORTAL_TIMEOUT,
            #[cfg(target_os = "linux")]
            picker_timeout: pinakin_core::screencast::PICKER_TIMEOUT,
            // Recording is Linux-only for now (D113), so nothing opens a picker.
            #[cfg(not(target_os = "linux"))]
            picker_timeout: PORTAL_TIMEOUT,
            displays: Arc::new(SystemDisplays),
            video_source: VideoSource::PipeWire,
            #[cfg(target_os = "linux")]
            restore_tokens: pinakin_core::screencast::TokenStore::default_path(),
            #[cfg(not(target_os = "linux"))]
            restore_tokens: None,
            audit_log: AuditLog::default_path(),
            approvals: Approvals::default_path(),
            approval_timeout: crate::approval::APPROVAL_TIMEOUT,
            frozen_ttl: Duration::from_secs(crate::protocol::FROZEN_TTL_SECS),
        })
    }
}

pub enum Started {
    Ready(Daemon),
    /// Another daemon holds the lock for this runtime directory.
    AlreadyRunning,
}

struct PidFile {
    path: PathBuf,
}

impl PidFile {
    /// Atomically writes the current process's PID to `path`.
    /// Must only be called while holding the daemon's singleton lock.
    fn write(path: PathBuf) -> io::Result<Self> {
        let tmp = path.with_extension("pid.tmp");
        let write = (|| {
            let mut file = File::options().create(true).truncate(true).write(true).open(&tmp)?;
            writeln!(file, "{}", std::process::id())?;
            drop(file);
            fs::rename(&tmp, &path)
        })();
        if let Err(e) = write {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        Ok(PidFile { path })
    }
}

impl Drop for PidFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub struct Daemon {
    listener: Listener,
    socket_path: PathBuf,
    state: Arc<State>,
    // Dropped before `_lock` so `daemon.pid` is removed while the lock is held.
    _pid_file: PidFile,
    _lock: File,
}

pub(crate) struct State {
    pub(crate) opts: Options,
    started: Instant,
    /// Portal captures run one at a time.
    pub(crate) capture_lock: Mutex<()>,
    pub(crate) pending: AtomicUsize,
    pub(crate) recordings: Recordings,
    private: AtomicBool,
    pub(crate) approvals: Approvals,
    audit: AuditLog,
    /// Screenshots being taken, for the indicator.
    shots: StdMutex<Vec<(u64, Activity)>>,
    next_shot: AtomicU64,
    /// The frozen frame of a selection in progress (D98).
    pub(crate) frozen: select::Slot,
    pub(crate) next_frozen: AtomicU64,
}

impl State {
    pub(crate) fn private_mode(&self) -> bool {
        self.private.load(Ordering::SeqCst)
    }
}

/// Takes the single-instance lock and binds the socket. Must be called inside
/// a Tokio runtime.
pub fn bind(opts: Options) -> Result<Started, StartError> {
    let dir = &opts.runtime_dir;
    pinakin_core::private::create_dir_secured(dir).map_err(io_err(format!("creating {}", dir.display())))?;

    let lock_path = dir.join("daemon.lock");
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(io_err(format!("opening {}", lock_path.display())))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Ok(Started::AlreadyRunning),
        Err(fs::TryLockError::Error(e)) => {
            return Err(io_err(format!("locking {}", lock_path.display()))(e));
        }
    }

    // Holding the lock means any socket file left here is stale.
    let socket_path = crate::socket_path(dir);
    let listener = transport::bind(&socket_path)
        .map_err(|(doing, e)| io_err(format!("{doing} {}", socket_path.display()))(e))?;

    // Store the PID in a separate file because Windows' mandatory lock blocks
    // reads of `daemon.lock` while the daemon is running.
    let pid_path = dir.join("daemon.pid");
    let pid_file = match PidFile::write(pid_path.clone()) {
        Ok(file) => file,
        Err(e) => {
            listener.close();
            return Err(io_err(format!("writing {}", pid_path.display()))(e));
        }
    };

    // Frames for selections don't outlive the daemon that took them.
    select::sweep(dir);

    // The config's private_mode is the state at start (5.5).
    let private = match Config::load(&opts.config_path) {
        Ok(c) => c.privacy.private_mode,
        Err(e) => {
            tracing::warn!(error = %e, "config is invalid; private mode starts off");
            false
        }
    };
    tracing::info!(socket = %socket_path.display(), private, "daemon listening");
    Ok(Started::Ready(Daemon {
        listener,
        socket_path,
        state: Arc::new(State {
            approvals: Approvals::new(opts.approvals.clone(), opts.approval_timeout),
            audit: AuditLog::new(opts.audit_log.clone()),
            opts,
            started: Instant::now(),
            capture_lock: Mutex::new(()),
            pending: AtomicUsize::new(0),
            recordings: Recordings::default(),
            private: AtomicBool::new(private),
            shots: StdMutex::new(Vec::new()),
            next_shot: AtomicU64::new(0),
            frozen: Arc::default(),
            next_frozen: AtomicU64::new(0),
        }),
        _pid_file: pid_file,
        _lock: lock,
    }))
}

impl Daemon {
    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Serves clients until `shutdown` completes, then finishes any
    /// recording and removes the socket.
    pub async fn run(mut self, shutdown: impl Future<Output = ()>) {
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                () = &mut shutdown => break,
                accepted = self.listener.accept() => match accepted {
                    Ok(stream) => {
                        let state = self.state.clone();
                        tokio::spawn(async move { serve(stream, &state).await });
                    }
                    Err(e) => tracing::warn!(error = %e, "accept failed"),
                },
            }
        }
        self.state.recordings.shutdown().await;
        select::drop_frame(&self.state.frozen);
        self.listener.close();
        tracing::info!("daemon stopped");
    }
}

/// Reads one request, a JSON line of up to [`MAX_REQUEST_BYTES`]. The inner
/// error is the answer to a line that isn't one. Everything a client sends
/// goes through here first, so this is what `fuzz/` feeds with random bytes.
pub async fn read_request(stream: impl AsyncRead + Unpin) -> io::Result<Result<Envelope, ErrorReply>> {
    let mut line = String::new();
    BufReader::new(stream.take(MAX_REQUEST_BYTES)).read_line(&mut line).await?;
    if !line.ends_with('\n') {
        return Ok(Err(ErrorReply::new("invalid_request", "request must be one JSON line under 64 KiB")));
    }
    Ok(serde_json::from_str(&line).map_err(|e| ErrorReply::new("invalid_request", e.to_string())))
}

async fn serve(stream: ServerStream, state: &State) {
    let (read, mut write) = tokio::io::split(stream);
    let response = match read_request(read).await {
        Ok(Ok(envelope)) => handle(envelope, state).await,
        Ok(Err(refused)) => Response::Error(refused),
        Err(e) => {
            tracing::debug!(error = %e, "reading request failed");
            return;
        }
    };
    let mut out = serde_json::to_vec(&response).expect("responses always serialize");
    out.push(b'\n');
    if let Err(e) = write.write_all(&out).await {
        tracing::debug!(error = %e, "client went away before the reply");
    }
}

async fn handle(envelope: Envelope, state: &State) -> Response {
    let Envelope { client, request } = envelope;
    let audited = audit::is_audited(&client, &request).then(|| request.clone());
    let result = match consent::check(&client, &request, state).await {
        Ok(()) => dispatch(&client, request, state).await,
        Err(e) => Err(e),
    };
    if let Some(request) = audited {
        let keep_days = Config::load(&state.opts.config_path)
            .map(|c| c.privacy.audit_log_days)
            .unwrap_or_else(|_| pinakin_core::config::Privacy::default().audit_log_days);
        let entry = audit::Entry::new(chrono::Local::now(), &client, &request, &result);
        state.audit.record(entry, keep_days).await;
    }
    match result {
        Ok(reply) => Response::Ok(reply),
        Err(e) => {
            tracing::info!(code = %e.code, message = %e.message, client = %client.name, "request failed");
            Response::Error(e)
        }
    }
}

async fn dispatch(client: &Client, request: Request, state: &State) -> Result<Reply, ErrorReply> {
    match request {
        Request::Status => Ok(Reply::Status(status(state))),
        Request::Screenshot(args) => screenshot(args, client, state).await.map(Reply::Screenshot),
        Request::RecordStart(args) => {
            state.recordings.start(args, client, state).await.map(Reply::RecordingStarted)
        }
        Request::RecordStop(args) => state.recordings.stop(args).await.map(Reply::RecordingSaved),
        Request::ListDisplays => library::displays(state).await.map(Reply::Displays),
        Request::ListCaptures(args) => library::list_captures(args, state).await.map(Reply::Captures),
        Request::ExtractFrames(args) => library::extract_frames(args, state).await.map(Reply::Frames),
        Request::SetPrivateMode(args) => Ok(Reply::PrivateMode(set_private(args, state).await)),
        Request::SelectFreeze => select::freeze(client, state).await.map(Reply::Frozen),
        Request::SelectSave(args) => select::save(args, client, state).await.map(Reply::Screenshot),
        Request::SelectDiscard(args) => Ok(Reply::Discarded { removed: select::discard(&args, state) }),
    }
}

/// Switches private mode. Switching it on stops any recording first.
async fn set_private(args: PrivateArgs, state: &State) -> PrivateState {
    let on = match args.on {
        Some(on) => {
            state.private.store(on, Ordering::SeqCst);
            on
        }
        None => !state.private.fetch_xor(true, Ordering::SeqCst),
    };
    tracing::info!(on, "private mode switched");
    if on && select::drop_frame(&state.frozen) {
        tracing::info!("private mode dropped the frozen frame of a selection");
    }
    let stopped = if on {
        match state.recordings.stop(StopArgs::default()).await {
            Ok(saved) => Some(saved),
            Err(e) if e.code == "not_recording" => None,
            Err(e) => {
                tracing::warn!(code = %e.code, "the recording failed as private mode stopped it");
                None
            }
        }
    } else {
        None
    };
    PrivateState { on, stopped }
}

fn status(state: &State) -> Status {
    let mut active: Vec<Activity> = state.shots.lock().unwrap().iter().map(|(_, a)| a.clone()).collect();
    active.extend(state.recordings.activity());
    Status {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        pid: std::process::id(),
        uptime_secs: state.started.elapsed().as_secs(),
        captures_pending: state.pending.load(Ordering::SeqCst),
        recordings: state.recordings.status(),
        private_mode: state.private_mode(),
        active,
    }
}

/// Lists a screenshot in `status` while it is being taken.
pub(crate) struct Shooting<'a> {
    state: &'a State,
    id: u64,
}

impl<'a> Shooting<'a> {
    pub(crate) fn new(state: &'a State, activity: Activity) -> Self {
        let id = state.next_shot.fetch_add(1, Ordering::SeqCst);
        state.shots.lock().unwrap().push((id, activity));
        Shooting { state, id }
    }
}

impl Drop for Shooting<'_> {
    fn drop(&mut self) {
        self.state.shots.lock().unwrap().retain(|(id, _)| *id != self.id);
    }
}

pub(crate) struct Pending<'a>(&'a AtomicUsize);

impl<'a> Pending<'a> {
    pub(crate) fn new(counter: &'a AtomicUsize) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        Pending(counter)
    }
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(crate) fn validate_screenshot_args(args: &ScreenshotArgs) -> Result<(), ErrorReply> {
    if args.display.is_some() && args.region.is_some() {
        return Err(ErrorReply::new("invalid_request", "pass either a display or a region, not both"));
    }
    if let Some(dir) = &args.dir
        && !dir.is_absolute()
    {
        return Err(ErrorReply::new("invalid_request", "dir must be an absolute path"));
    }
    Ok(())
}

async fn screenshot(
    args: ScreenshotArgs,
    client: &Client,
    state: &State,
) -> Result<pinakin_core::Capture, ErrorReply> {
    let _pending = Pending::new(&state.pending);
    let opts = &state.opts;
    let activity = Activity {
        kind: ActivityKind::Screenshot,
        client: client.clone(),
        target: describe_target(args.display.as_deref(), args.region.as_ref(), false),
    };

    validate_screenshot_args(&args)?;
    let target = match (args.display, args.region) {
        (Some(_), Some(_)) => unreachable!("validated above"),
        (Some(name), None) => Target::Display(name),
        (None, Some(rect)) => Target::Region(rect),
        (None, None) => Target::Full,
    };

    // Read on every request, so edits take effect without a restart (5.5).
    let config = Config::load(&opts.config_path)?;

    let crop = if target == Target::Full {
        None
    } else {
        let source = opts.displays.clone();
        let displays = tokio::task::spawn_blocking(move || source.displays())
            .await
            .map_err(|e| ErrorReply::new("internal", e.to_string()))??;
        resolve_target(&target, &displays)?
    };

    let shot = ShotOptions {
        dir: args.dir.unwrap_or(config.output.screenshot_dir),
        format: args.format.unwrap_or(config.output.screenshot_format),
        crop,
        timeout: opts.portal_timeout,
    };

    let _turn = state.capture_lock.lock().await;
    // Private mode may have come on while this request waited.
    if state.private_mode() {
        return Err(consent::private_mode_error());
    }
    let _shooting = Shooting::new(state, activity);
    let desktop = connect_desktop(opts.bus_address.as_deref()).await?;
    let capture = take_screenshot(&desktop, &shot).await?;
    if state.private_mode() {
        let _ = fs::remove_file(&capture.path);
        return Err(consent::private_mode_error());
    }
    tracing::info!(path = %capture.path.display(), client = %client.name, "screenshot saved");
    Ok(capture)
}

/// Connects to the desktop session, or on Linux to the bus at `address`.
pub(crate) async fn connect_desktop(address: Option<&str>) -> Result<Desktop, ErrorReply> {
    Ok(Desktop::connect(address).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pid_file_replaces_stale_content_and_cleans_up_on_drop() {
        let tmp = tempfile::tempdir().unwrap();
        let pid_path = tmp.path().join("daemon.pid");
        let tmp_path = pid_path.with_extension("pid.tmp");
        fs::write(&pid_path, "999999\n").unwrap();

        let guard = PidFile::write(pid_path.clone()).unwrap();
        assert_eq!(fs::read_to_string(&pid_path).unwrap(), format!("{}\n", std::process::id()));
        assert!(!tmp_path.exists(), "temp file should be renamed into place");

        drop(guard);
        assert!(!pid_path.exists(), "daemon.pid should be removed on drop");
    }

    #[test]
    fn pid_file_write_failure_removes_temp_file() {
        let tmp = tempfile::tempdir().unwrap();
        let pid_path = tmp.path().join("daemon.pid");
        let tmp_path = pid_path.with_extension("pid.tmp");
        // A directory at the target path makes renaming over it fail.
        fs::create_dir(&pid_path).unwrap();

        let err = PidFile::write(pid_path.clone()).err().expect("rename over a directory should fail");
        assert!(!err.to_string().is_empty());
        assert!(!tmp_path.exists(), "temp file should be removed after failure");
        assert!(pid_path.is_dir(), "target path should remain intact");
    }
}
