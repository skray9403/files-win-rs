use crate::events::UiEvent;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::CancelIoEx;

/// Zero-idle-CPU live Windows directory watcher backed by `ReadDirectoryChangesW`
/// with a 200ms storm debounce window.
pub struct DirWatcher {
    dir: PathBuf,
    handle: HANDLE,
    stop: Arc<AtomicBool>,
}

impl DirWatcher {
    pub fn watch(dir: &Path, tx: async_channel::Sender<UiEvent>) -> Option<Self> {
        let wide: Vec<u16> = OsStr::new(dir)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let handle = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )
        }
        .ok()?;

        if handle == INVALID_HANDLE_VALUE {
            return None;
        }

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let handle_raw = handle.0 as usize;
        let dir_bg = dir.to_path_buf();

        thread::spawn(move || {
            let h = HANDLE(handle_raw as *mut _);
            let mut buf = vec![0u8; 32 * 1024];
            let mut last_post = Instant::now() - Duration::from_secs(1);

            let flags = FILE_NOTIFY_CHANGE_FILE_NAME
                | FILE_NOTIFY_CHANGE_DIR_NAME
                | FILE_NOTIFY_CHANGE_SIZE
                | FILE_NOTIFY_CHANGE_LAST_WRITE;

            while !stop_bg.load(Ordering::Relaxed) {
                let mut returned = 0u32;
                let ok = unsafe {
                    ReadDirectoryChangesW(
                        h,
                        buf.as_mut_ptr() as *mut core::ffi::c_void,
                        buf.len() as u32,
                        false,
                        flags,
                        Some(&mut returned),
                        None,
                        None,
                    )
                };
                if ok.is_err() || stop_bg.load(Ordering::Relaxed) {
                    break;
                }
                let now = Instant::now();
                if now.duration_since(last_post) >= Duration::from_millis(200) {
                    last_post = now;
                    let _ = tx.send_blocking(UiEvent::FsChanged(dir_bg.clone()));
                }
            }
        });

        Some(Self {
            dir: dir.to_path_buf(),
            handle,
            stop,
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

impl Drop for DirWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        unsafe {
            let _ = CancelIoEx(self.handle, None);
            let _ = CloseHandle(self.handle);
        }
    }
}
