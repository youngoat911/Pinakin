//! Pinakin's desktop UI (5.6). This library holds the parts that need no
//! window, so they can be tested; `main.rs` wires them to Tauri.

pub mod activity;
pub mod agents;
pub mod autostart;
pub mod error;
pub mod gallery;
pub mod hiding;
pub mod library;
pub mod library_catalog;
pub mod library_thumbs;
pub mod recent;
pub mod select;
pub mod settings;
pub mod shortcuts;
pub mod status;
pub mod thumbs;

use std::path::Path;

pub use error::{Result, UiError};

/// `path` with the home folder written as `~`, as people write it.
pub fn contract_home(path: &Path) -> String {
    if let Some(home) = dirs::home_dir()
        && let Ok(rest) = path.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() { "~".to_owned() } else { format!("~/{}", rest.display()) };
    }
    path.display().to_string()
}

/// `0:42`, or `1:02:03` past an hour.
pub fn duration(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    let (h, m, s) = (s / 3600, s % 3600 / 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
mod tests {
    #[test]
    fn durations_read_like_a_clock() {
        assert_eq!(super::duration(4.9), "0:04");
        assert_eq!(super::duration(62.0), "1:02");
        assert_eq!(super::duration(3723.0), "1:02:03");
        assert_eq!(super::duration(-1.0), "0:00");
    }
}
