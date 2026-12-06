//! Stopping a session: Ctrl+C, a second Ctrl+C a moment later (Claude Code exits on the
//! second), then a hard kill if it is still running after a few seconds.

use std::time::{Duration, Instant};

/// Gap between the two Ctrl+C presses. Sent together, they could arrive as one read.
pub const SECOND_CTRL_C_AFTER: Duration = Duration::from_millis(250);
/// Kill if still running this long after Stop was pressed.
pub const KILL_AFTER: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopAction {
    Nothing,
    SendCtrlC,
    Kill,
}

#[derive(Debug)]
pub struct Stopper {
    begun: Instant,
    ctrl_c_sent: u8,
    last_ctrl_c: Instant,
    done: bool,
}

impl Stopper {
    pub fn new(now: Instant) -> Self {
        Self {
            begun: now,
            ctrl_c_sent: 0,
            last_ctrl_c: now,
            done: false,
        }
    }

    /// What to do now. Call every frame while stopping.
    pub fn poll(&mut self, now: Instant, running: bool) -> StopAction {
        if self.done {
            return StopAction::Nothing;
        }
        if !running {
            self.done = true;
            return StopAction::Nothing;
        }
        match self.ctrl_c_sent {
            0 => {
                self.ctrl_c_sent = 1;
                self.last_ctrl_c = now;
                StopAction::SendCtrlC
            }
            1 if now >= self.last_ctrl_c + SECOND_CTRL_C_AFTER => {
                self.ctrl_c_sent = 2;
                self.last_ctrl_c = now;
                StopAction::SendCtrlC
            }
            2 if now >= self.begun + KILL_AFTER => {
                self.done = true;
                StopAction::Kill
            }
            _ => StopAction::Nothing,
        }
    }

    /// How long until the next step, for scheduling a repaint. `None` when done.
    pub fn wake_in(&self, now: Instant) -> Option<Duration> {
        if self.done {
            return None;
        }
        let at = match self.ctrl_c_sent {
            0 => now,
            1 => self.last_ctrl_c + SECOND_CTRL_C_AFTER,
            _ => self.begun + KILL_AFTER,
        };
        Some(at.saturating_duration_since(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn two_ctrl_c_then_kill() {
        let t0 = Instant::now();
        let mut s = Stopper::new(t0);
        assert_eq!(s.poll(t0, true), StopAction::SendCtrlC);
        assert_eq!(s.poll(t0 + ms(100), true), StopAction::Nothing);
        assert_eq!(s.wake_in(t0 + ms(100)), Some(ms(150)));
        assert_eq!(s.poll(t0 + ms(260), true), StopAction::SendCtrlC);
        assert_eq!(s.poll(t0 + ms(1000), true), StopAction::Nothing);
        assert_eq!(s.wake_in(t0 + ms(1000)), Some(ms(2000)));
        assert_eq!(s.poll(t0 + ms(3000), true), StopAction::Kill);
        assert_eq!(s.poll(t0 + ms(3100), true), StopAction::Nothing);
        assert_eq!(s.wake_in(t0 + ms(3100)), None);
    }

    #[test]
    fn nothing_more_once_the_process_has_exited() {
        let t0 = Instant::now();
        let mut s = Stopper::new(t0);
        assert_eq!(s.poll(t0, true), StopAction::SendCtrlC);
        assert_eq!(s.poll(t0 + ms(300), false), StopAction::Nothing);
        assert_eq!(s.poll(t0 + ms(5000), false), StopAction::Nothing);
        assert_eq!(s.wake_in(t0 + ms(5000)), None);
    }
}
