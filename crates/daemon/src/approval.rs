//! Agent approval (5.4, R3): the user allows an agent through a desktop
//! notification with Allow and Deny buttons.
//!
//! `agent_approval` decides when to ask: `ask-once` asks on a client's first
//! request and remembers the answer "allow" in
//! `$XDG_STATE_HOME/pinakin/approvals.json`; `always` asks every time;
//! `never` doesn't ask.
//!
//! There is a prompt on Linux and on Windows (D127). Elsewhere asking fails
//! with `approval_unavailable`, so an agent is never let in unasked (D113).

use std::collections::BTreeMap;
#[cfg(target_os = "linux")]
use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Local;
#[cfg(target_os = "linux")]
use futures_util::StreamExt;
use pinakin_core::Desktop;
use pinakin_core::config::AgentApproval;
use serde::{Deserialize, Serialize};
#[cfg(target_os = "linux")]
use zbus::zvariant::Value;

use crate::protocol::ErrorReply;

#[cfg(windows)]
#[path = "windows/toast.rs"]
mod toast;
#[cfg(windows)]
use toast::ask;

/// How long a prompt waits for an answer.
pub const APPROVAL_TIMEOUT: Duration = Duration::from_secs(60);

/// The most characters of an agent's name, and of what it wants to do, that
/// a prompt shows.
const NAME_CHARS: usize = 32;
const WHAT_CHARS: usize = 80;

#[cfg(target_os = "linux")]
const BUS_NAME: &str = "org.freedesktop.Notifications";
#[cfg(target_os = "linux")]
const PATH: &str = "/org/freedesktop/Notifications";
#[cfg(target_os = "linux")]
const INTERFACE: &str = "org.freedesktop.Notifications";
/// How long to wait for an action after the prompt closed.
#[cfg(target_os = "linux")]
const LATE_ACTION: Duration = Duration::from_millis(200);
#[cfg(any(target_os = "linux", windows))]
const ALLOW: &str = "allow";
#[cfg(target_os = "linux")]
const DENY: &str = "deny";

/// Clients allowed under `ask-once`, by name, with when they were allowed.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Remembered {
    #[serde(default)]
    clients: BTreeMap<String, String>,
}

pub(crate) struct Approvals {
    /// `None` remembers nothing between requests (only in tests).
    store: Option<PathBuf>,
    timeout: Duration,
    /// One prompt at a time, so parallel requests from a new agent ask once.
    turn: tokio::sync::Mutex<()>,
}

impl Approvals {
    pub(crate) fn new(store: Option<PathBuf>, timeout: Duration) -> Self {
        Approvals { store, timeout, turn: tokio::sync::Mutex::new(()) }
    }

    /// `$XDG_STATE_HOME/pinakin/approvals.json`.
    pub fn default_path() -> Option<PathBuf> {
        default_path()
    }

    /// Succeeds when `client` may go ahead with `what` (e.g. "take a
    /// screenshot of display eDP-1"), asking the user if the policy says so.
    pub(crate) async fn require(
        &self,
        client: &str,
        what: &str,
        policy: AgentApproval,
        desktop: impl AsyncFnOnce() -> Result<Desktop, ErrorReply>,
    ) -> Result<(), ErrorReply> {
        if policy == AgentApproval::Never {
            return Ok(());
        }
        let _turn = self.turn.lock().await;
        let once = policy == AgentApproval::AskOnce;
        if once && self.is_remembered(client) {
            return Ok(());
        }
        let (summary, body) = question(client, what, once);
        if !ask(desktop, &summary, &body, self.timeout).await? {
            return Err(ErrorReply::new(
                "consent_denied",
                format!("the user did not allow {client} to {what}"),
            ));
        }
        if once {
            self.remember(client);
        }
        Ok(())
    }

    fn load(&self) -> Remembered {
        let Some(path) = &self.store else { return Remembered::default() };
        load(path)
    }

    fn is_remembered(&self, client: &str) -> bool {
        self.load().clients.contains_key(client)
    }

