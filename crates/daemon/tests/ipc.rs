//! The daemon over its real channel, on every system: a Unix socket, or a
//! named pipe on Windows (D113). Nothing here needs a portal, so CI runs it
//! on Windows and macOS too. Windows takes real screenshots here (D126), shows
//! real approval prompts (D127), and records a test pattern (D130) and reads it
//! back (D131); what a system can't capture answers `unsupported_platform`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pinakin_core::{Display, Rect};
use pinakin_daemon::client::{self, ClientError};
use pinakin_daemon::protocol::{Client, ListArgs, MAX_PRIVATE_SECS, PrivateArgs, Reply, Request, Response};
#[cfg(not(target_os = "linux"))]
use pinakin_daemon::protocol::{RecordArgs, ScreenshotArgs};
use pinakin_daemon::recording::VideoSource;
use pinakin_daemon::server::{self, Daemon, Options, Started};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const TIMEOUT: Duration = Duration::from_secs(5);
const SHOT: &str = "pinakin-2026-12-25_10-00-00.png";

/// Options for a daemon in `dir`. `bus_address` stays `None`: nothing here
/// may reach a real portal, so these tests never ask for a capture on Linux.
fn options(dir: &Path) -> Options {
    let config = dir.join("config.toml");
    // TOML literal strings, so Windows backslashes stay as they are.
    let text = format!(
        "[output]\nscreenshot_dir = '{}'\nvideo_dir = '{}'\n",
        dir.join("shots").display(),
        dir.join("videos").display()
    );
    std::fs::write(&config, text).unwrap();
    Options {
        runtime_dir: dir.join("run"),
        config_path: config,
        bus_address: None,
        portal_timeout: TIMEOUT,
        picker_timeout: TIMEOUT,
        displays: Arc::new(vec![Display {
            name: "DP-1".into(),
            logical: Rect { x: 0, y: 0, width: 1920, height: 1080 },
            scale: 1.0,
        }]),
        video_source: VideoSource::TestPattern { num_buffers: None },
        restore_tokens: None,
        audit_log: None,
        approvals: None,
        approval_timeout: TIMEOUT,
        frozen_ttl: Duration::from_secs(300),
    }
}

fn ready(opts: Options) -> Daemon {
    match server::bind(opts).unwrap() {
        Started::Ready(daemon) => daemon,
        Started::AlreadyRunning => panic!("no other daemon holds this folder's lock"),
    }
}

/// Runs `daemon` until the sender is used or dropped.
fn serve(daemon: Daemon) -> (PathBuf, oneshot::Sender<()>, JoinHandle<()>) {
    let socket = daemon.socket_path().to_owned();
    let (stop, stopped) = oneshot::channel::<()>();
    let task = tokio::spawn(daemon.run(async {
        let _ = stopped.await;
    }));
    (socket, stop, task)
}

