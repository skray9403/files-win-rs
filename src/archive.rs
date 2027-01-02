use crate::fs_win::FileEntry;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveLocation {
    pub archive_path: PathBuf,
    /// Relative folder inside archive using '/' separators, empty for root (e.g. "src/ui/")
    pub inner_dir: String,
}

pub fn is_archive(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    matches!(ext.as_deref(), Some("zip" | "7z" | "rar" | "tar" | "tgz" | "gz"))
}

fn find_7z_exe() -> Option<PathBuf> {
    let candidates = [
        r"C:\Program Files\7-Zip\7z.exe",
        r"C:\Program Files (x86)\7-Zip\7z.exe",
        r"C:\Program Files\OneCommander\Resources\Tools\7z.exe",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

pub fn list_archive_entries(archive_path: &Path, inner_dir: &str) -> io::Result<Vec<FileEntry>> {
    let ext = archive_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let raw_items: Vec<(String, u64, bool)> = if ext == "zip" {
        list_zip_raw(archive_path)?
    } else if ext == "7z" || ext == "rar" {
        list_7z_raw(archive_path)?
    } else {
        list_tar_raw(archive_path)?
    };

    let prefix = if inner_dir.is_empty() {
        String::new()
    } else if inner_dir.ends_with('/') {
        inner_dir.to_string()
    } else {
        format!("{inner_dir}/")
    };

    let mut children: BTreeMap<String, (bool, u64)> = BTreeMap::new();
    for (raw_name, size, is_dir_entry) in raw_items {
        let norm = raw_name.replace('\\', "/");
        let norm = norm.trim_start_matches("./").trim_start_matches('/');
        if !norm.starts_with(&prefix) {
            continue;
        }
        let rest = &norm[prefix.len()..];
        let rest = rest.trim_end_matches('/');
        if rest.is_empty() {
            continue;
        }
        if let Some(slash) = rest.find('/') {
            let folder = rest[..slash].to_string();
            children.entry(folder).or_insert((true, 0));
        } else {
            let entry = children
                .entry(rest.to_string())
                .or_insert((is_dir_entry, size));
            if is_dir_entry {
                entry.0 = true;
            } else {
                entry.1 = size;
            }
        }
    }

    let mut out: Vec<FileEntry> = children
        .into_iter()
        .map(|(name, (is_dir, size))| {
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}{name}")
            };
            FileEntry {
                name_lower: name.to_lowercase(),
                name,
                path: PathBuf::from(rel),
                is_dir,
                is_symlink: false,
                is_hidden: false,
                attributes: 0,
                size,
                modified_ft: 0,
            }
        })
        .collect();

    out.sort_unstable_by(|a, b| match (a.is_dir, b.is_dir) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.name_lower.cmp(&b.name_lower),
    });
    Ok(out)
}

fn list_zip_raw(archive_path: &Path) -> io::Result<Vec<(String, u64, bool)>> {
    let file = File::open(archive_path)?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    let mut out = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        if let Ok(entry) = zip.by_index(i) {
            let name = entry.name().to_string();
            let is_dir = entry.is_dir() || name.ends_with('/');
            out.push((name, entry.size(), is_dir));
        }
    }
    Ok(out)
}

fn list_7z_raw(archive_path: &Path) -> io::Result<Vec<(String, u64, bool)>> {
    let exe = find_7z_exe().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "7z.exe not found for .7z/.rar browsing",
        )
    })?;
    let output = Command::new(exe)
        .args(["l", "-slt"])
        .arg(archive_path)
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut out = Vec::new();
    let mut cur_path: Option<String> = None;
    let mut cur_size: u64 = 0;
    let mut cur_dir = false;
    let mut in_entries = false;

    for line in text.lines() {
        if line.starts_with("----------") {
            in_entries = true;
            continue;
        }
        if !in_entries {
            continue;
        }
        if line.trim().is_empty() {
            if let Some(p) = cur_path.take() {
                out.push((p, cur_size, cur_dir));
            }
            cur_size = 0;
            cur_dir = false;
            continue;
        }
        if let Some(v) = line.strip_prefix("Path = ") {
            cur_path = Some(v.to_string());
        } else if let Some(v) = line.strip_prefix("Size = ") {
            cur_size = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = line.strip_prefix("Folder = ") {
            cur_dir = v.trim() == "+";
        }
    }
    if let Some(p) = cur_path {
        out.push((p, cur_size, cur_dir));
    }
    Ok(out)
}

fn list_tar_raw(archive_path: &Path) -> io::Result<Vec<(String, u64, bool)>> {
    let output = Command::new("tar.exe")
        .arg("-tf")
        .arg(archive_path)
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut out = Vec::new();
    for line in text.lines() {
        let s = line.trim();
        if !s.is_empty() {
            out.push((s.to_string(), 0, s.ends_with('/')));
        }
    }
    Ok(out)
}

pub fn extract_archive_file_to_temp(archive_path: &Path, inner_path: &str) -> io::Result<PathBuf> {
    let tmp = std::env::temp_dir().join("files-win-rs-archive");
    fs::create_dir_all(&tmp)?;
    let file_name = Path::new(inner_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("extracted");
    let dest = tmp.join(file_name);

    let ext = archive_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "zip" {
        let file = File::open(archive_path)?;
        let mut zip = zip::ZipArchive::new(file)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        let mut entry = zip
            .by_name(inner_path)
            .map_err(|e| io::Error::new(io::ErrorKind::NotFound, e.to_string()))?;
        let mut out = File::create(&dest)?;
        io::copy(&mut entry, &mut out)?;
        return Ok(dest);
    }

    if let Some(exe) = find_7z_exe() {
        let status = Command::new(exe)
            .args(["e", "-y"])
            .arg(format!("-o{}", tmp.display()))
            .arg(archive_path)
            .arg(inner_path)
            .creation_flags(CREATE_NO_WINDOW)
            .status()?;
        if status.success() && dest.exists() {
            return Ok(dest);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::Other,
        "Extraction failed for this archive entry",
    ))
}

pub fn extract_entire_archive(archive_path: &Path, dest_dir: &Path) -> io::Result<PathBuf> {
    let stem = archive_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("extracted");
    let out_dir = dest_dir.join(stem);
    fs::create_dir_all(&out_dir)?;

    let ext = archive_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "zip" {
        let file = File::open(archive_path)?;
        let mut zip = zip::ZipArchive::new(file)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        for i in 0..zip.len() {
            let mut entry = zip
                .by_index(i)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
            let Some(enclosed) = entry.enclosed_name() else {
                continue;
            };
            let target = out_dir.join(enclosed);
            if entry.is_dir() {
                fs::create_dir_all(&target)?;
            } else {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut out = File::create(&target)?;
                io::copy(&mut entry, &mut out)?;
            }
        }
        return Ok(out_dir);
    }

    if (ext == "7z" || ext == "rar") && find_7z_exe().is_some() {
        let exe = find_7z_exe().unwrap();
        let status = Command::new(exe)
            .args(["x", "-y"])
            .arg(format!("-o{}", out_dir.display()))
            .arg(archive_path)
            .creation_flags(CREATE_NO_WINDOW)
            .status()?;
        if status.success() {
            return Ok(out_dir);
        }
    }

    let status = Command::new("tar.exe")
        .arg("-xf")
        .arg(archive_path)
        .arg("-C")
        .arg(&out_dir)
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;
    if status.success() {
        Ok(out_dir)
    } else {
        Err(io::Error::new(io::ErrorKind::Other, "Archive extraction failed"))
    }
}
