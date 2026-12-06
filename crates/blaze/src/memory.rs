//! Blaze's memory use, shown in the sidebar footer: its own, plus the preview helper's
//! while one runs.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

/// How often the meter reads the number.
const EVERY: Duration = Duration::from_secs(2);
/// Smaller changes don't repaint the window.
const STEP: u64 = 1024 * 1024;

/// Memory only this process uses, in bytes: not shared libraries or the graphics driver's
/// shared mappings. Windows: private bytes. Linux: anonymous resident memory. macOS: the
/// physical footprint (what Activity Monitor shows).
pub fn own_memory() -> Option<u64> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        // SAFETY: GetCurrentProcess returns a pseudo handle that needs no closing.
        private_bytes(unsafe { GetCurrentProcess() })
    }
    #[cfg(target_os = "linux")]
    {
        parse_rss_anon(&std::fs::read_to_string("/proc/self/status").ok()?)
    }
    #[cfg(target_os = "macos")]
    {
        footprint(std::process::id())
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

/// Same measure as [`own_memory`], for another process (the preview helper).
pub fn process_memory(pid: u32) -> Option<u64> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        // SAFETY: plain Win32 calls; the handle is checked and closed once.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let bytes = private_bytes(handle);
            CloseHandle(handle);
            bytes
        }
    }
    #[cfg(target_os = "linux")]
    {
        parse_rss_anon(&std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?)
    }
    #[cfg(target_os = "macos")]
    {
        footprint(pid)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}

/// Private bytes of the process behind `handle`.
#[cfg(windows)]
fn private_bytes(handle: windows_sys::Win32::Foundation::HANDLE) -> Option<u64> {
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: the pointer and size describe `counters`, which outlives the call.
    let ok = unsafe {
        GetProcessMemoryInfo(
            handle,
            (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            counters.cb,
        )
    };
    (ok != 0).then_some(counters.PrivateUsage as u64)
}

/// The physical footprint of process `pid` (what Activity Monitor shows).
#[cfg(target_os = "macos")]
fn footprint(pid: u32) -> Option<u64> {
    // SAFETY: zeroed is a valid rusage_info_v2; the pointer is to that local.
    let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        libc::proc_pid_rusage(
            pid as libc::c_int,
            libc::RUSAGE_INFO_V2,
            (&raw mut info).cast(),
        )
    };
    (ok == 0).then_some(info.ri_phys_footprint)
}

/// "38 MB", "1.2 GB".
pub fn format_memory(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let mb = bytes as f64 / MB;
    if mb < 1024.0 {
        format!("{} MB", mb.round().max(1.0))
    } else {
        format!("{:.1} GB", mb / 1024.0)
    }
}

/// `RssAnon` from `/proc/self/status`, in bytes.
#[cfg(any(target_os = "linux", test))]
fn parse_rss_anon(status: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.starts_with("RssAnon:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

/// Reads [`own_memory`] every few seconds on its own thread, plus the preview helper's
/// memory while it runs.
pub struct MemoryMeter {
    bytes: Arc<AtomicU64>,
}

impl MemoryMeter {
    /// `helper_pid` is the preview helper's process id, 0 when none runs.
    pub fn spawn(ctx: egui::Context, helper_pid: Arc<AtomicU32>) -> Self {
        let bytes = Arc::new(AtomicU64::new(0));
        let shared = bytes.clone();
        let started = std::thread::Builder::new()
            .name("blaze-memory".into())
            .spawn(move || {
                while let Some(own) = own_memory() {
                    let pid = helper_pid.load(Ordering::Relaxed);
                    let helper = if pid == 0 {
                        0
                    } else {
                        process_memory(pid).unwrap_or(0)
                    };
                    let now = own + helper;
                    let shown = shared.load(Ordering::Relaxed);
                    if now.abs_diff(shown) >= STEP {
                        shared.store(now, Ordering::Relaxed);
                        ctx.request_repaint();
                    }
                    std::thread::sleep(EVERY);
                }
            });
        if let Err(e) = started {
            log::warn!("no memory readout: {e}");
        }
        Self { bytes }
    }

    /// The last reading, if there is one yet.
    pub fn bytes(&self) -> Option<u64> {
        Some(self.bytes.load(Ordering::Relaxed)).filter(|&b| b > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_has_a_reading() {
        let bytes = own_memory().expect("a reading on this OS");
        assert!(bytes > 1024 * 1024, "{bytes} bytes");
    }

    #[test]
    fn another_process_has_a_reading() {
        let mut command = if cfg!(windows) {
            let mut c = std::process::Command::new("ping");
            c.args(["-n", "5", "127.0.0.1"]);
            c
        } else {
            let mut c = std::process::Command::new("sleep");
            c.arg("5");
            c
        };
        let mut child = command
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("start a stand-in");
        let reading = process_memory(child.id());
        let _ = child.kill();
        let _ = child.wait();
        assert!(reading.is_some_and(|n| n > 0), "{reading:?}");
    }

    #[test]
    fn sizes_read_as_mb_or_gb() {
        assert_eq!(format_memory(38 * 1024 * 1024 + 300_000), "38 MB");
        assert_eq!(format_memory(512 * 1024), "1 MB");
        assert_eq!(format_memory(1536 * 1024 * 1024), "1.5 GB");
    }

    #[test]
    fn linux_status_gives_anonymous_memory() {
        let status =
            "Name:\tblaze\nVmRSS:\t  91000 kB\nRssAnon:\t   32768 kB\nRssFile:\t   58000 kB\n";
        assert_eq!(parse_rss_anon(status), Some(32768 * 1024));
        assert_eq!(parse_rss_anon("Name:\tblaze\n"), None);
    }
}
