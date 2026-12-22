//! The only way out of a sandbox: an HTTP CONNECT proxy with a host allowlist.
//!
//! The sandbox has its own network namespace with nothing but loopback. The
//! outer half listens on a Unix socket mounted into the sandbox. The inner
//! half, [`forward`], gives the CLI a loopback port that leads to that socket.
#![cfg(target_os = "linux")]

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::Result;

/// Connection counts by `host:port`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Log {
    pub allowed: BTreeMap<String, u64>,
    pub denied: BTreeMap<String, u64>,
}

/// Distinct denied targets kept. The rest are counted under `other`.
const MAX_DENIED: usize = 50;

pub struct Proxy(Arc<Mutex<Log>>);

impl Proxy {
    /// Serves until the process exits. `allowed` holds exact `host:port` values.
    pub fn start(socket: &Path, allowed: &[String]) -> Result<Self> {
        let listener =
            UnixListener::bind(socket).map_err(|e| format!("{}: {e}", socket.display()))?;
        let log = Arc::new(Mutex::new(Log::default()));
        let (shared, allowed) = (Arc::clone(&log), Arc::new(allowed.to_vec()));
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let (log, allowed) = (Arc::clone(&shared), Arc::clone(&allowed));
                std::thread::spawn(move || serve(client, &allowed, &log));
            }
        });
        Ok(Self(log))
    }

    pub fn log(&self) -> Log {
        self.0.lock().expect("no panics while held").clone()
    }
}

fn serve(mut client: UnixStream, allowed: &[String], log: &Mutex<Log>) {
    let _ = client.set_read_timeout(Some(Duration::from_secs(10)));
    let Some(target) = read_target(&mut client) else {
        let _ = client.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
        return;
    };
    if !allowed.contains(&target) {
        let mut log = log.lock().expect("no panics while held");
        let full = log.denied.len() >= MAX_DENIED && !log.denied.contains_key(&target);
        *log.denied
            .entry(if full { "other".into() } else { target })
            .or_default() += 1;
        drop(log);
        let _ = client.write_all(b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n");
        return;
    }
    let upstream = TcpStream::connect(&target);
    *log.lock()
        .expect("no panics while held")
        .allowed
        .entry(target)
        .or_default() += 1;
    let Ok(upstream) = upstream else {
        let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\n\r\n");
        return;
    };
    let _ = client.set_read_timeout(None);
    if client.write_all(b"HTTP/1.1 200 OK\r\n\r\n").is_ok() {
        splice(client, upstream);
    }
}

/// Reads one CONNECT request head. Any other method is refused, so plain HTTP
/// never leaves the sandbox.
fn read_target(client: &mut UnixStream) -> Option<String> {
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 8192 || client.read(&mut byte).ok()? == 0 {
            return None;
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).ok()?;
    let mut words = head.lines().next()?.split(' ');
    (words.next()? == "CONNECT").then_some(())?;
    Some(words.next()?.to_ascii_lowercase())
}

trait Duplex: Read + Write + Send + Sized + 'static {
    fn twin(&self) -> std::io::Result<Self>;
    fn finish(&self);
}

macro_rules! duplex {
    ($t:ty) => {
        impl Duplex for $t {
            fn twin(&self) -> std::io::Result<Self> {
                self.try_clone()
            }
            fn finish(&self) {
                let _ = self.shutdown(Shutdown::Write);
            }
        }
    };
}
duplex!(TcpStream);
duplex!(UnixStream);

fn splice<A: Duplex, B: Duplex>(a: A, b: B) {
    let (Ok(mut a_in), Ok(mut b_in)) = (a.twin(), b.twin()) else {
        return;
    };
    let (mut a_out, mut b_out) = (a, b);
    let up = std::thread::spawn(move || {
        let _ = std::io::copy(&mut a_in, &mut b_out);
        b_out.finish();
    });
    let _ = std::io::copy(&mut b_in, &mut a_out);
    a_out.finish();
    let _ = up.join();
}

/// The inner half. Returns once the port is listening.
pub fn forward(port: u16, socket: &'static str) -> Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("cannot listen inside the sandbox: {e}"))?;
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            std::thread::spawn(move || {
                if let Ok(out) = UnixStream::connect(socket) {
                    splice(client, out);
                }
            });
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::TempDir;

    fn ask(socket: &Path, request: &str) -> (String, UnixStream) {
        let mut s = UnixStream::connect(socket).unwrap();
        s.write_all(request.as_bytes()).unwrap();
        let mut buf = [0; 12];
        s.read_exact(&mut buf).unwrap();
        (String::from_utf8_lossy(&buf[9..12]).into_owned(), s)
    }

    #[test]
    fn only_listed_targets_connect() {
        let echo = TcpListener::bind("127.0.0.1:0").unwrap();
        let target = echo.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let (mut s, _) = echo.accept().unwrap();
            s.write_all(b"hello").unwrap();
        });
        let dir = TempDir::new().unwrap();
        let socket = dir.path().join("p.sock");
        let proxy = Proxy::start(&socket, std::slice::from_ref(&target)).unwrap();

        let (code, mut s) = ask(&socket, &format!("CONNECT {target} HTTP/1.1\r\n\r\n"));
        assert_eq!(code, "200");
        let mut rest = String::new();
        s.read_to_string(&mut rest).unwrap();
        assert!(rest.ends_with("hello"), "{rest:?}");

        assert_eq!(
            ask(&socket, "CONNECT example.com:443 HTTP/1.1\r\n\r\n").0,
            "403"
        );
        assert_eq!(
            ask(&socket, &format!("GET http://{target}/ HTTP/1.1\r\n\r\n")).0,
            "400"
        );
        let log = proxy.log();
        assert_eq!(log.allowed.get(&target), Some(&1));
        assert_eq!(log.denied.get("example.com:443"), Some(&1));
    }
}