    fn remember(&self, client: &str) {
        let Some(path) = &self.store else { return };
        let mut remembered = self.load();
        remembered.clients.insert(client.to_owned(), Local::now().to_rfc3339());
        if let Err(e) = save(path, &remembered) {
            tracing::warn!(error = %e, "saving approvals failed; Pinakin will ask again");
        }
    }
}

/// The title and the text of a prompt. The text has one line per sentence:
/// what the agent wants, and that Pinakin won't ask again.
fn question(client: &str, what: &str, once: bool) -> (String, String) {
    let (mut client, what) = (one_line(client, NAME_CHARS), one_line(what, WHAT_CHARS));
    if client.is_empty() {
        // As the MCP server calls an agent that gives no name.
        client = "unknown-agent".to_owned();
    }
    let summary = format!("Allow {client} to see your screen?");
    let mut body = format!("{client} wants to {what}.");
    if once {
        body += &format!("\nIf you allow it, Pinakin won't ask again for {client}.");
    }
    (summary, body)
}

/// `text` as one line of at most `max` characters. The agent picks its name
/// and what it asks for, and neither may push the rest of the prompt out of
/// sight or turn it around.
fn one_line(text: &str, max: usize) -> String {
    let gap = |c: char| match c {
        // XML doesn't allow these two.
        '\u{fffe}' | '\u{ffff}' => true,
        // Nobody sees these.
        '\u{200b}' | '\u{2060}' | '\u{feff}' => true,
        // These change the direction of the text after them.
        '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => true,
        _ => c.is_whitespace() || c.is_control(),
    };
    let line = text.split(gap).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= max {
        return line;
    }
    // Both ends stay: a path ends in the name of the file.
    let (start, end) = (max / 2, (max - 1) / 2);
    chars[..start].iter().chain(&['…']).chain(&chars[chars.len() - end..]).collect()
}

/// `approvals.json` in the state folder: `$XDG_STATE_HOME/pinakin` on Linux
/// (see [`pinakin_core::paths::state_dir`]).
pub fn default_path() -> Option<PathBuf> {
    pinakin_core::paths::state_dir().map(|d| d.join("approvals.json"))
}

fn load(path: &Path) -> Remembered {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "approvals file is unreadable; asking again");
            Remembered::default()
        }),
        Err(_) => Remembered::default(),
    }
}

/// The clients allowed under `ask-once`: name to RFC 3339 time allowed.
pub fn remembered(path: &Path) -> BTreeMap<String, String> {
    load(path).clients
}

/// Forgets `client`, so Pinakin asks again on its next capture. Returns
/// whether it was remembered.
pub fn forget(path: &Path, client: &str) -> io::Result<bool> {
    let mut remembered = load(path);
    if remembered.clients.remove(client).is_none() {
        return Ok(false);
    }
    save(path, &remembered)?;
    Ok(true)
}

fn save(path: &Path, remembered: &Remembered) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        pinakin_core::private::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(remembered).map_err(io::Error::other)?;
    pinakin_core::private::file_options()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&tmp)?
        .write_all(&bytes)?;
    fs::rename(tmp, path)
}

fn unavailable(detail: impl std::fmt::Display) -> ErrorReply {
    #[cfg(target_os = "linux")]
    const NEEDS: &str = "It needs a notification server with action buttons; or set \
                         agent_approval = \"never\" under [privacy]";
    #[cfg(windows)]
    const NEEDS: &str = "It needs you at the unlocked PC, with notifications on for the PC and for Pinakin \
                         (Settings > System > Notifications); or set agent_approval = \"never\" under [privacy]";
    #[cfg(not(any(target_os = "linux", windows)))]
    const NEEDS: &str = "To let agents in without asking, set agent_approval = \"never\" under [privacy]";
    ErrorReply::new("approval_unavailable", format!("Pinakin could not ask for approval ({detail}). {NEEDS}"))
}

#[cfg(any(target_os = "linux", windows))]
fn nobody_answered(timeout: Duration) -> ErrorReply {
    ErrorReply::new(
        "approval_timeout",
        format!("nobody answered the approval prompt within {} s", timeout.as_secs()),
    )
}

