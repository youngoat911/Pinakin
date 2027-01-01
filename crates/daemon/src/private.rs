//! Private mode, and when it ends by itself (D136).

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Nothing runs while the time goes by: whoever asks compares the clock with
/// the end. So there is no timer that could still fire for an earlier
/// `private on`, and each switch replaces everything that was set before.
#[derive(Debug)]
pub(crate) struct PrivateMode(Mutex<Mode>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    /// `until` is on the clock that nobody can set. It may stand still while
    /// the computer sleeps, so private mode can end late, but never early.
    On {
        until: Option<Instant>,
    },
}

impl Mode {
    pub(crate) fn is_on(self) -> bool {
        self != Mode::Off
    }

    /// Whole seconds until it ends by itself, rounded up: 0 would say that it
    /// has ended.
    pub(crate) fn secs_left(self, now: Instant) -> Option<u64> {
        match self {
            Mode::On { until: Some(until) } => {
                let left = until.saturating_duration_since(now);
                Some(left.as_secs() + u64::from(left.subsec_nanos() > 0))
            }
            _ => None,
        }
    }
}

impl PrivateMode {
    pub(crate) fn new(on: bool) -> Self {
        PrivateMode(Mutex::new(if on { Mode::On { until: None } } else { Mode::Off }))
    }

    pub(crate) fn get(&self, now: Instant) -> Mode {
        *self.lock(now)
    }

    /// Switches it on, for `time` or until the next switch, or off. `None`
    /// flips it.
    pub(crate) fn switch(&self, on: Option<bool>, time: Option<Duration>, now: Instant) -> Mode {
        let mut mode = self.lock(now);
        let on = on.unwrap_or(!mode.is_on());
        *mode = if on { Mode::On { until: time.map(|t| now + t) } } else { Mode::Off };
        *mode
    }

    /// The mode as it is at `now`.
    fn lock(&self, now: Instant) -> MutexGuard<'_, Mode> {
        let mut mode = self.0.lock().unwrap();
        if matches!(*mode, Mode::On { until: Some(until) } if until <= now) {
            tracing::info!("private mode ended, its time is up");
            *mode = Mode::Off;
        }
        mode
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn it_ends_when_the_time_is_up_and_not_before() {
        let private = PrivateMode::new(false);
        let start = Instant::now();
        let tick = Duration::from_nanos(1);

        assert_eq!(private.switch(Some(true), Some(MINUTE), start).secs_left(start), Some(60));

        let last = private.get(start + MINUTE - tick);
        assert_eq!((last.is_on(), last.secs_left(start + MINUTE - tick)), (true, Some(1)));
        assert_eq!(private.get(start + MINUTE), Mode::Off);
    }

    #[test]
    fn every_switch_replaces_the_time() {
        let start = Instant::now();
        let later = start + MINUTE * 5;
        for (on, time, mode) in [
            (Some(true), None, Mode::On { until: None }),
            (Some(true), Some(MINUTE * 9), Mode::On { until: Some(start + MINUTE * 9) }),
            (Some(false), None, Mode::Off),
            (None, None, Mode::Off),
        ] {
            let private = PrivateMode::new(false);
            private.switch(Some(true), Some(MINUTE), start);
            assert_eq!(private.switch(on, time, start), mode);
            assert_eq!(private.get(later), mode, "{on:?} for {time:?}");
        }
    }

    #[test]
    fn a_toggle_after_the_end_switches_it_on() {
        let private = PrivateMode::new(false);
        let start = Instant::now();
        private.switch(Some(true), Some(MINUTE), start);
        assert!(private.switch(None, None, start + MINUTE).is_on());
    }
}