async fn ok(socket: &Path, request: Request) -> Reply {
    match client::call(socket, &request).await.unwrap() {
        Response::Ok(reply) => reply,
        Response::Error(e) => panic!("{request:?} failed: {} ({})", e.message, e.code),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_daemon_answers_over_its_channel() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("shots")).unwrap();
    image::RgbImage::new(4, 3).save(tmp.path().join("shots").join(SHOT)).unwrap();

    let daemon = ready(options(tmp.path()));
    assert_eq!(daemon.socket_path(), pinakin_daemon::socket_path(&tmp.path().join("run")));
    let (socket, stop, task) = serve(daemon);

    let Reply::Status(status) = ok(&socket, Request::Status).await else { panic!("not a status") };
    assert_eq!(status.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(status.pid, std::process::id());
    assert!(!status.private_mode);

    // Clients at once: on Windows each needs its own pipe instance.
    let calls: Vec<_> = (0..8)
        .map(|_| {
            let socket = socket.clone();
            tokio::spawn(async move { client::call(&socket, &Request::Status).await })
        })
        .collect();
    for call in calls {
        assert!(matches!(call.await.unwrap().unwrap(), Response::Ok(Reply::Status(_))));
    }

    let Reply::Displays(list) = ok(&socket, Request::ListDisplays).await else { panic!("not displays") };
    assert_eq!(list.displays.len(), 1);
    assert_eq!(list.displays[0].name, "DP-1");

    let Reply::Captures(list) = ok(&socket, Request::ListCaptures(ListArgs::default())).await else {
        panic!("not captures")
    };
    assert_eq!(list.captures.len(), 1);
    assert_eq!(list.captures[0].path, tmp.path().join("shots").join(SHOT));
    assert_eq!((list.captures[0].width, list.captures[0].height), (Some(4), Some(3)));

    // A second daemon for the same folder leaves the first alone.
    assert!(matches!(server::bind(options(tmp.path())).unwrap(), Started::AlreadyRunning));
    ok(&socket, Request::Status).await;

    let Reply::PrivateMode(state) =
        ok(&socket, Request::SetPrivateMode(PrivateArgs { on: Some(true), for_secs: None })).await
    else {
        panic!("not private mode")
    };
    assert!(state.on);
    let Reply::Status(status) = ok(&socket, Request::Status).await else { panic!("not a status") };
    assert!(status.private_mode);

    stop.send(()).unwrap();
    task.await.unwrap();
    let gone = client::call(&socket, &Request::Status).await.unwrap_err();
    assert!(matches!(gone, ClientError::NotRunning), "{gone:?}");

    // The lock and the channel are free again for the next daemon. On
    // Windows a reply still being flushed keeps its pipe instance, and so
    // the pipe name, for a moment: allow for that.
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    let daemon = loop {
        match server::bind(options(tmp.path())) {
            Ok(Started::Ready(daemon)) => break daemon,
            Ok(Started::AlreadyRunning) => panic!("the stopped daemon still holds the lock"),
            Err(e) if std::time::Instant::now() < deadline => {
                eprintln!("restart: {e}; trying again");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(e) => panic!("the daemon could not start again: {e}"),
        }
    };
    let (socket, stop, task) = serve(daemon);
    ok(&socket, Request::Status).await;
    stop.send(()).unwrap();
    task.await.unwrap();
}

/// Someone else's pipe: nothing is sent, and no daemon is started (D146).
#[cfg(windows)]
#[tokio::test]
async fn a_pipe_of_another_user_is_refused() {
    use tokio::net::windows::named_pipe::ServerOptions;

    // The Service Control Manager serves this one as LocalSystem, on every
    // Windows. Opening and closing it is harmless.
    let system = PathBuf::from(r"\\.\pipe\ntsvcs");
    // This one can't be opened for writing, like another user's pipe with
    // default permissions.
    let tmp = tempfile::tempdir().unwrap();
    let closed = pinakin_daemon::socket_path(tmp.path());
    let _server = ServerOptions::new().access_inbound(false).create(&closed).unwrap();

    for pipe in [system, closed] {
        let spawn = || panic!("started a daemon for {}", pipe.display());
        let e = client::call_or_start(&pipe, &Request::Status, spawn, TIMEOUT).await.unwrap_err();
        assert!(matches!(e, ClientError::Untrusted(_)), "{}: {e:?}", pipe.display());
        assert_eq!(e.code(), "daemon_untrusted");
    }
}

/// Takes real pictures of the machine that runs this. They go into the
/// test's own folder and are deleted with it.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn windows_takes_screenshots_unless_private_mode_is_on() {
    use pinakin_daemon::protocol::SelectDiscardArgs;

    let tmp = tempfile::tempdir().unwrap();
    let shots = tmp.path().join("shots");
    let (socket, stop, task) = serve(ready(options(tmp.path())));
    let shot = Request::Screenshot(ScreenshotArgs::default());

    ok(&socket, Request::SetPrivateMode(PrivateArgs { on: Some(true), for_secs: None })).await;
    match client::call(&socket, &shot).await.unwrap() {
        Response::Error(e) => assert_eq!(e.code, "private_mode", "{}", e.message),
        Response::Ok(reply) => panic!("worked in private mode: {reply:?}"),
    }
    assert!(!shots.exists(), "private mode let a screenshot through");
    ok(&socket, Request::SetPrivateMode(PrivateArgs { on: Some(false), for_secs: None })).await;

    let saved = match client::call(&socket, &shot).await.unwrap() {
        Response::Ok(Reply::Screenshot(saved)) => saved,
        // The core tests are strict about this on a machine with a desktop.
        Response::Error(e) if e.code == "no_display" => return eprintln!("skipped: {}", e.message),
        other => panic!("{other:?}"),
    };
    assert_eq!(saved.path.parent(), Some(shots.as_path()));
    assert_eq!(image::image_dimensions(&saved.path).unwrap(), (saved.width, saved.height));
    assert_eq!(std::fs::read_dir(&shots).unwrap().count(), 1);

    // The frozen frame of a selection is the same picture. It stays in the
    // daemon's own folder and goes with the selection.
    let Reply::Frozen(frozen) = ok(&socket, Request::SelectFreeze).await else { panic!("not a frame") };
    assert!(frozen.path.starts_with(tmp.path().join("run")), "{}", frozen.path.display());
    assert_eq!((frozen.width, frozen.height), (saved.width, saved.height));
    ok(&socket, Request::SelectDiscard(SelectDiscardArgs { id: frozen.id })).await;
    assert!(!frozen.path.exists(), "the frame outlived the selection");

    stop.send(()).unwrap();
    task.await.unwrap();
}

/// Shows real prompts for a moment. Nobody answers them, so the agent gets
/// nothing, and the prompts are taken back (D127).
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn windows_asks_before_an_agent_captures() {
    use pinakin_daemon::protocol::{Client, FramesArgs};
    use windows::UI::Notifications::ToastNotificationManager;
    use windows::core::h;

    let key = r"HKCU\Software\Classes\AppUserModelId\io.github.youngoat911.pinakin";
    let reg = |args: &[&str]| std::process::Command::new("reg").args(args).output().unwrap().status.success();
    let named = reg(&["query", key]);

    let tmp = tempfile::tempdir().unwrap();
    let mut opts = options(tmp.path());
    opts.approval_timeout = Duration::from_secs(1);
    let (socket, stop, task) = serve(ready(opts));
    let display = Some("DP-1".to_owned());
    // A region that is too small fails before anybody is asked.
    let small = Rect { x: 0, y: 0, width: 40, height: 40 };
    let bad = Request::RecordStart(RecordArgs { region: Some(small), ..Default::default() });
    let bad = client::call(&socket, &bad.by(Client::agent("claude-code", "x"))).await.unwrap();
    let mut replies = Vec::new();
    for request in [
        Request::Screenshot(ScreenshotArgs { display: display.clone(), ..Default::default() }),
        Request::RecordStart(RecordArgs { display, ..Default::default() }),
        Request::ExtractFrames(FramesArgs { path: "a.mp4".into(), timestamps: vec![0.0], max_edge: None }),
    ] {
        let request = request.by(Client::agent("claude-code", "x"));
        replies.push(client::call(&socket, &request).await.unwrap());
    }
    let shown = || {
        ToastNotificationManager::History()
            .and_then(|all| all.GetHistoryWithId(h!("io.github.youngoat911.pinakin"))?.Size())
    };
    // Windows may take a moment to clear it away.
    let deadline = std::time::Instant::now() + TIMEOUT;
    while shown().is_ok_and(|n| n > 0) && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let left = shown();
    stop.send(()).unwrap();
    task.await.unwrap();
    // The daemon wrote it, and this PC may have no other use for it.
    assert!(named || reg(&["delete", key, "/f"]), "{key} is still there");

    assert!(matches!(&bad, Response::Error(e) if e.code == "invalid_region"), "{bad:?}");
    let captures = ["shots", "videos"].map(|dir| tmp.path().join(dir));
    assert!(captures.iter().all(|dir| !dir.exists()), "an agent captured something");
    for reply in replies {
        let Response::Error(e) = reply else { panic!("an agent got in unasked: {reply:?}") };
        match e.code.as_str() {
            "approval_timeout" => {
                assert_eq!(left.as_ref().ok(), Some(&0), "a prompt is in the notification centre")
            }
            "approval_unavailable" => eprintln!("skipped, there can be no prompt here: {}", e.message),
            code => panic!("{code}: {}", e.message),
        }
    }
}

/// Records the test pattern, never the screen of the machine that runs this.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn windows_records_until_somebody_stops_it() {
    use pinakin_daemon::protocol::{FramesArgs, SavedRecording, StopArgs};

    let tmp = tempfile::tempdir().unwrap();
    let videos = tmp.path().join("videos");
    let (socket, stop, task) = serve(ready(options(tmp.path())));
    let record = async |args: RecordArgs| client::call(&socket, &Request::RecordStart(args)).await.unwrap();
    let started = |reply: Response| match reply {
        Response::Ok(Reply::RecordingStarted(r)) => r,
        other => panic!("{other:?}"),
    };
    let end = async |id: Option<String>| {
        client::call(&socket, &Request::RecordStop(StopArgs { id })).await.unwrap()
    };
    let code = |reply: Response| match reply {
        Response::Error(e) => e.code,
        Response::Ok(reply) => panic!("worked: {reply:?}"),
    };
    // Its index is the last thing that is written.
    let whole = |path: &Path| std::fs::read(path).unwrap().windows(4).any(|kind| kind == b"mfra");
    let check = |saved: &SavedRecording, at_least: f64| {
        assert!((at_least..at_least + 5.0).contains(&saved.duration_secs), "{saved:?}");
        assert_eq!(std::fs::metadata(&saved.path).unwrap().len(), saved.size_bytes);
        assert!(whole(&saved.path), "{} has no end", saved.path.display());
    };

    let first = match record(RecordArgs::default()).await {
        // The core tests are strict about this where there is one.
        Response::Error(e) if e.code == "encoder_unavailable" => return eprintln!("skipped: {}", e.message),
        reply => started(reply),
    };
    assert_eq!((first.path.parent(), first.fps), (Some(videos.as_path()), 30));
    let Reply::Status(status) = ok(&socket, Request::Status).await else { panic!("not a status") };
    assert_eq!(status.recordings.len(), 1);
    assert_eq!((&status.recordings[0].id, &status.recordings[0].path), (&first.id, &first.path));
    // There is only this one, so it is the main one.
    assert_eq!(status.active[0].target, "display DP-1");

    assert_eq!(code(record(RecordArgs::default()).await), "already_recording");
    assert_eq!(code(end(Some("another".into())).await), "unknown_recording");
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let Response::Ok(Reply::RecordingSaved(saved)) = end(Some(first.id.clone())).await else {
        panic!("not saved")
    };
    assert_eq!((&saved.id, &saved.path), (&first.id, &first.path));
    // It ends with its last frame, and a busy machine can be late with that one.
    check(&saved, 0.5);
    assert_eq!(code(end(None).await), "not_recording");
    let Reply::Status(status) = ok(&socket, Request::Status).await else { panic!("not a status") };
    assert!(status.recordings.is_empty() && status.active.is_empty(), "{status:?}");

    // Its frames can be read back, and nothing outside of the folder.
    let frames = async |path: &Path, timestamps: &[f64]| {
        let args = FramesArgs { path: path.into(), timestamps: timestamps.into(), max_edge: Some(320) };
        client::call(&socket, &Request::ExtractFrames(args)).await.unwrap()
    };
    let list = match frames(&saved.path, &[0.5, 0.0, saved.duration_secs]).await {
        Response::Ok(Reply::Frames(list)) => list,
        other => panic!("{other:?} for {saved:?}"),
    };
    let read: Vec<_> = list.frames.iter().map(|f| (f.timestamp_secs, f.width.max(f.height))).collect();
    assert_eq!(read, [(0.5, 320), (0.0, 320), (saved.duration_secs, 320)]);
    assert_eq!(code(frames(&saved.path, &[0.0, 60.0]).await), "invalid_timestamp");
    let other = tmp.path().join("other.mp4");
    std::fs::copy(&saved.path, &other).unwrap();
    assert_eq!(code(frames(&other, &[0.0]).await), "path_not_allowed");

    let region = |x, y, width, height| Some(Rect { x, y, width, height });
    let display = || Some("DP-1".to_owned());
    for (args, want) in [
        (RecordArgs { region: region(0, 0, 40, 200), ..Default::default() }, "invalid_region"),
        (RecordArgs { region: region(1900, 0, 200, 200), ..Default::default() }, "invalid_region"),
        (RecordArgs { display: Some("DP-2".into()), ..Default::default() }, "no_display"),
        (
            RecordArgs { display: display(), region: region(0, 0, 90, 90), ..Default::default() },
            "invalid_request",
        ),
        (RecordArgs { fps: Some(121), ..Default::default() }, "invalid_request"),
        (RecordArgs { dir: Some("videos".into()), ..Default::default() }, "invalid_request"),
    ] {
        assert_eq!(code(record(args.clone()).await), want, "{args:?}");
    }
    assert_eq!(std::fs::read_dir(&videos).unwrap().count(), 1, "a refused recording left a file");

    // Private mode ends a recording, and lets no new one start.
    let args = RecordArgs { region: region(100, 100, 201, 121), fps: Some(10), ..Default::default() };
    let second = started(record(args.clone()).await);
    let Reply::Status(status) = ok(&socket, Request::Status).await else { panic!("not a status") };
    assert_eq!(status.active[0].target, "region 100,100 201x121");
    let on = Request::SetPrivateMode(PrivateArgs { on: Some(true), for_secs: None });
    let Reply::PrivateMode(state) = ok(&socket, on).await else { panic!("not private mode") };
    let saved = state.stopped.expect("private mode stops it");
    assert_eq!(saved.path, second.path);
    check(&saved, 0.0);
    assert_eq!(code(record(args).await), "private_mode");
    ok(&socket, Request::SetPrivateMode(PrivateArgs { on: Some(false), for_secs: None })).await;

    // So does the end of the daemon.
    let last = started(record(RecordArgs { display: display(), ..Default::default() }).await);
    stop.send(()).unwrap();
    task.await.unwrap();
    assert!(whole(&last.path), "{} has no end", last.path.display());
    assert_eq!(std::fs::read_dir(&videos).unwrap().count(), 3);
}

