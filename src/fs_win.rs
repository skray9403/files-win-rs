use crate::settings::SortField;
use std::cmp::Ordering;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
use windows::Win32::Storage::FileSystem::{
    FindClose, FindFirstFileExW, FindNextFileW, GetLogicalDriveStringsW,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM, FIND_FIRST_EX_LARGE_FETCH,
    FINDEX_INFO_LEVELS, FINDEX_SEARCH_OPS, WIN32_FIND_DATAW,
};
use windows::Win32::UI::Shell::{
    SHFileOperationW, ShellExecuteW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
    FO_DELETE, SHFILEOPSTRUCTW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub name: String,
    pub name_lower: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub is_hidden: bool,
    pub attributes: u32,
    pub size: u64,
    pub modified_ft: u64,
}

impl FileEntry {
    pub fn unix_secs(&self) -> Option<u64> {
        if self.modified_ft == 0 {
            return None;
        }
        const EPOCH_DIFF_SECS: u64 = 11_644_473_600;
        let secs = self.modified_ft / 10_000_000;
        secs.checked_sub(EPOCH_DIFF_SECS)
    }

    pub fn formatted_size(&self, computed_dir_size: Option<u64>) -> String {
        if self.is_dir {
            match computed_dir_size {
                Some(sz) => format_bytes(sz),
                None => "…".to_string(),
            }
        } else {
            format_bytes(self.size)
        }
    }

    pub fn formatted_type(&self) -> String {
        if self.is_dir {
            return "[DIR]".to_string();
        }
        self.path
            .extension()
            .and_then(|e| e.to_str())
            .filter(|s| !s.is_empty() && s.len() <= 6)
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_else(|| "FILE".to_string())
    }

    pub fn formatted_date_time(&self) -> (String, String) {
        let Some(unix) = self.unix_secs() else {
            return ("—".to_string(), "".to_string());
        };
        format_unix_parts(unix)
    }

    pub fn formatted_modified(&self) -> String {
        let (d, t) = self.formatted_date_time();
        if t.is_empty() {
            d
        } else {
            format!("{d} {t}")
        }
    }

    /// Returns `(age_label, bucket)` where bucket 0 = <24h, 1 = <7d, 2 = <90d, 3 = <1y, 4 = >=1y.
    pub fn formatted_age(&self, now_unix: u64) -> (String, u8) {
        let Some(unix) = self.unix_secs() else {
            return ("—".to_string(), 4);
        };
        let diff = now_unix.saturating_sub(unix);
        if diff < 3600 {
            let mins = (diff / 60).max(1);
            (format!("{mins} m"), 0)
        } else if diff < 86_400 {
            let hrs = diff / 3600;
            (format!("{hrs} h"), 0)
        } else if diff < 86_400 * 7 {
            let days = diff / 86_400;
            (format!("{days} d"), 1)
        } else if diff < 86_400 * 90 {
            let days = diff / 86_400;
            (format!("{days} d"), 2)
        } else if diff < 86_400 * 365 {
            let days = diff / 86_400;
            (format!("{days} d"), 3)
        } else {
            let yrs = diff / (86_400 * 365);
            (format!("{yrs} y"), 4)
        }
    }

    pub fn attributes_label(&self) -> String {
        let mut flags = Vec::new();
        if self.attributes & FILE_ATTRIBUTE_READONLY.0 != 0 {
            flags.push("Read-Only");
        }
        if self.attributes & FILE_ATTRIBUTE_HIDDEN.0 != 0 {
            flags.push("Hidden");
        }
        if self.attributes & FILE_ATTRIBUTE_SYSTEM.0 != 0 {
            flags.push("System");
        }
        if self.is_symlink {
            flags.push("Link");
        }
        if flags.is_empty() {
            "Normal".to_string()
        } else {
            flags.join(", ")
        }
    }

    pub fn badge(&self) -> &'static str {
        if self.is_dir {
            return "DIR";
        }
        let ext = self
            .path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase());
        match ext.as_deref() {
            Some("png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg" | "ico") => "IMG",
            Some("mp4" | "mkv" | "webm" | "mov" | "avi") => "VID",
            Some("mp3" | "flac" | "ogg" | "wav" | "m4a") => "AUD",
            Some("zip" | "7z" | "rar" | "tar" | "gz" | "zst") => "ZIP",
            Some("pdf") => "PDF",
            Some("exe" | "msi" | "bat" | "ps1" | "cmd") => "EXE",
            Some("rs" | "py" | "js" | "ts" | "c" | "cpp" | "h" | "json" | "toml" | "yaml") => "SRC",
            _ => "DOC",
        }
    }
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut val = bytes as f64;
    let mut idx = 0;
    while val >= 1024.0 && idx < UNITS.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    if val >= 100.0 {
        format!("{val:.1} {}", UNITS[idx])
    } else {
        format!("{val:.1} {}", UNITS[idx])
    }
}

fn format_unix_parts(secs: u64) -> (String, String) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };

    (format!("{year:04}-{m:02}-{d:02}"), format!("{hour:02}:{min:02}"))
}

fn to_wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

