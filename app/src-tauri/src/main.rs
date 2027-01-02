//! `pinakin-app`: Pinakin's desktop UI (5.6). It is a client of the daemon,
//! like the CLI, and starts the daemon when needed. The daemon runs in its
//! own process group, so closing or crashing the app never stops it or a
//! recording (section 6).
//!
//! Usage: `pinakin-app [--toggle | --select | --select-record] [--hidden]
//! [--verbose]`. With `--toggle`, a running app shows or hides its window,
//! for a compositor keybind. With `--hidden`, the app starts in the tray, for
//! autostart (D92). `--select` and `--select-record` open the drag-to-select
//! overlay, starting the app in the tray if it isn't running (D98).

mod commands;
mod daemon;
mod desktop;
mod live;
mod preview;
mod tray;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pinakin_app::agents;
use pinakin_app::library_images::{self, LibraryImages};
use pinakin_app::library_thumbs::LibraryThumbs;
use pinakin_app::select::Mode;
use pinakin_app::status::StatusView;
use tauri::{Emitter, Manager, RunEvent, WindowEvent};
use tokio::sync::{Notify, Semaphore};

/// Thumbnails made at once: recordings need a GStreamer pipeline each.
const THUMBNAIL_JOBS: usize = 4;

/// When the hidden selection overlay is made, after the start.
const PREPARE_OVERLAY: Duration = Duration::from_secs(2);

pub struct AppState {
    pub daemon: daemon::Daemon,
    pub config_path: PathBuf,
    pub audit_path: Option<PathBuf>,
    pub approvals_path: Option<PathBuf>,
    /// The autostart entry, `~/.config/autostart/…` (D92).
    pub autostart_path: Option<PathBuf>,
    pub thumbs_dir: Option<PathBuf>,
    pub library_images: Arc<LibraryImages>,
    pub library_thumbs: Option<Arc<LibraryThumbs>>,
    /// How agents should run Pinakin: `pinakin`, or a full path.
    pub pinakin_cmd: String,
    pub tray: Mutex<Option<tray::Tray>>,
    /// The last status sent to the window and tray.
    pub status: Mutex<StatusView>,
    /// Wakes the status loop after an action, so the UI updates at once.
    pub poke: Notify,
    pub thumbnail_jobs: Semaphore,
    /// `dark`, `light`, or `None` to follow the webview.
    pub theme: Mutex<Option<String>>,
    /// Closing the window hides it when a tray shows the icon, and quits
    /// otherwise, so the app is never unreachable.
    pub keep_in_tray: AtomicBool,
    /// The drag-to-select overlay, while it is open (D98).
    pub selecting: Mutex<Option<commands::Selecting>>,
    /// The window was open when an area recording started, so it comes back
    /// when nothing records any more (D116).
    pub return_after_recording: AtomicBool,
    /// Held while a selection is being opened.
    pub opening: tokio::sync::Mutex<()>,
    /// The overlay has the frozen frame and is on screen.
    pub overlay_ready: Notify,
    /// The preview of the last capture, in the corner (D120).
    pub preview: preview::Preview,
    /// The last capture the user was told about.
    pub announced: Mutex<Option<PathBuf>>,
    /// The window is its small self, as it starts (D122).
    pub compact: AtomicBool,
    pub sizes: Mutex<desktop::Sizes>,
}

/// Locks `m`, even if a thread panicked while holding it.
pub fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Args {
    verbose: bool,
    /// Start in the tray, without showing the window.
    hidden: bool,
    /// Open the drag-to-select overlay once started.
    select: Option<Mode>,
}

/// The selection a command line asks for: `--select` or `--select-record`.
fn select_arg<S: AsRef<str>>(argv: &[S]) -> Option<Mode> {
    argv.iter().find_map(|a| match a.as_ref() {
        "--select" => Some(Mode::Shot),
        "--select-record" => Some(Mode::Record),
        _ => None,
    })
}

