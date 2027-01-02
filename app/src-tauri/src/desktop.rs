//! The desktop around the app: the window, opening files, the clipboard
//! (R7), the light or dark preference, and whether a tray is shown.

use std::path::Path;
use std::process::{Command, Stdio};

use futures_util::StreamExt;
use pinakin_app::{Result, UiError};
use tauri::{AppHandle, Emitter, Manager};
use zbus::zvariant::OwnedValue;

use crate::preview::{self, Saved};
use crate::{AppState, commands, lock};

pub fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// The window's two sizes (D122), in logical pixels: a small bar to capture
/// from, and the full window with its pages. `ui/js/layout.js` switches.
const COMPACT: (i32, i32) = (500, 172);
const FULL: (i32, i32) = (900, 600);
const FULL_MIN: (i32, i32) = (560, 420);

/// What the main window measured when it was last on screen. GTK's answers
/// for a hidden window mix the old size with the one asked for.
#[derive(Default)]
pub struct Sizes {
    /// The full window, as the user left it. GTK's own measure, which
    /// `resize` takes back unchanged. Tauri's includes the title bar and
    /// shadow, so the window would grow each time.
    full: Option<(i32, i32)>,
    /// The title bar and shadow, when GTK draws them.
    frame: (i32, i32),
}

impl Sizes {
    fn measure(&mut self, window: &gtk::ApplicationWindow, compact: bool) {
        use gtk::prelude::{GtkWindowExt, WidgetExt};
        let Some(surface) = window.window().filter(|_| window.is_visible()) else { return };
        let (w, h) = window.size();
        self.frame = (surface.width() - w, surface.height() - h);
        if !compact {
            self.full = Some((w, h));
        }
    }
}

/// Hides the main window to the tray, keeping what it measured.
pub fn close_to_tray(window: &tauri::Window) {
    let state = window.state::<AppState>();
    if let Ok(w) = window.gtk_window() {
        lock(&state.sizes).measure(&w, state.compact.load(std::sync::atomic::Ordering::Relaxed));
    }
    let _ = window.hide();
}

/// Makes the main window small or full, keeping the size the user gave the
/// full one.
pub fn set_compact(app: &AppHandle, compact: bool) {
    let Some(w) = app.get_webview_window("main") else { return };
    let state = app.state::<AppState>();
    if state.compact.swap(compact, std::sync::atomic::Ordering::Relaxed) == compact {
        return;
    }
    let handle = app.clone();
    let resized = app.run_on_main_thread(move || {
        let Ok(window) = w.gtk_window() else { return };
        let state = handle.state::<AppState>();
        let mut sizes = lock(&state.sizes);
        // It was the other size until now.
        sizes.measure(&window, !compact);
        if compact {
            reopen(&window, COMPACT, COMPACT, sizes.frame);
        } else {
            reopen(&window, FULL_MIN, sizes.full.unwrap_or(FULL), sizes.frame);
        }
    });
    if let Err(e) = resized {
        tracing::warn!(error = %e, "couldn't resize the window");
    }
}

/// Gives a GTK window a new minimum and size by hiding and showing it, so the
/// compositor puts it in the middle again. Resizing it in place does nothing
/// on niri, which tells floating windows their size (D122).
///
/// GTK keeps the old size for a window the compositor called "tiled", as
/// niri does with `prefer-no-csd`, so that mark is cleared while the window
/// is hidden. Unrealizing the window would forget the size too, but WebKit's
/// picture stays black after that.
fn reopen(window: &gtk::ApplicationWindow, min: (i32, i32), size: (i32, i32), frame: (i32, i32)) {
    use gtk::glib::translate::ToGlibPtr;
    use gtk::prelude::{GtkWindowExt, WidgetExt};
    let shown = window.is_visible();
    window.hide();
    let hints = gtk::gdk::Geometry::new(min.0, min.1, 0, 0, 0, 0, 0, 0, 0.0, 0.0, gtk::gdk::Gravity::Center);
    window.set_geometry_hints(None::<&gtk::Window>, Some(&hints), gtk::gdk::WindowHints::MIN_SIZE);
    window.resize(size.0, size.1);
    if let Some(surface) = window.window() {
        // SAFETY: `surface` is a live GdkWindow, and this is the GTK thread.
        unsafe {
            gtk::gdk::ffi::gdk_synthesize_window_state(
                surface.to_glib_none().0,
                gtk::gdk::ffi::GDK_WINDOW_STATE_TILED,
                0,
            );
        }
        surface.resize(size.0 + frame.0, size.1 + frame.1);
    }
    if shown {
        window.show_all();
        window.present();
    }
}

