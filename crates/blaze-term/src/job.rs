//! Making sure programs started in a terminal don't outlive the app.

use std::io;

/// Tie every program this process starts (and their children) to this process, so they
/// all end when it ends, even if it is killed.
///
/// Windows: puts this process in a job object that ends all its processes when the last
/// handle to it closes, which happens when this process ends. Programs that should
/// outlive the app (a file manager window) must be started with
/// `CREATE_BREAKAWAY_FROM_JOB`.
///
/// Elsewhere this does nothing: closing the PTY already hangs up the programs in it.
pub fn end_children_with_this_process() -> io::Result<()> {
    #[cfg(windows)]
    windows::join_kill_on_close_job()?;
    Ok(())
}

#[cfg(windows)]
mod windows {
    use std::io;
    use std::mem::size_of;

    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    pub fn join_kill_on_close_job() -> io::Result<()> {
        // SAFETY: plain Win32 calls with valid pointers to locals. The job handle is never
        // closed on purpose: Windows closes it when the process ends, which ends the job.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags =
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            let set = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if set == 0 {
                return Err(io::Error::last_os_error());
            }
            if AssignProcessToJobObject(job, GetCurrentProcess()) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }
}
