#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod conpty;
mod fs_win;
mod renderer;
mod settings;

use app::{term_grid_dims, AppState, FocusArea, LIST_HEADER_H, ROW_H, WM_APP_SHA_DONE};
use conpty::{WM_APP_TERM_DIRTY, WM_APP_TERM_EXITED};
use renderer::D2DRenderer;
use settings::{SortField, ViewMode};
use std::cell::RefCell;
use std::path::PathBuf;
use windows::core::w;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{InvalidateRect, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_ESCAPE,
    VK_F3, VK_F4, VK_F9, VK_LEFT, VK_MENU, VK_OEM_MINUS, VK_OEM_PLUS, VK_RETURN, VK_RIGHT,
    VK_SHIFT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, LoadCursorW,
    PostQuitMessage, RegisterClassExW, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW,
    CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW, WM_CHAR, WM_DESTROY, WM_DPICHANGED, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONUP, WM_SIZE,
    WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};

struct WindowCtx {
    app: AppState,
    renderer: D2DRenderer,
}

thread_local! {
    static CTX: RefCell<Option<WindowCtx>> = const { RefCell::new(None) };
}

fn main() -> windows::core::Result<()> {
    // Enable Per-Monitor V2 DPI awareness for razor-sharp Direct2D/DirectWrite text
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let initial_dir = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(fs_win::user_home);

    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let class_name = w!("FilesWinRsWindowClass");

        let wc = WNDCLASSEXW {
            cbSize: core::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassExW(&wc);

        let hwnd = CreateWindowExW(
            Default::default(),
            class_name,
            w!("Files RS"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1360,
            840,
            None,
            None,
            hinstance,
            None,
        )?;

        let dark: BOOL = BOOL(1);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const core::ffi::c_void,
            core::mem::size_of::<BOOL>() as u32,
        );

        let dpi = (GetDpiForWindow(hwnd) as f32).max(96.0);
        let mut rc = windows::Win32::Foundation::RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let phys_w = (rc.right - rc.left).max(1) as u32;
        let phys_h = (rc.bottom - rc.top).max(1) as u32;

        let mut app_state = AppState::new(hwnd, dpi, initial_dir);
        app_state.width = phys_w as f32 * 96.0 / dpi;
        app_state.height = phys_h as f32 * 96.0 / dpi;

        let renderer = D2DRenderer::new(hwnd, phys_w, phys_h, dpi)?;

        CTX.with(|c| {
            *c.borrow_mut() = Some(WindowCtx {
                app: app_state,
                renderer,
            });
        });

        let _ = ShowWindow(hwnd, SW_SHOW);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

fn key_down(vk: u16) -> bool {
    unsafe { (GetKeyState(vk as i32) as u16 & 0x8000) != 0 }
}

fn loword(v: isize) -> i16 {
    (v & 0xffff) as i16
}

fn hiword(v: isize) -> i16 {
    ((v >> 16) & 0xffff) as i16
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xffff) as f32;
            CTX.with(|c| {
                if let Some(ctx) = c.borrow_mut().as_mut() {
                    ctx.app.dpi = new_dpi.max(96.0);
                    ctx.renderer.set_dpi(ctx.app.dpi);
                }
            });
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_SIZE => {
            let w = (lparam.0 & 0xffff) as u32;
            let h = ((lparam.0 >> 16) & 0xffff) as u32;
            CTX.with(|c| {
                if let Some(ctx) = c.borrow_mut().as_mut() {
                    let scale = 96.0 / ctx.app.dpi.max(96.0);
                    ctx.app.width = (w.max(1) as f32) * scale;
                    ctx.app.height = (h.max(1) as f32) * scale;
                    ctx.renderer.resize(w, h);
                    if ctx.app.term_open {
                        let layout = ctx.app.compute_layout();
                        if let (Some(tr), Some(term)) = (layout.term_rect, ctx.app.terminal.as_ref()) {
                            let (cols, rows) = term_grid_dims(tr);
                            term.resize(cols, rows);
                        }
                    }
                }
            });
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            CTX.with(|c| {
                if let Some(ctx) = c.borrow_mut().as_mut() {
                    ctx.renderer.render(&mut ctx.app);
                }
            });
            unsafe {
                let _ = ValidateRect(hwnd, None);
            }
            LRESULT(0)
        }
        WM_APP_TERM_DIRTY | WM_APP_SHA_DONE => {
            CTX.with(|c| {
                if let Some(ctx) = c.borrow_mut().as_mut() {
                    ctx.app.poll_background_results();
                }
            });
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_APP_TERM_EXITED => {
            CTX.with(|c| {
                if let Some(ctx) = c.borrow_mut().as_mut() {
                    ctx.app.terminal = None;
                    ctx.app.term_open = false;
                    ctx.app.focus = FocusArea::Pane;
                }
            });
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let px = loword(lparam.0) as f32;
            let py = hiword(lparam.0) as f32;
            CTX.with(|c| {
                if let Some(ctx) = c.borrow_mut().as_mut() {
                    let scale = 96.0 / ctx.app.dpi.max(96.0);
                    handle_left_click(&mut ctx.app, px * scale, py * scale);
                }
            });
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let px = loword(lparam.0) as f32;
            let py = hiword(lparam.0) as f32;
            CTX.with(|c| {
                if let Some(ctx) = c.borrow_mut().as_mut() {
                    let scale = 96.0 / ctx.app.dpi.max(96.0);
                    let x = px * scale;
                    let y = py * scale;
                    ctx.app.mouse_x = x;
                    ctx.app.mouse_y = y;

                    if ctx.app.dragging_sidebar {
                        ctx.app.settings.sidebar_width = x.clamp(150.0, 380.0);
                    } else if let Some(is_right) = ctx.app.dragging_scrollbar {
                        scroll_pane_to_y(&mut ctx.app, is_right, y);
                    }
                    unsafe {
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            CTX.with(|c| {
                if let Some(ctx) = c.borrow_mut().as_mut() {
                    if ctx.app.dragging_sidebar {
                        ctx.app.dragging_sidebar = false;
                        ctx.app.settings.save();
                        unsafe {
                            let _ = ReleaseCapture();
                        }
                    }
                    if ctx.app.dragging_scrollbar.is_some() {
                        ctx.app.dragging_scrollbar = None;
                        unsafe {
                            let _ = ReleaseCapture();
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let px = loword(lparam.0) as i32;
            let py = hiword(lparam.0) as i32;
            CTX.with(|c| {
                if let Some(ctx) = c.borrow_mut().as_mut() {
                    let scale = 96.0 / ctx.app.dpi.max(96.0);
                    select_at_point(&mut ctx.app, px as f32 * scale, py as f32 * scale);
                    ctx.app.show_context_menu(px, py);
                }
            });
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = hiword(wparam.0 as isize) as f32;
            CTX.with(|c| {
                if let Some(ctx) = c.borrow_mut().as_mut() {
                    if key_down(VK_CONTROL.0) {
                        ctx.app.adjust_zoom(Some(if delta > 0.0 { 12.0 } else { -12.0 }));
                    } else {
                        let layout = ctx.app.compute_layout();
                        let is_right = ctx.app.tab().active_is_right;
                        let rect = if is_right {
                            layout.right_pane_rect.unwrap_or(layout.left_pane_rect)
                        } else {
                            layout.left_pane_rect
                        };
                        let settings = ctx.app.settings.clone();
                        let pane = ctx.app.tab_mut().active_mut();
                        let max_s = pane.max_scroll(rect, &settings);
                        pane.scroll_y = (pane.scroll_y - delta * 0.75).clamp(0.0, max_s);
                    }
                }
            });
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            CTX.with(|c| {
                if let Some(ctx) = c.borrow_mut().as_mut() {
                    handle_keydown(&mut ctx.app, vk);
                }
            });
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_CHAR => {
            let ch = char::from_u32(wparam.0 as u32);
            CTX.with(|c| {
                if let Some(ctx) = c.borrow_mut().as_mut() {
                    if let Some(ch) = ch {
                        handle_char(&mut ctx.app, ch);
                    }
                }
            });
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            CTX.with(|c| {
                *c.borrow_mut() = None;
            });
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn scroll_pane_to_y(app: &mut AppState, is_right: bool, y: f32) {
    let layout = app.compute_layout();
    let rect = if is_right {
        layout.right_pane_rect.unwrap_or(layout.left_pane_rect)
    } else {
        layout.left_pane_rect
    };
    let settings = app.settings.clone();
    let pane = if is_right {
        app.tab_mut().right.as_mut().unwrap_or(&mut app.tab_mut().left)
    } else {
        &mut app.tab_mut().left
    };
    let track_top = rect.y + LIST_HEADER_H + 4.0;
    let track_h = (rect.y + rect.h - track_top - 6.0).max(20.0);
    let ratio = ((y - track_top) / track_h).clamp(0.0, 1.0);
    let max_s = pane.max_scroll(rect, &settings);
    pane.scroll_y = ratio * max_s;
}

fn handle_left_click(app: &mut AppState, x: f32, y: f32) {
    let layout = app.compute_layout();

    if layout.divider_rect.contains(x, y) {
        app.dragging_sidebar = true;
        unsafe {
            SetCapture(app.hwnd);
        }
        return;
    }

    if layout.btn_new_tab.contains(x, y) {
        let dir = app.tab().active().dir.clone();
        app.open_new_tab(dir);
        return;
    }
    if layout.btn_back.contains(x, y) {
        let cfg = app.settings.clone();
        let fq = app.filter_query.clone();
        app.tab_mut().active_mut().go_back(&cfg, &fq);
        app.sync_path_and_terminal();
        return;
    }
    if layout.btn_fwd.contains(x, y) {
        let cfg = app.settings.clone();
        let fq = app.filter_query.clone();
        app.tab_mut().active_mut().go_forward(&cfg, &fq);
        app.sync_path_and_terminal();
        return;
    }
    if layout.btn_up.contains(x, y) {
        let cfg = app.settings.clone();
        let fq = app.filter_query.clone();
        app.tab_mut().active_mut().go_up(&cfg, &fq);
        app.sync_path_and_terminal();
        return;
    }

    // Breadcrumb segment clicks vs editable path bar
    if layout.path_rect.contains(x, y) {
        if app.focus != FocusArea::PathBar {
            for crumb in app.breadcrumbs.clone() {
                if crumb.rect.contains(x, y) {
                    let cfg = app.settings.clone();
                    let fq = app.filter_query.clone();
                    app.tab_mut().active_mut().navigate(crumb.path, &cfg, &fq);
                    app.sync_path_and_terminal();
                    return;
                }
            }
        }
        app.focus = FocusArea::PathBar;
        return;
    }

    if layout.btn_filter.contains(x, y) {
        app.toggle_filter();
        return;
    }
    if layout.btn_term.contains(x, y) {
        app.toggle_terminal();
        return;
    }
    if layout.btn_split.contains(x, y) {
        app.toggle_split();
        return;
    }
    if layout.btn_info.contains(x, y) {
        app.info_open = !app.info_open;
        app.refresh_info_snippet();
        return;
    }
    if layout.btn_view.contains(x, y) {
        app.toggle_view_mode();
        return;
    }

    if layout.tabbar_rect.h > 0.0 && layout.tabbar_rect.contains(x, y) {
        let n = app.tabs.len().max(1) as f32;
        let tw = (layout.tabbar_rect.w / n).min(210.0);
        let idx = ((x - layout.tabbar_rect.x) / tw).floor() as usize;
        if idx < app.tabs.len() {
            app.active_tab = idx;
            app.sync_path_and_terminal();
        }
        return;
    }

    for item in app.sidebar_items.clone() {
        if item.rect.contains(x, y) {
            if item.path.is_dir() {
                let cfg = app.settings.clone();
                let fq = app.filter_query.clone();
                app.tab_mut().active_mut().navigate(item.path, &cfg, &fq);
                app.sync_path_and_terminal();
            } else {
                fs_win::open_default(&item.path);
            }
            app.focus = FocusArea::Pane;
            return;
        }
    }

    if let Some(sbr) = layout.sha_btn_rect {
        if sbr.contains(x, y) {
            app.trigger_sha256();
            return;
        }
    }

    if let Some(tr) = layout.term_rect {
        if tr.contains(x, y) {
            app.focus = FocusArea::Terminal;
            return;
        }
    }

    if let Some(fr) = layout.filter_rect {
        if fr.contains(x, y) {
            app.focus = FocusArea::FilterBar;
            return;
        }
    }

    // Check scrollbar click/drag & column header sort clicks
    for (is_right, opt_rect) in [(false, Some(layout.left_pane_rect)), (true, layout.right_pane_rect)] {
        let Some(rect) = opt_rect else {
            continue;
        };
        if !rect.contains(x, y) {
            continue;
        }
        // Scrollbar track hit
        if x >= rect.x + rect.w - 14.0 && y > rect.y + LIST_HEADER_H {
            app.dragging_scrollbar = Some(is_right);
            scroll_pane_to_y(app, is_right, y);
            unsafe {
                SetCapture(app.hwnd);
            }
            return;
        }
        // List column header click -> sort
        if y >= rect.y && y <= rect.y + LIST_HEADER_H + 2.0 {
            let mod_w = 136.0;
            let size_w = 92.0;
            let name_w = (rect.w - mod_w - size_w - 44.0).max(100.0);
            if x < rect.x + 18.0 + name_w {
                app.cycle_sort(SortField::Name);
            } else if x < rect.x + 18.0 + name_w + size_w {
                app.cycle_sort(SortField::Size);
            } else {
                app.cycle_sort(SortField::Modified);
            }
            return;
        }
    }

    if let Some((is_right, idx)) = select_at_point(app, x, y) {
        app.focus = FocusArea::Pane;
        let now = unsafe { GetTickCount64() };
        if app.last_click_idx == Some((is_right, idx)) && now.saturating_sub(app.last_click_time) < 420 {
            if let Some(entry) = app.tab().active().selected_entry().cloned() {
                app.activate_entry(entry);
            }
            app.last_click_idx = None;
        } else {
            app.last_click_idx = Some((is_right, idx));
            app.last_click_time = now;
        }
    }
}

fn select_at_point(app: &mut AppState, x: f32, y: f32) -> Option<(bool, usize)> {
    let layout = app.compute_layout();
    let (is_right, rect) = if let Some(rr) = layout.right_pane_rect {
        if rr.contains(x, y) {
            (true, rr)
        } else if layout.left_pane_rect.contains(x, y) {
            (false, layout.left_pane_rect)
        } else {
            return None;
        }
    } else if layout.left_pane_rect.contains(x, y) {
        (false, layout.left_pane_rect)
    } else {
        return None;
    };

    app.tab_mut().active_is_right = is_right;
    let mode = app.tab().active().effective_mode(&app.settings);
    let icon_size = app.settings.icon_size;
    let scroll_y = app.tab().active().scroll_y;
    let count = app.tab().active().filtered.len();

    let hit = match mode {
        ViewMode::List => {
            let list_top = rect.y + LIST_HEADER_H + 4.0;
            if y < list_top {
                None
            } else {
                let row = ((y - list_top + scroll_y) / ROW_H).floor() as usize;
                (row < count).then_some(row)
            }
        }
        ViewMode::Grid => {
            let cell_w = icon_size + 52.0;
            let cell_h = icon_size + 46.0;
            let cols = ((rect.w - 24.0) / cell_w).floor().max(1.0) as usize;
            let col = ((x - rect.x - 10.0) / cell_w).floor() as isize;
            let row = ((y - rect.y - 10.0 + scroll_y) / cell_h).floor() as isize;
            if col >= 0 && (col as usize) < cols && row >= 0 {
                let idx = (row as usize) * cols + (col as usize);
                (idx < count).then_some(idx)
            } else {
                None
            }
        }
    };

    app.tab_mut().active_mut().selected = hit;
    app.sync_path_and_terminal();
    hit.map(|i| (is_right, i))
}

fn handle_keydown(app: &mut AppState, vk: u16) {
    let ctrl = key_down(VK_CONTROL.0);
    let shift = key_down(VK_SHIFT.0);
    let alt = key_down(VK_MENU.0);

    if vk == VK_F3.0 {
        app.toggle_split();
        return;
    }
    if vk == VK_F4.0 {
        app.toggle_terminal();
        return;
    }
    if vk == VK_F9.0 || (ctrl && shift && vk == b'P' as u16) {
        app.info_open = !app.info_open;
        app.refresh_info_snippet();
        return;
    }

    if app.focus == FocusArea::Terminal {
        if vk == VK_ESCAPE.0 {
            app.focus = FocusArea::Pane;
            return;
        }
        if let Some(term) = app.terminal.as_ref() {
            match vk {
                v if v == VK_TAB.0 => term.send_bytes(b"\t"),
                v if v == VK_RETURN.0 => term.send_bytes(b"\r"),
                v if v == VK_BACK.0 => term.send_bytes(b"\x7f"),
                v if v == VK_UP.0 => term.send_bytes(b"\x1b[A"),
                v if v == VK_DOWN.0 => term.send_bytes(b"\x1b[B"),
                v if v == VK_RIGHT.0 => term.send_bytes(b"\x1b[C"),
                v if v == VK_LEFT.0 => term.send_bytes(b"\x1b[D"),
                _ => {}
            }
        }
        return;
    }

    if app.focus == FocusArea::PathBar {
        if vk == VK_ESCAPE.0 {
            app.focus = FocusArea::Pane;
            app.path_input = app.tab().active().dir.to_string_lossy().into_owned();
        } else if vk == VK_RETURN.0 {
            let p = PathBuf::from(app.path_input.trim());
            if p.is_dir() {
                let cfg = app.settings.clone();
                let fq = app.filter_query.clone();
                app.tab_mut().active_mut().navigate(p, &cfg, &fq);
                app.sync_path_and_terminal();
            } else {
                app.toast = Some("Directory not found".to_string());
            }
            app.focus = FocusArea::Pane;
        } else if vk == VK_BACK.0 {
            app.path_input.pop();
        }
        return;
    }

    if app.focus == FocusArea::FilterBar {
        if vk == VK_ESCAPE.0 {
            app.toggle_filter();
        } else if vk == VK_BACK.0 {
            app.filter_query.pop();
            app.apply_filter_to_active_tab();
        }
        return;
    }

    if ctrl && shift && vk == b'I' as u16 {
        app.toggle_filter();
    } else if ctrl && vk == b'L' as u16 {
        app.focus = FocusArea::PathBar;
    } else if ctrl && vk == b'T' as u16 {
        let dir = app.tab().active().dir.clone();
        app.open_new_tab(dir);
    } else if ctrl && vk == b'W' as u16 {
        app.close_active_tab();
    } else if ctrl && vk == b'H' as u16 {
        app.toggle_hidden();
    } else if ctrl && vk == b'Z' as u16 {
        app.undo_last();
    } else if ctrl && shift && vk == b'D' as u16 {
        app.duplicate_selected();
    } else if shift && vk == VK_DELETE.0 {
        if let Some(e) = app.tab().active().selected_entry().cloned() {
            app.confirm_permanent_delete(e.path);
        }
    } else if ctrl && vk == VK_OEM_PLUS.0 {
        app.adjust_zoom(Some(12.0));
    } else if ctrl && vk == VK_OEM_MINUS.0 {
        app.adjust_zoom(Some(-12.0));
    } else if ctrl && vk == b'0' as u16 {
        app.adjust_zoom(None);
    } else if alt && vk == VK_LEFT.0 {
        let cfg = app.settings.clone();
        let fq = app.filter_query.clone();
        app.tab_mut().active_mut().go_back(&cfg, &fq);
        app.sync_path_and_terminal();
    } else if alt && vk == VK_RIGHT.0 {
        let cfg = app.settings.clone();
        let fq = app.filter_query.clone();
        app.tab_mut().active_mut().go_forward(&cfg, &fq);
        app.sync_path_and_terminal();
    } else if alt && vk == VK_UP.0 {
        let cfg = app.settings.clone();
        let fq = app.filter_query.clone();
        app.tab_mut().active_mut().go_up(&cfg, &fq);
        app.sync_path_and_terminal();
    } else if ctrl && vk == b'1' as u16 {
        app.cycle_sort(SortField::Name);
    } else if ctrl && vk == b'2' as u16 {
        app.cycle_sort(SortField::Size);
    } else if ctrl && vk == b'3' as u16 {
        app.cycle_sort(SortField::Modified);
    } else if vk == VK_RETURN.0 {
        if let Some(e) = app.tab().active().selected_entry().cloned() {
            app.activate_entry(e);
        }
    } else if vk == VK_DOWN.0 {
        let pane = app.tab_mut().active_mut();
        if !pane.filtered.is_empty() {
            pane.selected = Some(match pane.selected {
                Some(i) => (i + 1).min(pane.filtered.len() - 1),
                None => 0,
            });
            app.refresh_info_snippet();
        }
    } else if vk == VK_UP.0 {
        let pane = app.tab_mut().active_mut();
        if !pane.filtered.is_empty() {
            pane.selected = Some(match pane.selected {
                Some(i) => i.saturating_sub(1),
                None => 0,
            });
            app.refresh_info_snippet();
        }
    }
}

fn handle_char(app: &mut AppState, ch: char) {
    match app.focus {
        FocusArea::Terminal => {
            if let Some(term) = app.terminal.as_ref() {
                if !matches!(ch, '\t' | '\r' | '\x08' | '\x1b') {
                    let mut buf = [0u8; 4];
                    term.send_bytes(ch.encode_utf8(&mut buf).as_bytes());
                }
            }
        }
        FocusArea::PathBar => {
            if !ch.is_control() {
                app.path_input.push(ch);
            }
        }
        FocusArea::FilterBar => {
            if !ch.is_control() {
                app.filter_query.push(ch);
                app.apply_filter_to_active_tab();
            }
        }
        FocusArea::Pane => {}
    }
}
