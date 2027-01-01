//! `pinakin list`, on every system: it needs no portal.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use pinakin_core::captures;

/// Where the system keeps config files, in the home folder of these tests.
const CONFIG_DIR: &str = if cfg!(windows) {
    "AppData/Roaming"
} else if cfg!(target_os = "macos") {
    "Library/Application Support"
} else {
    "config"
};

/// A home folder of its own for the binary, and so its own daemon. Stops the
/// daemon on drop.
struct Home(tempfile::TempDir);

struct Output {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Home {
    fn new() -> Home {
        let home = Home(tempfile::tempdir().unwrap());
        // Windows only finds folders that exist.
        for dir in [&format!("{CONFIG_DIR}/pinakin"), "AppData/Local", "run", "shots", "videos"] {
            fs::create_dir_all(home.path(dir)).unwrap();
        }
        let config = format!(
            "[output]\nscreenshot_dir = {:?}\nvideo_dir = {:?}\n",
            home.path("shots"),
            home.path("videos")
        );
        fs::write(home.path(CONFIG_DIR).join("pinakin/config.toml"), config).unwrap();
        home
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    /// A capture of `size` bytes, saved `age` seconds ago.
    fn save(&self, dir: &str, name: &str, size: u64, age: u64) -> PathBuf {
        let path = self.path(dir).join(name);
        let file = File::create(&path).unwrap();
        file.set_len(size).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
        path
    }

    /// The output goes to files: a daemon that a command starts on Windows
    /// can keep the caller's pipes open.
    fn run(&self, args: &[&str]) -> Output {
        let (out, err) = (self.path("stdout"), self.path("stderr"));
        let status = Command::new(env!("CARGO_BIN_EXE_pinakin"))
            .args(args)
            .env("HOME", self.0.path())
            // Windows builds the paths of both AppData folders from it.
            .env("USERPROFILE", self.0.path())
            .env("XDG_CONFIG_HOME", self.path("config"))
            .env("XDG_STATE_HOME", self.path("state"))
            .env("XDG_RUNTIME_DIR", self.path("run"))
            // Keep the daemon off the real desktop.
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("RUST_LOG")
            .stdout(File::create(&out).unwrap())
            .stderr(File::create(&err).unwrap())
            .status()
            .unwrap();
        Output {
            code: status.code(),
            stdout: fs::read_to_string(out).unwrap(),
            stderr: fs::read_to_string(err).unwrap(),
        }
    }

    /// The daemon's pid. Asking for it never starts one.
    fn daemon_pid(&self) -> Option<u32> {
        let status = self.run(&["status"]).stdout;
        status.strip_prefix("daemon: running (pid ")?.split(',').next()?.parse().ok()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let Some(pid) = self.daemon_pid() else { return };
        let mut kill = if cfg!(windows) {
            let mut kill = Command::new("taskkill");
            kill.arg("/F").arg("/PID");
            kill
        } else {
            Command::new("kill")
        };
        let _ = kill.arg(pid.to_string()).output();
    }
}

/// The line for the capture at `path`, with the time that the daemon reports.
fn line(path: &Path, kind_and_size: &str) -> String {
    let found = captures::list(&[path.parent().unwrap()], None, 200).unwrap();
    let time = &found.iter().find(|c| c.path == path).unwrap().modified;
    format!("{} {}  {kind_and_size}  {}\n", &time[..10], &time[11..19], path.display())
}

#[test]
fn lists_captures_newest_first() {
    let home = Home::new();
    let small = home.save("shots", "pinakin-small.png", 999, 50);
    let kilo = home.save("shots", "pinakin-kilo.jpg", 1000, 40);
    // A space in the path is printed as it is.
    let mega = home.save("videos", "pinakin-mega 1.mp4", 1_234_567, 30);
    let big = home.save("videos", "pinakin-big.mp4", 45_600_000, 0);
    home.save("shots", "notes.txt", 10, 0);
    assert_eq!(home.daemon_pid(), None);

    let all = home.run(&["list"]);

    assert_eq!((all.code, all.stderr.as_str()), (Some(0), ""));
    let big = line(&big, "recording     46 MB");
    let mega = line(&mega, "recording    1.2 MB");
    let kilo = line(&kilo, "screenshot   1.0 kB");
    let small = line(&small, "screenshot    999 B");
    assert_eq!(all.stdout, format!("{big}{mega}{kilo}{small}"));
    assert!(home.daemon_pid().is_some(), "it starts the daemon, like `shot`");

    let two = home.run(&["list", "--limit", "2"]);
    assert_eq!(two.stdout, format!("{big}{mega}"));
    let shots = home.run(&["list", "--kind", "screenshot"]);
    assert_eq!(shots.stdout, format!("{kilo}{small}"));
    let newest_video = home.run(&["list", "--limit", "1", "--kind", "recording"]);
    assert_eq!(newest_video.stdout, big);
}

#[test]
fn an_empty_folder_is_no_error() {
    let home = Home::new();

    let out = home.run(&["list"]);

    assert_eq!(out.code, Some(0));
    assert_eq!((out.stdout.as_str(), out.stderr.as_str()), ("", "pinakin: no captures found\n"));
}

#[test]
fn wrong_values_fail_before_the_daemon_starts() {
    let home = Home::new();

    for (args, says) in [
        (["list", "--limit", "0"], "0 is not in 1..=200"),
        (["list", "--limit", "201"], "201 is not in 1..=200"),
        (["list", "--kind", "photo"], "[possible values: screenshot, recording"),
    ] {
        let out = home.run(&args);
        assert_eq!(out.code, Some(2), "{args:?}");
        assert!(out.stderr.contains(says), "{args:?}: {}", out.stderr);
    }
    assert_eq!(home.daemon_pid(), None);
}
