//! What namespaces do not cover: descriptors, the kernel keyring and system
//! calls that reach past the sandbox (EXP-COV-001).
#![cfg(target_os = "linux")]

use std::io::{Error, ErrorKind};
use std::os::fd::RawFd;

use crate::Result;

/// Socket families a CLI or its tools need. Others leave the network
/// namespace: vsock reached a listener on the host (observed).
const FAMILIES: [i32; 4] = [
    libc::AF_UNIX,
    libc::AF_INET,
    libc::AF_INET6,
    libc::AF_NETLINK,
];

/// The process's session keyring, or None if the kernel has no keyrings.
pub fn session_keyring() -> Option<i64> {
    // SAFETY: takes plain numbers.
    let id = unsafe {
        libc::syscall(
            libc::SYS_keyctl,
            libc::KEYCTL_GET_KEYRING_ID,
            libc::KEY_SPEC_SESSION_KEYRING,
            0,
        )
    };
    (id > 0).then_some(id)
}

/// Leaves the launcher's session keyring and passes on only `keep` and the
/// standard streams. For use between fork and exec, so it does not allocate.
pub fn before_exec(keep: &[RawFd]) -> std::io::Result<()> {
    // SAFETY: async-signal-safe system calls on this process's own state.
    unsafe {
        let name = std::ptr::null::<libc::c_char>();
        if libc::syscall(libc::SYS_keyctl, libc::KEYCTL_JOIN_SESSION_KEYRING, name) < 0 {
            let error = Error::last_os_error();
            if error.raw_os_error() != Some(libc::ENOSYS) {
                return Err(error);
            }
        }
        // Marked and not closed: the standard library still needs one of them.
        let flag = libc::CLOSE_RANGE_CLOEXEC;
        if libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, flag) != 0 {
            return Err(Error::last_os_error());
        }
        for fd in keep {
            if libc::fcntl(*fd, libc::F_SETFD, 0) == -1 {
                return Err(Error::last_os_error());
            }
        }
    }
    Ok(())
}

#[cfg(target_arch = "x86_64")]
const ARCH: u32 = 0xC000_003E;
#[cfg(target_arch = "aarch64")]
const ARCH: u32 = 0xC000_00B7;

// Offsets into the kernel's `seccomp_data`. Both hosts are little-endian.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
const NUMBER: u32 = 0;
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
const ARCHITECTURE: u32 = 4;
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
const FIRST_ARGUMENT: u32 = 16;

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
fn rules() -> Vec<libc::sock_filter> {
    const ALLOW: u32 = libc::SECCOMP_RET_ALLOW;
    let refuse = |errno: i32| libc::SECCOMP_RET_ERRNO | errno as u32;
    let op = |code: u32, k: u32, jt: u8, jf: u8| libc::sock_filter {
        code: code as u16,
        jt,
        jf,
        k,
    };
    let load = |at| op(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, at, 0, 0);
    let give = |k| op(libc::BPF_RET | libc::BPF_K, k, 0, 0);
    // Skips `jt` steps if equal and `jf` if not.
    let equal = |k, jt, jf| op(libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K, k, jt, jf);

    // A program for another architecture numbers its calls differently.
    let mut steps = vec![
        load(ARCHITECTURE),
        equal(ARCH, 1, 0),
        give(refuse(libc::ENOSYS)),
        load(NUMBER),
    ];
    // So does the x32 variant, which has the same architecture.
    #[cfg(target_arch = "x86_64")]
    steps.extend([
        op(
            libc::BPF_JMP | libc::BPF_JGE | libc::BPF_K,
            0x4000_0000,
            0,
            1,
        ),
        give(refuse(libc::ENOSYS)),
    ]);
    for (call, errno) in [
        (libc::SYS_keyctl, libc::EPERM),
        (libc::SYS_add_key, libc::EPERM),
        (libc::SYS_request_key, libc::EPERM),
        // It can make sockets without the calls checked below. Programs fall
        // back when the kernel seems not to have it.
        (libc::SYS_io_uring_setup, libc::ENOSYS),
        (libc::SYS_io_uring_enter, libc::ENOSYS),
        (libc::SYS_io_uring_register, libc::ENOSYS),
    ] {
        steps.extend([equal(call as u32, 0, 1), give(refuse(errno))]);
    }
    let mut check = vec![load(FIRST_ARGUMENT)];
    for family in FAMILIES {
        check.extend([equal(family as u32, 0, 1), give(ALLOW)]);
    }
    check.push(give(refuse(libc::EPERM)));
    steps.extend([
        equal(libc::SYS_socket as u32, 1, 0),
        equal(libc::SYS_socketpair as u32, 0, check.len() as u8),
    ]);
    steps.extend(check);
    steps.push(give(ALLOW));
    steps
}

/// Filters the system calls of this process and of all it starts. Nothing can
/// lift it again.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
pub fn filter() -> Result<()> {
    let mut steps = rules();
    let program = libc::sock_fprog {
        len: steps.len() as u16,
        filter: steps.as_mut_ptr(),
    };
    // SAFETY: the kernel copies the program, which outlives both calls.
    let done = unsafe {
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
            && libc::prctl(
                libc::PR_SET_SECCOMP,
                libc::SECCOMP_MODE_FILTER,
                &raw const program,
            ) == 0
    };
    match done {
        true => Ok(()),
        false => Err(format!("system call filter: {}", Error::last_os_error())),
    }
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
pub fn filter() -> Result<()> {
    Err("no system call filter for this processor".into())
}

/// Whether a filter is in force: 2 if so (proc(5), `Seccomp`).
pub fn filtered() -> Option<u32> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find_map(|l| l.strip_prefix("Seccomp:"))?;
    line.trim().parse().ok()
}

