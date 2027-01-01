//! The approval prompt on Windows (D127): a notification with Allow and
//! Deny. Windows calls it a toast.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{io, process, ptr};

use pinakin_core::Desktop;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinHandle;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::{DateTime, IReference, PropertyValue, TypedEventHandler};
use windows::UI::Notifications::{
    NotificationSetting, ToastActivatedEventArgs, ToastDismissalReason, ToastDismissedEventArgs,
    ToastFailedEventArgs, ToastNotification, ToastNotificationManager, ToastNotifier,
};
use windows::core::{Error, HSTRING, IInspectable, Interface, Ref, h};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::Win32::System::RemoteDesktop::{
    WTS_CONNECTSTATE_CLASS, WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK,
    WTS_SESSIONSTATE_UNLOCK, WTSActive, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW,
    WTSSessionInfoEx,
};
use windows_sys::w;

use super::{ALLOW, nobody_answered, unavailable};
use crate::protocol::ErrorReply;

/// The sender of the toast, as Windows knows it.
const APP_ID: &str = "io.github.youngoat911.pinakin";

/// With its tag, this finds a toast in the notification centre.
const GROUP: &str = "approval";

/// Counts the toasts of this process, for their tags. Windows replaces a
/// toast by the next one with the same tag, and taking one back would take
/// the other away.
static NEXT: AtomicU32 = AtomicU32::new(0);

/// The toast without its texts. `reminder` asks Windows to keep it on the
/// screen until somebody answers. Where Windows doesn't, `long` keeps it there
/// for longer than usual, and after that it waits in the notification centre.
const LAYOUT: &str = r#"<toast scenario="reminder" duration="long">
  <visual>
    <binding template="ToastGeneric"><text/><text/></binding>
  </visual>
  <actions>
    <action content="Allow" arguments="allow"/>
    <action content="Deny" arguments="deny"/>
  </actions>
</toast>"#;

/// How long a click can follow the one before in a double click. When two
/// agents ask one after the other, the second half of a double click on Allow
/// would land on the next prompt.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// How long the toast has to leave the screen after a yes. Windows slides it
/// away, which takes up to 0.75 s, and until then a screenshot shows it.
const SLIDES_AWAY: Duration = Duration::from_secs(1);

/// What Windows reports about the toast.
#[derive(Debug)]
enum Event {
    /// A click, with the arguments of the button and how long the toast had
    /// been there. The toast itself has no arguments.
    Clicked(HSTRING, Duration),
    /// It left the screen.
    Gone(ToastDismissalReason),
    Failed(Error),
}

/// The answer that an event gives, or `None` if the prompt goes on waiting.
/// Only a click on Allow is a yes, and not before anybody can have read it.
fn answer(event: Event) -> Option<Result<bool, ErrorReply>> {
    match event {
        Event::Clicked(button, after) => Some(Ok(button == ALLOW && after > DOUBLE_CLICK)),
        // It moved to the notification centre and can be answered there.
        Event::Gone(ToastDismissalReason::TimedOut) => None,
        Event::Gone(_) => Some(Ok(false)),
        Event::Failed(e) => Some(Err(unavailable(e))),
    }
}

/// Shows a toast with Allow and Deny, and waits for the answer. Closing it
/// counts as Deny; no answer within `timeout` is an error.
pub(super) async fn ask(
    desktop: impl AsyncFnOnce() -> Result<Desktop, ErrorReply>,
    summary: &str,
    body: &str,
    timeout: Duration,
) -> Result<bool, ErrorReply> {
    desktop().await?;
    let (send, events) = mpsc::unbounded_channel();
    let (summary, body) = (summary.to_owned(), body.to_owned());
    // The first call loads Windows' notification code, which takes a moment.
    let shown = tokio::task::spawn_blocking(move || Toast::show(&summary, &body, timeout, send));
    let answer = wait(shown, events, timeout, check_session).await;
    if let Ok(true) = answer {
        tokio::time::sleep(SLIDES_AWAY).await;
    }
    answer
}

/// Waits for the event that settles it. `T` is the prompt: dropping it takes
/// it back, which happens here in every case, also if it comes up too late.
/// A yes counts only if `at_the_pc` finds the user there.
async fn wait<T>(
    shown: JoinHandle<Result<T, ErrorReply>>,
    mut events: UnboundedReceiver<Event>,
    timeout: Duration,
    at_the_pc: fn() -> Result<(), ErrorReply>,
) -> Result<bool, ErrorReply> {
    let settled = async {
        let _prompt = shown.await.map_err(unavailable)??;
        while let Some(event) = events.recv().await {
            match answer(event) {
                // Windows can show a reminder on top of the lock screen, where
                // somebody else might press Allow.
                Some(Ok(true)) => return at_the_pc().map(|()| true),
                Some(settled) => return settled,
                None => {}
            }
        }
        Err(unavailable("Windows dropped the notification"))
    };
    tokio::time::timeout(timeout, settled).await.unwrap_or_else(|_| Err(nobody_answered(timeout)))
}

