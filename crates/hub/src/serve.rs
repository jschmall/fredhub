//! The HTTP server with limits: how many connections, how long a request may take to arrive, and how
//! long a connection may stay without any data. (`axum::serve` has none of them.)

use axum::Router;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, OwnedSemaphorePermit, Semaphore};
use tokio::time::{Instant, Sleep};

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Open connections, live sockets included. More of them wait. (Linux gives a program 1,024
    /// open files by default.)
    pub connections: usize,
    /// For the first line and the headers of a request, and for the next request on an open connection.
    pub request: Duration,
    /// A connection with no byte in both directions for this time is closed. The live socket sends a
    /// ping more often.
    pub idle: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            connections: 512,
            request: Duration::from_secs(60),
            idle: Duration::from_secs(300),
        }
    }
}

/// Answer requests until `stop` ends, then finish the open ones.
pub async fn serve(listener: TcpListener, app: Router, limits: Limits, stop: impl Future) {
    let free = Arc::new(Semaphore::new(limits.connections));
    // each connection has a receiver: it tells them the end, and shows when all of them are closed
    let (end, ending) = watch::channel(false);
    let mut http = hyper::server::conn::http1::Builder::new();
    http.timer(TokioTimer::new())
        .header_read_timeout(limits.request);
    tokio::pin!(stop);
    loop {
        let next = async {
            if free.available_permits() == 0 {
                crate::guard::log_refused(|| {
                    format!("{} open connections: new ones wait", limits.connections)
                });
            }
            let permit = free.clone().acquire_owned().await.expect("never closed");
            (listener.accept().await, permit)
        };
        let (conn, permit) = tokio::select! {
            c = next => c,
            _ = &mut stop => break,
        };
        let stream = match conn {
            Ok((s, _)) => s,
            Err(e) => {
                // a client that went away again is no problem; no free file is one: wait for it
                if !matches!(
                    e.kind(),
                    io::ErrorKind::ConnectionAborted | io::ErrorKind::ConnectionReset
                ) {
                    eprintln!("fredhub: http: {e}");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                continue;
            }
        };
        let io = TokioIo::new(Guarded::new(stream, limits.idle, permit));
        let service = TowerToHyperService::new(app.clone());
        let conn = http.serve_connection(io, service).with_upgrades();
        let mut ending = ending.clone();
        tokio::spawn(async move {
            // an error here is a client that went away or was too slow
            let mut conn = std::pin::pin!(conn);
            tokio::select! {
                _ = conn.as_mut() => return,
                _ = ending.wait_for(|e| *e) => conn.as_mut().graceful_shutdown(),
            }
            let _ = conn.await;
        });
    }
    drop(listener);
    drop(ending);
    let _ = end.send(true);
    end.closed().await;
}

/// A connection that ends when it is idle for too long. It keeps its place in the count until it is
/// closed, also as a live socket.
struct Guarded {
    io: TcpStream,
    idle: Duration,
    last: Instant,
    timer: Pin<Box<Sleep>>,
    _place: OwnedSemaphorePermit,
}

impl Guarded {
    fn new(io: TcpStream, idle: Duration, place: OwnedSemaphorePermit) -> Self {
        Guarded {
            io,
            idle,
            last: Instant::now(),
            timer: Box::pin(tokio::time::sleep(idle)),
            _place: place,
        }
    }

    /// Note the activity, or end a wait that is too long.
    fn check<T>(&mut self, cx: &mut Context<'_>, p: Poll<io::Result<T>>) -> Poll<io::Result<T>> {
        if p.is_ready() {
            self.last = Instant::now();
            return p;
        }
        while self.timer.as_mut().poll(cx).is_ready() {
            let end = self.last + self.idle;
            if end <= Instant::now() {
                return Poll::Ready(Err(io::ErrorKind::TimedOut.into()));
            }
            self.timer.as_mut().reset(end);
        }
        Poll::Pending
    }
}

impl AsyncRead for Guarded {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let p = Pin::new(&mut self.io).poll_read(cx, buf);
        self.check(cx, p)
    }
}

impl AsyncWrite for Guarded {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let p = Pin::new(&mut self.io).poll_write(cx, buf);
        self.check(cx, p)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let p = Pin::new(&mut self.io).poll_write_vectored(cx, bufs);
        self.check(cx, p)
    }

    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream as Client};

    /// A server with small limits: `/` answers at once, `/slow` after 600 ms, `/big` with 64 MB.
    async fn start(limits: Limits) -> (SocketAddr, tokio::sync::oneshot::Sender<()>) {
        use axum::routing::get;
        let app = Router::new()
            .route("/", get(|| async { "ok" }))
            .route(
                "/slow",
                get(|| async {
                    tokio::time::sleep(Duration::from_millis(600)).await;
                    "slow"
                }),
            )
            .route("/big", get(|| async { "x".repeat(64 << 20) }));
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(serve(l, app, limits, rx));
        (addr, tx)
    }

    fn client(addr: SocketAddr, send: &str) -> Client {
        let mut c = Client::connect(addr).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        c.write_all(send.as_bytes()).unwrap();
        c
    }

    fn rest(mut c: Client) -> String {
        let mut b = Vec::new();
        let _ = c.read_to_end(&mut b);
        String::from_utf8_lossy(&b).into_owned()
    }

    const GET: &str = "GET / HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n";

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_request_that_does_not_arrive_and_idle_connections_are_closed() {
        let (addr, _stop) = start(Limits {
            connections: 10,
            request: ms(300),
            idle: ms(1_500),
        })
        .await;
        tokio::task::spawn_blocking(move || {
            assert!(rest(client(addr, GET)).ends_with("ok"));
            for send in ["", "GET / HTT", "GET / HTTP/1.1\r\nhost: hub\r\nx: "] {
                let t0 = std::time::Instant::now();
                let r = rest(client(addr, send));
                assert!(!r.contains("200 OK"), "{r}");
                assert!(t0.elapsed() < ms(2_500), "{send:?} {:?}", t0.elapsed());
            }
            // a slow answer is no slow request
            let r = rest(client(addr, &GET.replace("/ ", "/slow ")));
            assert!(r.ends_with("slow"), "{r}");
            // a client that does not read its answer
            let c = client(addr, &GET.replace("/ ", "/big "));
            std::thread::sleep(ms(3_500));
            assert!(rest(c).len() < 64 << 20);
        })
        .await
        .unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn more_connections_than_the_limit_wait() {
        let (addr, stop) = start(Limits {
            connections: 2,
            request: ms(700),
            idle: ms(5_000),
        })
        .await;
        tokio::task::spawn_blocking(move || {
            let held = [client(addr, ""), client(addr, "GET ")];
            std::thread::sleep(ms(100));
            // it waits until the two have had their time, and gets its answer then
            let t0 = std::time::Instant::now();
            assert!(rest(client(addr, GET)).ends_with("ok"));
            assert!(t0.elapsed() > ms(300), "{:?}", t0.elapsed());
            drop(held);
            // at the end, an open request gets its answer
            let c = client(addr, &GET.replace("/ ", "/slow "));
            std::thread::sleep(ms(100));
            stop.send(()).unwrap();
            assert!(rest(c).ends_with("slow"));
            assert!(Client::connect(addr).is_err());
        })
        .await
        .unwrap();
    }
}
