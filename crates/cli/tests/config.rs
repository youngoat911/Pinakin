//! `pinakin config`, on every system: it needs no portal and no daemon.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

/// Where the system keeps config files, in the home folder of these tests.
const CONFIG_DIR: &str = if cfg!(windows) {
    "AppData/Roaming"
} else if cfg!(target_os = "macos") {
    "Library/Application Support"
} else {
    "config"
};

/// A home folder of its own for the binary, so it neither reads the user's
/// config nor finds their daemon.
struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Home {
        let home = Home(tempfile::tempdir().unwrap());
        // Windows only finds folders that exist.
        for dir in [CONFIG_DIR, "AppData/Local", "run"] {
            fs::create_dir_all(home.0.path().join(dir)).unwrap();
        }
        home
    }

    fn run(&self, args: &[&str]) -> Output {
        let home = self.0.path();
        Command::new(env!("CARGO_BIN_EXE_pinakin"))
            .args(args)
            .env("HOME", home)
            // Windows builds the paths of both AppData folders from it.
            .env("USERPROFILE", home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_RUNTIME_DIR", home.join("run"))
            .env_remove("RUST_LOG")
            .output()
            .unwrap()
    }

    /// What `config path` prints. It must be in this home folder: the tests
    /// write there.
    fn config_path(&self) -> PathBuf {
        let out = self.run(&["config", "path"]);
        assert!(out.status.success(), "{}", stderr(&out));
        let path = PathBuf::from(stdout(&out).trim_end());
        assert!(path.ends_with("pinakin/config.toml"), "{}", path.display());
        let dir = path.ancestors().nth(2).unwrap();
        assert_eq!(dir.canonicalize().unwrap(), self.0.path().join(CONFIG_DIR).canonicalize().unwrap());
        path
    }

    fn assert_no_daemon(&self) {
        assert_eq!(stdout(&self.run(&["status"])), "daemon: not running\n");
    }
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn no_file_is_ok_and_none_is_written() {
    let home = Home::new();
    let path = home.config_path();

    let out = home.run(&["config", "check"]);

    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "ok (no config file, so the defaults apply)\n");
    assert!(!path.parent().unwrap().exists());
    home.assert_no_daemon();
}

#[test]
fn check_says_ok_or_where_the_mistake_is() {
    let home = Home::new();
    let path = home.config_path();
    fs::create_dir(path.parent().unwrap()).unwrap();

    fs::write(&path, "[recording]\nfps = 60\n").unwrap();
    let out = home.run(&["config", "check"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "ok\n");

    for (text, mistake) in [
        ("[recording\nfps = 60\n", "line 1, column 11: "),
        ("[recording]\nfps = 0\n", "line 2, column 7: fps must be between 1 and 120, got 0\n"),
    ] {
        fs::write(&path, text).unwrap();
        let out = home.run(&["config", "check"]);
        assert_eq!(out.status.code(), Some(1), "{text:?}");
        assert_eq!(stdout(&out), "", "{text:?}");
        let start =
            format!("pinakin: error [config_invalid]: invalid config file {}: {mistake}", path.display());
        assert!(stderr(&out).starts_with(&start), "{}", stderr(&out));
    }
    home.assert_no_daemon();
}