/// Opens the window on the capture at `path`.
pub fn view_capture(app: &AppHandle, path: &Path) {
    // Before it shows, so it doesn't open small first.
    set_compact(app, false);
    show_window(app);
    let _ = app.emit("view", path);
}

/// The main window, for [`pinakin_app::hiding`].
pub struct MainWindow(tauri::WebviewWindow);

pub fn main_window(app: &AppHandle) -> Option<MainWindow> {
    app.get_webview_window("main").map(MainWindow)
}

impl pinakin_app::hiding::Window for MainWindow {
    fn is_shown(&self) -> bool {
        self.0.is_visible().unwrap_or(false) && !self.0.is_minimized().unwrap_or(false)
    }
    fn hide(&self) {
        let _ = self.0.hide();
    }
    fn show(&self) {
        let _ = self.0.show();
        let _ = self.0.set_focus();
    }
}

/// Hides the window if it is shown and focused, and shows it otherwise.
pub fn toggle_window(app: &AppHandle) {
    let Some(w) = app.get_webview_window("main") else { return };
    let shown = w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false);
    if shown && w.is_focused().unwrap_or(false) {
        let _ = w.hide();
    } else {
        show_window(app);
    }
}

/// Opens `path` in the user's default app.
pub fn open(path: &Path) -> Result<()> {
    let mut child = Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| UiError::io("running xdg-open", e))?;
    // Reap it, so it doesn't linger as a zombie.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Shows `path` selected in the file manager, or opens its folder.
pub async fn show_in_folder(path: &Path) -> Result<()> {
    let uri = url::Url::from_file_path(path).map_err(|()| UiError::invalid("not an absolute path"))?;
    let shown = async {
        let conn = zbus::Connection::session().await?;
        let proxy = zbus::Proxy::new(
            &conn,
            "org.freedesktop.FileManager1",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1",
        )
        .await?;
        proxy.call_method("ShowItems", &(vec![uri.as_str()], "")).await?;
        Ok::<_, zbus::Error>(())
    }
    .await;
    match shown {
        Ok(()) => Ok(()),
        Err(e) => {
            tracing::debug!(error = %e, "no FileManager1; opening the folder");
            open(path.parent().unwrap_or(path))
        }
    }
}

/// Lets `window`'s page play recordings from their files (D117). WebKit only
/// gives files to pages of a "local" scheme, and Tauri's isn't one. Call it
/// before the page loads. What the page may load stays limited by the
/// content security policy: files as media, and nothing else.
pub fn allow_file_media(window: &tauri::WebviewWindow) {
    use webkit2gtk::{SecurityManagerExt, WebContextExt, WebViewExt};
    let done = window.with_webview(|w| {
        if let Some(security) = w.inner().context().and_then(|c| c.security_manager()) {
            security.register_uri_scheme_as_local("tauri");
        }
    });
    if let Err(e) = done {
        tracing::warn!(error = %e, "recordings won't play in the window");
    }
}

/// Runs `f` on the GTK main thread and returns its result.
async fn on_main<T: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(f());
    })
    .map_err(|e| UiError::new("internal", e.to_string()))?;
    rx.await.map_err(|_| UiError::new("internal", "the main thread dropped the request"))?
}

fn clipboard() -> gtk::Clipboard {
    gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD)
}

pub async fn copy_text(app: &AppHandle, text: String) -> Result<()> {
    on_main(app, move || {
        clipboard().set_text(&text);
        Ok(())
    })
    .await
}

