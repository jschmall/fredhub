//! A small MQTT 3.1.1 client that only publishes, with QoS 0. fredd and fredhub need no more, and
//! it uses the standard library only. No TLS: the broker is in your own network.
//!
//! [`Client`] sends from a thread of its own and connects again when the connection breaks, so
//! the caller never waits. Two kinds of messages:
//!
//! - [`Client::publish`]: an event. It waits in a queue while there is no connection, for
//!   [`MAX_AGE`] at most: an old one is not news any more.
//! - [`Client::retain`]: a state, which the broker keeps for new subscribers. Only the newest one
//!   of each topic is kept here, and all of them go out again after each new connection (a broker
//!   without a disk loses them when it restarts).

mod packet;

use std::collections::{BTreeMap, VecDeque};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The port of a broker without TLS.
pub const DEFAULT_PORT: u16 = 1883;
/// Events that wait for the connection: about a minute of the busiest sender (ITC, 15 a second).
const QUEUE: usize = 1024;
/// An event that waited longer than this is not sent.
pub const MAX_AGE: Duration = Duration::from_secs(60);
/// The broker closes the connection when it hears nothing for 1.5 times this.
const KEEP_ALIVE: Duration = Duration::from_secs(30);
/// For a connection, an answer or a write.
const TIMEOUT: Duration = Duration::from_secs(10);
/// Wait before the next try to connect: this, then twice as long each time ...
const RETRY_FIRST: Duration = Duration::from_secs(1);
/// ... up to this.
const RETRY_MAX: Duration = Duration::from_secs(30);

/// Which broker, and who connects to it.
#[derive(Clone, Default)]
pub struct Settings {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    /// Start of the client ID (at most 7 characters). The rest is random: a broker closes the
    /// older of two connections with one ID.
    pub name: String,
    /// Topic and message that the broker publishes (retained) when this client is gone.
    pub will: Option<(String, String)>,
}

impl Settings {
    /// `HOST`, `HOST:PORT` or `[IPv6]:PORT`, also with `mqtt://` before it.
    pub fn new(broker: &str, user: &str, password: &str) -> std::result::Result<Self, String> {
        let b = broker.trim();
        let b = match b.split_once("://") {
            None => b,
            Some(("mqtt", rest)) => rest.trim_end_matches('/'),
            Some((s, _)) => return Err(format!("{s}:// is not possible (only MQTT without TLS)")),
        };
        let bad = || format!("'{broker}' is not a broker: write HOST or HOST:PORT");
        if b.contains('@') {
            return Err(
                "the user name and the password have settings of their own, not in the address"
                    .into(),
            );
        }
        let (host, port) = if let Some(rest) = b.strip_prefix('[') {
            let (h, p) = rest.split_once(']').ok_or_else(bad)?;
            (h, p.strip_prefix(':').or(p.is_empty().then_some("")))
        } else {
            match b.split_once(':') {
                Some((h, p)) => (h, Some(p)),
                None => (b, Some("")),
            }
        };
        let port = match port.ok_or_else(bad)? {
            "" if !b.ends_with(':') => DEFAULT_PORT,
            p => p.parse().ok().filter(|p| *p > 0).ok_or_else(bad)?,
        };
        if host.is_empty() || host.contains(|c: char| c.is_whitespace() || c == '/') {
            return Err(bad());
        }
        if user.is_empty() && !password.is_empty() {
            return Err("a password needs a user name".into());
        }
        if user.len().max(password.len()) > 65_535 {
            return Err("the user name or the password is too long".into());
        }
        Ok(Settings {
            host: host.into(),
            port,
            user: user.into(),
            password: password.into(),
            ..Default::default()
        })
    }
}

/// Never the password.
impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "mqtt {}:{}", self.host, self.port)
    }
}

