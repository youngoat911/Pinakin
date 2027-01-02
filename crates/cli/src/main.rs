use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::builder::RangedU64ValueParser;
use clap::{Args, Parser, Subcommand, ValueEnum};
use pinakin_core::config::RecordAudio;
use pinakin_core::{Config, ImageFormat, Rect};
use pinakin_daemon::client::{self, ClientError, START_TIMEOUT};
use pinakin_daemon::protocol;
use pinakin_daemon::protocol::{
    ActivityKind, Client, ClientKind, PrivateArgs, RecordArgs, Reply, Request, Response, ScreenshotArgs,
    StopArgs,
};
use pinakin_daemon::server::{self, Options, StartError, Started};

/// Wayland screen recorder and screenshot tool.
#[derive(Debug, Parser)]
#[command(name = "pinakin", version)]
struct Cli {
    /// Log debug details to stderr.
    #[arg(short, long, global = true)]
    verbose: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Take a screenshot and print the saved file's path. Starts the daemon if needed.
    Shot(ShotArgs),
    /// Start a recording, or stop the one that is running. Starts the daemon if needed.
    Toggle(ToggleArgs),
    /// Turn private mode on or off; without an argument, switch it. While it
    /// is on, nothing is captured.
    Private {
        #[arg(value_enum)]
        state: Option<OnOff>,
    },
    /// Run the MCP server for AI agents on stdin and stdout.
    Mcp,
    /// Print the completion script for a shell.
    #[command(hide = true)]
    Completions { shell: clap_complete::Shell },
    /// Run the background service that owns all capture.
    Daemon,
    /// List recent captures, newest first: time, kind, size and path. Starts the daemon if needed.
    List {
        /// How many to list, 1 to 200.
        #[arg(long, value_name = "N", default_value_t = protocol::DEFAULT_LIST_LIMIT, value_parser = list_limit())]
        limit: usize,
        /// List captures of one kind only.
        #[arg(long, value_enum)]
        kind: Option<pinakin_core::captures::CaptureKind>,
    },
    /// Show whether the daemon is running.
    Status,
    /// Show where the config file is, or check it for mistakes. Never starts the daemon.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
}

#[derive(Debug, Subcommand)]
enum ConfigCommand {
    /// Print where the config file is, or would be if there is none.
    Path,
    /// Check the config file, and say where the first mistake is.
    Check,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OnOff {
    On,
    Off,
}

#[derive(Debug, Args)]
struct ShotArgs {
    /// Capture one monitor, by connector name (e.g. eDP-1).
    #[arg(long, value_name = "NAME", conflicts_with = "region")]
    display: Option<String>,

    /// Capture a region in compositor coordinates.
    #[arg(long, value_name = "X,Y,W,H", allow_hyphen_values = true, value_parser = parse_region)]
    region: Option<Rect>,

    /// Image format (default from config, else png).
    #[arg(long, value_name = "png|jpeg|webp")]
    format: Option<ImageFormat>,

    /// Output folder (default from config, else $XDG_PICTURES_DIR/Pinakin).
    #[arg(long, value_name = "DIR", value_hint = clap::ValueHint::DirPath)]
    dir: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct ToggleArgs {
    /// Record one monitor, by connector name (e.g. eDP-1). Without --display
    /// or --region, pick the monitor in the portal dialog.
    #[arg(long, value_name = "NAME", conflicts_with = "region")]
    display: Option<String>,

    /// Record a region in compositor coordinates, inside one monitor.
    #[arg(long, value_name = "X,Y,W,H", allow_hyphen_values = true, value_parser = parse_region)]
    region: Option<Rect>,

    /// Frames per second, 1 to 120 (default from config, else 30).
    #[arg(long, value_parser = parse_fps)]
    fps: Option<u32>,

    /// Output folder (default from config, else $XDG_VIDEOS_DIR/Pinakin).
    #[arg(long, value_name = "DIR", value_hint = clap::ValueHint::DirPath)]
    dir: Option<PathBuf>,

    /// Record sound too: off, or system for what the computer plays (default
    /// from config, else off).
    #[arg(long, value_name = "SOURCE")]
    audio: Option<RecordAudio>,
}

fn parse_fps(s: &str) -> Result<u32, String> {
    let fps: u32 = s.parse().map_err(|_| format!("not a number: {s:?}"))?;
    pinakin_core::config::check_fps(fps)
}

fn list_limit() -> RangedU64ValueParser<usize> {
    RangedU64ValueParser::new().range(1..=protocol::MAX_LIST_LIMIT as u64)
}

fn parse_region(s: &str) -> Result<Rect, String> {
    s.parse().map_err(|e: pinakin_core::Error| e.to_string())
}

fn init_logging(verbose: bool) {
    // Under systemd, stderr goes to the journal (D90): log at info there,
    // without colours, and without a time, which the journal adds.
    let journal = std::env::var_os("JOURNAL_STREAM").is_some();
    let default = match (verbose, journal) {
        (true, _) => "debug",
        (false, true) => "info",
        (false, false) => "warn",
    };
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(default));
    let builder = tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr);
    if journal {
        builder.with_ansi(false).without_time().init();
    } else {
        builder.init();
    }
}