pub fn read_directory_fast(
    dir: &Path,
    show_hidden: bool,
    sort_by: SortField,
    ascending: bool,
) -> io::Result<Vec<FileEntry>> {
    let mut pattern = dir.as_os_str().to_os_string();
    let s = pattern.to_string_lossy();
    if !s.ends_with('\\') && !s.ends_with('/') {
        pattern.push("\\");
    }
    pattern.push("*");
    let wide_pattern = to_wide_null(&pattern);

    let mut entries = Vec::with_capacity(128);
    let mut find_data = WIN32_FIND_DATAW::default();

    let handle: HANDLE = unsafe {
        FindFirstFileExW(
            PCWSTR(wide_pattern.as_ptr()),
            FINDEX_INFO_LEVELS(1),
            &mut find_data as *mut _ as *mut core::ffi::c_void,
            FINDEX_SEARCH_OPS(0),
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        )
    }
    .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;

    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }

    loop {
        let len = find_data
            .cFileName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(find_data.cFileName.len());
        let name = String::from_utf16_lossy(&find_data.cFileName[..len]);

        if name != "." && name != ".." {
            let attrs = find_data.dwFileAttributes;
            let is_hidden =
                (attrs & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0)) != 0 || name.starts_with('.');
            if show_hidden || !is_hidden {
                let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
                let is_symlink = (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0;
                let size =
                    ((find_data.nFileSizeHigh as u64) << 32) | (find_data.nFileSizeLow as u64);
                let modified_ft = filetime_to_u64(find_data.ftLastWriteTime);
                let name_lower = name.to_lowercase();
                let path = dir.join(&name);

                entries.push(FileEntry {
                    name,
                    name_lower,
                    path,
                    is_dir,
                    is_symlink,
                    is_hidden,
                    attributes: attrs,
                    size,
                    modified_ft,
                });
            }
        }

        if unsafe { FindNextFileW(handle, &mut find_data) }.is_err() {
            break;
        }
    }

    unsafe {
        let _ = FindClose(handle);
    }

    sort_entries(&mut entries, sort_by, ascending);
    Ok(entries)
}

/// Fast bounded recursive folder size calculation using `FindFirstFileExW`.
pub fn folder_size_fast(root: &Path, max_entries: usize) -> u64 {
    let mut total: u64 = 0;
    let mut visited: usize = 0;
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        if visited >= max_entries {
            break;
        }
        let mut pattern = dir.as_os_str().to_os_string();
        let s = pattern.to_string_lossy();
        if !s.ends_with('\\') && !s.ends_with('/') {
            pattern.push("\\");
        }
        pattern.push("*");
        let wide = to_wide_null(&pattern);
        let mut fd = WIN32_FIND_DATAW::default();
        let Ok(handle) = (unsafe {
            FindFirstFileExW(
                PCWSTR(wide.as_ptr()),
                FINDEX_INFO_LEVELS(1),
                &mut fd as *mut _ as *mut core::ffi::c_void,
                FINDEX_SEARCH_OPS(0),
                None,
                FIND_FIRST_EX_LARGE_FETCH,
            )
        }) else {
            continue;
        };
        if handle == INVALID_HANDLE_VALUE {
            continue;
        }

        loop {
            visited += 1;
            if visited >= max_entries {
                break;
            }
            let len = fd.cFileName.iter().position(|&c| c == 0).unwrap_or(fd.cFileName.len());
            let name = String::from_utf16_lossy(&fd.cFileName[..len]);
            if name != "." && name != ".." {
                let attrs = fd.dwFileAttributes;
                let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
                let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0;
                if is_dir && !is_reparse {
                    stack.push(dir.join(&name));
                } else if !is_dir {
                    total = total.saturating_add(
                        ((fd.nFileSizeHigh as u64) << 32) | (fd.nFileSizeLow as u64),
                    );
                }
            }
            if unsafe { FindNextFileW(handle, &mut fd) }.is_err() {
                break;
            }
        }
        unsafe {
            let _ = FindClose(handle);
        }
    }
    total
}

pub fn sort_entries(entries: &mut [FileEntry], sort_by: SortField, ascending: bool) {
    entries.sort_unstable_by(|a, b| {
        match (a.is_dir, b.is_dir) {
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            _ => {}
        }
        let ord = match sort_by {
            SortField::Name => a.name_lower.cmp(&b.name_lower),
            SortField::Size => a.size.cmp(&b.size).then_with(|| a.name_lower.cmp(&b.name_lower)),
            SortField::Modified => a
                .modified_ft
                .cmp(&b.modified_ft)
                .then_with(|| a.name_lower.cmp(&b.name_lower)),
        };
        if ascending {
            ord
        } else {
            ord.reverse()
        }
    });
}

pub fn user_home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\"))
}

pub fn default_places() -> Vec<(String, PathBuf)> {
    let home = user_home();
    let mut out = vec![("Home".to_string(), home.clone())];
    for name in ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos"] {
        let p = home.join(name);
        if p.exists() {
            out.push((name.to_string(), p));
        }
    }
    out
}