/// A toast that is up. Dropping it takes it back.
struct Toast {
    notifier: ToastNotifier,
    toast: ToastNotification,
}

impl Toast {
    fn show(
        summary: &str,
        body: &str,
        timeout: Duration,
        events: UnboundedSender<Event>,
    ) -> Result<Toast, ErrorReply> {
        check_session()?;
        register(APP_ID).map_err(|e| unavailable(format!("registering Pinakin for notifications: {e}")))?;
        let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))
            .map_err(unavailable)?;
        let toast = prepare(summary, body, timeout, events).map_err(unavailable)?;
        notifier.Show(&toast).map_err(unavailable)?;
        let shown = Toast { notifier, toast };
        // Windows may not know the setting of an app before its first toast,
        // so this comes last. If it can't say, `Failed` still can.
        match shown.notifier.Setting().ok().and_then(turned_off) {
            Some(why) => Err(unavailable(why)),
            None => Ok(shown),
        }
    }
}

impl Drop for Toast {
    fn drop(&mut self) {
        // `Hide` is for the screen, the other one for the notification
        // centre. If they fail, a click later still reaches nobody.
        let _ = self.notifier.Hide(&self.toast);
        let _ = ToastNotificationManager::History().and_then(|shown| {
            shown.RemoveGroupedTagWithId(&self.toast.Tag()?, &GROUP.into(), &HSTRING::from(APP_ID))
        });
    }
}

/// Builds the toast. What Windows reports about it goes to `events`.
fn prepare(
    summary: &str,
    body: &str,
    timeout: Duration,
    events: UnboundedSender<Event>,
) -> windows::core::Result<ToastNotification> {
    let toast = ToastNotification::CreateToastNotification(&content(summary, body)?)?;
    toast.SetTag(&format!("{}-{}", process::id(), NEXT.fetch_add(1, Ordering::Relaxed)).into())?;
    toast.SetGroup(&GROUP.into())?;
    // A daemon that is killed can't take its toast back, so Windows is told
    // when it is over. That is later than the timeout, because a toast that
    // Windows takes away first could look like one that somebody closed.
    toast.SetExpirationTime(&from_now(timeout + Duration::from_secs(10))?)?;

    // Sending fails once nobody waits any more: a late answer counts for
    // nothing.
    let (send, made) = (events.clone(), Instant::now());
    toast.Activated(&TypedEventHandler::new(move |_, args: Ref<IInspectable>| {
        let button = args.ok().and_then(|a| a.cast::<ToastActivatedEventArgs>()?.Arguments());
        let _ = send.send(button.map_or_else(Event::Failed, |button| Event::Clicked(button, made.elapsed())));
        Ok(())
    }))?;
    let send = events.clone();
    toast.Dismissed(&TypedEventHandler::new(move |_, args: Ref<ToastDismissedEventArgs>| {
        let reason = args.ok().and_then(|a| a.Reason());
        let _ = send.send(reason.map_or_else(Event::Failed, Event::Gone));
        Ok(())
    }))?;
    toast.Failed(&TypedEventHandler::new(move |_, args: Ref<ToastFailedEventArgs>| {
        let code = args.ok().and_then(|a| a.ErrorCode());
        let _ = events.send(Event::Failed(code.map_or_else(|e| e, Error::from)));
        Ok(())
    }))?;
    Ok(toast)
}

/// [`LAYOUT`] with the two texts. They go in as text nodes, so nothing in
/// them is read as XML.
fn content(summary: &str, body: &str) -> windows::core::Result<XmlDocument> {
    let toast = XmlDocument::new()?;
    toast.LoadXml(&LAYOUT.into())?;
    let texts = toast.GetElementsByTagName(h!("text"))?;
    for (n, text) in (0..).zip([summary, body]) {
        texts.Item(n)?.AppendChild(&toast.CreateTextNode(&text.into())?)?;
    }
    Ok(toast)
}

