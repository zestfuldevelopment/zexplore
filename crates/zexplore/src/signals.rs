use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

pub fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::Relaxed)
}

#[cfg(unix)]
pub fn install() -> io::Result<()> {
    extern "C" fn on_interrupt(signal: libc::c_int) {
        if INTERRUPTED.swap(true, Ordering::Relaxed) {
            // Do not wait for a cancellation checkpoint after a second signal.
            unsafe { libc::_exit(128 + signal) };
        }
    }

    let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
    action.sa_sigaction = on_interrupt as *const () as libc::sighandler_t;
    let result = unsafe {
        libc::sigemptyset(&mut action.sa_mask);
        libc::sigaddset(&mut action.sa_mask, libc::SIGINT);
        libc::sigaddset(&mut action.sa_mask, libc::SIGTERM);
        libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut())
            | libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut())
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(windows)]
pub fn install() -> io::Result<()> {
    use windows_sys::Win32::System::Console::{
        CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler,
    };

    unsafe extern "system" fn on_interrupt(event: u32) -> i32 {
        if matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT) {
            INTERRUPTED.store(true, Ordering::Relaxed);
            1
        } else {
            0
        }
    }

    if unsafe { SetConsoleCtrlHandler(Some(on_interrupt), 1) } != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(unix, windows)))]
pub fn install() -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn exp_res_004_second_signal_exits_immediately() {
        const CHILD: &str = "ZEXPLORE_TEST_SECOND_SIGNAL";
        if std::env::var_os(CHILD).is_some() {
            install().unwrap();
            assert_eq!(unsafe { libc::raise(libc::SIGINT) }, 0);
            assert!(interrupted());
            unsafe { libc::raise(libc::SIGTERM) };
            panic!("the second signal returned");
        }

        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "signals::tests::exp_res_004_second_signal_exits_immediately",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert_eq!(
            status.status.code(),
            Some(128 + libc::SIGTERM),
            "{status:?}"
        );
    }
}
