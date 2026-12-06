//! Helpers shared by unit tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A folder under the system temp dir, deleted when dropped.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("blaze-app-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A preview helper running inside this process: the real `serve` code on a thread, over
/// pipes. The flag is set when it stops (its input closed).
pub fn in_process_helper() -> (
    crate::workers::preview::Launcher,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    let ended = Arc::new(AtomicBool::new(false));
    let flag = ended.clone();
    let launch: crate::workers::preview::Launcher = Box::new(move || {
        let (helper_reads, blaze_writes) = std::io::pipe()?;
        let (blaze_reads, helper_writes) = std::io::pipe()?;
        let flag = flag.clone();
        std::thread::spawn(move || {
            let _ = crate::preview::helper::serve(
                std::io::BufReader::new(helper_reads),
                helper_writes,
            );
            flag.store(true, Ordering::SeqCst);
        });
        Ok(crate::workers::preview::HelperProcess {
            to_helper: Box::new(blaze_writes),
            from_helper: Box::new(blaze_reads),
            child: None,
        })
    });
    (launch, ended)
}
