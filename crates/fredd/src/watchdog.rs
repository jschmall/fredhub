//! Exit the process when the main loop stops making progress.
//!
//! A SoapySDR call can block forever (seen when the SoapyRemote server restarted under a running
//! fredd: no error, no timeout, the read or close just never returned). Nothing in-process can
//! recover from that, so a separate thread watches a heartbeat the main loop touches and exits
//! non-zero, without running destructors (those are what can block). The start script of the image starts fredd again.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Exit code when the main loop is stuck.
pub const EXIT_STUCK: i32 = 3;
/// After a stop request the main loop gets this long to finish before the watchdog exits.
const STOP_GRACE: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub struct Heartbeat {
    start: Instant,
    last_ms: Arc<AtomicU64>,
}

impl Heartbeat {
    pub fn new() -> Self {
        Heartbeat {
            start: Instant::now(),
            last_ms: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Mark progress.
    pub fn beat(&self) {
        self.last_ms
            .store(self.start.elapsed().as_millis() as u64, Ordering::Relaxed);
    }

    /// Time since the last beat.
    pub fn age(&self) -> Duration {
        let now = self.start.elapsed().as_millis() as u64;
        Duration::from_millis(now.saturating_sub(self.last_ms.load(Ordering::Relaxed)))
    }
}

/// Start the watchdog thread. `limit` zero disables the progress check (the stop grace stays).
pub fn spawn(hb: Heartbeat, limit: Duration, stop: Arc<AtomicBool>) {
    hb.beat();
    std::thread::Builder::new()
        .name("watchdog".into())
        .spawn(move || {
            let mut stop_seen: Option<Instant> = None;
            loop {
                std::thread::sleep(Duration::from_secs(1));
                if stop.load(Ordering::Relaxed) {
                    let t = *stop_seen.get_or_insert_with(Instant::now);
                    if t.elapsed() > STOP_GRACE {
                        eprintln!(
                            "fredd: watchdog: still running {} s after the stop request (blocked in an SDR call?); exiting",
                            STOP_GRACE.as_secs()
                        );
                        std::process::exit(EXIT_STUCK);
                    }
                    continue;
                }
                let age = hb.age();
                if !limit.is_zero() && age > limit {
                    eprintln!(
                        "fredd: watchdog: no progress for {} s (blocked in an SDR call?); exiting",
                        age.as_secs()
                    );
                    std::process::exit(EXIT_STUCK);
                }
            }
        })
        .expect("start watchdog thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heartbeat_age_resets_on_beat() {
        let hb = Heartbeat::new();
        hb.beat();
        std::thread::sleep(Duration::from_millis(30));
        assert!(hb.age() >= Duration::from_millis(25));
        hb.beat();
        assert!(hb.age() < Duration::from_millis(25));
    }
}
