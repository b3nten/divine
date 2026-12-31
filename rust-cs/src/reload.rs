//! Pure debounce and polling state for automatic hot reload.

use std::time::{Duration, Instant};

const DEFAULT_POLL: Duration = Duration::from_millis(200);
const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(150);

#[derive(Debug)]
pub(crate) struct ReloadState {
    live: [u8; 32],
    interval: Duration,
    debounce: Duration,
    last_poll: Option<Instant>,
    pending: Option<([u8; 32], Instant)>,
    attempted: Option<[u8; 32]>,
    error: Option<String>,
}

impl ReloadState {
    pub(crate) fn new(live: [u8; 32]) -> Self {
        Self {
            live,
            interval: DEFAULT_POLL,
            debounce: DEFAULT_DEBOUNCE,
            last_poll: None,
            pending: None,
            attempted: None,
            error: None,
        }
    }

    pub(crate) fn configure(&mut self, interval: Duration, debounce: Duration) {
        self.interval = interval;
        self.debounce = debounce;
    }

    pub(crate) fn due(&mut self, now: Instant) -> bool {
        if self
            .last_poll
            .is_some_and(|at| now.saturating_duration_since(at) < self.interval)
        {
            return false;
        }
        self.last_poll = Some(now);
        true
    }

    pub(crate) fn observe(&mut self, now: Instant, hash: [u8; 32]) -> bool {
        self.error = None;
        if hash == self.live {
            self.pending = None;
            self.attempted = None;
            return false;
        }
        if self.attempted == Some(hash) {
            return false;
        }
        self.attempted = None;
        let since = match self.pending {
            Some((seen, since)) if seen == hash => since,
            _ => {
                self.pending = Some((hash, now));
                now
            }
        };
        if now.saturating_duration_since(since) < self.debounce {
            return false;
        }
        self.pending = None;
        self.attempted = Some(hash);
        true
    }

    pub(crate) fn report_error(&mut self, message: &str) -> bool {
        self.pending = None;
        if self.error.as_deref() == Some(message) {
            return false;
        }
        self.error = Some(message.to_owned());
        true
    }

    pub(crate) fn stale(&mut self) {
        // The candidate changed after the probe; it was never actually tried.
        self.attempted = None;
    }

