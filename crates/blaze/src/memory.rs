//! Blaze's own memory use, shown in the sidebar footer.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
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
        use windows_sys::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let mut counters = PROCESS_MEMORY_COUNTERS_EX {
            cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        // SAFETY: the pointer and size describe `counters`, which outlives the call.
        let ok = unsafe {
            GetProcessMemoryInfo(
                GetCurrentProcess(),
                (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
                counters.cb,
            )
        };
        (ok != 0).then_some(counters.PrivateUsage as u64)
    }
    #[cfg(target_os = "linux")]
    {
        parse_rss_anon(&std::fs::read_to_string("/proc/self/status").ok()?)
    }
    #[cfg(target_os = "macos")]
    {
        // SAFETY: zeroed is a valid rusage_info_v2; the pointer is to that local.
        let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            libc::proc_pid_rusage(
                std::process::id() as libc::c_int,
                libc::RUSAGE_INFO_V2,
                (&raw mut info).cast(),
            )
        };
        (ok == 0).then_some(info.ri_phys_footprint)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        None
    }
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

/// Reads [`own_memory`] every few seconds on its own thread.
pub struct MemoryMeter {
    bytes: Arc<AtomicU64>,
}

impl MemoryMeter {
    pub fn spawn(ctx: egui::Context) -> Self {
        let bytes = Arc::new(AtomicU64::new(0));
        let shared = bytes.clone();
        let started = std::thread::Builder::new()
            .name("blaze-memory".into())
            .spawn(move || {
                while let Some(now) = own_memory() {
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
