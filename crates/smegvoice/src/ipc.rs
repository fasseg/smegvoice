//! Single-instance remote control over a Unix socket.
//!
//! Protocol: the client writes one command per line; the server answers each with the
//! reply text followed by a line containing only ".".

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::Duration;

use crate::events::{self, AppEvent};

pub fn socket_path() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("smegvoice.sock")
}

/// Sends commands to a running instance. Returns None if no instance is running.
pub fn send_to_running(cmds: &[String]) -> Option<Vec<String>> {
    let stream = UnixStream::connect(socket_path()).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
    let mut writer = stream.try_clone().ok()?;
    let mut reader = BufReader::new(stream);
    let mut replies = Vec::new();
    for c in cmds {
        writeln!(writer, "{c}").ok()?;
        let mut reply = Vec::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).ok()? == 0 {
                break;
            }
            let line = line.trim_end_matches('\n');
            if line == "." {
                break;
            }
            reply.push(line.to_string());
        }
        replies.push(reply.join("\n"));
    }
    Some(replies)
}

/// PIDs of our own running SmegVoice processes whose executable was replaced on disk
/// (e.g. by a package upgrade), i.e. instances still running an old version.
pub fn outdated_instances() -> Vec<u32> {
    use std::os::unix::fs::MetadataExt;
    let Ok(me) = std::fs::metadata("/proc/self") else { return Vec::new() };
    let self_pid = std::process::id();
    let Ok(dir) = std::fs::read_dir("/proc") else { return Vec::new() };
    dir.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok().map(|pid| (pid, e.path())))
        .filter(|(pid, path)| {
            *pid != self_pid
                && std::fs::metadata(path).is_ok_and(|m| m.uid() == me.uid())
                && std::fs::read_link(path.join("exe")).is_ok_and(|exe| {
                    let exe = exe.to_string_lossy();
                    exe.ends_with(" (deleted)")
                        && exe.rsplit('/').next().is_some_and(|f| f.starts_with("smegvoice ") || f.starts_with("smegvoice."))
                })
        })
        .map(|(pid, _)| pid)
        .collect()
}

/// Asks the running instance to quit and waits (up to 5 s) until the given processes exit.
pub fn replace_running(pids: &[u32]) {
    let _ = send_to_running(&["quit".to_string()]);
    for _ in 0..50 {
        if pids.iter().all(|p| !std::path::Path::new(&format!("/proc/{p}")).exists()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Starts the server thread. Commands are forwarded to the UI via the event bus.
pub fn serve() -> std::io::Result<()> {
    let path = socket_path();
    if UnixStream::connect(&path).is_err() {
        let _ = std::fs::remove_file(&path); // stale socket from a crash
    }
    let listener = UnixListener::bind(&path)?;
    std::thread::Builder::new().name("smegvoice-ipc".into()).spawn(move || {
        for conn in listener.incoming().flatten() {
            std::thread::spawn(move || handle(conn));
        }
    })?;
    Ok(())
}

fn handle(conn: UnixStream) {
    let Ok(mut writer) = conn.try_clone() else { return };
    for line in BufReader::new(conn).lines() {
        let Ok(line) = line else { break };
        let line = line.trim().to_string();
        if line.is_empty() {
            continue;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        events::send(AppEvent::Remote(line, tx));
        let reply = rx.recv_timeout(Duration::from_secs(5)).unwrap_or_else(|_| "error: timeout".into());
        if write!(writer, "{reply}\n.\n").is_err() {
            break;
        }
    }
}

pub fn cleanup() {
    let _ = std::fs::remove_file(socket_path());
}
