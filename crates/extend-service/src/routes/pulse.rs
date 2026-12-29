//! When to ping a device: every 15 s, but an idle device whose app announces `slow_heartbeat` is
//! asked every 4 minutes, so its radio and processor can sleep.
//!
//! Each ping says when the next one comes at the latest, and the service keeps that promise: the app
//! gives a connection up only when it is broken.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use extend_protocol::frames::ServiceFrame;
use extend_protocol::{HEARTBEAT_IDLE_S, HEARTBEAT_S, OFFLINE_AFTER_S};

const FAST: Duration = Duration::from_secs(HEARTBEAT_S);
const SLOW: Duration = Duration::from_secs(HEARTBEAT_IDLE_S);

pub struct Pulse {
    /// The app announced `slow_heartbeat`.
    pub slow: bool,
    sessions: HashSet<String>,
    /// Somebody looks at the device: ask now whether it is still there.
    asked: bool,
    last: Instant,
    /// How long after `last` the app was told to expect a ping.
    promised: Duration,
    unanswered: Option<Instant>,
    nonce: u64,
}

impl Pulse {
    /// The first ping goes out at once.
    pub fn new(now: Instant) -> Self {
        Self {
            slow: false,
            sessions: HashSet::new(),
            asked: false,
            last: now,
            promised: Duration::ZERO,
            unanswered: None,
            nonce: 0,
        }
    }

    /// Sessions need the short pulse. `frame` is on its way to the device.
    pub fn sent(&mut self, frame: &ServiceFrame) {
        match frame {
            ServiceFrame::SessionStarted { session_id, .. } => {
                self.sessions.insert(session_id.to_string());
            }
            ServiceFrame::SessionEnded { session_id, .. } => {
                self.sessions.remove(session_id.as_str());
            }
            _ => {}
        }
    }

    pub fn ask(&mut self) {
        self.asked = true;
    }

    /// Something came from the device.
    pub fn heard(&mut self) {
        self.unanswered = None;
    }

    fn every(&self) -> Duration {
        if self.slow && self.sessions.is_empty() && self.unanswered.is_none() {
            SLOW
        } else {
            FAST
        }
    }

    pub fn due(&self) -> Instant {
        let wait = if self.asked { FAST } else { self.every() };
        self.last + wait.min(self.promised)
    }

    /// The ping that is due now, or `None` when the device stopped answering.
    pub fn ping(&mut self, now: Instant) -> Option<ServiceFrame> {
        if self
            .unanswered
            .is_some_and(|since| now.duration_since(since) > Duration::from_secs(OFFLINE_AFTER_S))
        {
            return None;
        }
        self.promised = self.every();
        self.unanswered.get_or_insert(now);
        self.last = now;
        self.asked = false;
        self.nonce += 1;
        Some(ServiceFrame::Ping {
            nonce: self.nonce,
            next_s: (self.promised > FAST).then_some(HEARTBEAT_IDLE_S),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use extend_protocol::model::EndReason;

    fn next(frame: Option<ServiceFrame>) -> Option<u64> {
        let Some(ServiceFrame::Ping { next_s, .. }) = frame else {
            panic!("no ping")
        };
        next_s
    }

    /// Runs `for_s` seconds of a device that answers, and counts its pings.
    fn count(p: &mut Pulse, from: Instant, for_s: u64) -> usize {
        let mut n = 0;
        while p.due() < from + Duration::from_secs(for_s) {
            let now = p.due().max(from);
            p.ping(now).unwrap();
            p.heard();
            n += 1;
        }
        n
    }

    #[test]
    fn an_idle_device_is_asked_every_four_minutes_only_if_its_app_can() {
        let start = Instant::now();
        assert_eq!(count(&mut Pulse::new(start), start, 3600), 240);
        let mut p = Pulse::new(start);
        assert_eq!(next(p.ping(start)), None);
        p.heard();
        // It says hello after the first ping, which promised the next in 15 s.
        p.slow = true;
        assert_eq!(p.due(), start + FAST);
        assert_eq!(next(p.ping(p.due())), Some(HEARTBEAT_IDLE_S));
        p.heard();
        assert_eq!(p.due(), start + FAST + SLOW);
        let mut p = Pulse::new(start);
        p.slow = true;
        assert_eq!(count(&mut p, start, 3600), 15);
    }

    #[test]
    fn a_session_or_somebody_who_looks_brings_the_short_pulse_back() {
        let start = Instant::now();
        let mut p = Pulse::new(start);
        p.slow = true;
        p.ping(start);
        p.heard();
        p.ask();
        assert_eq!(p.due(), start + FAST);
        assert_eq!(next(p.ping(start + FAST)), Some(HEARTBEAT_IDLE_S));
        p.heard();
        p.sent(&ServiceFrame::SessionStarted {
            target: None,
            session_id: "a3f".parse().unwrap(),
            silicon_id: "si:chef".into(),
            since: time::OffsetDateTime::now_utc(),
            side: None,
        });
        let now = p.due();
        assert_eq!(now, start + FAST + FAST);
        assert_eq!(next(p.ping(now)), None);
        p.heard();
        p.sent(&ServiceFrame::SessionEnded {
            target: None,
            session_id: "a3f".parse().unwrap(),
            reason: EndReason::IdleTimeout,
        });
        // As promised to the app, and slowly from then on.
        assert_eq!(p.due(), now + FAST);
        assert_eq!(next(p.ping(p.due())), Some(HEARTBEAT_IDLE_S));
    }

    #[test]
    fn a_device_that_does_not_answer_is_gone_within_a_minute_of_the_ping() {
        let start = Instant::now();
        let mut p = Pulse::new(start);
        p.slow = true;
        p.ping(start);
        for after in [15, 30, 45] {
            assert_eq!(p.due(), start + Duration::from_secs(after));
            p.ping(p.due()).unwrap();
        }
        assert_eq!(p.ping(p.due()), None);
    }
}
