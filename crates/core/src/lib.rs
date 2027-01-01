//! Pinakin core: capture through xdg-desktop-portal, recording with
//! GStreamer, display layout, image output, configuration, and paths.
//!
//! The portal, PipeWire and GStreamer modules are Linux-only (D113). Windows
//! lists its monitors (D125) and takes screenshots with GDI (D126). Everything
//! else that needs the screen or a video fails outside Linux with
//! [`Error::Unsupported`].

pub mod captures;
pub mod config;
pub mod desktop;
#[cfg(target_os = "linux")]
pub mod displays;
#[cfg(windows)]
#[path = "windows/displays.rs"]
pub mod displays;
#[cfg(not(any(target_os = "linux", windows)))]
#[path = "unsupported/displays.rs"]
pub mod displays;
pub mod error;
pub mod frames;
#[cfg(windows)]
#[path = "windows/gdi.rs"]
mod gdi;
pub mod geometry;
pub mod paths;
#[cfg(target_os = "linux")]
pub mod portal;
pub mod private;
#[cfg(target_os = "linux")]
pub mod recorder;
#[cfg(target_os = "linux")]
pub mod screencast;
pub mod screenshot;

pub use config::{Config, ImageFormat};
pub use desktop::Desktop;
pub use error::{Error, Result};
pub use geometry::{Area, Display, Rect, Target};
pub use screenshot::{Capture, ShotOptions, take_screenshot};
