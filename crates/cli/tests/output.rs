//! The output of a command that starts the daemon ends with the command, not
//! with the daemon. On Linux, `shot.rs` and `mcp.rs` read such output too.

#![cfg(windows)]

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

/// Far more than a command needs, so only output that stays open takes so long.
const LIMIT: Duration = Duration::from_secs(10);
const ENDED: Result<String, RecvTimeoutError> = Err(RecvTimeoutError::Disconnected);
const PINAKIN: &str = env!("CARGO_BIN_EXE_pinakin");

/// A user profile of its own, and so its own daemon: Windows finds the user's
/// folders through `USERPROFILE`. Stops the daemon it started on drop.
struct Env {
    profile: tempfile::TempDir,
}

impl Env {
    fn new() -> Self {
        let profile = tempfile::tempdir().unwrap();
        for folder in [r"AppData\Local", r"AppData\Roaming"] {
            std::fs::create_dir_all(profile.path().join(folder)).unwrap();
        }
        let env = Env { profile };
        assert_eq!(env.daemon_pid(), None, "this is not a profile of its own");
        env
    }

    fn command(&self, program: &str, args: &[&str]) -> Command {
        let mut cmd = Command::new(program);
        cmd.args(args).env("USERPROFILE", self.profile.path()).env_remove("RUST_LOG");
        cmd
    }

    fn lock_file(&self) -> PathBuf {
        self.profile.path().join(r"AppData\Local\pinakin\run\daemon.lock")
    }

    /// The daemon's pid. Asking for it never starts one.
    fn daemon_pid(&self) -> Option<u32> {
        let out = self.command(PINAKIN, &["status"]).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        text.strip_prefix("daemon: running (pid ")?.split(',').next()?.parse().ok()
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        if let Some(pid) = self.daemon_pid() {
            let _ = Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).output();
        }
    }
}

/// The lines of `pipe` as they come. The channel closes when the pipe ends.
/// A thread reads them, so a pipe that stays open fails the test, but can't
/// stop it.
fn lines(pipe: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(pipe).lines() {
            let _ = tx.send(line.unwrap());
        }
    });
    rx
}

#[test]
fn the_daemon_lets_go_of_the_callers_pipes() {
    let env = Env::new();
    let mut cli = env
        .command(PINAKIN, &["private", "on"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = cli.stdin.take().unwrap();
    let stdout = lines(cli.stdout.take().unwrap());
    let stderr = lines(cli.stderr.take().unwrap());

    let first = stdout.recv_timeout(LIMIT);
    assert_eq!(first.as_deref(), Ok("private mode: on"), "{:?}", stderr.try_iter().collect::<Vec<_>>());
    assert_eq!(stdout.recv_timeout(LIMIT), ENDED, "stdout stayed open");
    assert_eq!(stderr.recv_timeout(LIMIT), ENDED, "stderr stayed open");
    assert!(cli.wait().unwrap().success());
    assert!(stdin.write_all(b"\n").is_err(), "stdin stayed open");

    assert!(env.daemon_pid().is_some(), "the daemon runs on");
    assert!(env.lock_file().exists(), "the daemon used another profile");
}

/// The same for the program that reads the output of a script. The shell hands
/// that pipe down to the CLI too, which knows nothing about it.
#[test]
fn the_daemon_lets_go_of_a_scripts_output() {
    let env = Env::new();
    let mut script = env
        .command("cmd", &["/d", "/c", r".\pinakin private on | findstr mode"])
        .current_dir(Path::new(PINAKIN).parent().unwrap())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = lines(script.stdout.take().unwrap());

    // `findstr` prints once the CLI's output has ended.
    assert_eq!(stdout.recv_timeout(LIMIT).as_deref(), Ok("private mode: on"), "the CLI's output stayed open");
    assert_eq!(stdout.recv_timeout(LIMIT), ENDED, "the script's output stayed open");
    assert!(script.wait().unwrap().success());
    assert!(env.daemon_pid().is_some(), "the daemon runs on");
}

/// The MCP server starts the daemon while its own pipes belong to the agent.
#[test]
fn the_mcp_server_keeps_its_own_pipes() {
    let env = Env::new();
    let mut server = env
        .command(PINAKIN, &["mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = server.stdin.take().unwrap();
    let stdout = lines(server.stdout.take().unwrap());
    let mut ask = |id: u32, method: &str, params: &str| {
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":{id},"method":"{method}","params":{params}}}"#).unwrap();
        let reply: serde_json::Value = serde_json::from_str(&stdout.recv_timeout(LIMIT).unwrap()).unwrap();
        assert_eq!(reply["id"], id, "{reply}");
    };

    let client =
        r#"{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"0"}}"#;
    ask(1, "initialize", client);
    assert_eq!(env.daemon_pid(), None);
    ask(2, "tools/call", r#"{"name":"list_displays"}"#);
    assert!(env.daemon_pid().is_some(), "the first tool call starts the daemon");
    ask(3, "tools/call", r#"{"name":"list_displays"}"#);

    drop(stdin);
    assert_eq!(stdout.recv_timeout(LIMIT), ENDED, "stdout stayed open");
    assert!(server.wait().unwrap().success());
    assert!(env.daemon_pid().is_some(), "the daemon outlives the MCP server");
}