fn parse_args() -> Result<Args, ExitCode> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut args = Args { verbose: false, hidden: false, select: select_arg(&argv) };
    for arg in argv {
        match arg.as_str() {
            "--verbose" | "-v" => args.verbose = true,
            "--hidden" => args.hidden = true,
            // Handled by the running app, through the single-instance plugin.
            "--toggle" => {}
            "--select" | "--select-record" => {}
            "--version" | "-V" => {
                println!("pinakin-app {}", env!("CARGO_PKG_VERSION"));
                return Err(ExitCode::SUCCESS);
            }
            "--help" | "-h" => {
                println!(
                    "Pinakin's desktop UI.\n\nUsage: pinakin-app [--toggle | --select | --select-record] [--hidden] \
                     [--verbose]\n\n  \
                     --toggle         show or hide the window of the running app\n  \
                     --select         drag a rectangle on the screen and save it as a screenshot\n  \
                     --select-record  drag a rectangle on the screen and record it\n  \
                     --hidden         start in the tray without showing the window\n  \
                     --verbose        log debug messages to stderr"
                );
                return Err(ExitCode::SUCCESS);
            }
            other => {
                eprintln!("pinakin-app: unknown argument {other:?}; see --help");
                return Err(ExitCode::from(2));
            }
        }
    }
    Ok(args)
}

/// Opens the drag-to-select overlay, and tells the user if it can't.
fn open_selection(app: tauri::AppHandle, mode: Mode) {
    tauri::async_runtime::spawn(async move {
        if let Err(e) = commands::select_open(&app, mode).await {
            tracing::warn!(error = %e.message, "couldn't open the selection");
            desktop::announce(&app, "Couldn't select an area", &e.message).await;
        }
    });
}

fn init_logging(verbose: bool) {
    let default = if verbose { "debug" } else { "warn" };
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(default));
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr).init();
}

/// Paces WebKit's drawing with a timer, at 60 frames a second, instead of the
/// display's vblank. On a 144 Hz display, WebKitGTK 2.54.3 can stop drawing
/// for good after a scroll: clicks still work, but nothing on screen changes
/// (D118). A value the user set wins.
fn pace_webkit_with_a_timer() {
    const VAR: &str = "WEBKIT_FORCE_VBLANK_TIMER";
    if std::env::var_os(VAR).is_none() {
        // SAFETY: called first in `main`, while this is the only thread.
        unsafe { std::env::set_var(VAR, "1") };
    }
}

