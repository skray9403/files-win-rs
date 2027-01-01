#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod conpty;
mod fs_win;
mod renderer;
mod settings;
mod watcher;

use app::{
    run_modal_confirm_delete_many, run_modal_context_menu, term_grid_dims, AppState, DragSelect,
    FocusArea, HEADER_H, LIST_HEADER_H, ROW_H, WM_APP_DIR_SIZES, WM_APP_SHA_DONE,
};
use conpty::{WM_APP_TERM_DIRTY, WM_APP_TERM_EXITED};
use renderer::D2DRenderer;
use settings::{SortField, ViewMode};
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Instant;
use watcher::WM_APP_FS_CHANGED;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{InvalidateRect, ScreenToClient, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_ESCAPE,
    VK_F3, VK_F4, VK_F9, VK_LEFT, VK_MENU, VK_OEM_MINUS, VK_OEM_PLUS, VK_RETURN, VK_RIGHT,
    VK_SHIFT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW,
    GetSystemMetrics, GetWindowRect, IsZoomed, LoadCursorW, PeekMessageW, PostMessageW,
    PostQuitMessage, RegisterClassExW, SetWindowPos, ShowWindow, TranslateMessage, CS_HREDRAW,
    CS_VREDRAW, CW_USEDEFAULT, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT,
    HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IDC_ARROW, MSG, NCCALCSIZE_PARAMS, PM_REMOVE,
    SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SM_CYSIZEFRAME, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, WM_CHAR,
    WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCHITTEST, WM_PAINT, WM_QUIT, WM_RBUTTONUP,
    WM_SIZE, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};

struct WindowCtx {
    app: AppState,
    renderer: D2DRenderer,
}

thread_local! {
    static CTX: RefCell<Option<WindowCtx>> = const { RefCell::new(None) };
}