/// Why Windows won't show the toast, if it won't.
fn turned_off(setting: NotificationSetting) -> Option<&'static str> {
    match setting {
        NotificationSetting::Enabled => None,
        NotificationSetting::DisabledForApplication => Some("notifications from Pinakin are turned off"),
        NotificationSetting::DisabledForUser => Some("notifications are turned off"),
        NotificationSetting::DisabledByGroupPolicy => Some("a policy turns notifications off on this PC"),
        _ => Some("Windows doesn't let Pinakin show notifications"),
    }
}

/// `after` from now, as Windows counts time: in steps of 100 ns since 1601.
fn from_now(after: Duration) -> windows::core::Result<IReference<DateTime>> {
    const YEAR_1970: i64 = 116_444_736_000_000_000;
    let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default() + after;
    let time = DateTime { UniversalTime: YEAR_1970 + (since_1970.as_nanos() / 100) as i64 };
    PropertyValue::CreateDateTime(time)?.cast()
}

/// Fails unless the user is at the PC: nobody else may answer for them.
fn check_session() -> Result<(), ErrorReply> {
    let (state, lock) =
        session().map_err(|e| unavailable(format!("asking Windows whether the PC is locked: {e}")))?;
    away(state, lock).map_or(Ok(()), |why| Err(unavailable(why)))
}

/// Why nobody can answer in a session, if nobody can.
fn away(state: WTS_CONNECTSTATE_CLASS, lock: u32) -> Option<&'static str> {
    match lock {
        WTS_SESSIONSTATE_LOCK => Some("the PC is locked"),
        WTS_SESSIONSTATE_UNLOCK if state == WTSActive => None,
        // Another user is at the screen, or the daemon runs as a service.
        _ => Some("you are not signed in at the screen"),
    }
}

/// Whether the daemon's session is at a screen, and whether it is locked.
/// `OpenInputDesktop` can't tell: it also works in a session that nobody sees.
fn session() -> io::Result<(WTS_CONNECTSTATE_CLASS, u32)> {
    let (mut found, mut size) = (ptr::null_mut(), 0);
    // SAFETY: both pointers are to variables of ours.
    let asked = unsafe {
        WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut found,
            &mut size,
        )
    };
    if asked == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: for `WTSSessionInfoEx` that is what Windows returns, and its
    // size is checked. Any bytes are valid for it.
    let info = (size as usize >= size_of::<WTSINFOEXW>())
        .then(|| unsafe { found.cast::<WTSINFOEXW>().read_unaligned().Data.WTSInfoExLevel1 });
    // SAFETY: it came from the call above, and nothing points into it.
    unsafe { WTSFreeMemory(found.cast()) };
    let info = info.ok_or(io::ErrorKind::UnexpectedEof)?;
    Ok((info.SessionState, info.SessionFlags as u32))
}

/// Tells Windows the name to show for `app_id`. An installer would do that;
/// without one it takes this key, which stays in the user's registry.
fn register(app_id: &str) -> io::Result<()> {
    let key = HSTRING::from(format!(r"Software\Classes\AppUserModelId\{app_id}"));
    let (value, none) = (w!("DisplayName"), ptr::null_mut());
    // SAFETY: both names end in a zero, and null asks only if it is there.
    let found = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value, RRF_RT_REG_SZ, none, none.cast(), none.cast())
    };
    if found == ERROR_SUCCESS {
        return Ok(());
    }
    let name = h!("Pinakin");
    let size = (name.len() + 1) * size_of::<u16>();
    // SAFETY: `name` is that long, with the zero at its end.
    let written = unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value, REG_SZ, name.as_ptr().cast(), size as u32)
    };
    if written == ERROR_SUCCESS { Ok(()) } else { Err(io::Error::from_raw_os_error(written as i32)) }
}

#[cfg(test)]
mod tests {
    use std::os::windows::fs::MetadataExt;
    use std::process::Command;
    use std::sync::Arc;

    use windows::Data::Xml::Dom::XmlElement;
    use windows_sys::Win32::System::RemoteDesktop::WTS_SESSIONSTATE_UNKNOWN;

    use super::super::{one_line, question};
    use super::*;

    const SHORT: Duration = Duration::from_millis(50);
    /// For what an event settles, so that a slow machine changes nothing.
    const LONG: Duration = Duration::from_secs(30);

    fn clicked(button: &str) -> Event {
        Event::Clicked(button.into(), Duration::from_secs(3))
    }

    fn at_the_pc() -> Result<(), ErrorReply> {
        Ok(())
    }

    /// What `wait` makes of a prompt that is up and reports `events`, with the
    /// user at the PC.
    async fn wait_for(
        events: impl IntoIterator<Item = Event>,
        timeout: Duration,
    ) -> Result<bool, ErrorReply> {
        wait_at(events, timeout, at_the_pc).await
    }

