//! `pinakin completions`, on every system.

use std::process::{Command, Output};

fn completions(shell: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pinakin")).args(["completions", shell]).output().unwrap()
}

#[test]
fn every_shell_gets_a_script_with_commands_and_options() {
    // What makes the script count for `pinakin` in each shell.
    for (shell, hook) in [
        ("bash", "complete -F _pinakin "),
        ("zsh", "#compdef pinakin\n"),
        ("fish", "complete -c pinakin "),
        ("powershell", "Register-ArgumentCompleter -Native -CommandName 'pinakin' "),
    ] {
        let out = completions(shell);
        let script = String::from_utf8(out.stdout).unwrap();
        assert!(out.status.success(), "{shell}: {}", String::from_utf8_lossy(&out.stderr));
        for word in [hook, "shot", "toggle", "private", "region", "display"] {
            assert!(script.contains(word), "{shell} has no {word:?}");
        }
    }
}

#[test]
fn an_unknown_shell_is_refused() {
    let out = completions("tcsh");
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("bash"), "it names the shells there are");
}
