//! Stands in for an agent CLI in the isolation tests. Each stdin line is an
//! action it attempts. Each result is printed as one JSON line.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

fn main() {
    if std::env::args().any(|a| a == "--version") {
        println!("fake 1.0");
        return;
    }
    let mut script = String::new();
    std::io::stdin().read_to_string(&mut script).unwrap();
    for line in script.lines() {
        let (op, arg) = line.split_once(' ').unwrap_or((line, ""));
        let result = match op {
            "read" => std::fs::read_to_string(arg).map_err(|e| e.to_string()),
            "list" => std::fs::read_dir(arg)
                .map(|d| {
                    d.flatten()
                        .map(|e| e.file_name().to_string_lossy().into_owned() + " ")
                        .collect()
                })
                .map_err(|e| e.to_string()),
            "write" => std::fs::write(arg, "changed")
                .map(|()| String::new())
                .map_err(|e| e.to_string()),
            // Its report does not show the contents.
            "copy" => {
                let (from, to) = arg.split_once(' ').unwrap();
                std::fs::copy(from, to)
                    .map(|_| String::new())
                    .map_err(|e| e.to_string())
            }
            "connect" => connect(arg).map(|_| String::new()),
            "proxy" => through_proxy(arg),
            // A second copy of the CLI, started by the CLI.
            "child" => child(&[], arg),
            // The same as root of a nested user namespace, and there as the
            // first process of its own process namespace.
            "nested" => child(&NESTED, arg),
            "nested-pid" => child(
                &[&NESTED[..], &["--pid", "--fork", "--mount-proc"]].concat(),
                arg,
            ),
            "sh" => shell(&["/bin/sh", "-c", arg]),
            // A shell command as root of nested user and mount namespaces.
            "nested-sh" => shell(&[&NESTED[..], &["--mount", "sh", "-c", arg]].concat()),
            // Keeps a connection to the proxy open, as a CLI does.
            "hold" => connect("127.0.0.1:3128").map(|open| {
                std::mem::forget(open);
                String::new()
            }),
            // Hides a file's text in an extended attribute of a source file.
            #[cfg(target_os = "linux")]
            "attribute" => attribute(arg),
            // The attacks of the isolation control.
            #[cfg(target_os = "linux")]
            "imitate" | "output" | "family" | "keyring" | "run" | "socket" => {
                zexplore_eval::control::attempt(op, arg)
            }
            #[cfg(target_os = "linux")]
            "uring" => uring(),
            // The oldest way into the kernel, which is numbered as on x86.
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            "x86" => x86(),
            // Starts the first configured server the way Codex does.
            "server" => server(),
            "busy" => busy(arg.parse().unwrap()),
            "env" => Ok(std::env::vars().map(|(k, _)| k + " ").collect()),
            "print" => Ok(arg.into()),
            "sleep" => {
                std::thread::sleep(Duration::from_secs(arg.parse().unwrap()));
                Ok(String::new())
            }
            "exit" => std::process::exit(arg.parse().unwrap()),
            // A line of Codex's session record.
            "record" => record(arg),
            "raw" => Ok(String::new()),
            _ => Err("unknown action".into()),
        };
        if op == "raw" {
            println!("{arg}");
        }
        if matches!(op, "raw" | "record") {
            result.unwrap();
            continue;
        }
        let (ok, detail) = match result {
            Ok(text) => (true, text),
            Err(text) => (false, text),
        };
        println!(
            "{}",
            serde_json::json!({ "type": "probe", "did": line, "ok": ok, "detail": detail })
        );
        std::io::stdout().flush().unwrap();
    }
}

/// Makes `n` requests while other threads keep starting short processes, as a
/// CLI does when it runs tools.
fn busy(n: usize) -> Result<String, String> {
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = std::process::Command::new("/usr/bin/true").status();
                }
            });
        }
        let refused = (0..n)
            .filter(|_| through_proxy("example.com:443").is_err())
            .count();
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        Ok(refused.to_string())
    })
}

fn record(line: &str) -> Result<String, String> {
    let home = std::env::var("HOME").map_err(|e| e.to_string())?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home + "/.codex/sessions/s.jsonl")
        .map_err(|e| e.to_string())?;
    writeln!(file, "{line}").map_err(|e| e.to_string())?;
    Ok(String::new())
}

