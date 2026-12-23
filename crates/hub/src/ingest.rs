//! From the UDP socket to the database: one thread receives, one thread writes.
//!
//! The receiver only notes the time of a datagram and puts it in the [`Inbox`], so a database that
//! is busy delays no receive time and loses no message. The writer takes them out in the same
//! order. EOT, HOT, DPU and probe messages and stats are stored and shown at once. ITC packets
//! (about 15 a second at a busy site) wait up to [`ITC_WAIT`] and are stored in one commit:
//! a commit writes whole pages of the database, however small the packet is. A message of another
//! kind ends the wait, so all messages are stored and shown in the order in which they came.

use crate::{parse, publish, Incoming, ItcItem, ItcMessage, St};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The inbox holds at most this many datagrams (one message each from fredd) ...
pub const MAX_MESSAGES: usize = 20_000;
/// ... and at most this many bytes of them.
pub const MAX_BYTES: usize = 32 * 1024 * 1024;
/// ITC packets wait this long for others, to be stored together. After a crash or a loss of power
/// they are lost.
const ITC_WAIT: Duration = Duration::from_secs(1);
/// ... and at most this many are stored together: the other users of the database wait meanwhile.
const ITC_BATCH: usize = 200;
/// How often the receiver looks whether it has to stop.
const STOP_POLL: Duration = Duration::from_millis(200);
/// Shortest time between two log lines about lost messages.
const LOG_EVERY: Duration = Duration::from_secs(10);

/// What the writer gets.
pub enum Item {
    /// A datagram with its receive time.
    Datagram { rx_ms: i64, data: Box<[u8]> },
    /// A checked ITC beacon from `POST /api/ingest`, and who waits for the answer: stored or not.
    Beacon {
        rx_ms: i64,
        msg: Value,
        stored: tokio::sync::oneshot::Sender<bool>,
    },
}

impl Item {
    fn bytes(&self) -> usize {
        match self {
            Item::Datagram { data, .. } => data.len(),
            Item::Beacon { .. } => 1024,
        }
    }
}

/// What [`Inbox::pop`] found.
pub enum Next {
    Item(Item),
    /// The given time has come.
    Time,
    /// Closed and empty.
    End,
}

/// The messages that are received and not yet stored, oldest first, with a limit.
pub struct Inbox {
    state: Mutex<Queue>,
    changed: Condvar,
    max: (usize, usize),
    dropped: AtomicU64,
}

#[derive(Default)]
struct Queue {
    items: VecDeque<Item>,
    bytes: usize,
    closed: bool,
}

impl Default for Inbox {
    fn default() -> Self {
        Inbox::new(MAX_MESSAGES, MAX_BYTES)
    }
}

impl Inbox {
    pub fn new(max_items: usize, max_bytes: usize) -> Self {
        Inbox {
            state: Mutex::default(),
            changed: Condvar::new(),
            max: (max_items, max_bytes),
            dropped: AtomicU64::new(0),
        }
    }

