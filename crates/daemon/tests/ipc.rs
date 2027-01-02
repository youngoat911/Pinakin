//! The daemon over its real channel, on every system: a Unix socket, or a
//! named pipe on Windows (D113). Nothing here needs a portal, so CI runs it
//! on Windows and macOS too, where capture answers `unsupported_platform`.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pinakin_core::{Display, Rect};
use pinakin_daemon::client::{self, ClientError};
use pinakin_daemon::protocol::{ListArgs, PrivateArgs, Reply, Request, Response};
use pinakin_daemon::recording::VideoSource;
use pinakin_daemon::server::{self, Daemon, Options, Started};
use serde::{Serialize, Serializer};
use tokio::io::{AsyncBufReadExt, BufReader};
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

/// A daemon in the folder of one that has just stopped. On Windows a pipe
/// instance that is still closing keeps the pipe name for a moment: allow
/// for that.
async fn restarted(dir: &Path) -> Daemon {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        match server::bind(options(dir)) {
            Ok(Started::Ready(daemon)) => return daemon,
            Ok(Started::AlreadyRunning) => panic!("the stopped daemon still holds the lock"),
            Err(e) if std::time::Instant::now() < deadline => {
                eprintln!("restart: {e}; trying again");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(e) => panic!("the daemon could not start again: {e}"),
        }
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
        ok(&socket, Request::SetPrivateMode(PrivateArgs { on: Some(true) })).await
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

    // The lock and the channel are free again for the next daemon.
    let (socket, stop, task) = serve(restarted(tmp.path()).await);
    ok(&socket, Request::Status).await;
    stop.send(()).unwrap();
    task.await.unwrap();
}

/// Reads `path` from a separate process, verifying OS-level readability while
/// the daemon holds its lock.
fn read_from_other_process(path: &Path) -> String {
    #[cfg(windows)]
    let out = std::process::Command::new("cmd").args(["/C", "type"]).arg(path).output().unwrap();
    #[cfg(not(windows))]
    let out = std::process::Command::new("cat").arg(path).output().unwrap();
    assert!(
        out.status.success(),
        "failed to read {}: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn pid_file_is_readable_while_locked_and_handles_stale_and_shutdown() {
    let tmp = tempfile::tempdir().unwrap();
    let run_dir = tmp.path().join("run");
    let pid_path = run_dir.join("daemon.pid");
    let lock_path = run_dir.join("daemon.lock");
    std::fs::create_dir_all(&run_dir).unwrap();
    // Stale PID left behind after a crash.
    std::fs::write(&pid_path, "999999\n").unwrap();

    // If binding the channel fails, the existing PID file is not overwritten
    // with this process's PID and the lock is released.
    let socket = pinakin_daemon::socket_path(&run_dir);
    #[cfg(windows)]
    let blocker = tokio::net::windows::named_pipe::ServerOptions::new()
        .first_pipe_instance(true)
        .create(&socket)
        .unwrap();
    #[cfg(unix)]
    let blocker = {
        std::fs::create_dir(&socket).unwrap();
        socket.clone()
    };
    assert!(server::bind(options(tmp.path())).is_err());
    assert_eq!(std::fs::read_to_string(&pid_path).unwrap(), "999999\n");
    let lock_check = std::fs::File::options().write(true).open(&lock_path).unwrap();
    lock_check.try_lock().expect("lock should be released after bind failure");
    drop(lock_check);
    #[cfg(windows)]
    drop(blocker);
    #[cfg(unix)]
    std::fs::remove_dir(blocker).unwrap();

    // Starting the daemon replaces the stale PID file with its own PID.
    let (socket, stop, task) = serve(ready(options(tmp.path())));
    let expected_pid = std::process::id();
    let pid_text = read_from_other_process(&pid_path);
    assert_eq!(pid_text, format!("{expected_pid}\n"));
    let Reply::Status(status) = ok(&socket, Request::Status).await else { panic!("not a status") };
    assert_eq!(status.pid, expected_pid);
    assert!(!pid_path.with_extension("pid.tmp").exists());

    // The lock file itself remains exclusively locked while running.
    let lock_check = std::fs::File::options().write(true).open(&lock_path).unwrap();
    assert!(matches!(lock_check.try_lock(), Err(std::fs::TryLockError::WouldBlock)));
    drop(lock_check);

    // A second daemon is refused and leaves daemon.pid untouched.
    assert!(matches!(server::bind(options(tmp.path())).unwrap(), Started::AlreadyRunning));
    assert_eq!(read_from_other_process(&pid_path), format!("{expected_pid}\n"));

    // Clean shutdown removes daemon.pid and releases the lock.
    stop.send(()).unwrap();
    task.await.unwrap();
    assert!(!pid_path.exists(), "daemon.pid should be removed on shutdown");
    let lock_check = std::fs::File::options().write(true).open(&lock_path).unwrap();
    lock_check.try_lock().expect("lock should be released on shutdown");
    drop(lock_check);

    // Restarting creates a readable daemon.pid again and removes it on stop.
    let (_socket, stop, task) = serve(restarted(tmp.path()).await);
    assert_eq!(read_from_other_process(&pid_path), format!("{expected_pid}\n"));
    stop.send(()).unwrap();
    task.await.unwrap();
    assert!(!pid_path.exists(), "daemon.pid should be removed after restart shutdown");
}

/// A status request that runs `F` as it is turned into JSON: the client has
/// connected by then, and writes right after.
struct Before<F>(Cell<Option<F>>);

impl<F: FnOnce()> Serialize for Before<F> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(run) = self.0.take() {
            run();
        }
        Request::Status.serialize(serializer)
    }
}

