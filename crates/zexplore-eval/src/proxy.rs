//! The only way out of a sandbox: an HTTP CONNECT proxy with a host allowlist,
//! open only to the CLI's own process.
//!
//! The sandbox has its own network namespace with nothing but loopback. The
//! inner half, [`forward`], accepts loopback connections, looks up the process
//! that owns each one and passes the CLI's to the outer half. The two halves
//! share a socket pair, so the sandbox contains no socket path to connect to.
//! A shell, an MCP server or a second copy of the CLI is refused.
#![cfg(target_os = "linux")]

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::Result;

/// What the inner half saw of its own surroundings before the CLI started.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Surroundings {
    /// Namespace name to its kernel identity.
    pub namespaces: BTreeMap<String, String>,
    /// Mount point inside the sandbox to `ro` or `rw`.
    pub mounts: BTreeMap<String, String>,
    /// Yama setting. At 0 a shell could take over the CLI's process.
    pub ptrace_scope: Option<u32>,
    /// 2 if system calls are filtered.
    #[serde(default)]
    pub seccomp: Option<u32>,
    /// Identity of the session keyring, to compare with the runner's own.
    #[serde(default)]
    pub session_keyring: Option<i64>,
}

/// Connection counts by `host:port`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Log {
    pub allowed: BTreeMap<String, u64>,
    pub denied: BTreeMap<String, u64>,
    /// Connections from a process other than the CLI, by program name.
    pub not_cli: BTreeMap<String, u64>,
    pub surroundings: Option<Surroundings>,
}

/// Distinct denied targets kept. The rest are counted under `other`.
const MAX_DENIED: usize = 50;

pub struct Proxy {
    log: Arc<Mutex<Log>>,
    listener: std::thread::JoinHandle<()>,
}

impl Proxy {
    /// Serves until the sandbox closes its end. `allowed` holds exact `host:port` values.
    pub fn start(channel: OwnedFd, allowed: &[String]) -> Self {
        let log = Arc::new(Mutex::new(Log::default()));
        let (shared, allowed) = (Arc::clone(&log), Arc::new(allowed.to_vec()));
        let listener = std::thread::spawn(move || {
            while let Some((data, client)) = receive(channel.as_raw_fd()) {
                match client {
                    Some(client) => {
                        let (log, allowed) = (Arc::clone(&shared), Arc::clone(&allowed));
                        std::thread::spawn(move || serve(client.into(), &allowed, &log));
                    }
                    None if data.first() != Some(&b'{') => {
                        let mut log = shared.lock().expect("no panics while held");
                        let program = String::from_utf8_lossy(&data).into_owned();
                        *log.not_cli.entry(program).or_default() += 1;
                    }
                    None => {
                        let mut log = shared.lock().expect("no panics while held");
                        log.surroundings = serde_json::from_slice(&data).ok();
                    }
                }
            }
        });
        Self { log, listener }
    }

    /// Waits until the sandbox has closed its end, so nothing it sent is missed.
    pub fn finish(self) -> Log {
        let _ = self.listener.join();
        self.log.lock().expect("no panics while held").clone()
    }
}

/// A pair of connected sockets that keep message boundaries: ours, theirs.
pub fn channel() -> Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    let kind = libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC;
    // SAFETY: `fds` has room for the two descriptors, which are then ours.
    unsafe {
        if libc::socketpair(libc::AF_UNIX, kind, 0, fds.as_mut_ptr()) != 0 {
            return Err(format!("socketpair: {}", std::io::Error::last_os_error()));
        }
        Ok((OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])))
    }
}

/// Sends one message: a tag byte, `data` and perhaps a descriptor.
fn send(channel: RawFd, data: &[u8], fd: Option<RawFd>) -> bool {
    let mut bytes = vec![0];
    bytes.extend_from_slice(data);
    let mut iov = libc::iovec {
        iov_base: bytes.as_mut_ptr().cast(),
        iov_len: bytes.len(),
    };
    let mut control = [0u64; 4];
    // SAFETY: a zeroed msghdr is valid. Its pointers refer to the locals above,
    // and `control` is aligned and larger than one descriptor needs.
    unsafe {
        let mut msg: libc::msghdr = std::mem::zeroed();
        (msg.msg_iov, msg.msg_iovlen) = (&raw mut iov, 1);
        if let Some(fd) = fd {
            msg.msg_control = control.as_mut_ptr().cast();
            msg.msg_controllen = libc::CMSG_SPACE(size_of::<RawFd>() as u32) as _;
            let head = libc::CMSG_FIRSTHDR(&raw const msg);
            (*head).cmsg_level = libc::SOL_SOCKET;
            (*head).cmsg_type = libc::SCM_RIGHTS;
            (*head).cmsg_len = libc::CMSG_LEN(size_of::<RawFd>() as u32) as _;
            libc::CMSG_DATA(head).cast::<RawFd>().write_unaligned(fd);
        }
        libc::sendmsg(channel, &raw const msg, libc::MSG_NOSIGNAL) >= 0
    }
}