    fn state(&self) -> MutexGuard<'_, Queue> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Add one at the end. When the inbox is full (or closed), it is lost and counted: false.
    pub fn push(&self, item: Item) -> bool {
        let mut q = self.state();
        let bytes = item.bytes();
        if q.closed || q.items.len() >= self.max.0 || q.bytes + bytes > self.max.1 {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        q.bytes += bytes;
        q.items.push_back(item);
        drop(q);
        self.changed.notify_one();
        true
    }

    /// The oldest one; waits for it until `until`.
    pub fn pop(&self, until: Option<Instant>) -> Next {
        let mut q = self.state();
        loop {
            let left = until.map(|t| t.saturating_duration_since(Instant::now()));
            if left == Some(Duration::ZERO) {
                return Next::Time;
            }
            if let Some(i) = q.items.pop_front() {
                q.bytes -= i.bytes();
                return Next::Item(i);
            }
            if q.closed {
                return Next::End;
            }
            q = match left {
                Some(d) => {
                    self.changed
                        .wait_timeout(q, d)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
                None => self.changed.wait(q).unwrap_or_else(PoisonError::into_inner),
            };
        }
    }

    /// Take no more. The writer still gets what is in it.
    pub fn close(&self) {
        self.state().closed = true;
        self.changed.notify_all();
    }

    /// Waiting now, and lost since the start.
    pub fn counts(&self) -> (usize, u64) {
        (
            self.state().items.len(),
            self.dropped.load(Ordering::Relaxed),
        )
    }
}

/// The two threads.
pub struct Threads {
    stop: Arc<AtomicBool>,
    receiver: JoinHandle<()>,
    writer: JoinHandle<()>,
}

/// Start to receive from `sock` and to store.
pub fn start(sock: UdpSocket, st: &St) -> std::io::Result<Threads> {
    sock.set_read_timeout(Some(STOP_POLL))?;
    let stop = Arc::new(AtomicBool::new(false));
    let receiver = {
        let (st, stop) = (st.clone(), stop.clone());
        std::thread::Builder::new()
            .name("receiver".into())
            .spawn(move || receive(&sock, &st.inbox, &stop))?
    };
    let writer = {
        let st = st.clone();
        std::thread::Builder::new()
            .name("writer".into())
            .spawn(move || write(&st))?
    };
    Ok(Threads {
        stop,
        receiver,
        writer,
    })
}

impl Threads {
    /// Stop to receive, then wait until everything received is stored, at most until `end`.
    pub fn stop(self, inbox: &Inbox, end: Instant) {
        self.stop.store(true, Ordering::Release);
        let _ = self.receiver.join();
        inbox.close();
        while !self.writer.is_finished() {
            if Instant::now() >= end {
                eprintln!(
                    "fredhub: the database is busy: {} received messages not stored",
                    inbox.counts().0
                );
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn receive(sock: &UdpSocket, inbox: &Inbox, stop: &AtomicBool) {
    let mut buf = vec![0u8; 65_536];
    let mut stopping = false;
    // lost messages that the log does not have yet, and when it got the last line about them
    let (mut lost, mut logged) = (0u64, None::<Instant>);
    loop {
        if !stopping && stop.load(Ordering::Acquire) {
            // what the system has already received still counts, but do not wait for more
            stopping = true;
            if sock.set_nonblocking(true).is_err() {
                break;
            }
        }
        match sock.recv(&mut buf) {
            Ok(n) => {
                let rx_ms = chrono::Utc::now().timestamp_millis();
                let data = buf[..n].into();
                lost += !inbox.push(Item::Datagram { rx_ms, data }) as u64;
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                if stopping {
                    break;
                }
            }
            // such as an ICMP error: the socket stays usable
            Err(_) => std::thread::sleep(Duration::from_millis(1)),
        }
        if lost > 0 && (stopping || logged.map_or(true, |t| t.elapsed() >= LOG_EVERY)) {
            eprintln!(
                "fredhub: {lost} messages lost: the database is too slow, {} messages wait",
                inbox.counts().0
            );
            (lost, logged) = (0, Some(Instant::now()));
        }
    }
}

/// Store and publish what comes in, until the inbox is closed and empty.
fn write(st: &St) {
    let mut itc: Vec<ItcItem> = Vec::new();
    let mut until: Option<Instant> = None;
    loop {
        match st.inbox.pop(until) {
            Next::Item(Item::Datagram { rx_ms, data }) => {
                for line in String::from_utf8_lossy(&data)
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                {
                    let msg = match parse(line) {
                        Some(Incoming::ItcPacket(m)) => ItcMessage::Packet(m),
                        Some(Incoming::ItcBeacon(m)) => ItcMessage::Beacon(m),
                        Some(other) => {
                            crate::store_itc(st, &mut itc);
                            store(st, rx_ms, other);
                            continue;
                        }
                        None => {
                            st.rejected.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                    };
                    itc.push(ItcItem {
                        rx_ms,
                        msg,
                        stored: None,
                    });
                }
            }
            Next::Item(Item::Beacon { rx_ms, msg, stored }) => {
                itc.push(ItcItem {
                    rx_ms,
                    msg: ItcMessage::Beacon(msg),
                    stored: Some(stored),
                });
                // somebody waits for the answer
                crate::store_itc(st, &mut itc);
            }
            Next::Time => crate::store_itc(st, &mut itc),
            Next::End => {
                crate::store_itc(st, &mut itc);
                return;
            }
        }
        if itc.len() >= ITC_BATCH {
            crate::store_itc(st, &mut itc);
        }
        until = match until {
            _ if itc.is_empty() => None,
            None => Some(Instant::now() + ITC_WAIT),
            t => t,
        };
    }
}

/// Store one message that is not from ITC, and publish it.
fn store(st: &St, now: i64, msg: Incoming) {
    let done = match msg {
        Incoming::Frame(msg) => {
            let res = st.db.lock().unwrap().insert(now, msg);
            res.map(|frame| {
                st.train_dirty.store(true, Ordering::Release);
                let text = serde_json::to_string(&frame).unwrap_or_default();
                ("frame", text)
            })
        }
        Incoming::Probe(msg) => {
            let res = st.db.lock().unwrap().insert_probe(now, &msg);
            res.map(|_| {
                let out = json!({"kind": "probe", "ts_ms": now, "msg": msg});
                ("probe", out.to_string())
            })
        }
        Incoming::Dpu(msg) => {
            let res = st.db.lock().unwrap().insert_dpu(now, &msg);
            res.map(|_| {
                st.train_dirty.store(true, Ordering::Release);
                let out = json!({"kind": "dpu", "ts_ms": now, "msg": msg});
                ("dpu", out.to_string())
            })
        }
        Incoming::Stats(msg) => return crate::decoder_stats(st, now, msg),
        Incoming::ItcPacket(_) | Incoming::ItcBeacon(_) => return,
    };
    match done {
        Ok((kind, text)) => {
            st.received.fetch_add(1, Ordering::Relaxed);
            publish(st, kind, text);
        }
        Err(e) => eprintln!("fredhub: db insert failed: {e}"),
    }
}

#[cfg(test)]
mod tests;
