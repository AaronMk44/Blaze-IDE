//! Making sure programs started in a terminal don't outlive the app.

use std::io;

/// Tie every program this process starts (and their children) to this process, so they
/// all end when it ends, even if it is killed.
///
/// Windows: puts this process in a job object that ends all its processes when the last
/// handle to it closes, which happens when this process ends. Programs that should
/// outlive the app (a file manager window) must be started with
/// `CREATE_BREAKAWAY_FROM_JOB`. On a normal exit, call [`keep_other_programs_on_exit`]
/// after closing the terminals.
///
/// Elsewhere this does nothing: closing the PTY already hangs up the programs in it.
pub fn end_children_with_this_process() -> io::Result<()> {
    #[cfg(windows)]
    windows::join_kill_on_close_job()?;
    Ok(())
}

/// For a normal exit, after the terminals were closed: let the remaining programs (say a
/// browser Claude opened) keep running. Only a crash or kill then ends them.
pub fn keep_other_programs_on_exit() {
    #[cfg(windows)]
    windows::stop_killing_on_close();
}

#[cfg(windows)]
mod windows {
    use std::io;
    use std::mem::size_of;
    use std::sync::OnceLock;

    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    /// The job this process is in (a HANDLE, stored as a number so it can be shared).
    static JOB: OnceLock<usize> = OnceLock::new();

    pub fn join_kill_on_close_job() -> io::Result<()> {
        // SAFETY: plain Win32 calls with valid pointers to locals. The job handle is never
        // closed on purpose: Windows closes it when the process ends, which ends the job.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            set_limits(
                job,
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK,
            )?;
            if AssignProcessToJobObject(job, GetCurrentProcess()) == 0 {
                return Err(io::Error::last_os_error());
            }
            let _ = JOB.set(job as usize);
        }
        Ok(())
    }

    pub fn stop_killing_on_close() {
        if let Some(&job) = JOB.get() {
            // SAFETY: `job` is the live job handle stored above.
            if let Err(e) = unsafe { set_limits(job as HANDLE, JOB_OBJECT_LIMIT_BREAKAWAY_OK) } {
                log::warn!("couldn't keep programs running after exit: {e}");
            }
        }
    }

    /// SAFETY: `job` must be a valid job handle.
    unsafe fn set_limits(job: HANDLE, flags: u32) -> io::Result<()> {
        // SAFETY: zeroed is valid for this plain struct; the pointer and size describe it.
        unsafe {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = flags;
            let set = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if set == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }
}