/// Puts `img` in the clipboard. It stays there while the app runs.
pub async fn copy_pixels(app: &AppHandle, img: image::DynamicImage) -> Result<()> {
    let img = img.into_rgba8();
    let (width, height) = (img.width() as i32, img.height() as i32);
    on_main(app, move || {
        let bytes = gtk::glib::Bytes::from_owned(img.into_raw());
        let rgb = gtk::gdk_pixbuf::Colorspace::Rgb;
        let pixbuf = gtk::gdk_pixbuf::Pixbuf::from_bytes(&bytes, rgb, true, 8, width, height, width * 4);
        clipboard().set_image(&pixbuf);
        Ok(())
    })
    .await
}

/// Puts the image at `path` in the clipboard.
pub async fn copy_image(app: &AppHandle, path: &Path) -> Result<()> {
    // Not decoded by GTK: for WebP it needs a package that many systems lack.
    let file = path.to_owned();
    let img = tokio::task::spawn_blocking(move || image::open(file))
        .await
        .map_err(|e| UiError::new("internal", e.to_string()))?
        .map_err(|e| UiError::new("copy_failed", format!("{}: {e}", path.display())))?;
    copy_pixels(app, img).await
}

/// Tells the user how something they started from outside the window went:
/// in a toast when the window is on screen, otherwise in a desktop
/// notification. A failed notification is only logged.
pub async fn announce(app: &AppHandle, title: &str, detail: &str) {
    if let Err(e) = tell(app, title, detail, None).await {
        tracing::warn!(error = %e, "couldn't show a notification");
    }
}

/// Like [`announce`], for a saved capture, once each: a preview in the
/// corner if the user wants one (D120), otherwise a toast or a notification
/// that opens it. Returns at once.
pub fn announce_saved(app: &AppHandle, title: &str, detail: &str, path: &Path) {
    let state = app.state::<AppState>();
    let _ = app.emit("captures-changed", ());
    if !preview::is_news(&state, path) {
        return;
    }
    let saved = Saved { title: title.to_owned(), detail: detail.to_owned(), path: path.to_owned() };
    let wanted = preview::is_on(&state);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if wanted && preview::show(&app, &saved).await {
            return;
        }
        let picture =
            if wanted { commands::thumbnail(app.clone(), saved.path.clone()).await.ok() } else { None };
        let capture = Some((saved.path.as_path(), picture.as_deref()));
        if let Err(e) = tell(&app, &saved.title, &saved.detail, capture).await {
            tracing::warn!(error = %e, "couldn't show a notification");
        }
    });
}

/// Announces a finished recording.
pub fn announce_recording(app: &AppHandle, path: &Path, seconds: f64) {
    let detail = format!("{} · {}", pinakin_app::contract_home(path), pinakin_app::duration(seconds));
    announce_saved(app, "Recording saved", &detail, path);
}

/// How long a click on a notification still opens the capture.
const CLICKABLE: std::time::Duration = std::time::Duration::from_secs(300);