fn fail(code: &str, message: impl std::fmt::Display) -> ExitCode {
    eprintln!("pinakin: error [{code}]: {message}");
    ExitCode::FAILURE
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    init_logging(cli.verbose);

    match cli.command {
        Command::Shot(args) => shot(args, cli.verbose).await,
        Command::Toggle(args) => toggle(args, cli.verbose).await,
        Command::Private { state } => private(state, cli.verbose).await,
        Command::Mcp => mcp(cli.verbose).await,
        Command::Completions { shell } => completions(shell),
        Command::Daemon => daemon().await,
        Command::List { limit, kind } => {
            list(protocol::ListArgs { limit: Some(limit), kind }, cli.verbose).await
        }
        Command::Status => status().await,
        Command::Config { command } => config(command),
    }
}

/// Who the daemon sees: the user, through the CLI or a keybind.
fn me() -> Client {
    Client::user("cli")
}

fn socket() -> Result<PathBuf, ExitCode> {
    pinakin_daemon::runtime_dir()
        .map(|dir| pinakin_daemon::socket_path(&dir))
        .ok_or_else(|| fail("daemon_unavailable", pinakin_daemon::NO_RUNTIME_DIR))
}

/// Starts `pinakin daemon`: with systemd when its unit is installed,
/// otherwise detached from this process and its terminal (D90).
fn spawn_daemon(verbose: bool) -> std::io::Result<()> {
    client::start_daemon(&std::env::current_exe()?, verbose)
}

async fn shot(args: ShotArgs, verbose: bool) -> ExitCode {
    let socket = match socket() {
        Ok(s) => s,
        Err(code) => return code,
    };
    let dir = match args.dir.map(std::path::absolute).transpose() {
        Ok(dir) => dir,
        Err(e) => return fail("io", format!("resolving --dir: {e}")),
    };
    let request = Request::Screenshot(ScreenshotArgs {
        display: args.display,
        region: args.region,
        format: args.format,
        dir,
    });

    let request = request.by(me());
    let response = client::call_or_start(&socket, &request, || spawn_daemon(verbose), START_TIMEOUT).await;
    match response {
        Ok(Response::Ok(Reply::Screenshot(capture))) => {
            println!("{}", capture.path.display());
            ExitCode::SUCCESS
        }
        Ok(Response::Ok(other)) => fail("daemon_protocol", format!("unexpected reply {other:?}")),
        Ok(Response::Error(e)) => fail(&e.code, e.message),
        Err(e) => fail(e.code(), e),
    }
}

async fn toggle(args: ToggleArgs, verbose: bool) -> ExitCode {
    let socket = match socket() {
        Ok(s) => s,
        Err(code) => return code,
    };
    let dir = match args.dir.map(std::path::absolute).transpose() {
        Ok(dir) => dir,
        Err(e) => return fail("io", format!("resolving --dir: {e}")),
    };
    // Check status first so stopping a recording does not log already_recording.
    let response = match client::call(&socket, &Request::Status.by(me())).await {
        Ok(Response::Ok(Reply::Status(s))) if !s.recordings.is_empty() => {
            client::call(&socket, &Request::RecordStop(StopArgs::default()).by(me())).await
        }
        _ => {
            let start = Request::RecordStart(RecordArgs {
                display: args.display,
                region: args.region,
                fps: args.fps,
                dir,
                audio: args.audio,
            })
            .by(me());
            match client::call_or_start(&socket, &start, || spawn_daemon(verbose), START_TIMEOUT).await {
                Ok(Response::Error(e)) if e.code == "already_recording" => {
                    client::call(&socket, &Request::RecordStop(StopArgs::default()).by(me())).await
                }
                other => other,
            }
        }
    };
    match response {
        Ok(Response::Ok(Reply::RecordingStarted(r))) => {
            println!("recording started: {}", r.path.display());
            ExitCode::SUCCESS
        }
        Ok(Response::Ok(Reply::RecordingSaved(r))) => {
            println!(
                "recording saved: {} ({:.1} s, {} bytes)",
                r.path.display(),
                r.duration_secs,
                r.size_bytes
            );
            if let Some(warning) = r.warning {
                eprintln!("pinakin: warning: {warning}");
            }
            ExitCode::SUCCESS
        }
        Ok(Response::Ok(other)) => fail("daemon_protocol", format!("unexpected reply {other:?}")),
        Ok(Response::Error(e)) => fail(&e.code, e.message),
        Err(e) => fail(e.code(), e),
    }
}