/// Names and values of a file's extended attributes, links not followed.
pub fn attributes(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    // Asks for the size first. Nothing else changes the file any more.
    let read = |name: Option<&std::ffi::CStr>| -> std::io::Result<Vec<u8>> {
        let call = |to: *mut u8, room: usize| {
            // SAFETY: `to` has `room` bytes, and with none the kernel only counts.
            let n = unsafe {
                match name {
                    None => libc::llistxattr(path.as_ptr(), to.cast(), room),
                    Some(n) => libc::lgetxattr(path.as_ptr(), n.as_ptr(), to.cast(), room),
                }
            };
            usize::try_from(n).map_err(|_| Error::last_os_error())
        };
        let mut bytes = vec![0; call(std::ptr::null_mut(), 0)?];
        let n = call(bytes.as_mut_ptr(), bytes.len())?;
        bytes.truncate(n);
        Ok(bytes)
    };
    let names = match read(None) {
        Err(e) if e.kind() == ErrorKind::Unsupported => return Ok(Vec::new()),
        names => names?,
    };
    let mut all = names.clone();
    for name in names.split_inclusive(|b| *b == 0) {
        let name = std::ffi::CStr::from_bytes_with_nul(name).map_err(Error::other)?;
        all.push(b'\n');
        // Such as a security label that only the system may read.
        if name.to_bytes().starts_with(b"user.") {
            all.extend(read(Some(name))?);
        }
    }
    Ok(all)
}

#[cfg(all(test, any(target_arch = "x86_64", target_arch = "aarch64")))]
mod tests {
    use super::*;

    /// Runs the rules as the kernel would. None means the call is let through.
    fn refused(architecture: u32, number: u32, argument: u32) -> Option<i32> {
        let (rules, mut at, mut value) = (rules(), 0, 0);
        loop {
            let step = rules[at];
            at += 1;
            let jump = |yes: bool| usize::from(if yes { step.jt } else { step.jf });
            match u32::from(step.code) {
                c if c == libc::BPF_LD | libc::BPF_W | libc::BPF_ABS => {
                    value = match step.k {
                        NUMBER => number,
                        ARCHITECTURE => architecture,
                        FIRST_ARGUMENT => argument,
                        other => panic!("reads offset {other}"),
                    }
                }
                c if c == libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K => {
                    at += jump(value == step.k)
                }
                c if c == libc::BPF_JMP | libc::BPF_JGE | libc::BPF_K => {
                    at += jump(value >= step.k)
                }
                c if c == libc::BPF_RET | libc::BPF_K => {
                    let errno = step.k & libc::SECCOMP_RET_DATA;
                    return (step.k != libc::SECCOMP_RET_ALLOW).then_some(errno as i32);
                }
                other => panic!("unknown step {other}"),
            }
        }
    }

    #[test]
    fn exp_cov_001_the_filter_refuses_what_leaves_the_namespaces() {
        let own = |call: i64, argument: i32| refused(ARCH, call as u32, argument as u32);
        for family in FAMILIES {
            assert_eq!(own(libc::SYS_socket, family), None);
            assert_eq!(own(libc::SYS_socketpair, family), None);
        }
        for family in [libc::AF_VSOCK, libc::AF_ALG, libc::AF_PACKET, 0, -1] {
            assert_eq!(own(libc::SYS_socket, family), Some(libc::EPERM));
            assert_eq!(own(libc::SYS_socketpair, family), Some(libc::EPERM));
        }
        for call in [libc::SYS_keyctl, libc::SYS_add_key, libc::SYS_request_key] {
            assert_eq!(own(call, 0), Some(libc::EPERM));
        }
        for call in [
            libc::SYS_io_uring_setup,
            libc::SYS_io_uring_enter,
            libc::SYS_io_uring_register,
        ] {
            assert_eq!(own(call, 1), Some(libc::ENOSYS));
        }
        for call in [libc::SYS_read, libc::SYS_execve, libc::SYS_connect] {
            assert_eq!(own(call, libc::AF_VSOCK), None);
        }
    }

    #[test]
    fn exp_cov_001_the_filter_refuses_calls_of_other_architectures() {
        // x86, 32-bit Arm, and this processor's 64-bit neighbour.
        for other in [0x4000_0003, 0x4000_0028, 0xC000_003E ^ 0xC000_00B7 ^ ARCH] {
            for call in [0, 1, 359, 425] {
                assert_eq!(refused(other, call, 1), Some(libc::ENOSYS));
            }
        }
        // x32 shares its architecture with x86-64 and sets this bit.
        if cfg!(target_arch = "x86_64") {
            let x32 = 0x4000_0000 | libc::SYS_socket as u32;
            assert_eq!(refused(ARCH, x32, 1), Some(libc::ENOSYS));
        }
    }
}
