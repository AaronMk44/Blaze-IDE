//! While Blaze runs it holds a named mutex. The Windows installer checks for that name and
//! asks the owner to close Blaze first, instead of replacing files that are in use.

/// The name `installer/blaze.iss` checks (`AppMutex`). Change both together.
pub const MUTEX_NAME: &str = "Blaze.Running";

/// Proof that Blaze is running. The name is free again once this is dropped (or Blaze
/// exits, crashes or is killed: Windows closes the handle).
#[cfg(windows)]
pub struct RunningMark(windows_sys::Win32::Foundation::HANDLE);

#[cfg(not(windows))]
pub struct RunningMark;

/// Create the named mutex (not owned: it only marks that Blaze runs). `None` if Windows
/// refuses, for example when another program holds the name with other rights.
#[cfg(windows)]
pub fn mark(name: &str) -> Option<RunningMark> {
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let wide = wide(name);
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call.
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
    (!handle.is_null()).then_some(RunningMark(handle))
}

/// Nothing checks for a running Blaze off Windows.
#[cfg(not(windows))]
pub fn mark(_name: &str) -> Option<RunningMark> {
    Some(RunningMark)
}

#[cfg(windows)]
impl Drop for RunningMark {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateMutexW and is closed only here.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};

    /// Whether a mutex with this name exists right now.
    fn is_marked(name: &str) -> bool {
        let wide = wide(name);
        let handle = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, wide.as_ptr()) };
        if handle.is_null() {
            return false;
        }
        unsafe { CloseHandle(handle) };
        true
    }

    #[test]
    fn a_mark_is_seen_until_it_is_dropped() {
        let name = format!("Blaze.Test.{}", std::process::id());
        assert!(!is_marked(&name));
        let held = mark(&name).expect("mutex created");
        assert!(is_marked(&name));
        drop(held);
        assert!(!is_marked(&name));
    }
}