    pub(crate) fn installed(&mut self, hash: [u8; 32]) {
        self.live = hash;
        self.error = None;
        self.pending = None;
        self.attempted = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(n: u8) -> [u8; 32] {
        [n; 32]
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_save_after_probe_cannot_run_unsettled_startup() {
        use crate::{
            CSharp,
            host::{Op, call},
        };
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("Game.cs");
        let invoked = Arc::new(AtomicBool::new(false));
        let flag = invoked.clone();
        let mut cs = CSharp::new();
        cs.register_function("mark", move || flag.store(true, Ordering::Relaxed))
            .unwrap();
        std::fs::write(&script, "RustCS.Host.Log(\"ok\");").unwrap();
        let game = cs.load(&script).unwrap();
        let mut payload = call(&cs.registry, Op::Probe, 0, &game.payload, 0.)
            .unwrap()
            .result;
        payload.extend_from_slice(&game.payload);
        std::fs::write(&script, "RustCS.Host.Mark();").unwrap();
        let stale = call(&cs.registry, Op::LoadIfCurrent, 0, &payload, 0.).unwrap();
        assert_eq!(stale.id, 0);
        assert!(stale.result.is_empty());
        assert!(!invoked.load(Ordering::Relaxed));
    }

    #[test]
    fn polls_on_default_interval() {
        let t = Instant::now();
        let mut s = ReloadState::new(h(1));
        assert!(s.due(t));
        assert!(!s.due(t + ms(199)));
        assert!(s.due(t + ms(200)));
        assert!(!s.due(t + ms(399)));
        assert!(s.due(t + ms(400)));
    }

    #[test]
    fn zero_configuration_is_immediate() {
        let t = Instant::now();
        let mut s = ReloadState::new(h(1));
        s.configure(Duration::ZERO, Duration::ZERO);
        assert!(s.due(t));
        assert!(s.due(t));
        assert!(s.observe(t, h(2)));
        assert!(!s.observe(t, h(2)));
    }

    #[test]
    fn debounces_changes_and_does_not_retry_failed_digest() {
        let t = Instant::now();
        let mut s = ReloadState::new(h(1));
        assert!(!s.observe(t, h(2)));
        assert!(!s.observe(t + ms(149), h(2)));
        assert!(s.observe(t + ms(150), h(2)));
        assert!(!s.observe(t + ms(500), h(2)));
        assert!(!s.observe(t + ms(600), h(3)));
        assert!(!s.observe(t + ms(749), h(3)));
        assert!(s.observe(t + ms(750), h(3)));
    }

    #[test]
    fn changing_candidate_restarts_debounce() {
        let t = Instant::now();
        let mut s = ReloadState::new(h(1));
        assert!(!s.observe(t, h(2)));
        assert!(!s.observe(t + ms(100), h(3)));
        assert!(!s.observe(t + ms(200), h(3)));
        assert!(s.observe(t + ms(250), h(3)));
    }

    #[test]
    fn restore_live_then_revert_to_bad_retries() {
        let t = Instant::now();
        let mut s = ReloadState::new(h(1));
        assert!(!s.observe(t, h(2)));
        assert!(s.observe(t + ms(150), h(2)));
        assert!(!s.observe(t + ms(300), h(2)));
        assert!(!s.observe(t + ms(400), h(1)));
        assert!(!s.observe(t + ms(500), h(2)));
        assert!(s.observe(t + ms(650), h(2)));
    }

    #[test]
    fn installed_preserves_timing_and_clears_state() {
        let t = Instant::now();
        let mut s = ReloadState::new(h(1));
        s.configure(ms(50), ms(10));
        assert!(s.due(t));
        assert!(!s.observe(t, h(2)));
        assert!(s.observe(t + ms(10), h(2)));
        s.installed(h(2));
        assert!(!s.observe(t + ms(20), h(2)));
        assert!(!s.due(t + ms(49)));
        assert!(s.due(t + ms(50)));
        assert!(!s.observe(t + ms(60), h(3)));
        assert!(s.observe(t + ms(70), h(3)));
    }

    #[test]
    fn stale_candidate_can_be_tried_after_settling_again() {
        let t = Instant::now();
        let mut s = ReloadState::new(h(1));
        assert!(!s.observe(t, h(2)));
        assert!(s.observe(t + ms(150), h(2)));
        s.stale();
        assert!(!s.observe(t + ms(300), h(2)));
        assert!(s.observe(t + ms(450), h(2)));
    }

    #[test]
    fn configure_does_not_forget_attempted_digest() {
        let t = Instant::now();
        let mut s = ReloadState::new(h(1));
        assert!(!s.observe(t, h(2)));
        assert!(s.observe(t + ms(150), h(2)));
        s.configure(ms(1), ms(1));
        assert!(!s.observe(t + ms(160), h(2)));
        assert!(!s.observe(t + ms(1000), h(2)));
        assert!(!s.observe(t + ms(1001), h(3)));
        assert!(s.observe(t + ms(1002), h(3)));
    }

    #[test]
    fn probe_errors_are_deduplicated_and_clear_pending() {
        let t = Instant::now();
        let mut s = ReloadState::new(h(1));
        assert!(!s.observe(t, h(2)));
        assert!(s.report_error("io 1"));
        assert!(!s.report_error("io 1"));
        assert!(s.report_error("io 2"));
        assert!(!s.observe(t + ms(500), h(2)));
        assert!(s.observe(t + ms(650), h(2)));
        assert!(s.report_error("io 2"));
        assert!(!s.report_error("io 2"));
    }

    #[test]
    fn probe_error_keeps_attempted_digest_suppressed() {
        let t = Instant::now();
        let mut s = ReloadState::new(h(1));
        assert!(!s.observe(t, h(2)));
        assert!(s.observe(t + ms(150), h(2)));
        assert!(s.report_error("io"));
        assert!(!s.observe(t + ms(1000), h(2)));
    }
}