/// A topic, or the start of topics, from a setting: without a `/` at the end.
pub fn topic(s: &str) -> std::result::Result<String, String> {
    let t = s.trim().trim_end_matches('/');
    let bad = t.is_empty()
        || t.len() > 200
        || t.starts_with(['/', '$'])
        || t.contains(|c: char| c == '+' || c == '#' || c.is_control());
    if bad {
        return Err(format!(
            "'{s}' is not a topic (no + or #, no / or $ at the start)"
        ));
    }
    Ok(t.into())
}

#[derive(Default)]
struct State {
    /// Waiting events: when they came, topic, message.
    events: VecDeque<(Instant, String, String)>,
    /// Topic -> (message, still to send).
    retained: BTreeMap<String, (String, bool)>,
    dropped: u64,
    /// No more messages: send what waits, then end.
    end: bool,
    ended: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Client {
    shared: Arc<Shared>,
}

impl Client {
    pub fn start(settings: Settings) -> Result<Client> {
        let shared = Arc::new(Shared::default());
        let s = shared.clone();
        std::thread::Builder::new()
            .name("mqtt".into())
            .spawn(move || {
                run(&settings, &s);
                s.lock().ended = true;
                s.changed.notify_all();
            })?;
        Ok(Client { shared })
    }

    /// Send an event. When the queue is full, the oldest one goes.
    pub fn publish(&self, topic: &str, message: &str) {
        let mut st = self.shared.lock();
        if st.end {
            return;
        }
        if st.events.len() >= QUEUE {
            st.events.pop_front();
            st.dropped += 1;
        }
        st.events
            .push_back((Instant::now(), topic.into(), message.into()));
        self.shared.changed.notify_all();
    }

    /// Send a state that the broker keeps. Nothing is sent when it did not change.
    pub fn retain(&self, topic: &str, message: &str) {
        let mut st = self.shared.lock();
        if st.end || st.retained.get(topic).is_some_and(|(m, _)| m == message) {
            return;
        }
        st.retained.insert(topic.into(), (message.into(), true));
        self.shared.changed.notify_all();
    }

    /// Events that were not sent: the queue was full, or they were too old.
    pub fn dropped(&self) -> u64 {
        self.shared.lock().dropped
    }

