use crate::events::UiEvent;
use std::collections::HashSet;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use windows::core::PCWSTR;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY,
};

#[derive(Clone)]
pub struct ThumbPixels {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    pub is_quicklook: bool,
}

struct ThumbReq {
    path: PathBuf,
    size: u32,
    is_quicklook: bool,
}

pub struct ThumbnailService {
    tx: mpsc::Sender<ThumbReq>,
    inflight: HashSet<(PathBuf, bool)>,
}

impl ThumbnailService {
    pub fn new(ui_tx: async_channel::Sender<UiEvent>) -> Self {
        let (tx, rx) = mpsc::channel::<ThumbReq>();
        thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            while let Ok(req) = rx.recv() {
                if let Some(pix) = extract_shell_thumbnail(&req.path, req.size, req.is_quicklook) {
                    let _ = ui_tx.send_blocking(UiEvent::ThumbReady(pix));
                }
            }
            CoUninitialize();
        });
        Self {
            tx,
            inflight: HashSet::new(),
        }
    }

    pub fn request(&mut self, path: PathBuf, size: u32, is_quicklook: bool) {
        let key = (path.clone(), is_quicklook);
        if self.inflight.contains(&key) {
            return;
        }
        if self.inflight.len() > 512 {
            self.inflight.clear();
        }
        self.inflight.insert(key);
        let _ = self.tx.send(ThumbReq {
            path,
            size,
            is_quicklook,
        });
    }
}

pub fn is_thumb_candidate(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    matches!(
        ext.as_deref(),
        Some(
            "png"
                | "jpg"
                | "jpeg"
                | "webp"
                | "gif"
                | "bmp"
                | "ico"
                | "tif"
                | "tiff"
                | "heic"
                | "mp4"
                | "mkv"
                | "mov"
                | "avi"
                | "webm"
                | "wmv"
                | "pdf"
                | "docx"
                | "xlsx"
                | "pptx"
                | "svg"
        )
    )
}

fn is_opaque_format(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    matches!(
        ext.as_deref(),
        Some("jpg" | "jpeg" | "bmp" | "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "pdf")
    )
}

pub fn is_code_or_text(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    matches!(
        ext.as_deref(),
        Some(
            "rs" | "py"
                | "js"
                | "ts"
                | "tsx"
                | "jsx"
                | "c"
                | "cpp"
                | "cc"
                | "h"
                | "hpp"
                | "cs"
                | "java"
                | "kt"
                | "go"
                | "json"
                | "toml"
                | "yaml"
                | "yml"
                | "xml"
                | "html"
                | "css"
                | "md"
                | "txt"
                | "log"
                | "ini"
                | "cfg"
                | "sh"
                | "ps1"
                | "bat"
                | "cmd"
                | "sql"
                | "csv"
        )
    )
}

unsafe fn extract_shell_thumbnail(
    path: &Path,
    size: u32,
    allow_icon_fallback: bool,
) -> Option<ThumbPixels> {
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let factory: IShellItemImageFactory =
        SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;

    let sz = SIZE {
        cx: size as i32,
        cy: size as i32,
    };
    let flags = if allow_icon_fallback {
        SIIGBF_BIGGERSIZEOK
    } else {
        SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK
    };
    let hbmp: HBITMAP = factory.GetImage(sz, flags).ok()?;
    let pix = hbitmap_to_bgra(hbmp, is_opaque_format(path));
    let _ = DeleteObject(HGDIOBJ(hbmp.0));
    pix.map(|(w, h, bgra)| ThumbPixels {
        path: path.to_path_buf(),
        width: w,
        height: h,
        bgra,
        is_quicklook: allow_icon_fallback,
    })
}

unsafe fn hbitmap_to_bgra(hbmp: HBITMAP, force_opaque: bool) -> Option<(u32, u32, Vec<u8>)> {
    let mut bmp = BITMAP::default();
    let got = GetObjectW(
        HGDIOBJ(hbmp.0),
        core::mem::size_of::<BITMAP>() as i32,
        Some(&mut bmp as *mut _ as *mut core::ffi::c_void),
    );
    if got == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
        return None;
    }
    let w = bmp.bmWidth as u32;
    let h = bmp.bmHeight as u32;
    let mut bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bmp.bmWidth,
            biHeight: -bmp.bmHeight, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut buf = vec![0u8; (w * h * 4) as usize];
    let hdc = CreateCompatibleDC(None);
    let lines = GetDIBits(
        hdc,
        hbmp,
        0,
        h,
        Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
        &mut bi,
        DIB_RGB_COLORS,
    );
    let _ = DeleteDC(hdc);
    if lines == 0 {
        return None;
    }

    // Windows Shell returns BGRX (alpha=0) for many JPEGs/videos/PDFs, or straight BGRA for PNGs/ICOs.
    // Force opaque alpha for opaque formats OR when the entire alpha channel is 0.
    let all_zero_alpha = !buf.chunks_exact(4).any(|px| px[3] != 0);
    if force_opaque || all_zero_alpha {
        for px in buf.chunks_exact_mut(4) {
            px[3] = 255;
        }
    }
    Some((w, h, buf))
}