fn main() -> ExitCode {
    // The decoder helper (D141): nothing of the app may start in it.
    if std::env::args_os().nth(1).is_some_and(|a| a == library_images::DECODE_ARG) {
        return library_images::decode_stdin();
    }
    let args = match parse_args() {
        Ok(args) => args,
        Err(code) => return code,
    };
    pace_webkit_with_a_timer();
    init_logging(args.verbose);
    let Some(config_path) = pinakin_core::Config::default_path() else {
        eprintln!("pinakin-app: no config folder; set HOME or XDG_CONFIG_HOME");
        return ExitCode::FAILURE;
    };
    let pinakin = daemon::find_pinakin();
    let pinakin_cmd = agents::pinakin_command(pinakin.as_deref(), agents::search_path().as_deref());
    // This running program, even if it was replaced on disk since.
    let library_images = Arc::new(LibraryImages::new(
        library_images::default_dir(),
        PathBuf::from("/proc/self/exe"),
        Default::default(),
    ));
    let state = AppState {
        daemon: daemon::Daemon::new(pinakin, args.verbose),
        config_path,
        audit_path: pinakin_daemon::audit::default_path(),
        approvals_path: pinakin_daemon::approval::default_path(),
        autostart_path: pinakin_app::autostart::default_path(),
        thumbs_dir: pinakin_app::thumbs::default_dir(),
        library_thumbs: LibraryThumbs::in_user_cache()
            .map(|thumbs| Arc::new(thumbs.with_images(library_images.clone()))),
        library_images,
        pinakin_cmd,
        tray: Mutex::new(None),
        status: Mutex::new(StatusView::from(None)),
        poke: Notify::new(),
        thumbnail_jobs: Semaphore::new(THUMBNAIL_JOBS),
        theme: Mutex::new(None),
        keep_in_tray: AtomicBool::new(false),
        selecting: Mutex::new(None),
        return_after_recording: AtomicBool::new(false),
        opening: tokio::sync::Mutex::new(()),
        overlay_ready: Notify::new(),
        preview: preview::Preview::default(),
        announced: Mutex::new(None),
        compact: AtomicBool::new(true),
        sizes: Mutex::new(desktop::Sizes::default()),
    };

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if argv.iter().any(|a| a == "--toggle") {
                desktop::toggle_window(app);
            } else if let Some(mode) = select_arg(&argv) {
                open_selection(app.clone(), mode);
            } else if argv.iter().any(|a| a == "--hidden") {
                // Autostart found the app running already: leave it be.
            } else {
                desktop::show_window(app);
            }
        }))
        .manage(state)
        .register_asynchronous_uri_scheme_protocol("library", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let main = ctx.webview_label() == "main";
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(commands::library_response(&app, main, request.uri()));
            });
        })
        .invoke_handler(tauri::generate_handler![
            commands::status,
            commands::start_daemon,
            commands::displays,
            commands::screenshot,
            commands::record_start,
            commands::record_stop,
            commands::set_private,
            commands::captures,
            commands::thumbnail,
            commands::library_image_prepare,
            commands::library_thumbnail,
            commands::delete_capture,
            commands::view_capture,
            commands::open_capture,
            commands::show_capture,
            commands::open_place,
            commands::copy_text,
            commands::copy_image,
            commands::activity,
            commands::settings,
            commands::set_setting,
            commands::approvals,
            commands::revoke,
            commands::agents,
            commands::connect_agent,
            commands::shortcuts,
            commands::save_niri_binds,
            commands::theme,
            commands::autostart,
            commands::set_autostart,
            commands::select_start,
            commands::select_view,
            commands::select_ready,
            commands::select_done,
            commands::select_cancel,
            commands::save_drawing,
            commands::copy_drawing,
            commands::set_compact,
            preview::preview_view,
            preview::preview_ready,
            preview::preview_open,
            preview::preview_close,
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            let state = handle.state::<AppState>();
            // First, before the page loads.
            if let Some(w) = handle.get_webview_window("main") {
                desktop::allow_file_media(&w);
            }
            let tray_host = tauri::async_runtime::block_on(desktop::has_tray_host());
            match tray::create(&handle) {
                Ok(tray) => {
                    *lock(&state.tray) = Some(tray);
                    state.keep_in_tray.store(tray_host, Ordering::Relaxed);
                }
                Err(e) => tracing::warn!(error = %e, "no tray icon"),
            }
            if !tray_host {
                tracing::info!("no status notifier host; closing the window quits");
            }
            // The window is created hidden. It stays so with --hidden or a
            // selection, unless there is no tray to reach the app from.
            let quiet = args.hidden || args.select.is_some();
            if !(quiet && state.keep_in_tray.load(Ordering::Relaxed)) {
                desktop::show_window(&handle);
            }
            desktop::watch_theme(handle.clone());
            // Start the daemon with the window, so the buttons work at once
            // and the first capture doesn't wait for it (D79).
            let starter = handle.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = commands::start_daemon(starter).await {
                    tracing::warn!(error = %e, "couldn't start the daemon");
                }
            });
            if let Some(mode) = args.select {
                open_selection(handle.clone(), mode);
            } else {
                // Once the window has had time to load (D116).
                let handle = handle.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(PREPARE_OVERLAY).await;
                    commands::prepare_overlay(&handle);
                });
            }
            live::start(handle);
            Ok(())
        })
        .on_window_event(|window, event| match event {
            // Closing the main window hides it while a tray shows the icon.
            WindowEvent::CloseRequested { api, .. }
                if window.label() == "main"
                    && window.state::<AppState>().keep_in_tray.load(Ordering::Relaxed) =>
            {
                api.prevent_close();
                desktop::close_to_tray(window);
                // It opens small again next time (D122).
                let _ = window.emit("window-closed", ());
            }
            // Without a tray, closing the window quits. The hidden overlay is
            // a window too, so Tauri wouldn't do that by itself.
            WindowEvent::Destroyed
                if window.label() == "main"
                    && !window.state::<AppState>().keep_in_tray.load(Ordering::Relaxed) =>
            {
                window.app_handle().exit(0)
            }
            // The overlay closed by the compositor, or gone with its web
            // process: drop the frozen frame (D98).
            WindowEvent::Destroyed if window.label() == "select" => {
                commands::overlay_gone(window.app_handle())
            }
            _ => {}
        })
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(e) => {
            eprintln!("pinakin-app: {e}");
            return ExitCode::FAILURE;
        }
    };
    app.run(|app, event| {
        // Closing the last window doesn't quit while the tray icon is up;
        // "Quit" in the tray menu exits with a code.
        if let RunEvent::ExitRequested { code: None, api, .. } = event
            && app.state::<AppState>().keep_in_tray.load(Ordering::Relaxed)
        {
            api.prevent_exit();
        }
    });
    ExitCode::SUCCESS
}