    /// No more messages: wait until all are sent, for `limit` at most. False: some were not.
    /// The broker does not publish the will after this.
    pub fn finish(&self, limit: Duration) -> bool {
        let mut st = self.shared.lock();
        st.end = true;
        self.shared.changed.notify_all();
        let (st, _) = self
            .shared
            .changed
            .wait_timeout_while(st, limit, |s| !s.ended)
            .unwrap_or_else(|e| e.into_inner());
        st.ended && st.events.is_empty()
    }
}

/// Connect, send, and connect again, until the end.
fn run(cfg: &Settings, shared: &Shared) {
    let mut wait = RETRY_FIRST;
    // the last problem in the log: the same one again is not written again
    let mut logged = String::new();
    loop {
        let e = match connect(cfg) {
            Ok(mut conn) => {
                eprintln!("{cfg:?}: connected");
                (wait, logged) = (RETRY_FIRST, String::new());
                for m in shared.lock().retained.values_mut() {
                    m.1 = true;
                }
                match send_all(&mut conn, shared) {
                    Ok(()) => return,
                    Err(e) => e,
                }
            }
            Err(e) => e,
        };
        let e = e.to_string();
        if e != logged {
            eprintln!("{cfg:?}: {e}; trying again");
            logged = e;
        }
        let until = Instant::now() + wait;
        wait = (wait * 2).min(RETRY_MAX);
        let mut st = shared.lock();
        loop {
            // at the end, one failed try is enough
            if st.end {
                return;
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            st = shared
                .changed
                .wait_timeout(st, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

fn client_id(name: &str) -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u32(std::process::id());
    let t = SystemTime::now().duration_since(UNIX_EPOCH);
    h.write_u128(t.unwrap_or_default().as_nanos());
    let name: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
    // each broker must take 23 characters
    format!("{}{:016x}", &name[..name.len().min(7)], h.finish())
}

fn connect(cfg: &Settings) -> Result<TcpStream> {
    let mut last = Error::new(ErrorKind::NotFound, "no address for this name");
    let mut conn = None;
    for a in (cfg.host.as_str(), cfg.port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&a, TIMEOUT) {
            Ok(c) => {
                conn = Some(c);
                break;
            }
            Err(e) => last = e,
        }
    }
    let mut c = conn.ok_or(last)?;
    c.set_nodelay(true)?;
    c.set_read_timeout(Some(TIMEOUT))?;
    c.set_write_timeout(Some(TIMEOUT))?;
    c.write_all(&packet::connect(
        &client_id(&cfg.name),
        &cfg.user,
        &cfg.password,
        cfg.will.as_ref().map(|(t, m)| (t.as_str(), m.as_str())),
        KEEP_ALIVE.as_secs() as u16,
    ))?;
    let mut answer = [0; 4];
    read(&mut c, &mut answer)?;
    packet::connected(answer).map_err(|e| Error::new(ErrorKind::ConnectionRefused, e))?;
    Ok(c)
}

fn read(c: &mut TcpStream, answer: &mut [u8]) -> Result<()> {
    c.read_exact(answer).map_err(|e| match e.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => {
            Error::new(ErrorKind::TimedOut, "no answer from the broker")
        }
        ErrorKind::UnexpectedEof => closed(),
        _ => e,
    })
}

fn closed() -> Error {
    Error::new(
        ErrorKind::ConnectionAborted,
        "the broker closed the connection",
    )
}

/// An error when the broker closed the connection. Without this, the first message after that
/// would go into the closed connection and be lost without an error.
fn still_open(c: &TcpStream) -> Result<()> {
    c.set_nonblocking(true)?;
    let r = c.peek(&mut [0]);
    c.set_nonblocking(false)?;
    match r {
        Ok(0) => Err(closed()),
        Err(e) if e.kind() != ErrorKind::WouldBlock => Err(e),
        _ => Ok(()),
    }
}

/// Send the messages as they come. `Ok` at the end, an error when the connection breaks.
fn send_all(c: &mut TcpStream, shared: &Shared) -> Result<()> {
    let mut last_sent = Instant::now();
    loop {
        // states first: an event can be about something that a state introduces
        let next = {
            let mut st = shared.lock();
            loop {
                if let Some((t, m)) = st.retained.iter_mut().find(|(_, m)| m.1) {
                    m.1 = false;
                    break Some((t.clone(), m.0.clone(), None));
                }
                if let Some((at, t, m)) = st.events.pop_front() {
                    if at.elapsed() > MAX_AGE {
                        st.dropped += 1;
                        continue;
                    }
                    break Some((t, m, Some(at)));
                }
                if st.end {
                    drop(st);
                    return c.write_all(&packet::DISCONNECT);
                }
                let left = KEEP_ALIVE.saturating_sub(last_sent.elapsed());
                if left.is_zero() {
                    break None;
                }
                st = shared
                    .changed
                    .wait_timeout(st, left)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
        };
        let sent = match &next {
            Some((topic, message, event)) => still_open(c)
                .and_then(|()| c.write_all(&packet::publish(topic, message, event.is_none()))),
            None => c.write_all(&packet::PING).and_then(|()| {
                let mut answer = [0; 2];
                read(c, &mut answer)?;
                if answer != packet::PING_ANSWER {
                    return Err(Error::new(
                        ErrorKind::InvalidData,
                        "an answer that is not MQTT",
                    ));
                }
                Ok(())
            }),
        };
        if let Err(e) = sent {
            // the event goes out after the next connection (a state does so anyway)
            if let Some((topic, message, Some(at))) = next {
                shared.lock().events.push_front((at, topic, message));
            }
            return Err(e);
        }
        last_sent = Instant::now();
    }
}

#[cfg(test)]
mod tests;
