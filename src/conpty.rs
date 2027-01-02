use crate::events::UiEvent;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows::Win32::System::Console::{
    ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole, COORD, HPCON,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, InitializeProcThreadAttributeList,
    UpdateProcThreadAttribute, EXTENDED_STARTUPINFO_PRESENT, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, STARTUPINFOEXW,
};

pub struct ConPtyTerminal {
    pub parser: Arc<Mutex<vt100::Parser>>,
    pub pending_cd: Arc<Mutex<Option<PathBuf>>>,
    hpc: HPCON,
    pipe_in_write: HANDLE,
    pipe_out_read: HANDLE,
    child_process: HANDLE,
    child_thread: HANDLE,
    is_powershell: bool,
    last_dir: PathBuf,
}

impl ConPtyTerminal {
    pub fn spawn(
        cwd: &Path,
        cols: u16,
        rows: u16,
        tx: async_channel::Sender<UiEvent>,
    ) -> Result<Self, String> {
        let mut in_read = HANDLE::default();
        let mut in_write = HANDLE::default();
        let mut out_read = HANDLE::default();
        let mut out_write = HANDLE::default();

        unsafe {
            CreatePipe(&mut in_read, &mut in_write, None, 0)
                .map_err(|e| format!("CreatePipe(in): {e}"))?;
            CreatePipe(&mut out_read, &mut out_write, None, 0)
                .map_err(|e| format!("CreatePipe(out): {e}"))?;
        }

        let size = COORD {
            X: cols as i16,
            Y: rows as i16,
        };
        let hpc = unsafe { CreatePseudoConsole(size, in_read, out_write, 0) }
            .map_err(|e| format!("CreatePseudoConsole: {e}"))?;

        unsafe {
            let _ = CloseHandle(in_read);
            let _ = CloseHandle(out_write);
        }

        let mut attr_size: usize = 0;
        unsafe {
            let _ = InitializeProcThreadAttributeList(
                LPPROC_THREAD_ATTRIBUTE_LIST::default(),
                1,
                0,
                &mut attr_size,
            );
        }
        let mut attr_buf = vec![0u8; attr_size];
        let attr_list = LPPROC_THREAD_ATTRIBUTE_LIST(attr_buf.as_mut_ptr() as *mut _);
        unsafe {
            InitializeProcThreadAttributeList(attr_list, 1, 0, &mut attr_size)
                .map_err(|e| format!("InitializeProcThreadAttributeList: {e}"))?;
            UpdateProcThreadAttribute(
                attr_list,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                Some(hpc.0 as *const core::ffi::c_void),
                core::mem::size_of::<HPCON>(),
                None,
                None,
            )
            .map_err(|e| format!("UpdateProcThreadAttribute: {e}"))?;
        }

        let mut si = STARTUPINFOEXW::default();
        si.StartupInfo.cb = core::mem::size_of::<STARTUPINFOEXW>() as u32;
        si.lpAttributeList = attr_list;

        let cwd_wide: Vec<u16> = OsStr::new(cwd)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let candidates = [
            ("pwsh.exe -NoLogo", true),
            ("powershell.exe -NoLogo", true),
            ("cmd.exe", false),
        ];

        let mut pi = PROCESS_INFORMATION::default();
        let mut is_powershell = false;
        let mut spawned = false;
        for (cmd, is_ps) in candidates {
            let mut cmd_wide: Vec<u16> = OsStr::new(cmd)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let ok = unsafe {
                CreateProcessW(
                    PCWSTR::null(),
                    PWSTR(cmd_wide.as_mut_ptr()),
                    None,
                    None,
                    false,
                    EXTENDED_STARTUPINFO_PRESENT,
                    None,
                    PCWSTR(cwd_wide.as_ptr()),
                    &si.StartupInfo,
                    &mut pi,
                )
            };
            if ok.is_ok() {
                is_powershell = is_ps;
                spawned = true;
                break;
            }
        }

        unsafe {
            DeleteProcThreadAttributeList(attr_list);
        }

        if !spawned {
            unsafe {
                ClosePseudoConsole(hpc);
                let _ = CloseHandle(in_write);
                let _ = CloseHandle(out_read);
            }
            return Err("Failed to spawn pwsh.exe / powershell.exe / cmd.exe".to_string());
        }

        let parser = Arc::new(Mutex::new(vt100::Parser::new(rows, cols, 2000)));
        let pending_cd: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));

        let parser_bg = parser.clone();
        let cd_bg = pending_cd.clone();
        let read_handle_raw = out_read.0 as usize;

        thread::spawn(move || {
            let handle = HANDLE(read_handle_raw as *mut _);
            let mut buf = [0u8; 4096];
            let mut osc_carry = Vec::new();
            loop {
                let mut read = 0u32;
                let ok = unsafe { ReadFile(handle, Some(&mut buf), Some(&mut read), None) };
                if ok.is_err() || read == 0 {
                    let _ = tx.send_blocking(UiEvent::TermExited);
                    break;
                }
                let chunk = &buf[..read as usize];
                if let Some(dir) = scan_osc7(chunk, &mut osc_carry) {
                    if let Ok(mut guard) = cd_bg.lock() {
                        *guard = Some(dir);
                    }
                }
                if let Ok(mut p) = parser_bg.lock() {
                    p.process(chunk);
                }
                let _ = tx.send_blocking(UiEvent::TermDirty);
            }
        });

        Ok(Self {
            parser,
            pending_cd,
            hpc,
            pipe_in_write: in_write,
            pipe_out_read: out_read,
            child_process: pi.hProcess,
            child_thread: pi.hThread,
            is_powershell,
            last_dir: cwd.to_path_buf(),
        })
    }

    pub fn send_bytes(&self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let mut written = 0u32;
        unsafe {
            let _ = WriteFile(self.pipe_in_write, Some(bytes), Some(&mut written), None);
        }
    }

    pub fn sync_dir(&mut self, dir: &Path) {
        if self.last_dir == dir {
            return;
        }
        self.last_dir = dir.to_path_buf();
        let path_str = dir.to_string_lossy();
        let cmd = if self.is_powershell {
            let escaped = path_str.replace('\'', "''");
            format!(" Set-Location -LiteralPath '{escaped}'\r\n")
        } else {
            format!(" cd /d \"{path_str}\"\r\n")
        };
        self.send_bytes(cmd.as_bytes());
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let cols = cols.max(20);
        let rows = rows.max(4);
        let coord = COORD {
            X: cols as i16,
            Y: rows as i16,
        };
        unsafe {
            let _ = ResizePseudoConsole(self.hpc, coord);
        }
        if let Ok(mut p) = self.parser.lock() {
            p.set_size(rows, cols);
        }
    }

    pub fn snapshot_text(&self) -> String {
        let Ok(p) = self.parser.lock() else {
            return String::new();
        };
        let screen = p.screen();
        let (rows, cols) = screen.size();
        let mut out = String::with_capacity((rows as usize) * (cols as usize + 1));
        for r in 0..rows {
            let mut line = String::with_capacity(cols as usize);
            for c in 0..cols {
                if let Some(cell) = screen.cell(r, c) {
                    let s = cell.contents();
                    if s.is_empty() {
                        line.push(' ');
                    } else {
                        line.push_str(&s);
                    }
                } else {
                    line.push(' ');
                }
            }
            out.push_str(line.trim_end());
            if r + 1 < rows {
                out.push('\n');
            }
        }
        out
    }
}