/// Without a capture backend, capture fails cleanly and the daemon stays up.
#[cfg(not(any(target_os = "linux", windows)))]
#[tokio::test(flavor = "multi_thread")]
async fn capture_is_unsupported_here() {
    use pinakin_daemon::protocol::{Client, FramesArgs};

    let tmp = tempfile::tempdir().unwrap();
    let (socket, stop, task) = serve(ready(options(tmp.path())));

    // An agent gets the same answer.
    let user = |request: Request| request.by(Client::user("cli"));
    let agent = |request: Request| request.by(Client::agent("claude-code", "x"));
    let frames = FramesArgs { path: "a.mp4".into(), ..Default::default() };
    for request in [
        user(Request::Screenshot(ScreenshotArgs::default())),
        user(Request::SelectFreeze),
        user(Request::RecordStart(RecordArgs::default())),
        agent(Request::RecordStart(RecordArgs::default())),
        agent(Request::ExtractFrames(frames)),
    ] {
        match client::call(&socket, &request).await.unwrap() {
            Response::Error(e) => assert_eq!(e.code, "unsupported_platform", "{request:?}: {}", e.message),
            Response::Ok(reply) => panic!("{request:?} worked: {reply:?}"),
        }
    }
    ok(&socket, Request::Status).await;
    assert!(!tmp.path().join("shots").exists(), "no screenshot folder was made");

    stop.send(()).unwrap();
    task.await.unwrap();
}