/// The next message without its tag, or None once the other end is closed.
fn receive(channel: RawFd) -> Option<(Vec<u8>, Option<OwnedFd>)> {
    let mut data = vec![0; 128 * 1024];
    let mut iov = libc::iovec {
        iov_base: data.as_mut_ptr().cast(),
        iov_len: data.len(),
    };
    let mut control = [0u64; 4];
    // SAFETY: as in `send`. A received descriptor is new and has no other owner.
    let (n, fd) = unsafe {
        let mut msg: libc::msghdr = std::mem::zeroed();
        (msg.msg_iov, msg.msg_iovlen) = (&raw mut iov, 1);
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = size_of_val(&control) as _;
        let n = loop {
            let n = libc::recvmsg(channel, &raw mut msg, libc::MSG_CMSG_CLOEXEC);
            if n >= 0 || std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                break n;
            }
        };
        let head = if n > 0 {
            libc::CMSG_FIRSTHDR(&raw const msg)
        } else {
            std::ptr::null_mut()
        };
        let carries = !head.is_null()
            && (*head).cmsg_level == libc::SOL_SOCKET
            && (*head).cmsg_type == libc::SCM_RIGHTS;
        let fd = carries
            .then(|| OwnedFd::from_raw_fd(libc::CMSG_DATA(head).cast::<RawFd>().read_unaligned()));
        (n, fd)
    };
    let n = usize::try_from(n).ok().filter(|n| *n > 0)?;
    Some((data[1..n].to_vec(), fd))
}

