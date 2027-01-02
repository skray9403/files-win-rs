use crate::events::UiEvent;
use crate::fs_win;
use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictChoice {
    Rename,
    Overwrite,
    Skip,
}

#[derive(Debug, Clone)]
pub struct FileOpJob {
    pub sources: Vec<PathBuf>,
    pub dest_dir: PathBuf,
    pub is_move: bool,
}

#[derive(Debug, Clone, Default)]
pub struct OpProgress {
    pub active: bool,
    pub paused: bool,
    pub is_move: bool,
    pub done_files: usize,
    pub total_files: usize,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub current_name: String,
    pub conflict_name: Option<String>,
    pub queued_jobs: usize,
    pub last_message: Option<String>,
}

struct SharedOpState {
    queue: Mutex<VecDeque<FileOpJob>>,
    queue_cv: Condvar,
    progress: Mutex<OpProgress>,
    paused: AtomicBool,
    cancelled: AtomicBool,
    conflict_choice: Mutex<Option<ConflictChoice>>,
    conflict_cv: Condvar,
}

#[derive(Clone)]
pub struct FileOpsQueue {
    shared: Arc<SharedOpState>,
}

impl FileOpsQueue {
    pub fn new(ui_tx: async_channel::Sender<UiEvent>) -> Self {
        let shared = Arc::new(SharedOpState {
            queue: Mutex::new(VecDeque::new()),
            queue_cv: Condvar::new(),
            progress: Mutex::new(OpProgress::default()),
            paused: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            conflict_choice: Mutex::new(None),
            conflict_cv: Condvar::new(),
        });

        let bg = shared.clone();
        thread::spawn(move || worker_loop(bg, ui_tx));

        Self { shared }
    }

    pub fn enqueue(&self, sources: Vec<PathBuf>, dest_dir: PathBuf, is_move: bool) {
        if sources.is_empty() {
            return;
        }
        if let Ok(mut q) = self.shared.queue.lock() {
            q.push_back(FileOpJob {
                sources,
                dest_dir,
                is_move,
            });
            if let Ok(mut p) = self.shared.progress.lock() {
                p.queued_jobs = q.len();
            }
            self.shared.queue_cv.notify_one();
        }
    }

    pub fn toggle_pause(&self) {
        let next = !self.shared.paused.load(Ordering::Relaxed);
        self.shared.paused.store(next, Ordering::Relaxed);
        if let Ok(mut p) = self.shared.progress.lock() {
            p.paused = next;
        }
    }

    pub fn cancel_current(&self) {
        self.shared.cancelled.store(true, Ordering::Relaxed);
        self.shared.paused.store(false, Ordering::Relaxed);
        if let Ok(mut c) = self.shared.conflict_choice.lock() {
            *c = Some(ConflictChoice::Skip);
            self.shared.conflict_cv.notify_all();
        }
    }

    pub fn resolve_conflict(&self, choice: ConflictChoice) {
        if let Ok(mut c) = self.shared.conflict_choice.lock() {
            *c = Some(choice);
            self.shared.conflict_cv.notify_all();
        }
    }
}

fn notify(shared: &Arc<SharedOpState>, ui_tx: &async_channel::Sender<UiEvent>) {
    if let Ok(p) = shared.progress.lock() {
        let _ = ui_tx.send_blocking(UiEvent::OpProgress(p.clone()));
    }
}