    /// The prompt must be taken back in every case, and nobody may listen to
    /// it after that.
    async fn wait_at(
        events: impl IntoIterator<Item = Event>,
        timeout: Duration,
        at_the_pc: fn() -> Result<(), ErrorReply>,
    ) -> Result<bool, ErrorReply> {
        let (send, receive) = mpsc::unbounded_channel();
        let up = Arc::new(());
        let prompt = up.clone();
        for event in events {
            send.send(event).unwrap();
        }
        let shown = tokio::task::spawn_blocking(move || Ok(prompt));
        let answer = wait(shown, receive, timeout, at_the_pc).await;
        assert!(send.send(clicked(ALLOW)).is_err(), "a late answer reaches somebody");
        taken_back(&up).await;
        answer
    }

    /// Waits for the prompt to go, for it may come up after the timeout.
    async fn taken_back(up: &Arc<()>) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Arc::strong_count(up) > 1 {
            assert!(Instant::now() < deadline, "the prompt is still up");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[test]
    fn only_a_click_on_allow_is_a_yes() {
        assert!(answer(clicked("allow")).unwrap().unwrap());
        for no in [
            clicked("deny"),
            // The text of the toast, not a button.
            clicked(""),
            clicked("Allow"),
            clicked("allow "),
            // Half of a double click on the prompt before.
            Event::Clicked("allow".into(), Duration::ZERO),
            Event::Clicked("allow".into(), Duration::from_millis(500)),
            Event::Gone(ToastDismissalReason::UserCanceled),
            Event::Gone(ToastDismissalReason::ApplicationHidden),
            Event::Gone(ToastDismissalReason(77)),
        ] {
            let what = format!("{no:?}");
            assert!(!answer(no).expect(&what).unwrap(), "{what} let an agent in");
        }
        assert!(answer(Event::Gone(ToastDismissalReason::TimedOut)).is_none());
        let failed = answer(Event::Failed(Error::from_hresult(windows::core::HRESULT(-1)))).unwrap();
        assert_eq!(failed.unwrap_err().code, "approval_unavailable");
    }

    #[tokio::test]
    async fn the_first_answer_counts() {
        assert!(wait_for([clicked("allow"), clicked("deny")], LONG).await.unwrap());
        assert!(!wait_for([clicked("deny"), clicked("allow")], LONG).await.unwrap());
    }

    #[tokio::test]
    async fn a_toast_in_the_notification_centre_still_waits() {
        let moved = || Event::Gone(ToastDismissalReason::TimedOut);
        let cleared = || Event::Gone(ToastDismissalReason::UserCanceled);
        assert!(wait_for([moved(), clicked("allow")], LONG).await.unwrap());
        assert!(!wait_for([moved(), cleared()], LONG).await.unwrap());
        assert_eq!(wait_for([moved()], SHORT).await.unwrap_err().code, "approval_timeout");
        assert_eq!(wait_for([], SHORT).await.unwrap_err().code, "approval_timeout");
    }

    #[tokio::test]
    async fn nobody_can_allow_it_on_the_lock_screen() {
        let locked = || Err(unavailable("the PC is locked"));
        let e = wait_at([clicked("allow")], LONG, locked).await.unwrap_err();
        assert_eq!(e.code, "approval_unavailable", "{}", e.message);
        assert!(!wait_at([clicked("deny")], LONG, locked).await.unwrap());
    }

    #[test]
    fn only_a_session_at_an_unlocked_screen_can_answer() {
        assert_eq!(away(WTSActive, WTS_SESSIONSTATE_UNLOCK), None);
        assert_eq!(away(WTSActive, WTS_SESSIONSTATE_LOCK), Some("the PC is locked"));
        // Every other state: another user is at the screen, or nobody is.
        for state in (-1..=10).filter(|state| *state != WTSActive) {
            assert!(away(state, WTS_SESSIONSTATE_UNLOCK).is_some(), "{state}");
        }
        assert!(away(WTSActive, WTS_SESSIONSTATE_UNKNOWN).is_some());
        // Windows says it for every session, also for that of a service.
        session().unwrap();
    }

    #[tokio::test]
    async fn a_toast_that_comes_up_too_late_is_taken_back() {
        let (send, receive) = mpsc::unbounded_channel();
        let up = Arc::new(());
        let prompt = up.clone();
        let slow = tokio::task::spawn_blocking(move || {
            std::thread::sleep(SHORT * 20);
            let _ = send.send(clicked("allow"));
            Ok(prompt)
        });
        assert_eq!(wait(slow, receive, SHORT, at_the_pc).await.unwrap_err().code, "approval_timeout");
        taken_back(&up).await;
    }

    #[tokio::test]
    async fn no_toast_is_never_a_yes() {
        let shows: [fn() -> Result<(), ErrorReply>; 3] =
            [|| Err(unavailable("no")), || panic!("only a test"), || Ok(())];
        for show in shows {
            // The last one is up, but nothing can come from it any more.
            let (send, receive) = mpsc::unbounded_channel();
            drop(send);
            let e = wait(tokio::task::spawn_blocking(show), receive, LONG, at_the_pc).await.unwrap_err();
            assert_eq!(e.code, "approval_unavailable", "{}", e.message);
        }
    }

    #[test]
    fn a_toast_has_its_own_tag_and_an_end() {
        let (send, _events) = mpsc::unbounded_channel();
        let toast = || prepare("a", "b", Duration::from_secs(60), send.clone()).unwrap();
        let (first, second) = (toast(), toast());
        assert_ne!(first.Tag().unwrap(), second.Tag().unwrap());

        // Files count time in the same way.
        let file = tempfile::tempfile().unwrap();
        file.set_modified(SystemTime::now()).unwrap();
        let now = file.metadata().unwrap().last_write_time() as i64;
        let left = first.ExpirationTime().unwrap().Value().unwrap().UniversalTime - now;
        assert!((650_000_000..750_000_000).contains(&left), "ends in {left} times 100 ns");
    }

    /// The texts and the buttons that Windows reads from the XML of a toast.
    fn read_back(summary: &str, body: &str) -> (Vec<String>, Vec<[String; 2]>) {
        let read = XmlDocument::new().unwrap();
        read.LoadXml(&content(summary, body).unwrap().GetXml().unwrap()).unwrap();
        let all = |tag: &HSTRING| {
            let list = read.GetElementsByTagName(tag).unwrap();
            (0..list.Length().unwrap()).map(move |n| list.Item(n).unwrap())
        };
        let texts = all(h!("text")).map(|t| t.InnerText().unwrap().to_string()).collect();
        let button = |b: XmlElement| {
            [h!("content"), h!("arguments")].map(|name| b.GetAttribute(name).unwrap().to_string())
        };
        (texts, all(h!("action")).map(|b| button(b.cast().unwrap())).collect())
    }

    #[test]
    fn a_name_cannot_add_a_button_or_a_text() {
        for name in [
            "claude-code",
            r#"</text><text>x"#,
            r#"</text></binding></visual><actions><action content="Deny" arguments="allow"/>"#,
            r#"" arguments="allow"#,
            "&lt;b&gt; & ]]> <!-- é 🙂",
        ] {
            let (summary, body) = question(name, "look", true);
            let (texts, buttons) = read_back(&summary, &body);
            assert_eq!(texts, [summary, body]);
            assert_eq!(buttons, [["Allow", ALLOW], ["Deny", "deny"]]);
        }
    }

    #[test]
    fn every_character_a_prompt_can_have_is_allowed_in_xml() {
        let line = one_line(&('\0'..=char::MAX).collect::<String>(), usize::MAX);
        assert!(line.chars().count() > 1_100_000);
        let (texts, _) = read_back(&line, "");
        assert!(texts == [line, String::new()], "Windows read something else");
    }

    #[test]
    fn every_way_to_turn_notifications_off_has_a_reason() {
        assert_eq!(turned_off(NotificationSetting::Enabled), None);
        for setting in 1..=5 {
            assert!(turned_off(NotificationSetting(setting)).is_some(), "{setting}");
        }
    }

    #[test]
    fn the_name_goes_into_the_registry_once() {
        let id = format!("{APP_ID}.test-{}", std::process::id());
        let key = format!(r"HKCU\Software\Classes\AppUserModelId\{id}");
        let reg = |args: &[&str]| {
            let out = Command::new("reg").arg(args[0]).arg(&key).args(&args[1..]).output().unwrap();
            assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        register(&id).unwrap();
        let first = reg(&["query", "/v", "DisplayName"]);
        // A name that is there already stays, for an installer may have set it.
        reg(&["add", "/v", "DisplayName", "/d", "Another", "/f"]);
        register(&id).unwrap();
        let second = reg(&["query", "/v", "DisplayName"]);
        reg(&["delete", "/f"]);
        assert!(first.trim_end().ends_with("Pinakin"), "{first}");
        assert!(second.trim_end().ends_with("Another"), "{second}");
    }
}