pub fn enumerate_drives() -> Vec<PathBuf> {
    let mut buf = [0u16; 256];
    let len = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
    if len == 0 || len >= buf.len() {
        return vec![PathBuf::from("C:\\")];
    }
    let mut drives = Vec::new();
    for slice in buf[..len].split(|&c| c == 0) {
        if !slice.is_empty() {
            drives.push(PathBuf::from(String::from_utf16_lossy(slice)));
        }
    }
    drives
}

pub fn open_default(path: &Path) {
    let wide = to_wide_null(path.as_os_str());
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR::null(),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn trash_path(path: &Path) -> Result<(), String> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    wide.push(0);

    let mut op = SHFILEOPSTRUCTW {
        hwnd: Default::default(),
        wFunc: FO_DELETE,
        pFrom: PCWSTR(wide.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT).0 as u16,
        fAnyOperationsAborted: false.into(),
        hNameMappings: core::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };

    let code = unsafe { SHFileOperationW(&mut op) };
    if code == 0 {
        Ok(())
    } else {
        Err(format!("Recycle Bin error code {code}"))
    }
}

pub fn permanent_delete(path: &Path) -> io::Result<()> {
    remove_recursive(path)
}

fn remove_recursive(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        fs::remove_file(path)
    } else {
        fs::remove_dir_all(path)
    }
}

pub fn unique_destination(dir: &Path, file_name: &str) -> PathBuf {
    let initial = dir.join(file_name);
    if !initial.exists() {
        return initial;
    }
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name);
    let ext = Path::new(file_name).extension().and_then(|s| s.to_str());
    for idx in 1..10_000 {
        let name = match ext {
            Some(e) if !e.is_empty() => format!("{stem} ({idx}).{e}"),
            _ => format!("{stem} ({idx})"),
        };
        let cand = dir.join(name);
        if !cand.exists() {
            return cand;
        }
    }
    dir.join(format!("{file_name}.copy"))
}

pub fn copy_recursive(src: &Path, dest_dir: &Path) -> io::Result<PathBuf> {
    let name = src
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid filename"))?;
    let dest = unique_destination(dest_dir, name);
    copy_entry(src, &dest)?;
    Ok(dest)
}

fn copy_entry(src: &Path, dest: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(src)?;
    if meta.is_dir() {
        fs::create_dir_all(dest)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_entry(&entry.path(), &dest.join(entry.file_name()))?;
        }
    } else {
        fs::copy(src, dest)?;
    }
    Ok(())
}

pub fn move_to_dir(src: &Path, dest_dir: &Path) -> io::Result<PathBuf> {
    let name = src
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid filename"))?;
    let dest = unique_destination(dest_dir, name);
    match fs::rename(src, &dest) {
        Ok(()) => Ok(dest),
        Err(_) => {
            copy_entry(src, &dest)?;
            remove_recursive(src)?;
            Ok(dest)
        }
    }
}

pub fn duplicate_path(src: &Path) -> io::Result<PathBuf> {
    let parent = src
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "No parent directory"))?;
    copy_recursive(src, parent)
}

pub fn create_symlink_for(src: &Path) -> io::Result<PathBuf> {
    let parent = src
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "No parent directory"))?;
    let name = src.file_name().and_then(|n| n.to_str()).unwrap_or("link");
    let link_path = unique_destination(parent, &format!("{name} (link)"));
    if src.is_dir() {
        std::os::windows::fs::symlink_dir(src, &link_path)?;
    } else {
        std::os::windows::fs::symlink_file(src, &link_path)?;
    }
    Ok(link_path)
}

pub fn calculate_sha256_cng(path: &Path) -> Result<String, String> {
    let data = fs::read(path).map_err(|e| format!("Read failed: {e}"))?;
    let mut hash = [0u8; 32];
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, &data, &mut hash) };
    if status.is_err() {
        return Err(format!("BCryptHash failed: {:?}", status));
    }
    let mut hex = String::with_capacity(64);
    for b in hash {
        hex.push_str(&format!("{b:02x}"));
    }
    Ok(hex)
}

#[derive(Debug, Clone)]
pub enum UndoAction {
    Move { from: PathBuf, to: PathBuf },
    Created { path: PathBuf },
}

#[derive(Default)]
pub struct UndoStack {
    actions: Vec<UndoAction>,
}

impl UndoStack {
    pub fn push(&mut self, action: UndoAction) {
        self.actions.push(action);
        if self.actions.len() > 64 {
            self.actions.remove(0);
        }
    }

    pub fn undo_last(&mut self) -> io::Result<Option<String>> {
        let Some(action) = self.actions.pop() else {
            return Ok(None);
        };
        match action {
            UndoAction::Move { from, to } => {
                if to.exists() {
                    fs::rename(&to, &from)?;
                    Ok(Some(format!("Restored {}", from.display())))
                } else {
                    Ok(None)
                }
            }
            UndoAction::Created { path } => {
                if path.exists() {
                    remove_recursive(&path)?;
                    Ok(Some(format!("Undid {}", path.display())))
                } else {
                    Ok(None)
                }
            }
        }
    }
}

#[allow(dead_code)]
fn _keep_pwstr_import(_: PWSTR) {}
