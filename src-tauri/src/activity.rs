//! Windows only signals that a tree changed. Paths always come from our own
//! session enumeration. Periodic reconciliation covers missed events and missing roots.
use std::path::Path;
use std::time::{Duration, Instant};

const RECONCILE: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Watch {
    last_check: Option<Instant>,
    #[cfg(windows)]
    changes: Option<native::Changes>,
}

impl Watch {
    pub fn due(&mut self, root: &Path) -> bool {
        let reconcile = self
            .last_check
            .is_none_or(|last| last.elapsed() >= RECONCILE);
        #[cfg(windows)]
        if reconcile {
            self.changes = native::Changes::open(root);
        } else if let Some(changes) = &self.changes {
            match changes.poll() {
                Some(changed) => return changed,
                None => self.changes = None,
            }
        } else if root.is_dir() {
            self.changes = native::Changes::open(root);
            if self.changes.is_some() {
                return true;
            }
        }
        #[cfg(not(windows))]
        let _ = root;
        if reconcile {
            self.last_check = Some(Instant::now());
        }
        reconcile
    }
}

#[cfg(windows)]
mod native {
    use std::path::Path;
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::Storage::FileSystem::{
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
        FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
    };
    use windows::Win32::System::Threading::WaitForSingleObject;
    use windows::core::HSTRING;

    pub struct Changes(HANDLE);
    impl Changes {
        pub fn open(root: &Path) -> Option<Self> {
            use std::os::windows::fs::MetadataExt;
            let metadata = std::fs::symlink_metadata(root).ok()?;
            if !metadata.is_dir() || metadata.file_attributes() & 0x400 != 0 {
                return None;
            }
            let path = HSTRING::from(root.as_os_str());
            // SAFETY: path is NUL-terminated, and this thread owns the returned handle until Drop.
            unsafe {
                FindFirstChangeNotificationW(
                    &path,
                    true,
                    FILE_NOTIFY_CHANGE_FILE_NAME
                        | FILE_NOTIFY_CHANGE_LAST_WRITE
                        | FILE_NOTIFY_CHANGE_SIZE,
                )
                .ok()
                .map(Self)
            }
        }

        pub fn poll(&self) -> Option<bool> {
            self.wait(0)
        }

        pub fn wait(&self, timeout_ms: u32) -> Option<bool> {
            // SAFETY: the borrow keeps the handle alive for both calls.
            unsafe {
                match WaitForSingleObject(self.0, timeout_ms) {
                    WAIT_OBJECT_0 => FindNextChangeNotification(self.0).ok().map(|_| true),
                    WAIT_TIMEOUT => Some(false),
                    _ => None,
                }
            }
        }
    }
    impl Drop for Changes {
        fn drop(&mut self) {
            // SAFETY: this handle came from FindFirstChangeNotificationW and has one owner.
            let _ = unsafe { FindCloseChangeNotification(self.0) };
        }
    }
}

// One non-blocking wake-up per burst. Keep Watch::due and latest_changed as
// the reconciliation path if a handle is lost or a writer keeps its file open.
#[cfg(windows)]
pub struct Wake {
    alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(windows)]
impl Wake {
    pub fn start(root: &Path, notify: impl Fn() + Send + 'static) -> Option<Self> {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        let alive = Arc::new(AtomicBool::new(true));
        let running = alive.clone();
        let root = root.to_path_buf();
        std::thread::Builder::new()
            .name("usage-watch".into())
            .spawn(move || {
                while running.load(Ordering::Acquire) {
                    let Some(changes) = native::Changes::open(&root) else {
                        std::thread::sleep(Duration::from_secs(2));
                        continue;
                    };
                    while running.load(Ordering::Acquire) {
                        match changes.wait(1000) {
                            Some(true) if running.load(Ordering::Acquire) => {
                                notify();
                                // Bound wake-ups from streaming tools without delaying the first record.
                                std::thread::sleep(Duration::from_millis(160));
                            }
                            Some(_) => {}
                            None => {
                                std::thread::sleep(Duration::from_secs(1));
                                break;
                            }
                        }
                    }
                }
            })
            .ok()?;
        Some(Self { alive })
    }
}

#[cfg(windows)]
impl Drop for Wake {
    fn drop(&mut self) {
        self.alive
            .store(false, std::sync::atomic::Ordering::Release);
    }
}

#[cfg(all(windows, test))]
mod tests {
    use super::*;
    #[test]
    fn notification_wakes_a_sleeping_receiver() {
        let dir = std::env::temp_dir().join(format!("usage-wake-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let wake = Wake::start(&dir, move || {
            let _ = tx.try_send(());
        })
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            std::fs::write(dir.join("record.jsonl"), b"{}\n").unwrap();
            if rx.recv_timeout(Duration::from_millis(80)).is_ok() {
                break;
            }
            assert!(Instant::now() < deadline, "missing directory wake");
        }
        drop(wake);
        std::fs::remove_file(dir.join("record.jsonl")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn creation_and_append_signal_without_waiting_for_reconciliation() {
        let dir = std::env::temp_dir().join(format!("usage-watch-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let mut watch = Watch::default();
        assert!(watch.due(&dir));
        assert!(!watch.due(&dir));
        for value in ["{}", "{}\n{}\n"] {
            std::fs::write(dir.join("session.jsonl"), value).unwrap();
            let deadline = Instant::now() + Duration::from_secs(2);
            while !watch.due(&dir) {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        drop(watch);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
