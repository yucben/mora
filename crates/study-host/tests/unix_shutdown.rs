#![cfg(unix)]

use std::fs;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const WORKER_PY: &str = r#"#!/usr/bin/env python3
import os
import subprocess
import sys
import time

here = os.path.dirname(os.path.abspath(__file__))
if len(sys.argv) > 1 and sys.argv[1] == "probe":
    child = subprocess.Popen(
        [sys.executable, "-c", "import time; time.sleep(30)"],
        stdin=subprocess.DEVNULL,
    )
    with open(os.path.join(here, "child.pid"), "w", encoding="utf-8") as f:
        f.write(str(child.pid))
    with open(os.path.join(here, "worker.pid"), "w", encoding="utf-8") as f:
        f.write(str(os.getpid()))
    with open(os.path.join(here, "ready"), "w", encoding="utf-8") as f:
        f.write("1")
    time.sleep(30)
    sys.exit(0)
sys.exit(0)
"#;

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().unwrap().port()
}

fn wait_for_health(port: u16, host: &mut Child) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = host.try_wait().expect("poll host") {
            panic!("study-host exited before becoming healthy: {status}");
        }
        if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = stream.write_all(
                b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            );
            let mut response = String::new();
            let _ = stream.read_to_string(&mut response);
            if response.contains("200") {
                return;
            }
        }
        assert!(
            Instant::now() < deadline,
            "study-host did not become healthy in time"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

fn wait_for_file(path: &Path) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(contents) = fs::read_to_string(path) {
            if !contents.trim().is_empty() {
                return contents.trim().to_string();
            }
        }
        assert!(Instant::now() < deadline, "timed out waiting for {path:?}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn process_gone(pid: i32) -> bool {
    let stat_path = format!("/proc/{pid}/stat");
    if let Ok(stat) = fs::read_to_string(stat_path) {
        if let Some(idx) = stat.rfind(')') {
            if let Some(state) = stat[idx + 1..].split_whitespace().next() {
                if state == "Z" || state == "X" || state == "x" {
                    return true;
                }
            }
        }
    }
    // SAFETY: signal 0 only probes process existence.
    if unsafe { libc::kill(pid, 0) } == 0 {
        return false;
    }
    io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

fn wait_for_process_gone(pid: i32, label: &str) {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if process_gone(pid) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{label} process {pid} survived host shutdown"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

fn start_host(tag: &str, ignore_sighup: bool) -> (PathBuf, Child, TcpStream, i32, i32) {
    let base: PathBuf = std::env::temp_dir().join(format!(
        "study-host-unix-shutdown-{}-{}",
        tag,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&base);
    let data_dir = base.join("data/clips");
    let ui_dir = base.join("ui");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&ui_dir).unwrap();

    let worker_path = base.join("mock_worker.py");
    fs::write(&worker_path, WORKER_PY).unwrap();
    let mut perms = fs::metadata(&worker_path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&worker_path, perms).unwrap();

    let port = free_port();
    let mut command = Command::new(env!("CARGO_BIN_EXE_study-host"));
    command
        .arg("--host")
        .arg("127.0.0.1")
        .arg("--port")
        .arg(port.to_string())
        .arg("--data-dir")
        .arg(&data_dir)
        .arg("--ui-dir")
        .arg(&ui_dir)
        .arg("--worker-cmd")
        .arg(&worker_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let disposition = if ignore_sighup {
        libc::SIG_IGN
    } else {
        libc::SIG_DFL
    };
    // SAFETY: setting a signal disposition before exec is async-signal-safe.
    unsafe {
        command.pre_exec(move || {
            if libc::signal(libc::SIGHUP, disposition) == libc::SIG_ERR {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    let mut host = command.spawn().expect("spawn study-host");

    wait_for_health(port, &mut host);

    let body = br#"{"url":"https://www.youtube.com/watch?v=hangtree"}"#;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        stream,
        "POST /api/import/probe HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .unwrap();
    stream.write_all(body).unwrap();
    stream.flush().unwrap();

    wait_for_file(&base.join("ready"));
    let worker_pid: i32 = wait_for_file(&base.join("worker.pid")).parse().unwrap();
    let child_pid: i32 = wait_for_file(&base.join("child.pid")).parse().unwrap();
    (base, host, stream, worker_pid, child_pid)
}

fn wait_for_host_exit(host: &mut Child, signal: i32) -> ExitStatus {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = host.try_wait().expect("poll host exit") {
            return status;
        }
        if Instant::now() >= deadline {
            let _ = host.kill();
            let _ = host.wait();
            panic!("study-host did not exit promptly after signal {signal}");
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn run_signal_case(signal: i32, tag: &str) {
    let (base, mut host, stream, worker_pid, child_pid) = start_host(tag, false);
    assert!(!process_gone(worker_pid));
    assert!(!process_gone(child_pid));

    // SAFETY: send the requested termination signal to the host process we spawned.
    assert_eq!(unsafe { libc::kill(host.id() as i32, signal) }, 0);

    let status = wait_for_host_exit(&mut host, signal);
    assert!(
        !status.success(),
        "study-host should exit non-success after signal {signal}: {status}"
    );

    wait_for_process_gone(worker_pid, "worker");
    wait_for_process_gone(child_pid, "worker descendant");
    drop(stream);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn host_shutdown_signals_kill_registered_worker_trees() {
    run_signal_case(libc::SIGHUP, "hup");
    run_signal_case(libc::SIGTERM, "term");
    run_signal_case(libc::SIGINT, "int");
}

#[test]
fn host_honors_inherited_sighup_ignore() {
    let (base, mut host, stream, worker_pid, child_pid) = start_host("ignhup", true);
    assert_eq!(unsafe { libc::kill(host.id() as i32, libc::SIGHUP) }, 0);
    thread::sleep(Duration::from_millis(300));
    assert!(
        host.try_wait().expect("poll host").is_none(),
        "study-host should survive SIGHUP inherited as ignored"
    );
    assert!(!process_gone(worker_pid));
    assert!(!process_gone(child_pid));

    assert_eq!(unsafe { libc::kill(host.id() as i32, libc::SIGTERM) }, 0);
    let status = wait_for_host_exit(&mut host, libc::SIGTERM);
    assert!(
        !status.success(),
        "study-host should exit non-success after SIGTERM: {status}"
    );
    wait_for_process_gone(worker_pid, "worker");
    wait_for_process_gone(child_pid, "worker descendant");
    drop(stream);
    let _ = fs::remove_dir_all(&base);
}
