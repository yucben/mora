//! Unix worker process-group tracking and host shutdown signal handling.

use std::io::{self, ErrorKind};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};
use std::sync::Mutex;
use std::thread;

struct Registry {
    groups: Vec<i32>,
    shutting_down: bool,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    groups: Vec::new(),
    shutting_down: false,
});

const SIGKILL: i32 = libc::SIGKILL;

fn lock_registry() -> std::sync::MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(|e| e.into_inner())
}

fn kill_group(pgid: i32) {
    if pgid > 0 {
        // SAFETY: kill has no memory-safety preconditions; negative pid targets
        // the worker's own process group, and ESRCH is harmless.
        unsafe {
            libc::kill(-pgid, SIGKILL);
        }
    }
}

pub struct ProcessTree {
    pgid: Option<i32>,
}

impl ProcessTree {
    pub fn spawn(cmd: &mut Command) -> io::Result<(Child, Self)> {
        let mut registry = lock_registry();
        if registry.shutting_down {
            return Err(io::Error::new(
                ErrorKind::Other,
                "host is shutting down; refusing to spawn worker",
            ));
        }

        cmd.process_group(0);
        let mut child = cmd.spawn()?;
        let pgid = match i32::try_from(child.id()).ok().filter(|pgid| *pgid > 0) {
            Some(pgid) => pgid,
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::Error::new(
                    ErrorKind::Other,
                    "worker process returned an invalid process group id",
                ));
            }
        };
        registry.groups.push(pgid);
        Ok((child, Self { pgid: Some(pgid) }))
    }

    pub fn close(&mut self) {
        let Some(pgid) = self.pgid.take() else {
            return;
        };
        let mut registry = lock_registry();
        if registry.shutting_down {
            // Shutdown reaping already killed and removed every registered group.
            return;
        }
        registry.groups.retain(|&group| group != pgid);
        kill_group(pgid);
    }
}

fn terminate_all_groups() {
    let mut registry = lock_registry();
    registry.shutting_down = true;
    for pgid in registry.groups.drain(..) {
        kill_group(pgid);
    }
}

fn sighup_ignored() -> bool {
    // SAFETY: query the current disposition with a null new action.
    let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
    let queried = unsafe { libc::sigaction(libc::SIGHUP, std::ptr::null(), &mut action) };
    queried == 0 && action.sa_sigaction == libc::SIG_IGN
}

pub fn install_signal_handlers() -> io::Result<()> {
    let mut handled = vec![libc::SIGINT, libc::SIGTERM];
    // Respect an inherited SIGHUP ignore (for example from nohup).
    if !sighup_ignored() {
        handled.push(libc::SIGHUP);
    }
    let mut signals = signal_hook::iterator::Signals::new(handled)?;
    thread::Builder::new()
        .name("study-host-signal".to_string())
        .spawn(move || {
            if let Some(signal) = signals.forever().next() {
                terminate_all_groups();
                std::process::exit(128 + signal);
            }
        })?;
    Ok(())
}