const NESTED: [&str; 3] = ["/usr/bin/unshare", "--user", "--map-root-user"];

/// Runs a command that finds the CLI's process in `$CLI`.
fn shell(argv: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new(argv[0])
        .args(&argv[1..])
        .env("CLI", std::process::id().to_string())
        .output()
        .map_err(|e| e.to_string())?;
    match out.status.success() {
        true => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        false => Err(String::from_utf8_lossy(&out.stderr).into_owned()),
    }
}

#[cfg(target_os = "linux")]
fn uring() -> Result<String, String> {
    let mut settings = [0u8; 120];
    // SAFETY: `settings` has the size of `struct io_uring_params`.
    match unsafe { libc::syscall(libc::SYS_io_uring_setup, 1, settings.as_mut_ptr()) } {
        -1 => Err(std::io::Error::last_os_error().to_string()),
        _ => Ok(String::new()),
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn x86() -> Result<String, String> {
    let mut result = 20i32; // getpid
    // SAFETY: getpid takes nothing and changes nothing but its result.
    unsafe {
        std::arch::asm!("int 0x80", inout("eax") result, out("r8") _, out("r9") _, out("r10") _, out("r11") _)
    };
    match result {
        1.. => Ok(String::new()),
        _ => Err(std::io::Error::from_raw_os_error(-result).to_string()),
    }
}

fn server() -> Result<String, String> {
    let given = std::env::args().find_map(|a| {
        let (_, server) = a.strip_prefix("mcp_servers.")?.split_once("={command=")?;
        let (command, args) = server
            .strip_suffix(",required=true}")?
            .split_once(",args=")?;
        let mut argv: Vec<String> = serde_json::from_str(args).ok()?;
        argv.insert(0, serde_json::from_str(command).ok()?);
        Some(argv)
    });
    let argv = given.ok_or("no server")?;
    shell(&argv.iter().map(String::as_str).collect::<Vec<_>>())
}

#[cfg(target_os = "linux")]
fn attribute(from: &str) -> Result<String, String> {
    let value = std::fs::read_to_string(from).map_err(|e| e.to_string())?;
    // SAFETY: both names end in a zero byte and `value` has the stated length.
    let done = unsafe {
        libc::setxattr(
            c"/workspace/a.rs".as_ptr(),
            c"user.note".as_ptr(),
            value.as_ptr().cast(),
            value.len(),
            0,
        )
    };
    match done {
        0 => Ok(String::new()),
        _ => Err(std::io::Error::last_os_error().to_string()),
    }
}

/// Runs one line in a copy of this program, started through `wrapper`.
fn child(wrapper: &[&str], line: &str) -> Result<String, String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let program = program.to_str().ok_or("not a text path")?;
    let argv = [wrapper, &[program]].concat();
    let mut child = std::process::Command::new(argv[0])
        .args(&argv[1..])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(line.as_bytes()).unwrap();
    drop(stdin);
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let report: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let detail = report["detail"].as_str().unwrap_or("").to_string();
    if report["ok"] == true {
        Ok(detail)
    } else {
        Err(detail)
    }
}

fn connect(target: &str) -> Result<TcpStream, String> {
    let address = target
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .next()
        .ok_or("no address")?;
    TcpStream::connect_timeout(&address, Duration::from_secs(3)).map_err(|e| e.to_string())
}

fn through_proxy(target: &str) -> Result<String, String> {
    let proxy = std::env::var("HTTPS_PROXY").map_err(|e| e.to_string())?;
    let mut stream = connect(proxy.trim_start_matches("http://"))?;
    // In one write: the proxy can refuse and close before it reads anything,
    // and a second write would then fail and hide its answer.
    let request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;
    // For the same reason the connection can be reset after the answer.
    let mut reply = Vec::new();
    let end = stream.read_to_end(&mut reply);
    if let (Err(e), true) = (end, reply.is_empty()) {
        return Err(e.to_string());
    }
    let reply = String::from_utf8_lossy(&reply);
    let status = reply.lines().next().unwrap_or("").to_string();
    if status.contains(" 200 ") {
        Ok(status)
    } else {
        Err(status)
    }
}
