//! JSON-lines outputs: stdout, UDP, TCP client (with reconnect), and the web port.

use crate::web::Web;
use anyhow::{bail, Context, Result};
use std::io::Write;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::mpsc::{channel, sync_channel, Receiver, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Messages waiting for a slow output: about 1 minute of the busiest one (ITC, 15 a second).
const QUEUE: usize = 1024;
/// A name lookup that takes longer than this is not repeated for each message.
const SLOW_LOOKUP: Duration = Duration::from_secs(1);
/// After such a lookup: how long the last known address is used.
const LOOKUP_PAUSE: Duration = Duration::from_secs(30);
/// How long the messages in the queue may take at the end of the input, and when fredd is stopped.
pub const FLUSH_END: Duration = Duration::from_secs(60);
pub const FLUSH_STOP: Duration = Duration::from_secs(3);

pub enum Output {
    Stdout,
    Net(NetOutput),
    /// The web port keeps the messages for its clients (`FREDD_HTTP`, not a part of `FREDD_OUTPUT`).
    Web(Arc<Web>),
}

impl Output {
    /// `json:stdout`, `json:udp:HOST:PORT`, `json:tcp:HOST:PORT`.
    pub fn parse(spec: &str) -> Result<Self> {
        let rest = spec
            .strip_prefix("json:")
            .with_context(|| format!("output '{spec}' must start with 'json:'"))?;
        let (kind, target) = rest.split_once(':').unwrap_or((rest, ""));
        Ok(match kind {
            "stdout" => Output::Stdout,
            "udp" => {
                let first = lookup(target).with_context(|| format!("resolve {target}"))?;
                Output::Net(NetOutput::udp(target, first, lookup)?)
            }
            "tcp" => Output::Net(NetOutput::tcp(target)?),
            _ => bail!("unknown output kind in '{spec}' (stdout, udp, tcp)"),
        })
    }

    /// All outputs but stdout also get the periodic stats messages.
    pub fn wants_stats(&self) -> bool {
        !matches!(self, Output::Stdout)
    }

    pub fn send(&self, line: &str) {
        match self {
            Output::Stdout => {
                let mut o = std::io::stdout().lock();
                let _ = writeln!(o, "{line}").and_then(|_| o.flush());
            }
            Output::Net(n) => n.send(line),
            Output::Web(w) => w.send(line),
        }
    }
}

/// Send what the UDP and TCP outputs still hold, in `limit` at most.
pub fn flush(outputs: &mut [Output], limit: Duration) {
    let until = Instant::now() + limit;
    for o in outputs {
        if let Output::Net(n) = o {
            n.finish(until.saturating_duration_since(Instant::now()));
        }
    }
}

/// All addresses of a name (at least one), IPv4 before IPv6.
fn lookup(target: &str) -> std::io::Result<Vec<SocketAddr>> {
    let mut a: Vec<_> = target.to_socket_addrs()?.collect();
    a.sort_by_key(|a| a.is_ipv6());
    if a.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "no address",
        ));
    }
    Ok(a)
}

/// Sends from a thread of its own: a name server or a hub that does not answer blocks for some
/// seconds, and the decoder must not lose samples then.
pub struct NetOutput {
    kind: &'static str,
    /// `None` after [`NetOutput::finish`].
    tx: Option<SyncSender<String>>,
    /// Closes when the thread has sent everything.
    done: Receiver<()>,
    target: String,
    dropped: std::cell::RefCell<Dropped>,
}

/// Messages dropped because the queue was full.
#[derive(Default)]
struct Dropped {
    total: u64,
    logged: Option<Instant>,
}

impl NetOutput {
    fn udp(
        target: &str,
        first: Vec<SocketAddr>,
        lookup: impl FnMut(&str) -> std::io::Result<Vec<SocketAddr>> + Send + 'static,
    ) -> Result<Self> {
        let t = target.to_string();
        Self::start("udp", target, move |rx| udp_writer(&t, first, lookup, rx))
    }

    fn tcp(target: &str) -> Result<Self> {
        let t = target.to_string();
        Self::start("tcp", target, move |rx| tcp_writer(&t, rx))
    }