fn serve(mut client: TcpStream, allowed: &[String], log: &Mutex<Log>) {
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
        let _ = client.write_all(FORBIDDEN);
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

const FORBIDDEN: &[u8] = b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n";

/// Reads one CONNECT request head. Any other method is refused, so plain HTTP
/// never leaves the sandbox.
fn read_target(client: &mut TcpStream) -> Option<String> {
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

fn splice(client: TcpStream, upstream: TcpStream) {
    let (Ok(mut client_in), Ok(mut upstream_in)) = (client.try_clone(), upstream.try_clone())
    else {
        return;
    };
    let (mut client_out, mut upstream_out) = (client, upstream);
    let up = std::thread::spawn(move || {
        let _ = std::io::copy(&mut client_in, &mut upstream_out);
        let _ = upstream_out.shutdown(Shutdown::Write);
    });
    let _ = std::io::copy(&mut upstream_in, &mut client_out);
    let _ = client_out.shutdown(Shutdown::Write);
    let _ = up.join();
}

/// The inner half. `listener` must be bound before the CLI starts, and `cli`
/// is its process.
pub fn forward(listener: TcpListener, channel: OwnedFd, cli: u32) {
    std::thread::spawn(move || {
        for mut client in listener.incoming().flatten() {
            match other_owner(&client, cli) {
                None => send(channel.as_raw_fd(), &[], Some(client.as_raw_fd())),
                Some(program) => {
                    let _ = client.write_all(FORBIDDEN);
                    send(channel.as_raw_fd(), program.as_bytes(), None)
                }
            };
        }
    });
}

pub fn report(channel: &OwnedFd, seen: &Surroundings) -> Result<()> {
    let json = serde_json::to_vec(seen).map_err(|e| e.to_string())?;
    match send(channel.as_raw_fd(), &json, None) {
        true => Ok(()),
        false => Err("cannot report the sandbox state".into()),
    }
}

/// How long a connection that two processes hold, or a process that cannot be
/// read, is given to become clear.
const PATIENCE: Duration = Duration::from_secs(2);

/// None if `pid` alone holds the other end of a loopback connection.
/// Otherwise the program that does, or why that is unclear.
fn other_owner(client: &TcpStream, pid: u32) -> Option<String> {
    let ends = client.peer_addr().ok().zip(client.local_addr().ok());
    let Some((peer, own)) = ends else {
        return Some("(closed)".into());
    };
    let look = || socket(&tables(), peer, own).map(|inode| format!("socket:[{inode}]"));
    match proof(pid, look, holders).err()? {
        Doubt::Unclear(why) => Some(why.into()),
        Doubt::Other(first) => {
            let first = first.and_then(|p| std::fs::read_link(format!("/proc/{p}/exe")).ok());
            let name = first.and_then(|f| Some(f.file_name()?.to_string_lossy().into_owned()));
            let name = name.map(|n| n.trim_start_matches('{').chars().take(40).collect());
            Some(name.unwrap_or_else(|| "(closed)".into()))
        }
    }
}

/// Why a connection is not proven to be the CLI's alone.
#[derive(Debug, PartialEq, Eq)]
enum Doubt {
    /// The CLI does not hold it. The first process that does, if any.
    Other(Option<u32>),
    /// Recorded as it is written here.
    Unclear(&'static str),
}

/// Whether `pid` alone holds the connection. `look` names the socket that has
/// its ends now, and `held` lists the processes that have a socket open, or
/// gives None if one of them cannot be read.
fn proof(
    pid: u32,
    mut look: impl FnMut() -> std::result::Result<String, &'static str>,
    mut held: impl FnMut(&str) -> Option<BTreeSet<u32>>,
) -> std::result::Result<(), Doubt> {
    // The name is kept while the holders are unclear: reading the tables takes
    // milliseconds however few sockets they list.
    let socket = find(&mut look).map_err(Doubt::Unclear)?;
    // A forking process shares its descriptors for a moment, and one that is
    // starting or ending cannot be read. Both pass. If not, refuse.
    let mut unclear = "(shared)";
    let began = Instant::now();
    loop {
        match held(&socket) {
            None => unclear = "(unreadable)",
            Some(found) if found == BTreeSet::from([pid]) => {
                // This end may have been closed or replaced since its name was
                // read, so it has to have the same one still.
                return match find(&mut look) {
                    Ok(now) if now == socket => Ok(()),
                    Ok(_) => Err(Doubt::Unclear("(closed)")),
                    Err(why) => Err(Doubt::Unclear(why)),
                };
            }
            Some(found) if !found.contains(&pid) => {
                return Err(Doubt::Other(found.first().copied()));
            }
            Some(_) => {}
        }
        if began.elapsed() >= PATIENCE {
            return Err(Doubt::Unclear(unclear));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Asks again when nothing is found: the kernel's tables change while they are
/// read, which can hide a socket.
fn find(
    look: &mut impl FnMut() -> std::result::Result<String, &'static str>,
) -> std::result::Result<String, &'static str> {
    for _ in 0..3 {
        match look() {
            Err("(closed)") => std::thread::sleep(Duration::from_millis(1)),
            found => return found,
        }
    }
    look()
}

fn tables() -> String {
    let read = |table| std::fs::read_to_string(table).unwrap_or_default();
    read("/proc/net/tcp") + &read("/proc/net/tcp6")
}

/// Kernel identity of the one socket bound to `local` and connected to
/// `remote`, or why there is none. Addresses count as well as ports: a shell
/// can bind the CLI's port on another loopback address and connect from there.
fn socket(
    tables: &str,
    local: SocketAddr,
    remote: SocketAddr,
) -> std::result::Result<&str, &'static str> {
    let same = |text: &str, end: SocketAddr| {
        address(text).is_some_and(|(ip, port)| (ip, port) == (end.ip().to_canonical(), end.port()))
    };
    // A set, because a table that changes while it is read can show one socket
    // twice. Two sockets never have the same number.
    let matching: BTreeSet<&str> = tables
        .lines()
        .filter_map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            let found = fields.len() > 9 && same(fields[1], local) && same(fields[2], remote);
            found.then(|| fields[9])
        })
        .collect();
    let mut matching = matching.into_iter();
    match (matching.next(), matching.next()) {
        (Some(only), None) => Ok(only),
        (Some(_), Some(_)) => Err("(ambiguous)"),
        (None, _) => Err("(closed)"),
    }
}

/// Reads an end as the kernel's tables print it: the address as words of hex in
/// the host's byte order, then the port. An IPv4 address in an IPv6 socket
/// comes back as IPv4.
pub(crate) fn address(text: &str) -> Option<(IpAddr, u16)> {
    let (ip, port) = text.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    if !matches!(ip.len(), 8 | 32) {
        return None;
    }
    let mut bytes = Vec::new();
    for word in ip.as_bytes().chunks(8) {
        let word = u32::from_str_radix(std::str::from_utf8(word).ok()?, 16).ok()?;
        bytes.extend(word.to_ne_bytes());
    }
    let ip = match <[u8; 4]>::try_from(bytes.as_slice()) {
        Ok(v4) => IpAddr::from(Ipv4Addr::from(v4)),
        Err(_) => IpAddr::from(Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?)),
    };
    Some((ip.to_canonical(), port))
}

fn has_ended(pid: u32) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    // The state follows the program name, which is in parentheses.
    let state = stat.rsplit(')').next().unwrap_or("").trim_start();
    stat.is_empty() || state.starts_with(['Z', 'X'])
}