fn worker_loop(shared: Arc<SharedOpState>, ui_tx: async_channel::Sender<UiEvent>) {
    loop {
        let job = {
            let mut q = match shared.queue.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            while q.is_empty() {
                q = match shared.queue_cv.wait(q) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            let j = q.pop_front().unwrap();
            if let Ok(mut p) = shared.progress.lock() {
                p.queued_jobs = q.len();
            }
            j
        };

        shared.cancelled.store(false, Ordering::Relaxed);
        shared.paused.store(false, Ordering::Relaxed);

        let (total_files, total_bytes) = scan_job_totals(&job.sources);
        if let Ok(mut p) = shared.progress.lock() {
            p.active = true;
            p.paused = false;
            p.is_move = job.is_move;
            p.done_files = 0;
            p.total_files = total_files.max(1);
            p.done_bytes = 0;
            p.total_bytes = total_bytes;
            p.current_name.clear();
            p.conflict_name = None;
            p.last_message = None;
        }
        notify(&shared, &ui_tx);

        let mut ok_count = 0usize;
        let mut last_err: Option<String> = None;

        for src in &job.sources {
            if shared.cancelled.load(Ordering::Relaxed) {
                break;
            }
            let Some(name) = src.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let mut dest = job.dest_dir.join(name);
            if dest == *src {
                dest = fs_win::unique_destination(&job.dest_dir, name);
            } else if dest.exists() {
                let choice = wait_for_conflict_choice(&shared, name, &ui_tx);
                match choice {
                    ConflictChoice::Skip => continue,
                    ConflictChoice::Rename => {
                        dest = fs_win::unique_destination(&job.dest_dir, name);
                    }
                    ConflictChoice::Overwrite => {
                        if dest.is_dir() {
                            let _ = fs::remove_dir_all(&dest);
                        } else {
                            let _ = fs::remove_file(&dest);
                        }
                    }
                }
            }

            if shared.cancelled.load(Ordering::Relaxed) {
                break;
            }

            let res = if job.is_move {
                match fs::rename(src, &dest) {
                    Ok(()) => {
                        let (cnt, bytes) = scan_job_totals(&[dest.clone()]);
                        if let Ok(mut p) = shared.progress.lock() {
                            p.done_files += cnt.max(1);
                            p.done_bytes += bytes;
                            p.current_name = name.to_string();
                        }
                        notify(&shared, &ui_tx);
                        Ok(())
                    }
                    Err(_) => {
                        let r = copy_recursive_tracked(&shared, src, &dest, &ui_tx);
                        if r.is_ok() && !shared.cancelled.load(Ordering::Relaxed) {
                            let _ = fs_win::permanent_delete(src);
                        }
                        r
                    }
                }
            } else {
                copy_recursive_tracked(&shared, src, &dest, &ui_tx)
            };

            match res {
                Ok(()) => ok_count += 1,
                Err(e) => last_err = Some(e.to_string()),
            }
        }

        let cancelled = shared.cancelled.load(Ordering::Relaxed);
        if let Ok(mut p) = shared.progress.lock() {
            p.active = false;
            p.paused = false;
            p.conflict_name = None;
            p.last_message = Some(if cancelled {
                "Transfer cancelled".to_string()
            } else if let Some(err) = last_err {
                format!("Transfer finished with error: {err}")
            } else {
                let verb = if job.is_move { "Moved" } else { "Copied" };
                format!("{verb} {ok_count} item(s)")
            });
        }
        notify(&shared, &ui_tx);
    }
}

fn wait_for_conflict_choice(
    shared: &Arc<SharedOpState>,
    name: &str,
    ui_tx: &async_channel::Sender<UiEvent>,
) -> ConflictChoice {
    if let Ok(mut c) = shared.conflict_choice.lock() {
        *c = None;
    }
    if let Ok(mut p) = shared.progress.lock() {
        p.conflict_name = Some(name.to_string());
    }
    notify(shared, ui_tx);

    let mut guard = match shared.conflict_choice.lock() {
        Ok(g) => g,
        Err(_) => return ConflictChoice::Skip,
    };
    while guard.is_none() {
        guard = match shared.conflict_cv.wait(guard) {
            Ok(g) => g,
            Err(_) => return ConflictChoice::Skip,
        };
    }
    let choice = guard.take().unwrap_or(ConflictChoice::Skip);
    if let Ok(mut p) = shared.progress.lock() {
        p.conflict_name = None;
    }
    notify(shared, ui_tx);
    choice
}

fn wait_if_paused(shared: &Arc<SharedOpState>) {
    while shared.paused.load(Ordering::Relaxed) && !shared.cancelled.load(Ordering::Relaxed) {
        thread::sleep(std::time::Duration::from_millis(60));
    }
}

fn copy_recursive_tracked(
    shared: &Arc<SharedOpState>,
    src: &Path,
    dest: &Path,
    ui_tx: &async_channel::Sender<UiEvent>,
) -> io::Result<()> {
    wait_if_paused(shared);
    if shared.cancelled.load(Ordering::Relaxed) {
        return Ok(());
    }
    let meta = fs::symlink_metadata(src)?;
    if meta.is_dir() {
        fs::create_dir_all(dest)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_recursive_tracked(shared, &entry.path(), &dest.join(entry.file_name()), ui_tx)?;
            if shared.cancelled.load(Ordering::Relaxed) {
                return Ok(());
            }
        }
        return Ok(());
    }

    let name = src
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    if let Ok(mut p) = shared.progress.lock() {
        p.current_name = name;
    }
    notify(shared, ui_tx);

    let mut reader = File::open(src)?;
    let mut writer = File::create(dest)?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut since_notify = 0u64;

    loop {
        wait_if_paused(shared);
        if shared.cancelled.load(Ordering::Relaxed) {
            drop(writer);
            let _ = fs::remove_file(dest);
            return Ok(());
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        since_notify += n as u64;
        if let Ok(mut p) = shared.progress.lock() {
            p.done_bytes += n as u64;
        }
        if since_notify >= 1024 * 1024 {
            since_notify = 0;
            notify(shared, ui_tx);
        }
    }

    if let Ok(mut p) = shared.progress.lock() {
        p.done_files += 1;
    }
    notify(shared, ui_tx);
    Ok(())
}

fn scan_job_totals(sources: &[PathBuf]) -> (usize, u64) {
    let mut files = 0usize;
    let mut bytes = 0u64;
    let mut stack: Vec<PathBuf> = sources.to_vec();
    while let Some(p) = stack.pop() {
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.is_dir() {
            if let Ok(rd) = fs::read_dir(&p) {
                for e in rd.flatten() {
                    stack.push(e.path());
                }
            }
        } else {
            files += 1;
            bytes = bytes.saturating_add(meta.len());
        }
    }
    (files, bytes)
}