    fn start(
        kind: &'static str,
        target: &str,
        writer: impl FnOnce(Receiver<String>) + Send + 'static,
    ) -> Result<Self> {
        let (tx, rx) = sync_channel(QUEUE);
        let (done_tx, done) = channel();
        std::thread::Builder::new()
            .name(format!("fredd-{kind}"))
            .spawn(move || {
                writer(rx);
                drop(done_tx);
            })?;
        Ok(NetOutput {
            kind,
            tx: Some(tx),
            done,
            target: target.into(),
            dropped: Default::default(),
        })
    }

    fn send(&self, line: &str) {
        let Some(tx) = &self.tx else { return };
        if tx.try_send(line.to_owned()).is_ok() {
            return;
        }
        // the first one, then at most one line a minute
        let mut d = self.dropped.borrow_mut();
        d.total += 1;
        if d.logged
            .map_or(true, |t| t.elapsed() >= Duration::from_secs(60))
        {
            d.logged = Some(Instant::now());
            eprintln!(
                "{} {}: queue full, {} message(s) dropped since the start",
                self.kind, self.target, d.total
            );
        }
    }

    /// No more messages: wait until the queue is sent, for `limit` at most.
    fn finish(&mut self, limit: Duration) {
        if self.tx.take().is_none() {
            return;
        }
        if self.done.recv_timeout(limit) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            eprintln!(
                "{} {}: stopped before all messages were sent",
                self.kind, self.target
            );
        }
        let n = self.dropped.borrow().total;
        if n > 0 {
            eprintln!(
                "{} {}: {n} message(s) dropped in total",
                self.kind, self.target
            );
        }
    }
}

impl Drop for NetOutput {
    fn drop(&mut self) {
        self.finish(FLUSH_STOP);
    }
}

/// Looks the name up again for each message, so that a hub that restarts with a new address is found
/// at once. While the name server does not answer, the last known address stays in use.
fn udp_writer(
    target: &str,
    mut addrs: Vec<SocketAddr>,
    mut lookup: impl FnMut(&str) -> std::io::Result<Vec<SocketAddr>>,
    rx: Receiver<String>,
) {
    // one socket for IPv4 and one for IPv6, made when an address needs it
    let mut socks: [Option<UdpSocket>; 2] = [None, None];
    let mut pause: Option<Instant> = None;
    for line in rx {
        if pause.map_or(true, |until| Instant::now() >= until) {
            let t0 = Instant::now();
            let found = lookup(target);
            // a quick failure is a hub that restarts: look again for the next message
            pause = (t0.elapsed() >= SLOW_LOOKUP).then(|| Instant::now() + LOOKUP_PAUSE);
            match found {
                Ok(a) => addrs = a,
                Err(e) => eprintln!(
                    "udp {target}: {e}; sending to the last known address {}",
                    addrs[0]
                ),
            }
        }
        // the first address that this computer can send to
        let mut failed = None;
        for a in &addrs {
            match send_udp(&mut socks[usize::from(a.is_ipv6())], &line, *a) {
                Ok(()) => {
                    failed = None;
                    break;
                }
                Err(e) => failed = failed.or(Some(format!("{a}: {e}"))),
            }
        }
        if let Some(e) = failed {
            eprintln!("udp {target}: {e}");
        }
    }
}

fn send_udp(sock: &mut Option<UdpSocket>, line: &str, to: SocketAddr) -> std::io::Result<()> {
    let s = match sock {
        Some(s) => s,
        None if to.is_ipv6() => sock.insert(UdpSocket::bind("[::]:0")?),
        None => sock.insert(UdpSocket::bind("0.0.0.0:0")?),
    };
    s.send_to(line.as_bytes(), to).map(drop)
}