/// `capture` is the saved file, and a small picture of it to show.
async fn tell(
    app: &AppHandle,
    title: &str,
    detail: &str,
    capture: Option<(&Path, Option<&Path>)>,
) -> zbus::Result<()> {
    use pinakin_app::hiding::Window;
    let (path, picture) = (capture.map(|c| c.0), capture.and_then(|c| c.1));
    if main_window(app).is_some_and(|w| w.is_shown()) {
        let news = serde_json::json!({ "title": title, "detail": detail, "path": path, "picture": picture });
        let _ = app.emit("announce", news);
        return Ok(());
    }
    {
        let conn = zbus::Connection::session().await?;
        let proxy = zbus::Proxy::new(
            &conn,
            "org.freedesktop.Notifications",
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
        )
        .await?;
        // Subscribe before showing it, so a quick click isn't missed.
        let mut clicks = proxy.receive_signal("ActionInvoked").await?;
        let mut closed = proxy.receive_signal("NotificationClosed").await?;
        let mut hints: std::collections::HashMap<&str, zbus::zvariant::Value<'_>> = Default::default();
        if let Some(uri) = picture.and_then(|p| url::Url::from_file_path(p).ok()) {
            hints.insert("image-path", uri.to_string().into());
        }
        // "default" is a click on the notification itself.
        let actions = if path.is_some() { vec!["default", "Open", "open", "Open"] } else { Vec::new() };
        let id: u32 = proxy
            .call("Notify", &("Pinakin", 0u32, "pinakin", title, detail, actions, hints, 5000i32))
            .await?;
        let Some(path) = path.map(Path::to_owned) else { return Ok(()) };
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let clicked = async {
                loop {
                    // Servers send ActionInvoked, then NotificationClosed.
                    tokio::select! {
                        biased;
                        Some(msg) = clicks.next() => {
                            if msg.body().deserialize::<(u32, String)>().is_ok_and(|(n, _)| n == id) {
                                return true;
                            }
                        }
                        Some(msg) = closed.next() => {
                            // Expired ones (1) may stay clickable in a
                            // notification centre; others are gone.
                            let gone = msg.body().deserialize::<(u32, u32)>();
                            if gone.is_ok_and(|(n, reason)| n == id && reason != 1) {
                                return false;
                            }
                        }
                        else => return false,
                    }
                }
            };
            if tokio::time::timeout(CLICKABLE, clicked).await.unwrap_or(false) {
                view_capture(&app, &path);
            }
        });
        Ok(())
    }
}

/// Whether a status notifier host (a tray) is running.
pub async fn has_tray_host() -> bool {
    async {
        let conn = zbus::Connection::session().await?;
        let dbus = zbus::fdo::DBusProxy::new(&conn).await?;
        let name = zbus::names::BusName::try_from("org.kde.StatusNotifierWatcher")?;
        Ok::<_, zbus::Error>(dbus.name_has_owner(name).await?)
    }
    .await
    .unwrap_or(false)
}

const SETTINGS_DEST: &str = "org.freedesktop.portal.Desktop";
const SETTINGS_PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS_IFACE: &str = "org.freedesktop.portal.Settings";
const APPEARANCE: &str = "org.freedesktop.appearance";
const COLOR_SCHEME: &str = "color-scheme";

/// The portal's `color-scheme`: 1 prefers dark, 2 prefers light.
fn theme_of(value: &OwnedValue) -> Option<String> {
    let n = u32::try_from(value).ok().or_else(|| {
        // Some portals wrap the value in another variant.
        let inner: &zbus::zvariant::Value = value.downcast_ref().ok()?;
        u32::try_from(inner).ok()
    })?;
    match n {
        1 => Some("dark".into()),
        2 => Some("light".into()),
        _ => None,
    }
}

fn set_theme(app: &AppHandle, theme: Option<String>) {
    let state = app.state::<AppState>();
    let changed = {
        let mut current = lock(&state.theme);
        let changed = *current != theme;
        *current = theme.clone();
        changed
    };
    if changed {
        let _ = app.emit("theme", theme);
    }
}

/// Follows the desktop's light or dark preference (5.6).
pub fn watch_theme(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let watched = async {
            let conn = zbus::Connection::session().await?;
            let proxy = zbus::Proxy::new(&conn, SETTINGS_DEST, SETTINGS_PATH, SETTINGS_IFACE).await?;
            let mut changes = proxy.receive_signal("SettingChanged").await?;
            let now: OwnedValue = proxy.call("ReadOne", &(APPEARANCE, COLOR_SCHEME)).await?;
            set_theme(&app, theme_of(&now));
            while let Some(msg) = changes.next().await {
                if let Ok((namespace, key, value)) = msg.body().deserialize::<(String, String, OwnedValue)>()
                    && namespace == APPEARANCE
                    && key == COLOR_SCHEME
                {
                    set_theme(&app, theme_of(&value));
                }
            }
            Ok::<_, zbus::Error>(())
        };
        if let Err(e) = watched.await {
            tracing::debug!(error = %e, "no colour-scheme setting; the webview decides");
        }
    });
}