async fn private(state: Option<OnOff>, verbose: bool) -> ExitCode {
    let socket = match socket() {
        Ok(s) => s,
        Err(code) => return code,
    };
    let on = state.map(|s| matches!(s, OnOff::On));
    let request = Request::SetPrivateMode(PrivateArgs { on }).by(me());
    let response = client::call_or_start(&socket, &request, || spawn_daemon(verbose), START_TIMEOUT).await;
    match response {
        Ok(Response::Ok(Reply::PrivateMode(p))) => {
            println!("private mode: {}", if p.on { "on" } else { "off" });
            if let Some(r) = p.stopped {
                println!(
                    "recording saved: {} ({:.1} s, {} bytes)",
                    r.path.display(),
                    r.duration_secs,
                    r.size_bytes
                );
            }
            ExitCode::SUCCESS
        }
        Ok(Response::Ok(other)) => fail("daemon_protocol", format!("unexpected reply {other:?}")),
        Ok(Response::Error(e)) => fail(&e.code, e.message),
        Err(e) => fail(e.code(), e),
    }
}

/// Prints the script that completes `pinakin` in `shell` (D134).
fn completions(shell: clap_complete::Shell) -> ExitCode {
    use std::io::Write;

    let mut cli = <Cli as clap::CommandFactory>::command();
    let mut script = Vec::new();
    clap_complete::generate(shell, &mut cli, "pinakin", &mut script);
    match std::io::stdout().write_all(&script) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail("io", format!("writing the script: {e}")),
    }
}

async fn mcp(verbose: bool) -> ExitCode {
    let socket = match socket() {
        Ok(s) => s,
        Err(code) => return code,
    };
    let launch: pinakin_mcp::Launcher = std::sync::Arc::new(move || spawn_daemon(verbose));
    match pinakin_mcp::serve_stdio(pinakin_mcp::Pinakin::new(socket, launch)).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail("mcp", e),
    }
}

async fn list(args: protocol::ListArgs, verbose: bool) -> ExitCode {
    let socket = match socket() {
        Ok(s) => s,
        Err(code) => return code,
    };
    let request = Request::ListCaptures(args).by(me());
    let response = client::call_or_start(&socket, &request, || spawn_daemon(verbose), START_TIMEOUT).await;
    let captures = match response {
        Ok(Response::Ok(Reply::Captures(list))) => list.captures,
        Ok(Response::Ok(other)) => return fail("daemon_protocol", format!("unexpected reply {other:?}")),
        Ok(Response::Error(e)) => return fail(&e.code, e.message),
        Err(e) => return fail(e.code(), e),
    };
    if captures.is_empty() {
        eprintln!("pinakin: no captures found");
        return ExitCode::SUCCESS;
    }
    let lines: String = captures.iter().map(capture_line).collect();
    match std::io::stdout().write_all(lines.as_bytes()) {
        // A closed pipe is fine: `pinakin list | head -n 1` has seen enough.
        Err(e) if e.kind() != ErrorKind::BrokenPipe => fail("io", format!("writing the list: {e}")),
        _ => ExitCode::SUCCESS,
    }
}

/// The path comes last and as it is, so scripts can take the rest of the line.
fn capture_line(c: &pinakin_core::captures::CaptureInfo) -> String {
    // `modified` is RFC 3339 in local time; people need no fractions or offset.
    let time = c.modified.get(..19).unwrap_or(&c.modified).replace('T', " ");
    let kind = c.kind.to_possible_value().map(|v| v.get_name().to_owned()).unwrap_or_default();
    format!("{time}  {kind:<10}  {:>7}  {}\n", format_bytes(c.size_bytes), c.path.display())
}

/// `2.4 MB`, as the app shows it.
fn format_bytes(n: u64) -> String {
    const UNITS: [&str; 4] = ["kB", "MB", "GB", "TB"];
    if n < 1000 {
        return format!("{n} B");
    }
    let (mut size, mut unit) = (n as f64 / 1000.0, 0);
    while size >= 1000.0 && unit + 1 < UNITS.len() {
        size /= 1000.0;
        unit += 1;
    }
    let digits = if size < 10.0 { 1 } else { 0 };
    format!("{size:.digits$} {}", UNITS[unit])
}