fn main() -> windows::core::Result<()> {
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

        // True CSD: extend DWM frame by 1px at top so Windows 11 keeps native rounded corners + shadow
        let margins = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 1,
            cyBottomHeight: 0,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );

        let dpi = (GetDpiForWindow(hwnd) as f32).max(96.0);
        let mut rc = RECT::default();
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

        // Hybrid VSync-locked animation loop:
        // - While animating scroll: drain pending input via PeekMessageW and step/render every VSync (ID2D1HwndRenderTarget::EndDraw)
        // - When idle: block on GetMessageW for 0% CPU usage
        let mut msg = MSG::default();
        loop {
            let animating = CTX.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|ctx| ctx.app.is_animating))
                    .unwrap_or(false)
            });

            if animating {
                let mut quit = false;
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        quit = true;
                        break;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if quit {
                    break;
                }
                CTX.with(|c| {
                    if let Ok(mut guard) = c.try_borrow_mut() {
                        if let Some(ctx) = guard.as_mut() {
                            let now = Instant::now();
                            let dt = ctx
                                .app
                                .last_anim_instant
                                .map(|prev| now.duration_since(prev).as_secs_f32().clamp(0.001, 0.05))
                                .unwrap_or(1.0 / 60.0);
                            ctx.app.last_anim_instant = Some(now);
                            let tab = ctx.app.tab_mut();
                            let a = tab.left.step_scroll(dt);
                            let b = tab.right.as_mut().map(|r| r.step_scroll(dt)).unwrap_or(false);
                            ctx.app.is_animating = a || b;
                            if !ctx.app.is_animating {
                                ctx.app.last_anim_instant = None;
                            }
                            ctx.renderer.render(&mut ctx.app);
                        }
                    }
                });
            } else {
                let ret = GetMessageW(&mut msg, None, 0, 0);
                if ret.0 <= 0 {
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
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

fn start_scroll_anim(app: &mut AppState) {
    app.is_animating = true;
    if app.last_anim_instant.is_none() {
        app.last_anim_instant = Some(Instant::now());
    }
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCALCSIZE => {
            if wparam.0 != 0 {
                unsafe {
                    if IsZoomed(hwnd).as_bool() {
                        let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                        let pad = GetSystemMetrics(SM_CXPADDEDBORDER);
                        let fx = GetSystemMetrics(SM_CXSIZEFRAME) + pad;
                        let fy = GetSystemMetrics(SM_CYSIZEFRAME) + pad;
                        params.rgrc[0].left += fx;
                        params.rgrc[0].top += fy;
                        params.rgrc[0].right -= fx;
                        params.rgrc[0].bottom -= fy;
                    }
                }
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_NCHITTEST => {
            let sx = loword(lparam.0) as i32;
            let sy = hiword(lparam.0) as i32;
            let mut wr = RECT::default();
            let maximized = unsafe {
                let _ = GetWindowRect(hwnd, &mut wr);
                IsZoomed(hwnd).as_bool()
            };

            let dpi = CTX
                .with(|c| {
                    c.try_borrow()
                        .ok()
                        .and_then(|g| g.as_ref().map(|ctx| ctx.app.dpi))
                })
                .unwrap_or(96.0)
                .max(96.0);

            if !maximized {
                let border = (6.0 * dpi / 96.0).round() as i32;
                let left = sx < wr.left + border;
                let right = sx >= wr.right - border;
                let top = sy < wr.top + border;
                let bottom = sy >= wr.bottom - border;
                if top && left {
                    return LRESULT(HTTOPLEFT as isize);
                }
                if top && right {
                    return LRESULT(HTTOPRIGHT as isize);
                }
                if bottom && left {
                    return LRESULT(HTBOTTOMLEFT as isize);
                }
                if bottom && right {
                    return LRESULT(HTBOTTOMRIGHT as isize);
                }
                if top {
                    return LRESULT(HTTOP as isize);
                }
                if bottom {
                    return LRESULT(HTBOTTOM as isize);
                }
                if left {
                    return LRESULT(HTLEFT as isize);
                }
                if right {
                    return LRESULT(HTRIGHT as isize);
                }
            }

            let mut pt = POINT { x: sx, y: sy };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut pt);
            }
            let scale = 96.0 / dpi;
            let x = pt.x as f32 * scale;
            let y = pt.y as f32 * scale;

            if y >= 0.0 && y < HEADER_H {
                let is_caption = CTX
                    .with(|c| {
                        let guard = c.try_borrow().ok()?;
                        let ctx = guard.as_ref()?;
                        let l = ctx.app.compute_layout();
                        let over_control = l.btn_new_tab.contains(x, y)
                            || l.btn_back.contains(x, y)
                            || l.btn_fwd.contains(x, y)
                            || l.btn_up.contains(x, y)
                            || l.path_rect.contains(x, y)
                            || l.btn_filter.contains(x, y)
                            || l.btn_term.contains(x, y)
                            || l.btn_split.contains(x, y)
                            || l.btn_info.contains(x, y)
                            || l.btn_theme.contains(x, y)
                            || l.btn_view.contains(x, y)
                            || l.btn_min.contains(x, y)
                            || l.btn_max.contains(x, y)
                            || l.btn_close.contains(x, y)
                            || l.divider_rect.contains(x, y);
                        Some(!over_control)
                    })
                    .unwrap_or(false);
                if is_caption {
                    return LRESULT(HTCAPTION as isize);
                }
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xffff) as f32;
            CTX.with(|c| {
                if let Ok(mut guard) = c.try_borrow_mut() {
                    if let Some(ctx) = guard.as_mut() {
                        ctx.app.dpi = new_dpi.max(96.0);
                        ctx.renderer.set_dpi(ctx.app.dpi);
                    }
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
                if let Ok(mut guard) = c.try_borrow_mut() {
                    if let Some(ctx) = guard.as_mut() {
                        let scale = 96.0 / ctx.app.dpi.max(96.0);
                        ctx.app.width = (w.max(1) as f32) * scale;
                        ctx.app.height = (h.max(1) as f32) * scale;
                        ctx.renderer.resize(w, h);
                        if ctx.app.term_open {
                            let layout = ctx.app.compute_layout();
                            if let (Some(tr), Some(term)) =
                                (layout.term_rect, ctx.app.terminal.as_ref())
                            {
                                let (cols, rows) = term_grid_dims(tr);
                                term.resize(cols, rows);
                            }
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
                if let Ok(mut guard) = c.try_borrow_mut() {
                    if let Some(ctx) = guard.as_mut() {
                        let now = unsafe { GetTickCount64() };
                        if !ctx.app.typeahead.is_empty()
                            && now.saturating_sub(ctx.app.typeahead_last_ms) > 1200
                        {
                            ctx.app.typeahead.clear();
                        }
                        ctx.renderer.render(&mut ctx.app);
                    }
                }
            });
            unsafe {
                let _ = ValidateRect(hwnd, None);
            }
            LRESULT(0)
        }
        WM_APP_FS_CHANGED => {
            CTX.with(|c| {
                if let Ok(mut guard) = c.try_borrow_mut() {
                    if let Some(ctx) = guard.as_mut() {
                        ctx.app.on_fs_changed();
                    }
                }
            });
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_APP_TERM_DIRTY | WM_APP_SHA_DONE | WM_APP_DIR_SIZES => {
            CTX.with(|c| {
                if let Ok(mut guard) = c.try_borrow_mut() {
                    if let Some(ctx) = guard.as_mut() {
                        ctx.app.poll_background_results();
                    }
                }
            });
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_APP_TERM_EXITED => {
            CTX.with(|c| {
                if let Ok(mut guard) = c.try_borrow_mut() {
                    if let Some(ctx) = guard.as_mut() {
                        ctx.app.terminal = None;
                        ctx.app.term_open = false;
                        ctx.app.focus = FocusArea::Pane;
                    }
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
                if let Ok(mut guard) = c.try_borrow_mut() {
                    if let Some(ctx) = guard.as_mut() {
                        let scale = 96.0 / ctx.app.dpi.max(96.0);
                        handle_left_click(&mut ctx.app, px * scale, py * scale);
                    }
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
                if let Ok(mut guard) = c.try_borrow_mut() {
                    if let Some(ctx) = guard.as_mut() {
                        let scale = 96.0 / ctx.app.dpi.max(96.0);
                        let x = px * scale;
                        let y = py * scale;
                        ctx.app.mouse_x = x;
                        ctx.app.mouse_y = y;

                        if ctx.app.dragging_sidebar {
                            ctx.app.settings.sidebar_width = x.clamp(150.0, 380.0);
                        } else if let Some(is_right) = ctx.app.dragging_scrollbar {
                            scroll_pane_to_y(&mut ctx.app, is_right, y);
                        } else if let Some(ds) = ctx.app.drag_select.as_mut() {
                            ds.cur_x = x;
                            ds.cur_y = y;
                            if !ds.active
                                && ((x - ds.start_x).abs() > 5.0 || (y - ds.start_y).abs() > 5.0)
                            {
                                ds.active = true;
                            }
                            if ds.active {
                                ctx.app.update_drag_selection();
                            }
                        }
                        if !ctx.app.is_animating {
                            unsafe {
                                let _ = InvalidateRect(hwnd, None, false);
                            }
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            CTX.with(|c| {
                if let Ok(mut guard) = c.try_borrow_mut() {
                    if let Some(ctx) = guard.as_mut() {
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
                        if let Some(ds) = ctx.app.drag_select.take() {
                            if ds.active {
                                ctx.app.refresh_info_snippet();
                            }
                            unsafe {
                                let _ = ReleaseCapture();
                            }
                        }
                    }
                }
            });
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let px = loword(lparam.0) as i32;
            let py = hiword(lparam.0) as i32;
            let selected_entries = CTX.with(|c| {
                let mut guard = c.try_borrow_mut().ok()?;
                let ctx = guard.as_mut()?;
                let scale = 96.0 / ctx.app.dpi.max(96.0);
                let hit = hit_test_pane(&ctx.app, px as f32 * scale, py as f32 * scale);
                if let Some((is_right, idx)) = hit {
                    ctx.app.tab_mut().active_is_right = is_right;
                    if !ctx.app.tab().active().is_selected(idx) {
                        ctx.app.tab_mut().active_mut().select_single(idx);
                    }
                }
                let list = ctx.app.tab().active().selected_entries();
                (!list.is_empty()).then_some(list)
            });
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            if let Some(entries) = selected_entries {
                let cmd = run_modal_context_menu(hwnd, px, py, entries.len());
                if cmd > 0 {
                    let pending_delete = CTX
                        .with(|c| {
                            let mut guard = c.try_borrow_mut().ok()?;
                            let ctx = guard.as_mut()?;
                            Some(ctx.app.apply_context_menu_cmd(cmd, entries))
                        })
                        .unwrap_or_default();

                    if !pending_delete.is_empty()
                        && run_modal_confirm_delete_many(hwnd, &pending_delete)
                    {
                        CTX.with(|c| {
                            if let Ok(mut guard) = c.try_borrow_mut() {
                                if let Some(ctx) = guard.as_mut() {
                                    ctx.app.execute_permanent_delete_many(pending_delete);
                                }
                            }
                        });
                    }
                    unsafe {
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let raw_delta = hiword(wparam.0 as isize) as f32;
            let mut pt = POINT {
                x: loword(lparam.0) as i32,
                y: hiword(lparam.0) as i32,
            };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut pt);
            }
            CTX.with(|c| {
                if let Ok(mut guard) = c.try_borrow_mut() {
                    if let Some(ctx) = guard.as_mut() {
                        if key_down(VK_CONTROL.0) {
                            ctx.app
                                .adjust_zoom(Some(if raw_delta > 0.0 { 12.0 } else { -12.0 }));
                            unsafe {
                                let _ = InvalidateRect(hwnd, None, false);
                            }
                            return;
                        }
                        let scale = 96.0 / ctx.app.dpi.max(96.0);
                        let mx = pt.x as f32 * scale;
                        let my = pt.y as f32 * scale;
                        let layout = ctx.app.compute_layout();

                        let (scroll_right, rect) = if let Some(rr) = layout.right_pane_rect {
                            if rr.contains(mx, my) {
                                (true, rr)
                            } else {
                                (false, layout.left_pane_rect)
                            }
                        } else {
                            (false, layout.left_pane_rect)
                        };

                        let settings = ctx.app.settings.clone();
                        let anim_on = ctx.app.animations_enabled;
                        let is_touchpad = raw_delta.abs() < 120.0;
                        // 120 DIPs/notch on notched wheel; 1:1 DIP gain on Precision Touchpad
                        let step = -(raw_delta / 120.0) * 120.0;

                        let tab = ctx.app.tab_mut();
                        let pane = if scroll_right {
                            tab.right.as_mut().unwrap_or(&mut tab.left)
                        } else {
                            &mut tab.left
                        };
                        let max_s = pane.max_scroll(rect, &settings);
                        pane.scroll_target_y = (pane.scroll_target_y + step).clamp(0.0, max_s);

                        if !anim_on {
                            pane.scroll_y = pane.scroll_target_y;
                            unsafe {
                                let _ = InvalidateRect(hwnd, None, false);
                            }
                        } else {
                            pane.scroll_tau = if is_touchpad { 0.018 } else { 0.085 };
                            start_scroll_anim(&mut ctx.app);
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            let pending_delete = CTX.with(|c| {
                let Ok(mut guard) = c.try_borrow_mut() else {
                    return Vec::new();
                };
                let Some(ctx) = guard.as_mut() else {
                    return Vec::new();
                };
                handle_keydown(&mut ctx.app, vk)
            });
            if !pending_delete.is_empty() && run_modal_confirm_delete_many(hwnd, &pending_delete) {
                CTX.with(|c| {
                    if let Ok(mut guard) = c.try_borrow_mut() {
                        if let Some(ctx) = guard.as_mut() {
                            ctx.app.execute_permanent_delete_many(pending_delete);
                        }
                    }
                });
            }
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_CHAR => {
            let ch = char::from_u32(wparam.0 as u32);
            CTX.with(|c| {
                if let Ok(mut guard) = c.try_borrow_mut() {
                    if let Some(ctx) = guard.as_mut() {
                        if let Some(ch) = ch {
                            handle_char(&mut ctx.app, ch);
                        }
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
                if let Ok(mut guard) = c.try_borrow_mut() {
                    *guard = None;
                }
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
    let tab = app.tab_mut();
    let pane = if is_right {
        tab.right.as_mut().unwrap_or(&mut tab.left)
    } else {
        &mut tab.left
    };
    let track_top = rect.y + LIST_HEADER_H + 4.0;
    let track_h = (rect.y + rect.h - track_top - 6.0).max(20.0);
    let ratio = ((y - track_top) / track_h).clamp(0.0, 1.0);
    let max_s = pane.max_scroll(rect, &settings);
    pane.scroll_y = ratio * max_s;
    pane.scroll_target_y = pane.scroll_y;
}

fn handle_left_click(app: &mut AppState, x: f32, y: f32) {
    let layout = app.compute_layout();

    // Merged Libadwaita CSD window controls
    if layout.btn_min.contains(x, y) {
        unsafe {
            let _ = ShowWindow(app.hwnd, SW_MINIMIZE);
        }
        return;
    }
    if layout.btn_max.contains(x, y) {
        unsafe {
            if IsZoomed(app.hwnd).as_bool() {
                let _ = ShowWindow(app.hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(app.hwnd, SW_MAXIMIZE);
            }
        }
        return;
    }
    if layout.btn_close.contains(x, y) {
        unsafe {
            let _ = PostMessageW(app.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        return;
    }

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
    if layout.btn_theme.contains(x, y) {
        app.toggle_theme();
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

    if let Some(sbr) = app.sha_btn_rect {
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

    for (is_right, opt_rect) in [
        (false, Some(layout.left_pane_rect)),
        (true, layout.right_pane_rect),
    ] {
        let Some(rect) = opt_rect else {
            continue;
        };
        if !rect.contains(x, y) {
            continue;
        }
        if x >= rect.x + rect.w - 14.0 && y > rect.y + LIST_HEADER_H {
            app.dragging_scrollbar = Some(is_right);
            scroll_pane_to_y(app, is_right, y);
            unsafe {
                SetCapture(app.hwnd);
            }
            return;
        }
        if y >= rect.y && y <= rect.y + LIST_HEADER_H + 2.0 {
            let size_x = rect.x + rect.w - 16.0 - 80.0;
            let date_x = size_x - 10.0 - 46.0 - 10.0 - 82.0;
            if x >= size_x {
                app.cycle_sort(SortField::Size);
            } else if x >= date_x {
                app.cycle_sort(SortField::Modified);
            } else {
                app.cycle_sort(SortField::Name);
            }
            return;
        }

        // Start potential rubber-band drag selection inside this pane
        app.focus = FocusArea::Pane;
        app.tab_mut().active_is_right = is_right;
        app.drag_select = Some(DragSelect {
            is_right,
            start_x: x,
            start_y: y,
            cur_x: x,
            cur_y: y,
            active: false,
        });
        unsafe {
            SetCapture(app.hwnd);
        }

        let ctrl = key_down(VK_CONTROL.0);
        let shift = key_down(VK_SHIFT.0);
        if let Some((_, idx)) = hit_test_pane(app, x, y) {
            if ctrl {
                app.tab_mut().active_mut().toggle_select(idx);
            } else if shift {
                app.tab_mut().active_mut().select_range(idx);
            } else {
                app.tab_mut().active_mut().select_single(idx);
                let now = unsafe { GetTickCount64() };
                if app.last_click_idx == Some((is_right, idx))
                    && now.saturating_sub(app.last_click_time) < 420
                {
                    app.drag_select = None;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    if let Some(entry) = app.tab().active().selected_entry().cloned() {
                        app.activate_entry(entry);
                    }
                    app.last_click_idx = None;
                    return;
                }
                app.last_click_idx = Some((is_right, idx));
                app.last_click_time = now;
            }
            app.sync_path_and_terminal();
        } else {
            app.tab_mut().active_mut().clear_selection();
            app.refresh_info_snippet();
        }
        return;
    }
}

fn hit_test_pane(app: &AppState, x: f32, y: f32) -> Option<(bool, usize)> {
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

    let pane = if is_right {
        app.tab().right.as_ref().unwrap_or(&app.tab().left)
    } else {
        &app.tab().left
    };
    let mode = pane.effective_mode(&app.settings);
    let icon_size = app.settings.icon_size;
    let scroll_y = pane.scroll_y;
    let count = pane.filtered.len();

    let hit = match mode {
        ViewMode::List => {
            let list_top = rect.y + LIST_HEADER_H + 1.0;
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
    hit.map(|i| (is_right, i))
}

fn handle_keydown(app: &mut AppState, vk: u16) -> Vec<PathBuf> {
    let ctrl = key_down(VK_CONTROL.0);
    let shift = key_down(VK_SHIFT.0);
    let alt = key_down(VK_MENU.0);

    if vk == VK_F3.0 {
        app.toggle_split();
        return Vec::new();
    }
    if vk == VK_F4.0 {
        app.toggle_terminal();
        return Vec::new();
    }
    if vk == VK_F9.0 || (ctrl && shift && vk == b'P' as u16) {
        app.info_open = !app.info_open;
        app.refresh_info_snippet();
        return Vec::new();
    }
    if ctrl && shift && vk == b'T' as u16 {
        app.toggle_theme();
        return Vec::new();
    }

    if app.focus == FocusArea::Terminal {
        if vk == VK_ESCAPE.0 {
            app.focus = FocusArea::Pane;
            return Vec::new();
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
        return Vec::new();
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
        return Vec::new();
    }

    if app.focus == FocusArea::FilterBar {
        if vk == VK_ESCAPE.0 {
            app.toggle_filter();
        } else if vk == VK_BACK.0 {
            app.filter_query.pop();
            app.apply_filter_to_active_tab();
        }
        return Vec::new();
    }

    if ctrl && vk == b'A' as u16 {
        app.tab_mut().active_mut().select_all();
    } else if ctrl && shift && vk == b'I' as u16 {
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
        return app
            .tab()
            .active()
            .selected_entries()
            .into_iter()
            .map(|e| e.path)
            .collect();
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
    } else if vk == VK_DOWN.0 || vk == VK_UP.0 {
        let layout = app.compute_layout();
        let is_right = app.tab().active_is_right;
        let rect = if is_right {
            layout.right_pane_rect.unwrap_or(layout.left_pane_rect)
        } else {
            layout.left_pane_rect
        };
        let settings = app.settings.clone();
        let anim_on = app.animations_enabled;
        let pane = app.tab_mut().active_mut();
        if !pane.filtered.is_empty() {
            let next = if vk == VK_DOWN.0 {
                match pane.selected {
                    Some(i) => (i + 1).min(pane.filtered.len() - 1),
                    None => 0,
                }
            } else {
                match pane.selected {
                    Some(i) => i.saturating_sub(1),
                    None => 0,
                }
            };
            if shift {
                pane.select_range(next);
            } else {
                pane.select_single(next);
            }
            pane.ensure_visible(next, rect, &settings);
            let need_anim = if !anim_on {
                pane.scroll_y = pane.scroll_target_y;
                false
            } else {
                pane.scroll_tau = 0.065;
                (pane.scroll_target_y - pane.scroll_y).abs() > 0.5
            };
            if need_anim {
                start_scroll_anim(app);
            }
            app.refresh_info_snippet();
        }
    }
    Vec::new()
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
        FocusArea::Pane => {
            if !ch.is_control() && !key_down(VK_CONTROL.0) && !key_down(VK_MENU.0) {
                let now = unsafe { GetTickCount64() };
                if app.handle_typeahead_char(ch, now) {
                    app.tab_mut().active_mut().scroll_tau = 0.065;
                    start_scroll_anim(app);
                }
            }
        }
    }
}