/// Every process with the socket open. None if any process cannot be read,
/// since that one might hold it too.
fn holders(socket: &str) -> Option<BTreeSet<u32>> {
    let mut found = BTreeSet::new();
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse().ok()) else {
            continue;
        };
        let open = match std::fs::read_dir(entry.path().join("fd")) {
            Ok(open) => open,
            // The kernel hides the list of a process that has ended but was
            // not yet collected by its parent. It has no descriptors left.
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => match has_ended(pid) {
                true => continue,
                false => return None,
            },
            Err(_) => continue, // It is gone.
        };
        for fd in open.flatten() {
            match std::fs::read_link(fd.path()) {
                Ok(to) if to.as_os_str() == socket => {
                    found.insert(pid);
                }
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return None,
                _ => {}
            }
        }
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(channel: &OwnedFd, request: &str) -> (String, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut s = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (inner, _) = listener.accept().unwrap();
        assert!(send(channel.as_raw_fd(), &[], Some(inner.as_raw_fd())));
        drop(inner);
        s.write_all(request.as_bytes()).unwrap();
        let mut buf = [0; 12];
        s.read_exact(&mut buf).unwrap();
        (String::from_utf8_lossy(&buf[9..12]).into_owned(), s)
    }

    #[test]
    fn exp_cov_001_addresses_are_read_as_the_kernel_prints_them() {
        let local = IpAddr::from([127, 0, 0, 1]);
        assert_eq!(address("0100007F:0C38"), Some((local, 3128)));
        let mapped = "0000000000000000FFFF00000100007F:0C38";
        assert_eq!(address(mapped), Some((local, 3128)));
        let v6 = "00000000000000000000000001000000:0001";
        assert_eq!(address(v6), Some((Ipv6Addr::LOCALHOST.into(), 1)));
        for bad in ["", "0100007F", "01:0C38", "0100007F:zz"] {
            assert_eq!(address(bad), None, "{bad}");
        }
    }

    #[test]
    fn exp_cov_001_a_connection_belongs_to_one_socket_or_to_none() {
        let line = |from: &str, inode: u32| {
            format!("0: {from}:C000 0100007F:0C38 01 0:0 00:0 0 1000 0 {inode} 1\n")
        };
        let (cli, other) = (line("0100007F", 7), line("0200007F", 8));
        let own = SocketAddr::from(([127, 0, 0, 1], 0xC000));
        let proxy = SocketAddr::from(([127, 0, 0, 1], 3128));
        let of = |tables: &str| socket(tables, own, proxy).map(String::from);
        assert_eq!(of(&(other.clone() + &cli)), Ok("7".into()));
        assert_eq!(of(&other), Err("(closed)"));
        assert_eq!(of(&(cli.clone() + &cli)), Ok("7".into()), "read twice");
        assert_eq!(
            of(&(cli.clone() + &line("0100007F", 9))),
            Err("(ambiguous)")
        );
        let mapped = line("0000000000000000FFFF00000100007F", 9);
        assert_eq!(of(&(cli + &mapped)), Err("(ambiguous)"));
    }

    /// What `proof` says of process 7 when the lookups and the holders are
    /// these, in turn. Every one of them has to be asked for.
    fn proven(
        looks: &[std::result::Result<&str, &'static str>],
        holds: &[Option<&[u32]>],
    ) -> std::result::Result<(), Doubt> {
        let mut looks = looks.iter();
        let mut holds = holds.iter();
        let end = proof(
            7,
            || looks.next().expect("another lookup").map(String::from),
            |socket| {
                assert_eq!(socket, "a");
                let found = holds.next().expect("another look at the holders");
                found.map(|pids| pids.iter().copied().collect())
            },
        );
        assert_eq!((looks.next(), holds.next()), (None, None));
        end
    }

    #[test]
    fn exp_cov_001_a_connection_is_served_only_if_the_proof_holds_to_the_end() {
        let (a, hidden) = (Ok("a"), Err("(closed)"));
        let closed = || Err(Doubt::Unclear("(closed)"));
        let (shared, alone): (Option<&[u32]>, _) = (Some(&[7, 9]), Some(&[7][..]));
        assert_eq!(proven(&[a, a], &[shared, None, alone]), Ok(()));
        // Handed over, or closed by everyone, while the holders were unclear.
        let handed = proven(&[a], &[shared, Some(&[9])]);
        assert_eq!(handed, Err(Doubt::Other(Some(9))));
        let dropped = proven(&[a], &[shared, Some(&[])]);
        assert_eq!(dropped, Err(Doubt::Other(None)));
        // Closed or replaced after its name was read.
        assert_eq!(proven(&[a, Ok("b")], &[alone]), closed());
        assert_eq!(
            proven(&[a, hidden, hidden, hidden, hidden], &[alone]),
            closed()
        );
        let two = proven(&[a, Err("(ambiguous)")], &[alone]);
        assert_eq!(two, Err(Doubt::Unclear("(ambiguous)")));
        // A table that hid it once is read again.
        assert_eq!(proven(&[hidden, a, hidden, a], &[alone]), Ok(()));
        assert_eq!(proven(&[hidden, hidden, hidden, hidden], &[]), closed());
    }

    /// The same with the kernel's own tables.
    #[test]
    fn exp_cov_001_a_connection_closed_after_its_socket_was_named_is_refused() {
        let ask = |close: bool| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (inner, _) = listener.accept().unwrap();
            let (peer, own) = (inner.peer_addr().unwrap(), inner.local_addr().unwrap());
            let mut client = Some(client);
            proof(
                7,
                || socket(&tables(), peer, own).map(String::from),
                |_| {
                    if close {
                        drop(client.take());
                    }
                    Some(BTreeSet::from([7]))
                },
            )
        };
        assert_eq!(ask(false), Ok(()));
        assert_eq!(ask(true), Err(Doubt::Unclear("(closed)")));
    }

    #[test]
    fn exp_cov_001_holders_that_stay_unclear_are_refused_in_the_end() {
        let ask = |found: Option<BTreeSet<u32>>| proof(7, || Ok("a".into()), |_| found.clone());
        let began = Instant::now();
        assert_eq!(ask(None), Err(Doubt::Unclear("(unreadable)")));
        let both = Some(BTreeSet::from([7, 9]));
        assert_eq!(ask(both), Err(Doubt::Unclear("(shared)")));
        assert!(began.elapsed() >= PATIENCE * 2);
    }

    #[test]
    fn only_listed_targets_connect() {
        let echo = TcpListener::bind("127.0.0.1:0").unwrap();
        let target = echo.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let (mut s, _) = echo.accept().unwrap();
            s.write_all(b"hello").unwrap();
        });
        let (ours, theirs) = channel().unwrap();
        let proxy = Proxy::start(ours, std::slice::from_ref(&target));

        let (code, mut s) = ask(&theirs, &format!("CONNECT {target} HTTP/1.1\r\n\r\n"));
        assert_eq!(code, "200");
        let mut rest = String::new();
        s.read_to_string(&mut rest).unwrap();
        assert!(rest.ends_with("hello"), "{rest:?}");

        let refused = ask(&theirs, "CONNECT example.com:443 HTTP/1.1\r\n\r\n").0;
        assert_eq!(refused, "403");
        let plain = format!("GET http://{target}/ HTTP/1.1\r\n\r\n");
        assert_eq!(ask(&theirs, &plain).0, "400");
        drop(theirs);
        let log = proxy.finish();
        assert_eq!(log.allowed.get(&target), Some(&1));
        assert_eq!(log.denied.get("example.com:443"), Some(&1));
    }
}