impl Drop for ConPtyTerminal {
    fn drop(&mut self) {
        unsafe {
            ClosePseudoConsole(self.hpc);
            let _ = CloseHandle(self.pipe_in_write);
            let _ = CloseHandle(self.pipe_out_read);
            let _ = CloseHandle(self.child_thread);
            let _ = CloseHandle(self.child_process);
        }
    }
}

fn scan_osc7(chunk: &[u8], carry: &mut Vec<u8>) -> Option<PathBuf> {
    carry.extend_from_slice(chunk);
    if carry.len() > 8192 {
        let drain = carry.len() - 4096;
        carry.drain(..drain);
    }
    let marker = b"\x1b]7;";
    let start = carry.windows(marker.len()).position(|w| w == marker)?;
    let rest = &carry[start + marker.len()..];
    let end = rest
        .iter()
        .position(|&b| b == 0x07)
        .or_else(|| rest.windows(2).position(|w| w == b"\x1b\\"))?;
    let uri = String::from_utf8_lossy(&rest[..end]).to_string();
    carry.drain(..start + marker.len() + end + 1);

    let stripped = uri.strip_prefix("file://")?;
    let slash = stripped.find('/')?;
    let mut raw_path = &stripped[slash + 1..];
    if raw_path.starts_with('/') {
        raw_path = &raw_path[1..];
    }
    let decoded = raw_path.replace("%20", " ").replace('/', "\\");
    let p = PathBuf::from(decoded);
    if p.is_dir() {
        Some(p)
    } else {
        None
    }
}
