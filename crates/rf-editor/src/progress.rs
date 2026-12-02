//! How far a long job is: told by the job, read from another thread, which
//! can also ask it to stop.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

/// Of the whole, what the bar counts in.
const WHOLE: f32 = 10_000.0;

#[derive(Default)]
pub struct Progress {
    step: Mutex<Step>,
    /// Never goes back, whatever order the threads tell it in.
    done: AtomicU32,
    stop: AtomicBool,
}

#[derive(Default)]
struct Step {
    text: String,
    from: f32,
    to: f32,
}

impl Progress {
    /// A step starts, which goes from a fraction of the whole job to another.
    pub fn step(&self, text: impl Into<String>, from: f32, to: f32) {
        let text = text.into();
        log::debug!("{text} (at {:.0}%)", from * 100.0);
        *self.step.lock().unwrap() = Step { text, from, to };
        self.done.fetch_max((from * WHOLE) as u32, Relaxed);
    }

    /// How many of the step's parts are done.
    pub fn of(&self, done: usize, total: usize) {
        let s = self.step.lock().unwrap();
        let at = s.from + (s.to - s.from) * done as f32 / total.max(1) as f32;
        self.done.fetch_max((at * WHOLE) as u32, Relaxed);
    }

    /// What it's doing, and the fraction of the whole done.
    pub fn now(&self) -> (String, f32) {
        (self.step.lock().unwrap().text.clone(), self.done.load(Relaxed) as f32 / WHOLE)
    }

    /// Asks the job to stop.
    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }

    /// `Err` once asked to stop, for the job to end there.
    pub fn go_on(&self) -> Result<(), String> {
        if self.stopped() { Err(STOPPED.into()) } else { Ok(()) }
    }
}

/// What a job asked to stop fails with.
pub const STOPPED: &str = "stopped";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_only_goes_on() {
        let p = Progress::default();
        p.step("a", 0.0, 0.5);
        p.of(5, 10);
        p.of(3, 10);
        assert_eq!(p.now(), ("a".into(), 0.25));
        p.step("b", 0.5, 1.0);
        p.of(10, 10);
        assert_eq!(p.now(), ("b".into(), 1.0));
        assert!(p.go_on().is_ok());
        p.stop();
        assert_eq!(p.go_on(), Err(STOPPED.into()));
    }
}
