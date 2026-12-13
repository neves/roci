use std::time::{Duration, Instant};

#[derive(Debug)]
pub enum Timeout {
    Resource,
    Deletion,
    Work,
}
impl std::fmt::Display for Timeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if matches!(self, Self::Work) {
            return f.write_str("Failed to wait until the work request entered the specified state. Outputting last known resource state");
        }
        if matches!(self, Self::Deletion) {
            return f.write_str("Failed to wait until the resource entered the specified state. Please retrieve the resource to find its current state");
        }
        f.write_str("Failed to wait until the resource entered the specified state. Outputting last known resource state")
    }
}
impl std::error::Error for Timeout {}

pub struct Waiter {
    pub original: serde_json::Value,
    start: Instant,
    timeout: Duration,
    interval: Duration,
    delay: Duration,
}
impl Waiter {
    pub fn begin(
        states: &[String],
        work: bool,
        original: serde_json::Value,
        max: Option<i64>,
        interval: Option<i64>,
    ) -> Self {
        let subject = if work { "work request" } else { "resource" };
        let suffix = if states.len() == 1 { "," } else { "" };
        eprintln!(
            "Action completed. Waiting until the {subject} has entered state: ('{}'{suffix})",
            states.join("', '")
        );
        Self {
            original,
            start: Instant::now(),
            timeout: Duration::from_secs(max.unwrap_or(1200).max(0) as u64),
            interval: Duration::from_secs(interval.unwrap_or(30).max(0) as u64),
            delay: Duration::from_secs(1),
        }
    }
    pub fn pause(&mut self) -> bool {
        let remaining = self.timeout.saturating_sub(self.start.elapsed());
        if remaining.is_zero() {
            return false;
        }
        std::thread::sleep(self.delay.min(self.interval).min(remaining));
        self.delay = self.delay.saturating_mul(2).min(self.interval);
        true
    }
}
