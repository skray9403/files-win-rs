use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::core::{w, PCSTR, PCWSTR};
use windows::Win32::Foundation::{BOOL, HANDLE, HGLOBAL, HWND, POINT};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    DragQueryFileW, IContextMenu, IShellFolder, SHBindToParent, SHParseDisplayName, CMF_NORMAL,
    CMINVOKECOMMANDINFO, DROPFILES, HDROP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, GetCursorPos, GetForegroundWindow, TrackPopupMenu, SW_SHOWNORMAL,
    TPM_RETURNCMD, TPM_RIGHTBUTTON,
};

const CF_HDROP: u32 = 15;
const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_MOVE: u32 = 2;

/// Copy or cut file paths onto the Windows `CF_HDROP` clipboard (compatible with Explorer, Desktop, etc.).
pub fn copy_paths_to_clipboard(paths: &[PathBuf], cut: bool) -> bool {
    if paths.is_empty() {
        return false;
    }
    let hwnd = unsafe { GetForegroundWindow() };
    let mut wide_list: Vec<u16> = Vec::new();
    for p in paths {
        wide_list.extend(p.as_os_str().encode_wide());
        wide_list.push(0);
    }
    wide_list.push(0);

    let header_sz = core::mem::size_of::<DROPFILES>();
    let total_bytes = header_sz + wide_list.len() * 2;

    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return false;
        }
        let _ = EmptyClipboard();

        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        let df = DROPFILES {
            pFiles: header_sz as u32,
            pt: POINT::default(),
            fNC: BOOL(0),
            fWide: BOOL(1),
        };
        core::ptr::copy_nonoverlapping(&df as *const DROPFILES as *const u8, ptr, header_sz);
        core::ptr::copy_nonoverlapping(
            wide_list.as_ptr() as *const u8,
            ptr.add(header_sz),
            wide_list.len() * 2,
        );
        let _ = GlobalUnlock(hmem);
        let _ = SetClipboardData(CF_HDROP, HANDLE(hmem.0));

        let fmt_effect = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if fmt_effect != 0 {
            if let Ok(heff) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, 4) {
                let eptr = GlobalLock(heff) as *mut u32;
                if !eptr.is_null() {
                    *eptr = if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY };
                    let _ = GlobalUnlock(heff);
                    let _ = SetClipboardData(fmt_effect, HANDLE(heff.0));
                }
            }
        }

        let _ = CloseClipboard();
    }
    true
}

/// Read file paths and whether they were cut (`Preferred DropEffect == DROPEFFECT_MOVE`) from Windows clipboard.
pub fn read_paths_from_clipboard() -> Option<(Vec<PathBuf>, bool)> {
    let hwnd = unsafe { GetForegroundWindow() };
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return None;
        }
        let mut is_move = false;
        let fmt_effect = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if fmt_effect != 0 {
            if let Ok(h) = GetClipboardData(fmt_effect) {
                let hg = HGLOBAL(h.0);
                let ptr = GlobalLock(hg) as *const u32;
                if !ptr.is_null() {
                    is_move = (*ptr & DROPEFFECT_MOVE) != 0;
                    let _ = GlobalUnlock(hg);
                }
            }
        }

        let Ok(hdrop_handle) = GetClipboardData(CF_HDROP) else {
            let _ = CloseClipboard();
            return None;
        };
        let hdrop = HDROP(hdrop_handle.0);
        let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
        let mut paths = Vec::with_capacity(count as usize);
        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, None);
            if len == 0 {
                continue;
            }
            let mut buf = vec![0u16; (len + 1) as usize];
            let got = DragQueryFileW(hdrop, i, Some(&mut buf));
            if got > 0 {
                paths.push(PathBuf::from(String::from_utf16_lossy(&buf[..got as usize])));
            }
        }
        let _ = CloseClipboard();
        (!paths.is_empty()).then_some((paths, is_move))
    }
}

/// Displays the full native Windows Explorer Shell context menu for `path` at the current screen cursor.
pub fn show_windows_shell_context_menu_at_cursor(path: &Path) -> bool {
    let mut pt = POINT::default();
    let hwnd = unsafe {
        let _ = GetCursorPos(&mut pt);
        GetForegroundWindow()
    };
    show_windows_shell_context_menu(hwnd, path, pt.x, pt.y)
}

pub fn show_windows_shell_context_menu(
    hwnd: HWND,
    path: &Path,
    screen_x: i32,
    screen_y: i32,
) -> bool {
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut pidl: *mut ITEMIDLIST = core::ptr::null_mut();
        if SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None).is_err()
            || pidl.is_null()
        {
            return false;
        }

        let mut child_pidl: *mut ITEMIDLIST = core::ptr::null_mut();
        let parent_res: windows::core::Result<IShellFolder> =
            SHBindToParent(pidl, Some(&mut child_pidl));
        let Ok(parent) = parent_res else {
            CoTaskMemFree(Some(pidl as *const core::ffi::c_void));
            return false;
        };

        let children = [child_pidl as *const ITEMIDLIST];
        let cm_res: windows::core::Result<IContextMenu> =
            parent.GetUIObjectOf(hwnd, &children, None);
        let Ok(cm) = cm_res else {
            CoTaskMemFree(Some(pidl as *const core::ffi::c_void));
            return false;
        };

        let Ok(hmenu) = CreatePopupMenu() else {
            CoTaskMemFree(Some(pidl as *const core::ffi::c_void));
            return false;
        };

        let mut invoked = false;
        if cm.QueryContextMenu(hmenu, 0, 1, 0x7FFF, CMF_NORMAL).is_ok() {
            let cmd = TrackPopupMenu(
                hmenu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                screen_x,
                screen_y,
                0,
                hwnd,
                None,
            );
            if cmd.0 > 0 {
                let verb = (cmd.0 as usize - 1) as *const u8;
                let info = CMINVOKECOMMANDINFO {
                    cbSize: core::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
                    hwnd,
                    lpVerb: PCSTR(verb),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                invoked = cm.InvokeCommand(&info).is_ok();
            }
        }

        let _ = DestroyMenu(hmenu);
        CoTaskMemFree(Some(pidl as *const core::ffi::c_void));
        invoked
    }
}