async fn status() -> ExitCode {
    let socket = match socket() {
        Ok(s) => s,
        Err(code) => return code,
    };
    match client::call(&socket, &Request::Status.by(me())).await {
        Ok(Response::Ok(Reply::Status(s))) => {
            println!("daemon: running (pid {}, version {})", s.pid, s.version);
            println!("uptime: {} s", s.uptime_secs);
            println!("private mode: {}", if s.private_mode { "on" } else { "off" });
            for a in &s.active {
                let what = match a.kind {
                    ActivityKind::Screenshot => "screenshot",
                    ActivityKind::Recording => "recording",
                };
                let who = match a.client.kind {
                    ClientKind::Agent => format!("agent {}", a.client.name),
                    ClientKind::User => a.client.name.clone(),
                };
                println!("capturing: {what} of {} for {who}", a.target);
            }
            println!("captures pending: {}", s.captures_pending);
            match s.recordings.as_slice() {
                [] => println!("recording: none"),
                recordings => {
                    for r in recordings {
                        let sound = if r.audio { ", with system audio" } else { "" };
                        println!(
                            "recording: {} ({:.0} s, {} fps{sound})",
                            r.path.display(),
                            r.elapsed_secs,
                            r.fps
                        );
                    }
                }
            }
            ExitCode::SUCCESS
        }
        Ok(Response::Ok(other)) => fail("daemon_protocol", format!("unexpected reply {other:?}")),
        Ok(Response::Error(e)) => fail(&e.code, e.message),
        Err(ClientError::NotRunning) => {
            println!("daemon: not running");
            ExitCode::FAILURE
        }
        Err(e) => fail(e.code(), e),
    }
}

fn config(command: ConfigCommand) -> ExitCode {
    let Some(path) = Config::default_path() else {
        return fail("io", StartError::NoConfigDir);
    };
    match command {
        ConfigCommand::Path => println!("{}", path.display()),
        ConfigCommand::Check => match Config::load(&path) {
            Ok(_) if path.exists() => println!("ok"),
            Ok(_) => println!("ok (no config file, so the defaults apply)"),
            Err(e) => return fail(e.code(), e),
        },
    }
    ExitCode::SUCCESS
}

async fn daemon() -> ExitCode {
    let opts = match Options::from_env() {
        Ok(opts) => opts,
        Err(e) => return fail("daemon_start", e),
    };
    let daemon = match server::bind(opts) {
        Ok(Started::Ready(daemon)) => daemon,
        Ok(Started::AlreadyRunning) => {
            eprintln!("pinakin: daemon is already running");
            return ExitCode::SUCCESS;
        }
        Err(e) => return fail("daemon_start", e),
    };
    daemon.run(shutdown_signal()).await;
    ExitCode::SUCCESS
}

#[cfg(unix)]
async fn shutdown_signal() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("installing SIGTERM handler");
    let mut hangup = signal(SignalKind::hangup()).expect("installing SIGHUP handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
        _ = hangup.recv() => {}
    }
}

/// Ctrl+C or Ctrl+Break, the console closing, or Windows shutting down.
#[cfg(windows)]
async fn shutdown_signal() {
    use tokio::signal::windows::{ctrl_break, ctrl_close, ctrl_shutdown};
    let mut brk = ctrl_break().expect("installing the Ctrl+Break handler");
    let mut close = ctrl_close().expect("installing the console-close handler");
    let mut shutdown = ctrl_shutdown().expect("installing the shutdown handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = brk.recv() => {}
        _ = close.recv() => {}
        _ = shutdown.recv() => {}
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;
    use clap::error::ErrorKind;

    use super::*;

    fn error_kind(args: &[&str]) -> ErrorKind {
        Cli::try_parse_from(args).unwrap_err().kind()
    }

    #[test]
    fn command_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn region_is_parsed() {
        let cli = Cli::try_parse_from(["pinakin", "shot", "--region", "0,0,100,100"]).unwrap();
        let Command::Shot(args) = cli.command else {
            panic!("expected shot");
        };
        assert_eq!(args.region, Some(Rect { x: 0, y: 0, width: 100, height: 100 }));
    }

    #[test]
    fn region_with_three_values_is_refused() {
        assert_eq!(error_kind(&["pinakin", "shot", "--region", "1,2,3"]), ErrorKind::ValueValidation);
    }

    #[test]
    fn fps_out_of_range_is_refused() {
        for fps in ["0", "121"] {
            assert_eq!(error_kind(&["pinakin", "toggle", "--fps", fps]), ErrorKind::ValueValidation);
        }
    }

    #[test]
    fn unknown_private_state_is_refused() {
        assert_eq!(error_kind(&["pinakin", "private", "maybe"]), ErrorKind::InvalidValue);
    }

    #[test]
    fn display_and_region_conflict() {
        let args = ["pinakin", "shot", "--display", "eDP-1", "--region", "0,0,100,100"];
        assert_eq!(error_kind(&args), ErrorKind::ArgumentConflict);
    }
}
