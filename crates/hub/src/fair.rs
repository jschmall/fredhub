//! A lock that is given in the order of the requests. With `std::sync::Mutex`, a thread that takes
//! the lock again right after it let it go (a catch-up from the stored packets, in batches) can
//! keep the others waiting for the whole job. Here each waits for those before it only.

use std::ops::{Deref, DerefMut};
use std::sync::{Condvar, LockResult, Mutex, MutexGuard, PoisonError};

pub struct FairMutex<T> {
    turn: Mutex<Turn>,
    changed: Condvar,
    value: Mutex<T>,
}

#[derive(Default)]
struct Turn {
    /// The number the next request gets.
    next: u64,
    /// The number that has the lock, or may take it.
    now: u64,
}

pub struct FairGuard<'a, T> {
    /// `None` only while it is dropped.
    value: Option<MutexGuard<'a, T>>,
    lock: &'a FairMutex<T>,
}

impl<T> FairMutex<T> {
    pub fn new(value: T) -> Self {
        FairMutex {
            turn: Mutex::default(),
            changed: Condvar::new(),
            value: Mutex::new(value),
        }
    }

    /// Wait for the turn of this request. As with `Mutex`, an error means that a thread panicked
    /// while it had the lock.
    pub fn lock(&self) -> LockResult<FairGuard<'_, T>> {
        let mut turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        let mine = turn.next;
        turn.next += 1;
        while turn.now != mine {
            turn = self
                .changed
                .wait(turn)
                .unwrap_or_else(PoisonError::into_inner);
        }
        drop(turn);
        // nobody else asks for it: the thread before let it go before it gave the turn on
        match self.value.lock() {
            Ok(g) => Ok(self.guard(g)),
            Err(e) => Err(PoisonError::new(self.guard(e.into_inner()))),
        }
    }

    fn guard<'a>(&'a self, g: MutexGuard<'a, T>) -> FairGuard<'a, T> {
        FairGuard {
            value: Some(g),
            lock: self,
        }
    }
}

impl<T> Drop for FairGuard<'_, T> {
    fn drop(&mut self) {
        self.value = None;
        let l = self.lock;
        l.turn.lock().unwrap_or_else(PoisonError::into_inner).now += 1;
        l.changed.notify_all();
    }
}

impl<T> Deref for FairGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.value.as_ref().expect("locked")
    }
}

impl<T> DerefMut for FairGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.value.as_mut().expect("locked")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    /// A job that takes the lock again and again lets every other thread in after one batch.
    #[test]
    fn a_job_in_batches_lets_the_others_in() {
        let m = Arc::new(FairMutex::new(0u32));
        let stop = Arc::new(AtomicBool::new(false));
        let job = {
            let (m, stop) = (m.clone(), stop.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let mut g = m.lock().unwrap();
                    *g += 1;
                    std::thread::sleep(Duration::from_millis(5));
                }
            })
        };
        while *m.lock().unwrap() == 0 {}
        for _ in 0..20 {
            let before = *m.lock().unwrap();
            let now = *m.lock().unwrap();
            assert!(now - before <= 1, "{} batches in between", now - before);
        }
        stop.store(true, Ordering::Relaxed);
        job.join().unwrap();
    }

    #[test]
    fn requests_are_served_in_their_order() {
        let m = Arc::new(FairMutex::new(Vec::new()));
        let first = m.lock().unwrap();
        let mut threads = Vec::new();
        for k in 0..8 {
            let t = m.clone();
            threads.push(std::thread::spawn(move || t.lock().unwrap().push(k)));
            // until this one has its number
            while m.turn.lock().unwrap().next < k + 2 {
                std::thread::yield_now();
            }
        }
        drop(first);
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(*m.lock().unwrap(), (0..8).collect::<Vec<_>>());
    }

    #[test]
    fn a_panic_is_reported_and_does_not_block() {
        let m = Arc::new(FairMutex::new(1));
        let t = m.clone();
        let r = std::thread::spawn(move || {
            let _g = t.lock().unwrap();
            panic!("on purpose");
        });
        assert!(r.join().is_err());
        assert!(m.lock().is_err());
        assert_eq!(*m.lock().unwrap_or_else(PoisonError::into_inner), 1);
    }
}
