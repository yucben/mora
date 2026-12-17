//! A non-inheritable job handle keeps all worker descendants tied to Mora.
use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::ptr::null;
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::{Diagnostics::ToolHelp::*, JobObjects::*, Threading::*};

pub struct ProcessTree(Option<OwnedHandle>);

fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: callers pass newly acquired, independently closeable handles.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn create_job() -> io::Result<OwnedHandle> {
    // SAFETY: null attributes give us a private, non-inheritable job handle.
    let job = owned(unsafe { CreateJobObjectW(null(), null()) })?;
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the buffer and size match the requested information class.
    let ok = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}

fn attach_and_resume(job: &OwnedHandle, child: &Child) -> io::Result<()> {
    // Command drops the primary thread handle. Find the suspended main thread
    // only after attaching the child, before it can launch FFmpeg or Deno.
    // SAFETY: all handles stay alive for the calls, and THREADENTRY32 is sized
    // and initialized before each snapshot read.
    unsafe {
        if AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) == 0 {
            return Err(io::Error::last_os_error());
        }
        let snapshot = owned(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0))?;
        let mut entry = THREADENTRY32::default();
        entry.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut found = Thread32First(snapshot.as_raw_handle(), &mut entry);
        while found != 0 {
            if entry.th32OwnerProcessID == child.id() {
                let thread = owned(OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID))?;
                match ResumeThread(thread.as_raw_handle()) {
                    u32::MAX => return Err(io::Error::last_os_error()),
                    1 => return Ok(()),
                    0 => {} // This was not the suspended primary thread.
                    _ => return Err(io::Error::other("Worker remains suspended")),
                }
            }
            entry.dwSize = size_of::<THREADENTRY32>() as u32;
            found = Thread32Next(snapshot.as_raw_handle(), &mut entry);
        }
        Err(io::Error::other("Worker thread not found"))
    }
}

impl ProcessTree {
    pub fn spawn(cmd: &mut Command) -> io::Result<(Child, Self)> {
        let job = create_job()?;
        let mut child = cmd
            .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
            .spawn()?;
        if let Err(err) = attach_and_resume(&job, &child) {
            let _ = child.kill();
            drop(job);
            let _ = child.wait();
            return Err(err);
        }
        Ok((child, Self(Some(job))))
    }

    pub fn close(&mut self) {
        self.0.take();
    }
}