/// Without an approval prompt, an agent that needs approval is refused.
#[cfg(not(any(target_os = "linux", windows)))]
#[tokio::test(flavor = "multi_thread")]
async fn agents_are_refused_without_an_approval_prompt() {
    use pinakin_daemon::protocol::Client;

    let tmp = tempfile::tempdir().unwrap();
    let (socket, stop, task) = serve(ready(options(tmp.path())));

    let request = Request::ListCaptures(ListArgs::default()).by(Client::agent("test-agent", "list_captures"));
    match client::call(&socket, &request).await.unwrap() {
        Response::Error(e) => assert_eq!(e.code, "approval_unavailable", "{}", e.message),
        Response::Ok(reply) => panic!("the agent got in: {reply:?}"),
    }

    stop.send(()).unwrap();
    task.await.unwrap();
}

/// D136 in real time. `private.rs` checks the exact end with a made-up clock.
#[tokio::test(flavor = "multi_thread")]
async fn private_mode_with_a_time_ends_by_itself() {
    let tmp = tempfile::tempdir().unwrap();
    let (socket, stop, task) = serve(ready(options(tmp.path())));
    let switch = async |on: bool, for_secs: Option<u64>| {
        let request = Request::SetPrivateMode(PrivateArgs { on: Some(on), for_secs });
        let Reply::PrivateMode(p) = ok(&socket, request).await else { panic!("not private mode") };
        (p.on, p.secs_left)
    };
    let status = async || {
        let Reply::Status(s) = ok(&socket, Request::Status).await else { panic!("not a status") };
        (s.private_mode, s.private_secs_left)
    };
    let agent = async || {
        let request = Request::ListDisplays.by(Client::agent("claude-code", "list_displays"));
        match client::call(&socket, &request).await.unwrap() {
            Response::Ok(_) => "ok".to_owned(),
            Response::Error(e) => e.code,
        }
    };
    let past_the_end = || tokio::time::sleep(Duration::from_millis(1100));

    assert_eq!(switch(true, Some(1)).await, (true, Some(1)));
    assert_eq!((status().await, agent().await.as_str()), ((true, Some(1)), "private_mode"));
    past_the_end().await;
    assert_eq!((status().await, agent().await.as_str()), ((false, None), "ok"));

    // A later `on` replaces the time.
    switch(true, Some(1)).await;
    assert_eq!(switch(true, None).await, (true, None));
    past_the_end().await;
    assert_eq!(status().await, (true, None));

    // So does an `off`: the old time can't end what is switched on after it.
    switch(true, Some(1)).await;
    assert_eq!(switch(false, None).await, (false, None));
    switch(true, Some(3600)).await;
    past_the_end().await;
    let (on, left) = status().await;
    assert!(on && (3590..3600).contains(&left.unwrap()), "{left:?}");

    // A restarted daemon starts from the config again, without the time.
    stop.send(()).unwrap();
    task.await.unwrap();
    let (socket, stop, task) = serve(ready(options(tmp.path())));
    let Reply::Status(s) = ok(&socket, Request::Status).await else { panic!("not a status") };
    assert_eq!((s.private_mode, s.private_secs_left), (false, None));
    stop.send(()).unwrap();
    task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_time_that_makes_no_sense_switches_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (socket, stop, task) = serve(ready(options(tmp.path())));
    for (on, for_secs) in [(None, 60), (Some(false), 60), (Some(true), 0), (Some(true), MAX_PRIVATE_SECS + 1)]
    {
        let request = Request::SetPrivateMode(PrivateArgs { on, for_secs: Some(for_secs) });
        let Response::Error(e) = client::call(&socket, &request).await.unwrap() else {
            panic!("{on:?} for {for_secs}")
        };
        assert_eq!(e.code, "invalid_request");
        let Reply::Status(s) = ok(&socket, Request::Status).await else { panic!("not a status") };
        assert!(!s.private_mode, "{on:?} for {for_secs}");
    }
    stop.send(()).unwrap();
    task.await.unwrap();
}
