//! `~/.config/pinakin/config.toml`.
//!
//! Every key is optional. A missing file means all defaults. Unknown keys are
//! ignored, so a config written for a later version still loads.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};

use crate::error::{Error, Result};
use crate::paths;

/// Image format for screenshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    #[default]
    Png,
    #[serde(alias = "jpg")]
    Jpeg,
    /// Lossless.
    Webp,
}

impl ImageFormat {
    pub fn extension(self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Webp => "webp",
        }
    }

    /// The format of a screenshot, from the extension of its file.
    pub fn of(path: &Path) -> Option<ImageFormat> {
        let extension = path.extension()?;
        [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::Webp]
            .into_iter()
            .find(|format| extension == format.extension())
    }
}

impl std::str::FromStr for ImageFormat {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "png" => Ok(ImageFormat::Png),
            "jpeg" | "jpg" => Ok(ImageFormat::Jpeg),
            "webp" => Ok(ImageFormat::Webp),
            other => Err(format!("unknown format {other:?}; use png, jpeg or webp")),
        }
    }
}

/// What sound a recording gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RecordAudio {
    #[default]
    Off,
    /// What the computer plays.
    System,
}

impl std::str::FromStr for RecordAudio {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, String> {
        match s {
            "off" => Ok(RecordAudio::Off),
            "system" => Ok(RecordAudio::System),
            other => Err(format!("unknown audio source {other:?}; use off or system")),
        }
    }
}

/// Agent approval policy (5.4, R3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentApproval {
    Always,
    #[default]
    AskOnce,
    Never,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub output: Output,
    pub recording: Recording,
    pub privacy: Privacy,
    pub library: Library,
    /// Reference only: binds live in the compositor (5.5).
    pub hotkeys: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Output {
    #[serde(deserialize_with = "de_dir")]
    pub screenshot_dir: PathBuf,
    #[serde(deserialize_with = "de_dir")]
    pub video_dir: PathBuf,
    pub screenshot_format: ImageFormat,
    /// Show a small picture of each capture in the corner of the screen.
    pub preview: bool,
}