/// Serves `socket` like a daemon that is just stopping: it lets one client
/// in, and is gone before that client writes the returned request.
fn closing_daemon(socket: &Path) -> impl Serialize {
    #[cfg(windows)]
    let close = {
        let pipe = tokio::net::windows::named_pipe::ServerOptions::new().create(socket).unwrap();
        move || drop(pipe)
    };
    #[cfg(unix)]
    let close = {
        let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
        let path = socket.to_owned();
        move || {
            drop(listener.accept().unwrap());
            std::fs::remove_file(path).unwrap();
        }
    };
    Before(Cell::new(Some(close)))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closing_daemon_counts_as_not_running() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("run")).unwrap();
    let socket = pinakin_daemon::socket_path(&tmp.path().join("run"));

    let gone = client::call(&socket, &closing_daemon(&socket)).await.unwrap_err();
    assert!(matches!(gone, ClientError::NotRunning), "{gone:?}");

    // `call_or_start` starts a new one, which gets the request.
    let (stop, stopped) = oneshot::channel::<()>();
    let mut new = None;
    let dir = tmp.path().to_owned();
    let spawn = || {
        new = Some(tokio::spawn(async move {
            restarted(&dir).await.run(async { drop(stopped.await) }).await;
        }));
        Ok(())
    };
    let reply = client::call_or_start(&socket, &closing_daemon(&socket), spawn, TIMEOUT).await.unwrap();
    assert!(matches!(reply, Response::Ok(Reply::Status(_))), "{reply:?}");
    stop.send(()).unwrap();
    new.expect("a new daemon was started").await.unwrap();
}

/// Once a daemon may have acted on a request, no other daemon gets it.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_was_read_is_not_sent_again() {
    let tmp = tempfile::tempdir().unwrap();
    let socket = pinakin_daemon::socket_path(tmp.path());
    #[cfg(windows)]
    let pipe = tokio::net::windows::named_pipe::ServerOptions::new().create(&socket).unwrap();
    #[cfg(unix)]
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    // Reads one request, and is gone without a reply.
    let daemon = tokio::spawn(async move {
        #[cfg(windows)]
        pipe.connect().await.unwrap();
        #[cfg(unix)]
        let (pipe, _) = listener.accept().await.unwrap();
        let mut line = String::new();
        BufReader::new(pipe).read_line(&mut line).await.unwrap();
        line
    });

    let spawn = || panic!("started another daemon");
    let e = client::call_or_start(&socket, &Request::Status, spawn, TIMEOUT).await.unwrap_err();
    assert_eq!(e.code(), "daemon_protocol", "{e:?}");
    assert_eq!(daemon.await.unwrap(), "{\"cmd\":\"status\"}\n");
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

/// Without a capture backend, capture fails cleanly and the daemon stays up.
#[cfg(not(target_os = "linux"))]
#[tokio::test(flavor = "multi_thread")]
async fn capture_is_unsupported_here() {
    use pinakin_daemon::protocol::{RecordArgs, ScreenshotArgs};

    let tmp = tempfile::tempdir().unwrap();
    let (socket, stop, task) = serve(ready(options(tmp.path())));

    let requests = [
        Request::Screenshot(ScreenshotArgs::default()),
        Request::RecordStart(RecordArgs::default()),
        Request::SelectFreeze,
    ];
    for request in requests {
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
#[cfg(not(target_os = "linux"))]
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
