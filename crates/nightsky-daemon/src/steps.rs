//! How long each part of coming up took, in one line of the log.

use std::time::Instant;

/// The steps of a start, each from the one before it to its own end.
pub struct Steps {
    began: Instant,
    last: Instant,
    took: Vec<(&'static str, f32)>,
}

impl Steps {
    pub fn new(now: Instant) -> Self {
        Self { began: now, last: now, took: Vec::new() }
    }

    /// `what` is done.
    pub fn done(&mut self, what: &'static str, now: Instant) {
        self.took.push((what, (now - self.last).as_secs_f32() * 1000.0));
        self.last = now;
    }

    /// "412 ms: island 80, dock 65, tray 12"; steps under a millisecond aren't named.
    pub fn line(&self) -> String {
        let steps: Vec<String> = self.took.iter().filter(|(_, ms)| *ms >= 1.0).map(|(what, ms)| format!("{what} {ms:.0}")).collect();
        format!("{:.0} ms: {}", (self.last - self.began).as_secs_f32() * 1000.0, steps.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn each_step_counts_from_the_one_before() {
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        let mut s = Steps::new(t);
        s.done("island", at(80));
        s.done("nothing much", at(80));
        s.done("dock", at(145));
        assert_eq!(s.line(), "145 ms: island 80, dock 65");
    }
}
