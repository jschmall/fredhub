//! JSON-lines outputs: stdout, UDP, TCP client (with reconnect).

use anyhow::{bail, Context, Result};
use std::io::Write;
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::time::Duration;

pub enum Output {
    Stdout,
    Udp {
        sock: UdpSocket,
        target: String,
    },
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
                target
                    .to_socket_addrs()
                    .with_context(|| format!("resolve {target}"))?;
                let sock = UdpSocket::bind("0.0.0.0:0")?;
                Output::Udp {
                    sock,
                    target: target.into(),
                }
            }
            "tcp" => {
                let (tx, rx) = sync_channel::<String>(1024);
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
            // Resolve on every send so a restarted hub container with a new IP is found again.
            Output::Udp { sock, target } => {
                if let Err(e) = sock.send_to(line.as_bytes(), target.as_str()) {
                    eprintln!("udp {target}: {e}");
                }
            }
            Output::Tcp { tx, target } => {
                if let Err(TrySendError::Full(_)) = tx.try_send(format!("{line}\n")) {
                    eprintln!("tcp {target}: queue full, dropping frame");
                }
            }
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