fn tcp_writer(target: &str, rx: Receiver<String>) {
    let mut conn: Option<TcpStream> = None;
    for mut line in rx {
        line.push('\n');
        for _attempt in 0..2 {
            if conn.is_none() {
                conn = TcpStream::connect(target).ok();
                if let Some(c) = &conn {
                    let _ = c.set_write_timeout(Some(Duration::from_secs(5)));
                } else {
                    eprintln!("tcp {target}: connect failed, dropping frame");
                    break;
                }
            }
            if conn
                .as_mut()
                .map(|c| c.write_all(line.as_bytes()))
                .transpose()
                .is_ok()
            {
                break;
            }
            conn = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Error, ErrorKind};

    fn sink() -> (UdpSocket, SocketAddr) {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let a = s.local_addr().unwrap();
        (s, a)
    }

    fn recv(s: &UdpSocket) -> String {
        let mut b = [0u8; 100];
        let n = s.recv(&mut b).expect("a message");
        String::from_utf8_lossy(&b[..n]).into_owned()
    }

    #[test]
    fn a_silent_name_server_does_not_block_and_nothing_is_lost() {
        let (hub, addr) = sink();
        let mut u = NetOutput::udp("hub:5550", vec![addr], |_| {
            std::thread::sleep(SLOW_LOOKUP);
            Err(Error::new(ErrorKind::TimedOut, "no answer"))
        })
        .unwrap();
        let t0 = Instant::now();
        for i in 0..100 {
            u.send(&i.to_string());
        }
        assert!(t0.elapsed() < Duration::from_millis(200), "send blocked");
        // the end of the input: all of them go out, in order
        u.finish(Duration::from_secs(5));
        for i in 0..100 {
            assert_eq!(recv(&hub), i.to_string());
        }
    }

    #[test]
    fn a_new_address_of_the_hub_is_used_at_once() {
        let ((old, a), (new, b)) = (sink(), sink());
        let mut n = 0;
        let u = NetOutput::udp("hub:5550", vec![a], move |_| {
            n += 1;
            match n {
                1 => Ok(vec![a]),
                2 => Err(Error::new(ErrorKind::NotFound, "the hub restarts")),
                _ => Ok(vec![b]),
            }
        })
        .unwrap();
        for i in 1..=4 {
            u.send(&i.to_string());
        }
        assert_eq!([recv(&old), recv(&old)], ["1", "2"]);
        assert_eq!([recv(&new), recv(&new)], ["3", "4"]);
    }

    #[test]
    fn a_full_queue_drops_and_counts() {
        let (hub, addr) = sink();
        let (go, wait) = channel::<()>();
        let mut u = NetOutput::udp("hub:5550", vec![addr], move |_| {
            let _ = wait.recv();
            Err(Error::new(ErrorKind::TimedOut, "no answer"))
        })
        .unwrap();
        u.send("first");
        std::thread::sleep(Duration::from_millis(100)); // the thread has it, the queue is empty
        for i in 0..QUEUE + 5 {
            u.send(&i.to_string());
        }
        assert_eq!(u.dropped.borrow().total, 5);
        // stopped while the lookup hangs: the end does not hang
        let t0 = Instant::now();
        u.finish(Duration::from_millis(100));
        assert!(t0.elapsed() < Duration::from_secs(2));
        drop(go);
        assert_eq!([recv(&hub), recv(&hub)], ["first", "0"]);
    }

    /// A name with an address that this computer cannot send to: the next one is used.
    #[test]
    fn all_addresses_of_a_name_are_tried() {
        let (hub, addr) = sink();
        // (port 0 cannot be sent to)
        let bad: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let u = NetOutput::udp("hub:5550", vec![addr], move |_| Ok(vec![bad, addr])).unwrap();
        u.send("one");
        u.send("two");
        assert_eq!([recv(&hub), recv(&hub)], ["one", "two"]);
        let v = lookup("127.0.0.1:5550").unwrap();
        assert_eq!(v, ["127.0.0.1:5550".parse().unwrap()]);
        // a hub that has an IPv6 address only
        let Ok(six) = UdpSocket::bind("[::1]:0") else {
            eprintln!("SKIP: no IPv6");
            return;
        };
        six.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let a = six.local_addr().unwrap();
        let u = NetOutput::udp("hub:5550", vec![a], move |_| Ok(vec![a])).unwrap();
        u.send("six");
        assert_eq!(recv(&six), "six");
    }

    #[test]
    fn tcp_messages_in_the_queue_are_sent_at_the_end() {
        use std::io::Read;
        let hub = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let spec = format!("json:tcp:{}", hub.local_addr().unwrap());
        let reader = std::thread::spawn(move || {
            let (mut c, _) = hub.accept().unwrap();
            let mut s = String::new();
            // a slow start: the socket buffers fill, so the messages wait in the queue
            std::thread::sleep(Duration::from_millis(500));
            c.read_to_string(&mut s).unwrap();
            s
        });
        let mut out = [Output::parse(&spec).unwrap()];
        let line = "x".repeat(10_000);
        for _ in 0..1_000 {
            out[0].send(&line);
        }
        flush(&mut out, Duration::from_secs(20));
        drop(out);
        let got = reader.join().unwrap();
        assert_eq!(got.lines().count(), 1_000);
        assert!(got.lines().all(|l| l == line));
    }
}