/// Asks the user, and fails closed: there is no prompt here yet.
#[cfg(not(any(target_os = "linux", windows)))]
async fn ask(
    _desktop: impl AsyncFnOnce() -> Result<Desktop, ErrorReply>,
    _summary: &str,
    _body: &str,
    _timeout: Duration,
) -> Result<bool, ErrorReply> {
    Err(unavailable(format!("there is no approval prompt on {} yet", std::env::consts::OS)))
}

/// Shows a notification with Allow and Deny, and waits for the answer.
/// Dismissing it counts as Deny; no answer within `timeout` is an error.
#[cfg(target_os = "linux")]
async fn ask(
    desktop: impl AsyncFnOnce() -> Result<Desktop, ErrorReply>,
    summary: &str,
    body: &str,
    timeout: Duration,
) -> Result<bool, ErrorReply> {
    let desktop = desktop().await?;
    let proxy = zbus::Proxy::new(desktop.bus(), BUS_NAME, PATH, INTERFACE).await.map_err(unavailable)?;
    let caps: Vec<String> = proxy.call("GetCapabilities", &()).await.map_err(unavailable)?;
    if !caps.iter().any(|c| c == "actions") {
        return Err(unavailable("the notification server has no action buttons"));
    }
    // Subscribe before showing it, so a quick answer isn't missed.
    let mut actions = proxy.receive_signal("ActionInvoked").await.map_err(unavailable)?;
    let mut closed = proxy.receive_signal("NotificationClosed").await.map_err(unavailable)?;

    let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
    hints.insert("urgency", Value::U8(2));
    let id: u32 = proxy
        .call(
            "Notify",
            &("Pinakin", 0u32, "", summary, body, vec![ALLOW, "Allow", DENY, "Deny"], hints, 0i32),
        )
        .await
        .map_err(unavailable)?;

    let action_of = |msg: zbus::Message| {
        msg.body().deserialize::<(u32, String)>().ok().filter(|(n, _)| *n == id).map(|(_, key)| key)
    };
    let answer = async {
        loop {
            // Servers send ActionInvoked, then NotificationClosed: look at
            // actions first, so a click isn't read as a dismissal.
            tokio::select! {
                biased;
                Some(msg) = actions.next() => {
                    if let Some(key) = action_of(msg) {
                        return key == ALLOW;
                    }
                }
                Some(msg) = closed.next() => {
                    if msg.body().deserialize::<(u32, u32)>().is_ok_and(|(n, _)| n == id) {
                        // Allow for a server that closes first.
                        let late = async {
                            while let Some(msg) = actions.next().await {
                                if let Some(key) = action_of(msg) {
                                    return key == ALLOW;
                                }
                            }
                            false
                        };
                        return tokio::time::timeout(LATE_ACTION, late).await.unwrap_or(false);
                    }
                }
                else => return false,
            }
        }
    };
    match tokio::time::timeout(timeout, answer).await {
        Ok(allowed) => {
            // Some servers leave the notification up after an action.
            let _ = proxy.call_method("CloseNotification", &(id,)).await;
            Ok(allowed)
        }
        Err(_) => {
            let _ = proxy.call_method("CloseNotification", &(id,)).await;
            Err(nobody_answered(timeout))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The error when a client must be asked and there is no desktop to reach.
    const ASKING_FAILS: &str =
        if cfg!(any(target_os = "linux", windows)) { "no_session_bus" } else { "approval_unavailable" };

    #[tokio::test]
    async fn never_needs_no_bus() {
        let a = Approvals::new(None, APPROVAL_TIMEOUT);
        let no_bus = async || -> Result<Desktop, ErrorReply> { panic!("must not connect") };
        a.require("x", "look", AgentApproval::Never, no_bus).await.unwrap();
    }

    #[test]
    fn the_prompt_says_who_wants_what() {
        let (summary, body) = question("claude-code", "take a screenshot of display A", true);
        assert_eq!(summary, "Allow claude-code to see your screen?");
        assert_eq!(
            body,
            "claude-code wants to take a screenshot of display A.\n\
             If you allow it, Pinakin won't ask again for claude-code."
        );
        let (_, body) = question("claude-code", "take a screenshot of display A", false);
        assert_eq!(body, "claude-code wants to take a screenshot of display A.");
    }

    #[test]
    fn what_an_agent_sends_cannot_hide_the_question() {
        let long = "x".repeat(60_000);
        let (summary, body) =
            question(&format!("claude\r\n\n\ncode{long}"), &format!("look\u{2028}{long}"), true);
        assert!(summary.starts_with("Allow claude codexxx") && summary.ends_with("xxx to see your screen?"));
        let lines: Vec<&str> = body.split(char::is_control).collect();
        assert_eq!(lines.len(), 2, "{body}");
        assert!(lines[0].contains("xxx wants to look xxx"), "{body}");
        assert!(
            lines[1].starts_with("If you allow it, Pinakin won't ask again for claude codexxx"),
            "{body}"
        );
        assert!(body.chars().count() < 250, "{body}");
    }

    #[test]
    fn an_agent_with_nothing_to_read_in_its_name_is_unknown() {
        for name in ["", " \n", "\u{0}\u{7f}", "\u{202e}\u{2069}", "\u{200b}\u{feff}", "\u{ffff}"] {
            let (summary, body) = question(name, "look", false);
            assert_eq!(summary, "Allow unknown-agent to see your screen?", "{name:?}");
            assert_eq!(body, "unknown-agent wants to look.");
        }
    }

    #[test]
    fn a_line_keeps_both_ends_and_loses_what_is_no_text() {
        assert_eq!(one_line(" a\tb\u{0}\u{1b}c\u{202e}d\u{2067}\u{200b}e\u{ffff} ", 40), "a b c d e");
        assert_eq!(one_line("日本語 é ا 🙂", 40), "日本語 é ا 🙂");
        assert_eq!(one_line("12345", 5), "12345");
        assert_eq!(one_line("123456", 5), "12…56");
        assert_eq!(one_line("1234567", 6), "123…67");
        let path = format!("see frames of the recording {}/pinakin-1.mp4", "d/".repeat(200));
        let line = one_line(&path, WHAT_CHARS);
        assert_eq!(line.chars().count(), WHAT_CHARS);
        assert!(line.starts_with("see frames of the recording d/") && line.ends_with("/pinakin-1.mp4"));
    }

    #[tokio::test]
    async fn remembered_clients_are_not_asked_under_ask_once() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("state/approvals.json");
        let a = Approvals::new(Some(path.clone()), APPROVAL_TIMEOUT);
        a.remember("claude-code");

        let no_bus = async || -> Result<Desktop, ErrorReply> { panic!("must not connect") };
        a.require("claude-code", "look", AgentApproval::AskOnce, no_bus).await.unwrap();

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"claude-code\""), "{text}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[tokio::test]
    async fn a_forgotten_client_is_asked_again() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("approvals.json");
        let a = Approvals::new(Some(path.clone()), APPROVAL_TIMEOUT);
        a.remember("claude-code");
        a.remember("codex");
        assert_eq!(remembered(&path).keys().collect::<Vec<_>>(), ["claude-code", "codex"]);

        assert!(forget(&path, "claude-code").unwrap());
        assert!(!forget(&path, "claude-code").unwrap());
        assert!(!a.is_remembered("claude-code"));
        assert!(a.is_remembered("codex"));
        let failing = async || Err(ErrorReply::new("no_session_bus", "none"));
        let err = a.require("claude-code", "look", AgentApproval::AskOnce, failing).await.unwrap_err();
        assert_eq!(err.code, ASKING_FAILS, "a forgotten client must be asked");
    }

    #[tokio::test]
    async fn a_broken_store_means_asking_again() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("approvals.json");
        fs::write(&path, "{not json").unwrap();
        let a = Approvals::new(Some(path), APPROVAL_TIMEOUT);
        assert!(!a.is_remembered("claude-code"));
        let failing = async || Err(ErrorReply::new("no_session_bus", "none"));
        let err = a.require("claude-code", "look", AgentApproval::AskOnce, failing).await.unwrap_err();
        assert_eq!(err.code, ASKING_FAILS);
    }
}
