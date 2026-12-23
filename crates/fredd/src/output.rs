//! JSON-lines outputs: stdout, UDP, TCP client (with reconnect).

use anyhow::{bail, Context, Result};
use std::io::Write;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::mpsc::{channel, sync_channel, Receiver, SyncSender, TrySendError};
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
    Udp(UdpOutput),
    Tcp {
        tx: SyncSender<String>,
        target: String,
    },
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
                let sock = UdpSocket::bind("0.0.0.0:0")?;
                Output::Udp(UdpOutput::start(sock, target, first, lookup)?)
            }
            "tcp" => {
                let (tx, rx) = sync_channel::<String>(QUEUE);
                let t = target.to_string();
                std::thread::spawn(move || tcp_writer(&t, rx));
                Output::Tcp {
                    tx,
                    target: target.into(),
                }
            }
            _ => bail!("unknown output kind in '{spec}' (stdout, udp, tcp)"),
        })
    }

    /// UDP/TCP outputs also carry periodic stats messages; stdout gets frames only.
    pub fn is_network(&self) -> bool {
        !matches!(self, Output::Stdout)
    }

    pub fn send(&self, line: &str) {
        match self {
            Output::Stdout => {
                let mut o = std::io::stdout().lock();
                let _ = writeln!(o, "{line}").and_then(|_| o.flush());
            }
            Output::Udp(u) => u.send(line),
            Output::Tcp { tx, target } => {
                if let Err(TrySendError::Full(_)) = tx.try_send(format!("{line}\n")) {
                    eprintln!("tcp {target}: queue full, dropping frame");
                }
            }
        }
    }
}

/// Send what the UDP outputs still hold, in `limit` at most.
pub fn flush(outputs: &mut [Output], limit: Duration) {
    let until = Instant::now() + limit;
    for o in outputs {
        if let Output::Udp(u) = o {
            u.finish(until.saturating_duration_since(Instant::now()));
        }
    }
}

fn lookup(target: &str) -> std::io::Result<SocketAddr> {
    let mut a = target.to_socket_addrs()?;
    a.next()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no address"))
}

/// Sends from a thread of its own: a name server that does not answer blocks a lookup for about
/// 10 s, and the decoder must not lose samples then.
pub struct UdpOutput {
    /// `None` after [`UdpOutput::finish`].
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

impl UdpOutput {
    fn start(
        sock: UdpSocket,
        target: &str,
        first: SocketAddr,
        lookup: impl FnMut(&str) -> std::io::Result<SocketAddr> + Send + 'static,
    ) -> Result<Self> {
        let (tx, rx) = sync_channel(QUEUE);
        let (done_tx, done) = channel();
        let t = target.to_string();
        std::thread::Builder::new()
            .name("fredd-udp".into())
            .spawn(move || {
                udp_writer(&sock, &t, first, lookup, rx);
                drop(done_tx);
            })?;
        Ok(UdpOutput {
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
                "udp {}: queue full, {} message(s) dropped since the start",
                self.target, d.total
            );
        }
    }

    /// No more messages: wait until the queue is sent, for `limit` at most.
    fn finish(&mut self, limit: Duration) {
        if self.tx.take().is_none() {
            return;
        }
        if self.done.recv_timeout(limit) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            eprintln!("udp {}: stopped before all messages were sent", self.target);
        }
        let n = self.dropped.borrow().total;
        if n > 0 {
            eprintln!("udp {}: {n} message(s) dropped in total", self.target);
        }
    }
}

impl Drop for UdpOutput {
    fn drop(&mut self) {
        self.finish(FLUSH_STOP);
    }
}

/// Looks the name up again for each message, so that a hub that restarts with a new address is found
/// at once. While the name server does not answer, the last known address stays in use.
fn udp_writer(
    sock: &UdpSocket,
    target: &str,
    mut addr: SocketAddr,
    mut lookup: impl FnMut(&str) -> std::io::Result<SocketAddr>,
    rx: Receiver<String>,
) {
    let mut pause: Option<Instant> = None;
    for line in rx {
        if pause.map_or(true, |until| Instant::now() >= until) {
            let t0 = Instant::now();
            let found = lookup(target);
            // a quick failure is a hub that restarts: look again for the next message
            pause = (t0.elapsed() >= SLOW_LOOKUP).then(|| Instant::now() + LOOKUP_PAUSE);
            match found {
                Ok(a) => addr = a,
                Err(e) => eprintln!("udp {target}: {e}; sending to the last known address {addr}"),
            }
        }
        if let Err(e) = sock.send_to(line.as_bytes(), addr) {
            eprintln!("udp {target}: {e}");
        }
    }
}

fn tcp_writer(target: &str, rx: std::sync::mpsc::Receiver<String>) {
    let mut conn: Option<TcpStream> = None;
    for line in rx {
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

    fn sender() -> UdpSocket {
        UdpSocket::bind("127.0.0.1:0").unwrap()
    }

    #[test]
    fn a_silent_name_server_does_not_block_and_nothing_is_lost() {
        let (hub, addr) = sink();
        let mut u = UdpOutput::start(sender(), "hub:5550", addr, |_| {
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
        let u = UdpOutput::start(sender(), "hub:5550", a, move |_| {
            n += 1;
            match n {
                1 => Ok(a),
                2 => Err(Error::new(ErrorKind::NotFound, "the hub restarts")),
                _ => Ok(b),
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
        let mut u = UdpOutput::start(sender(), "hub:5550", addr, move |_| {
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
}