impl Default for Output {
    fn default() -> Self {
        Output {
            screenshot_dir: paths::default_screenshot_dir().unwrap_or_else(|_| PathBuf::from("Pinakin")),
            video_dir: paths::default_video_dir().unwrap_or_else(|_| PathBuf::from("Pinakin")),
            screenshot_format: ImageFormat::Png,
            preview: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Recording {
    #[serde(deserialize_with = "de_fps")]
    pub fps: u32,
    /// Off unless the user turns it on; recordings an agent starts never
    /// have sound.
    pub audio: RecordAudio,
}

impl Default for Recording {
    fn default() -> Self {
        Recording { fps: 30, audio: RecordAudio::Off }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Privacy {
    /// Private mode when the daemon starts; it can be switched at runtime.
    pub private_mode: bool,
    pub agent_approval: AgentApproval,
    /// Let agents capture everything (all displays, or the monitor picked in
    /// the dialog) without passing a display or region (R4).
    pub agent_full_display: bool,
    /// Days of audit log kept; 0 keeps everything.
    pub audit_log_days: u32,
}

impl Default for Privacy {
    fn default() -> Self {
        Privacy {
            private_mode: false,
            agent_approval: AgentApproval::AskOnce,
            agent_full_display: false,
            audit_log_days: 30,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Library {
    /// Folders the Library may look in; an empty list turns it off. The
    /// default is [`paths::default_library_dirs`].
    #[serde(deserialize_with = "de_dirs")]
    pub folders: Vec<PathBuf>,
}

impl Default for Library {
    fn default() -> Self {
        Library { folders: paths::default_library_dirs() }
    }
}

/// A folder as written in the file: `~` is expanded, and the result must be
/// absolute.
fn folder(raw: &str) -> std::result::Result<PathBuf, String> {
    let path = paths::expand_tilde(raw).map_err(|e| e.to_string())?;
    if !path.is_absolute() {
        return Err(format!("folder must be an absolute path or start with ~/, got {raw:?}"));
    }
    Ok(path)
}

fn de_dir<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<PathBuf, D::Error> {
    folder(&String::deserialize(d)?).map_err(serde::de::Error::custom)
}

fn de_dirs<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Vec<PathBuf>, D::Error> {
    let raw = Vec::<String>::deserialize(d)?;
    raw.iter().map(|raw| folder(raw).map_err(serde::de::Error::custom)).collect()
}

/// Highest recording frame rate accepted.
pub const MAX_FPS: u32 = 120;

/// Checks a recording frame rate: 1 to [`MAX_FPS`].
pub fn check_fps(fps: u32) -> std::result::Result<u32, String> {
    if (1..=MAX_FPS).contains(&fps) {
        Ok(fps)
    } else {
        Err(format!("fps must be between 1 and {MAX_FPS}, got {fps}"))
    }
}

fn de_fps<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<u32, D::Error> {
    check_fps(u32::deserialize(d)?).map_err(serde::de::Error::custom)
}

/// The line and column of byte `offset` in `text`, both counted from 1. The
/// column counts characters, as editors do, not bytes. The `\r` of a Windows
/// line end is no column.
fn line_and_column(text: &str, offset: usize) -> (usize, usize) {
    let (mut line, mut column) = (1, 1);
    for (_, c) in text.char_indices().take_while(|(i, _)| *i < offset) {
        if c == '\n' {
            line += 1;
            column = 1;
        } else if c != '\r' {
            column += 1;
        }
    }
    (line, column)
}

impl Config {
    /// Default location: `$XDG_CONFIG_HOME/pinakin/config.toml`.
    pub fn default_path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("pinakin").join("config.toml"))
    }

    /// Reads `text`, the contents of `path`. An error says which line and
    /// column to look at.
    pub fn parse(text: &str, path: &Path) -> Result<Config> {
        // Notepad and PowerShell may put a byte order mark first. Editors don't
        // show it, so it is no column either.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        toml::from_str(text).map_err(|e: toml::de::Error| {
            let message = match e.span() {
                Some(span) => {
                    let (line, column) = line_and_column(text, span.start);
                    format!("line {line}, column {column}: {}", e.message())
                }
                None => e.message().to_owned(),
            };
            Error::ConfigInvalid { path: path.to_owned(), message }
        })
    }

    /// Loads `path`. A missing file gives the defaults.
    pub fn load(path: &Path) -> Result<Config> {
        match std::fs::read_to_string(path) {
            Ok(text) => Config::parse(&text, path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(Error::io(format!("reading {}", path.display()), e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Config> {
        Config::parse(text, Path::new("config.toml"))
    }

    #[test]
    fn empty_file_gives_defaults() {
        let c = parse("").unwrap();
        assert_eq!(c, Config::default());
        assert_eq!(c.output.screenshot_format, ImageFormat::Png);
        assert!(c.output.preview);
        assert_eq!(c.recording.fps, 30);
        assert_eq!(c.recording.audio, RecordAudio::Off);
        assert_eq!(c.privacy.agent_approval, AgentApproval::AskOnce);
        assert_eq!(c.privacy.audit_log_days, 30);
        assert!(!c.privacy.private_mode);
        assert!(!c.privacy.agent_full_display);
    }

    #[test]
    fn readme_example_parses() {
        let c = parse(
            r#"
[output]
screenshot_dir = "~/Pictures/Pinakin"
video_dir      = "~/Videos/Pinakin"
screenshot_format = "png"

[recording]
fps       = 30
container = "mp4"

[privacy]
private_mode   = false
agent_approval = "ask-once"   # "always" | "ask-once" | "never"
audit_log_days = 30
"#,
        )
        .unwrap();
        let home = dirs::home_dir().unwrap();
        assert_eq!(c.output.screenshot_dir, home.join("Pictures/Pinakin"));
        assert_eq!(c.output.video_dir, home.join("Videos/Pinakin"));
    }

    #[test]
    fn all_fields_are_read() {
        // An absolute folder on this system; Windows needs a drive.
        let shots = if cfg!(windows) { r"C:\srv\shots" } else { "/srv/shots" };
        let c = parse(&format!(
            r#"
hotkeys = {{ select = "Super+Shift+S", record = "Super+Shift+R" }}
[output]
screenshot_dir = '{shots}'
screenshot_format = "jpg"
preview = false
[recording]
fps = 60
audio = "system"
[privacy]
private_mode = true
agent_approval = "always"
agent_full_display = true
audit_log_days = 7
"#,
        ))
        .unwrap();
        assert_eq!(c.output.screenshot_dir, PathBuf::from(shots));
        assert_eq!(c.output.screenshot_format, ImageFormat::Jpeg);
        assert!(!c.output.preview);
        assert_eq!(c.recording.fps, 60);
        assert_eq!(c.recording.audio, RecordAudio::System);
        assert!(c.privacy.private_mode);
        assert_eq!(c.privacy.agent_approval, AgentApproval::Always);
        assert_eq!(c.privacy.audit_log_days, 7);
        assert!(c.privacy.agent_full_display);
        assert_eq!(c.hotkeys["select"], "Super+Shift+S");
    }

    #[test]
    fn invalid_values_are_reported_with_code() {
        for text in [
            "[output]\nscreenshot_format = \"gif\"",
            "[output]\nscreenshot_dir = \"relative/dir\"",
            "[recording]\nfps = 0",
            "[recording]\nfps = 121",
            "[recording]\naudio = \"mic\"",
            "[privacy]\nagent_approval = \"sometimes\"",
            "not toml",
        ] {
            let err = parse(text).unwrap_err();
            assert_eq!(err.code(), "config_invalid", "{text}");
        }
    }

    #[test]
    fn errors_say_which_line_and_column() {
        for (text, place) in [
            // A syntax error, on the first line and on a later one.
            ("not toml", "line 1, column 5: "),
            ("[privacy]\n\nagent_approval = always\n", "line 3, column 18: "),
            // A wrong type, and a value out of range.
            ("[recording]\nfps = \"fast\"", "line 2, column 7: "),
            ("[recording]\nfps = 0", "line 2, column 7: fps must be between 1 and 120, got 0"),
            // Windows line ends.
            ("[recording]\r\nfps = 0\r\n", "line 2, column 7: "),
            ("[output]\r\nscreenshot_dir = \"~/a\r\n", "line 2, column 22: "),
            // A byte order mark.
            ("\u{feff}[recording\r\n", "line 1, column 11: "),
            // The very end of the file.
            ("[recording]\nfps =", "line 2, column 6: "),
            // Characters, not bytes: é takes two.
            ("# résumé\nhotkeys = { a = \"éé\", b = 5 }", "line 2, column 27: "),
        ] {
            let message = parse(text).unwrap_err().to_string();
            assert!(
                message.starts_with(&format!("invalid config file config.toml: {place}")),
                "{text:?}: {message}"
            );
        }
    }

    #[test]
    fn missing_file_gives_defaults() {
        let tmp = tempfile::tempdir().unwrap();
        let c = Config::load(&tmp.path().join("nope.toml")).unwrap();
        assert_eq!(c, Config::default());
    }

    /// An absolute folder on this system; Windows needs a drive.
    fn absolute(name: &str) -> PathBuf {
        PathBuf::from(if cfg!(windows) { r"C:\srv" } else { "/srv" }).join(name)
    }

    #[test]
    fn library_defaults_without_folders_in_the_file() {
        let defaults = paths::default_library_dirs();
        assert_eq!(Config::default().library.folders, defaults);
        // A config from before the section existed, and an empty section.
        for text in ["[output]\npreview = false\n[privacy]\naudit_log_days = 7", "[library]"] {
            assert_eq!(parse(text).unwrap().library.folders, defaults, "{text}");
        }
    }

    #[test]
    fn library_folders_replace_the_defaults() {
        // Neither folder exists: a folder the user names is kept all the same.
        let photos = absolute("pinakin-no-such-folder");
        let c = parse(&format!("[library]\nfolders = ['~/pinakin-no-such-folder', '{}']", photos.display()))
            .unwrap();
        let home = dirs::home_dir().unwrap();
        assert_eq!(c.library.folders, [home.join("pinakin-no-such-folder"), photos]);
    }

    #[test]
    fn an_empty_library_list_stays_empty() {
        let c = parse("[library]\nfolders = []").unwrap();
        assert!(c.library.folders.is_empty());
    }

    #[test]
    fn library_folders_must_be_absolute() {
        let good = absolute("photos");
        for folders in [
            "['relative/dir']".to_owned(),
            "['']".to_owned(),
            "['~someone/photos']".to_owned(),
            format!("['{}', 'relative/dir']", good.display()),
            format!("'{}'", good.display()),
        ] {
            let err = parse(&format!("[library]\nfolders = {folders}")).unwrap_err();
            assert_eq!(err.code(), "config_invalid", "{folders}");
        }
    }

    #[test]
    fn format_parses_from_cli_text() {
        assert_eq!("PNG".parse::<ImageFormat>().unwrap(), ImageFormat::Png);
        assert_eq!("jpg".parse::<ImageFormat>().unwrap(), ImageFormat::Jpeg);
        assert_eq!("webp".parse::<ImageFormat>().unwrap(), ImageFormat::Webp);
        assert!("gif".parse::<ImageFormat>().is_err());
        let config = Config::parse("[output]\nscreenshot_format = \"webp\"\n", Path::new("c.toml")).unwrap();
        assert_eq!(config.output.screenshot_format, ImageFormat::Webp);
        for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::Webp] {
            let file = format!("/p/pinakin-1.{}", format.extension());
            assert_eq!(ImageFormat::of(Path::new(&file)), Some(format));
        }
        assert_eq!(ImageFormat::of(Path::new("/p/pinakin-1.mp4")), None);
        assert_eq!(ImageFormat::Jpeg.extension(), "jpg");
    }
}

#[cfg(all(test, target_os = "macos"))]
mod macos_tests {
    use super::*;

    #[test]
    fn config_is_in_application_support() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(
            Config::default_path().unwrap(),
            home.join("Library/Application Support/pinakin/config.toml")
        );
    }
}
