use crate::app::{
    AppState, BreadcrumbCrumb, FocusArea, Layout, PaneState, RectF, SidebarItem, LIST_HEADER_H,
    ROW_H, SIDEBAR_ROW_H,
};
use crate::fs_win;
use crate::settings::{SortField, ViewMode};
use std::collections::HashMap;
use std::path::PathBuf;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};

#[derive(Clone, Copy)]
struct Theme {
    view_bg: D2D1_COLOR_F,
    zebra_bg: D2D1_COLOR_F,
    sidebar_bg: D2D1_COLOR_F,
    header_bg: D2D1_COLOR_F,
    pill_bg: D2D1_COLOR_F,
    border: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
    accent_soft: D2D1_COLOR_F,
    accent_pill: D2D1_COLOR_F,
    hover: D2D1_COLOR_F,
    hover_strong: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    dim: D2D1_COLOR_F,
    folder_back: D2D1_COLOR_F,
    folder_front: D2D1_COLOR_F,
    folder_hi: D2D1_COLOR_F,
    scroll_thumb: D2D1_COLOR_F,
    scroll_hover: D2D1_COLOR_F,
    age_bg: [D2D1_COLOR_F; 5],
    age_fg: [D2D1_COLOR_F; 5],
}

impl Theme {
    fn light() -> Self {
        Self {
            view_bg: rgb(0xfa, 0xfa, 0xfa),
            zebra_bg: rgb(0xf0, 0xf1, 0xf4),
            sidebar_bg: rgb(0xeb, 0xeb, 0xee),
            header_bg: rgb(0xeb, 0xeb, 0xee),
            pill_bg: rgb(0xde, 0xde, 0xe4),
            border: rgb(0xd5, 0xd5, 0xdc),
            accent: rgb(0x35, 0x84, 0xe4),
            accent_soft: rgba(0x35, 0x84, 0xe4, 0.18),
            accent_pill: rgba(0x35, 0x84, 0xe4, 0.15),
            hover: rgba(0x00, 0x00, 0x00, 0.045),
            hover_strong: rgba(0x00, 0x00, 0x00, 0.085),
            text: rgb(0x1c, 0x1c, 0x20),
            dim: rgb(0x5e, 0x5c, 0x64),
            folder_back: rgb(0x35, 0x84, 0xe4),
            folder_front: rgb(0x62, 0xa0, 0xea),
            folder_hi: rgb(0x99, 0xc1, 0xf1),
            scroll_thumb: rgba(0x00, 0x00, 0x00, 0.22),
            scroll_hover: rgba(0x00, 0x00, 0x00, 0.42),
            age_bg: [
                rgb(0x99, 0xe9, 0xb2),
                rgb(0xa3, 0xed, 0xd8),
                rgb(0x8e, 0xe3, 0xed),
                rgb(0xfa, 0xdf, 0x99),
                rgb(0xe2, 0xe3, 0xe8),
            ],
            age_fg: [
                rgb(0x14, 0x42, 0x24),
                rgb(0x12, 0x42, 0x36),
                rgb(0x12, 0x3b, 0x44),
                rgb(0x4a, 0x34, 0x0a),
                rgb(0x48, 0x48, 0x52),
            ],
        }
    }

    fn dark() -> Self {
        Self {
            view_bg: rgb(0x1d, 0x1d, 0x20),
            zebra_bg: rgb(0x22, 0x22, 0x26),
            sidebar_bg: rgb(0x24, 0x24, 0x28),
            header_bg: rgb(0x24, 0x24, 0x28),
            pill_bg: rgb(0x30, 0x30, 0x36),
            border: rgb(0x34, 0x34, 0x3c),
            accent: rgb(0x35, 0x84, 0xe4),
            accent_soft: rgba(0x35, 0x84, 0xe4, 0.28),
            accent_pill: rgba(0x35, 0x84, 0xe4, 0.22),
            hover: rgba(0xff, 0xff, 0xff, 0.06),
            hover_strong: rgba(0xff, 0xff, 0xff, 0.11),
            text: rgb(0xf2, 0xf2, 0xf5),
            dim: rgb(0x9a, 0x99, 0x96),
            folder_back: rgb(0x35, 0x84, 0xe4),
            folder_front: rgb(0x62, 0xa0, 0xea),
            folder_hi: rgb(0x99, 0xc1, 0xf1),
            scroll_thumb: rgba(0xff, 0xff, 0xff, 0.24),
            scroll_hover: rgba(0xff, 0xff, 0xff, 0.42),
            age_bg: [
                rgb(0x1f, 0x4d, 0x32),
                rgb(0x1d, 0x4c, 0x44),
                rgb(0x1d, 0x4e, 0x59),
                rgb(0x54, 0x42, 0x1b),
                rgb(0x32, 0x32, 0x3a),
            ],
            age_fg: [
                rgb(0x9d, 0xf0, 0xb8),
                rgb(0x99, 0xf0, 0xdf),
                rgb(0x8e, 0xe5, 0xf2),
                rgb(0xfc, 0xd9, 0x88),
                rgb(0xb8, 0xb8, 0xc2),
            ],
        }
    }
}

const C_TERM_BG: D2D1_COLOR_F = rgb(0x16, 0x16, 0x1a);
const C_TERM_TEXT: D2D1_COLOR_F = rgb(0xf2, 0xf2, 0xf5);

const fn rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    rgba(r, g, b, 1.0)
}

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

#[derive(Clone, Copy)]
enum VecIcon {
    Plus,
    Back,
    Forward,
    Up,
    Search,
    Terminal,
    Split,
    Info,
    Sun,
    Moon,
    Grid,
    List,
    Home,
    Desktop,
    Docs,
    Downloads,
    Pictures,
    Music,
    Videos,
    Pin,
    Drive,
    Chevron,
    WinMin,
    WinMax,
    WinClose,
}

#[derive(Clone, Copy)]
enum Align {
    Left,
    Center,
    Right,
}

pub struct D2DRenderer {
    _d2d: ID2D1Factory,
    rt: ID2D1HwndRenderTarget,
    _dwrite: IDWriteFactory,
    font_ui: IDWriteTextFormat,
    font_semi: IDWriteTextFormat,
    font_section: IDWriteTextFormat,
    font_small: IDWriteTextFormat,
    font_mono: IDWriteTextFormat,
    brush: ID2D1SolidColorBrush,
}

impl D2DRenderer {
    pub fn new(hwnd: HWND, width: u32, height: u32, dpi: f32) -> windows::core::Result<Self> {
        let d2d: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let rt = unsafe {
            d2d.CreateHwndRenderTarget(
                &D2D1_RENDER_TARGET_PROPERTIES::default(),
                &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: D2D_SIZE_U {
                        width: width.max(1),
                        height: height.max(1),
                    },
                    presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                },
            )?
        };
        unsafe {
            rt.SetDpi(dpi, dpi);
        }

        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };

        let make_font = |family: PCWSTR,
                         size: f32,
                         weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
                         ellipsis: bool|
         -> windows::core::Result<IDWriteTextFormat> {
            let fmt = unsafe {
                dwrite.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )?
            };
            unsafe {
                let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                if ellipsis {
                    if let Ok(sign) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
                        let trimming = DWRITE_TRIMMING {
                            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                            delimiter: 0,
                            delimiterCount: 0,
                        };
                        let _ = fmt.SetTrimming(&trimming, &sign);
                    }
                }
            }
            Ok(fmt)
        };

        let ui_family = w!("Segoe UI Variable Text");
        let font_ui = make_font(ui_family, 13.0, DWRITE_FONT_WEIGHT_NORMAL, true)
            .or_else(|_| make_font(w!("Segoe UI"), 13.0, DWRITE_FONT_WEIGHT_NORMAL, true))?;
        let font_semi = make_font(ui_family, 12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, true)
            .or_else(|_| make_font(w!("Segoe UI"), 12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, true))?;
        let font_section = make_font(ui_family, 11.0, DWRITE_FONT_WEIGHT_BOLD, false)
            .or_else(|_| make_font(w!("Segoe UI"), 11.0, DWRITE_FONT_WEIGHT_BOLD, false))?;
        let font_small = make_font(ui_family, 12.0, DWRITE_FONT_WEIGHT_NORMAL, true)
            .or_else(|_| make_font(w!("Segoe UI"), 12.0, DWRITE_FONT_WEIGHT_NORMAL, true))?;
        let font_mono = make_font(w!("Cascadia Mono"), 12.0, DWRITE_FONT_WEIGHT_NORMAL, false)
            .or_else(|_| make_font(w!("Consolas"), 12.0, DWRITE_FONT_WEIGHT_NORMAL, false))?;

        let brush = unsafe { rt.CreateSolidColorBrush(&rgb(0, 0, 0), None)? };

        Ok(Self {
            _d2d: d2d,
            rt,
            _dwrite: dwrite,
            font_ui,
            font_semi,
            font_section,
            font_small,
            font_mono,
            brush,
        })
    }

    pub fn set_dpi(&self, dpi: f32) {
        unsafe {
            self.rt.SetDpi(dpi, dpi);
        }
    }

    pub fn resize(&self, width: u32, height: u32) {
        let _ = unsafe {
            self.rt.Resize(&D2D_SIZE_U {
                width: width.max(1),
                height: height.max(1),
            })
        };
    }

    pub fn render(&self, app: &mut AppState) {
        let theme = if app.settings.dark_mode {
            Theme::dark()
        } else {
            Theme::light()
        };
        let layout = app.compute_layout();
        let now_unix = fs_win::now_unix_secs();
        let dir_sizes = app.dir_sizes.lock().ok().map(|m| m.clone()).unwrap_or_default();

        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&theme.view_bg));
        }

        self.draw_sidebar(app, &layout, &theme);
        self.draw_header(app, &layout, &theme);
        self.draw_tabbar(app, &layout, &theme);

        let is_split = app.tab().right.is_some();
        let active_right = app.tab().active_is_right;
        self.draw_pane(
            &app.tab().left,
            layout.left_pane_rect,
            is_split && !active_right,
            &app.settings,
            &theme,
            now_unix,
            &dir_sizes,
            app.mouse_x,
            app.mouse_y,
        );
        if let (Some(rpane), Some(rrect)) = (app.tab().right.as_ref(), layout.right_pane_rect) {
            self.draw_pane(
                rpane,
                rrect,
                is_split && active_right,
                &app.settings,
                &theme,
                now_unix,
                &dir_sizes,
                app.mouse_x,
                app.mouse_y,
            );
            self.fill_rect(RectF { x: rrect.x, y: rrect.y, w: 1.0, h: rrect.h }, theme.border);
        }

        if let Some(ds) = app.drag_select {
            if ds.active {
                let r = ds.rect();
                self.fill_round(r, 3.0, rgba(0x35, 0x84, 0xe4, 0.16));
                self.stroke_round(r, 3.0, theme.accent);
            }
        }

        app.sha_btn_rect = None;
        if let Some(ir) = layout.info_rect {
            self.draw_info_panel(app, ir, &theme, &dir_sizes);
        }
        if let Some(fr) = layout.filter_rect {
            self.draw_filter_bar(app, fr, &theme);
        }
        if let Some(tr) = layout.term_rect {
            self.draw_terminal(app, tr, &theme);
        }
        self.draw_status_bar(app, layout.status_rect, &theme);

        unsafe {
            let _ = self.rt.EndDraw(None, None);
        }
    }

    fn draw_sidebar(&self, app: &mut AppState, layout: &Layout, t: &Theme) {
        let sr = layout.sidebar_rect;
        self.fill_rect(sr, t.sidebar_bg);
        self.fill_rect(RectF { x: sr.w - 1.0, y: 0.0, w: 1.0, h: sr.h }, t.border);

        self.draw_text("Files", RectF { x: 16.0, y: 0.0, w: sr.w - 60.0, h: 46.0 }, &self.font_semi, t.text, Align::Left);
        self.draw_vec_button(layout.btn_new_tab, VecIcon::Plus, false, app.mouse_x, app.mouse_y, t);

        app.sidebar_items.clear();
        let mut y = 48.0;
        let row_w = sr.w - 16.0;

        self.draw_text("PLACES", RectF { x: 16.0, y, w: row_w, h: 20.0 }, &self.font_section, t.dim, Align::Left);
        y += 22.0;

        for (name, path) in &app.places {
            let icon = match name.as_str() {
                "Home" => VecIcon::Home,
                "Desktop" => VecIcon::Desktop,
                "Documents" => VecIcon::Docs,
                "Downloads" => VecIcon::Downloads,
                "Pictures" => VecIcon::Pictures,
                "Music" => VecIcon::Music,
                "Videos" => VecIcon::Videos,
                _ => VecIcon::Docs,
            };
            let rect = RectF { x: 8.0, y, w: row_w, h: SIDEBAR_ROW_H };
            let active = app.tab().active().dir == *path;
            let hovered = rect.contains(app.mouse_x, app.mouse_y);
            if active {
                self.fill_round(rect, 7.0, t.accent_soft);
            } else if hovered {
                self.fill_round(rect, 7.0, t.hover);
            }
            self.draw_vec_icon(icon, 25.0, y + SIDEBAR_ROW_H * 0.5, if active { t.accent } else { t.dim });
            self.draw_text(
                name,
                RectF { x: 42.0, y, w: (row_w - 38.0).max(20.0), h: SIDEBAR_ROW_H },
                if active { &self.font_semi } else { &self.font_ui },
                t.text,
                Align::Left,
            );
            app.sidebar_items.push(SidebarItem { label: name.clone(), path: path.clone(), section: 0, rect });
            y += SIDEBAR_ROW_H + 2.0;
        }

        y += 10.0;
        self.draw_text("PINNED", RectF { x: 16.0, y, w: row_w, h: 20.0 }, &self.font_section, t.dim, Align::Left);
        y += 22.0;

        if app.settings.pinned.is_empty() {
            self.draw_text("Right-click any item to pin", RectF { x: 16.0, y, w: row_w - 12.0, h: 22.0 }, &self.font_small, t.dim, Align::Left);
            y += 24.0;
        } else {
            for item in &app.settings.pinned {
                let path = PathBuf::from(item);
                let label = path.file_name().and_then(|n| n.to_str()).unwrap_or(item).to_string();
                let rect = RectF { x: 8.0, y, w: row_w, h: SIDEBAR_ROW_H };
                if rect.contains(app.mouse_x, app.mouse_y) {
                    self.fill_round(rect, 7.0, t.hover);
                }
                self.draw_vec_icon(VecIcon::Pin, 25.0, y + SIDEBAR_ROW_H * 0.5, t.accent);
                self.draw_text(&label, RectF { x: 42.0, y, w: (row_w - 38.0).max(20.0), h: SIDEBAR_ROW_H }, &self.font_ui, t.text, Align::Left);
                app.sidebar_items.push(SidebarItem { label, path, section: 1, rect });
                y += SIDEBAR_ROW_H + 2.0;
            }
        }

        y += 10.0;
        self.draw_text("DRIVES", RectF { x: 16.0, y, w: row_w, h: 20.0 }, &self.font_section, t.dim, Align::Left);
        y += 22.0;

        for drv in &app.drives {
            let letter = drv.to_string_lossy().trim_end_matches('\\').to_string();
            let label = if letter.eq_ignore_ascii_case("C:") {
                "Local Disk (C:)".to_string()
            } else {
                format!("Volume ({letter})")
            };
            let rect = RectF { x: 8.0, y, w: row_w, h: SIDEBAR_ROW_H };
            let active = app.tab().active().dir == *drv;
            if active {
                self.fill_round(rect, 7.0, t.accent_soft);
            } else if rect.contains(app.mouse_x, app.mouse_y) {
                self.fill_round(rect, 7.0, t.hover);
            }
            self.draw_vec_icon(VecIcon::Drive, 25.0, y + SIDEBAR_ROW_H * 0.5, if active { t.accent } else { t.dim });
            self.draw_text(&label, RectF { x: 42.0, y, w: (row_w - 38.0).max(20.0), h: SIDEBAR_ROW_H }, &self.font_ui, t.text, Align::Left);
            app.sidebar_items.push(SidebarItem { label, path: drv.clone(), section: 2, rect });
            y += SIDEBAR_ROW_H + 2.0;
        }
    }

    fn draw_header(&self, app: &mut AppState, layout: &Layout, t: &Theme) {
        self.fill_rect(layout.header_rect, t.header_bg);
        self.fill_rect(RectF { x: layout.header_rect.x, y: layout.header_rect.h - 1.0, w: layout.header_rect.w, h: 1.0 }, t.border);

        let mx = app.mouse_x;
        let my = app.mouse_y;

        self.draw_vec_button(layout.btn_back, VecIcon::Back, false, mx, my, t);
        self.draw_vec_button(layout.btn_fwd, VecIcon::Forward, false, mx, my, t);
        self.draw_vec_button(layout.btn_up, VecIcon::Up, false, mx, my, t);

        let pr = layout.path_rect;
        if app.focus == FocusArea::PathBar {
            self.fill_round(pr, 8.0, t.view_bg);
            self.stroke_round(pr, 8.0, t.accent);
            let txt = format!("{}|", app.path_input);
            self.draw_text(&txt, RectF { x: pr.x + 12.0, y: pr.y, w: pr.w - 24.0, h: pr.h }, &self.font_ui, t.text, Align::Left);
            app.breadcrumbs.clear();
        } else {
            self.fill_round(pr, 8.0, t.pill_bg);
            app.breadcrumbs.clear();
            let dir = app.tab().active().dir.clone();
            let mut accum = PathBuf::new();
            let mut parts: Vec<(String, PathBuf)> = Vec::new();
            for comp in dir.components() {
                accum.push(comp.as_os_str());
                let raw = comp.as_os_str().to_string_lossy().to_string();
                let label = raw.trim_end_matches('\\').to_string();
                if !label.is_empty() {
                    parts.push((label, accum.clone()));
                }
            }
            let total_parts = parts.len();
            let start_idx = total_parts.saturating_sub(5);
            let mut cx = pr.x + 8.0;
            let max_x = pr.x + pr.w - 10.0;
            for (idx, (label, path)) in parts.into_iter().enumerate().skip(start_idx) {
                if idx > start_idx {
                    if cx + 14.0 > max_x {
                        break;
                    }
                    self.draw_vec_icon(VecIcon::Chevron, cx + 5.0, pr.y + pr.h * 0.5, t.dim);
                    cx += 13.0;
                }
                let seg_w = ((label.chars().count() as f32 * 8.8) + 22.0).clamp(36.0, 210.0);
                if cx + seg_w > max_x {
                    break;
                }
                let seg_rect = RectF { x: cx, y: pr.y + 3.0, w: seg_w, h: pr.h - 6.0 };
                let is_last = idx + 1 == total_parts;
                if seg_rect.contains(mx, my) {
                    self.fill_round(seg_rect, 6.0, t.hover_strong);
                }
                self.draw_text(
                    &label,
                    RectF { x: seg_rect.x + 8.0, y: seg_rect.y, w: seg_rect.w - 16.0, h: seg_rect.h },
                    if is_last { &self.font_semi } else { &self.font_ui },
                    if is_last { t.text } else { t.dim },
                    Align::Left,
                );
                app.breadcrumbs.push(BreadcrumbCrumb { label, path, rect: seg_rect });
                cx += seg_w + 2.0;
            }
        }

        self.draw_vec_button(layout.btn_filter, VecIcon::Search, app.filter_open, mx, my, t);
        self.draw_vec_button(layout.btn_term, VecIcon::Terminal, app.term_open, mx, my, t);
        self.draw_vec_button(layout.btn_split, VecIcon::Split, app.tab().right.is_some(), mx, my, t);
        self.draw_vec_button(layout.btn_info, VecIcon::Info, app.info_open, mx, my, t);
        self.draw_vec_button(layout.btn_theme, if app.settings.dark_mode { VecIcon::Sun } else { VecIcon::Moon }, false, mx, my, t);
        self.draw_vec_button(
            layout.btn_view,
            match app.settings.view_mode {
                ViewMode::List => VecIcon::Grid,
                ViewMode::Grid => VecIcon::List,
            },
            false,
            mx,
            my,
            t,
        );

        // Subtle separator before merged Libadwaita window controls
        self.fill_rect(
            RectF { x: layout.btn_min.x - 9.0, y: 12.0, w: 1.0, h: 22.0 },
            t.border,
        );
        self.draw_win_button(layout.btn_min, VecIcon::WinMin, false, mx, my, t);
        self.draw_win_button(layout.btn_max, VecIcon::WinMax, false, mx, my, t);
        self.draw_win_button(layout.btn_close, VecIcon::WinClose, true, mx, my, t);
    }

    fn draw_tabbar(&self, app: &AppState, layout: &Layout, t: &Theme) {
        if layout.tabbar_rect.h <= 0.0 {
            return;
        }
        self.fill_rect(layout.tabbar_rect, t.sidebar_bg);
        self.fill_rect(RectF { x: layout.tabbar_rect.x, y: layout.tabbar_rect.y + layout.tabbar_rect.h - 1.0, w: layout.tabbar_rect.w, h: 1.0 }, t.border);
        let n = app.tabs.len().max(1) as f32;
        let tw = (layout.tabbar_rect.w / n).min(210.0);
        for (i, tab) in app.tabs.iter().enumerate() {
            let r = RectF { x: layout.tabbar_rect.x + i as f32 * tw + 4.0, y: layout.tabbar_rect.y + 3.0, w: tw - 8.0, h: layout.tabbar_rect.h - 6.0 };
            if i == app.active_tab {
                self.fill_round(r, 6.0, t.pill_bg);
            } else if r.contains(app.mouse_x, app.mouse_y) {
                self.fill_round(r, 6.0, t.hover);
            }
            self.draw_text(
                &tab.title(),
                RectF { x: r.x + 10.0, y: r.y, w: r.w - 20.0, h: r.h },
                if i == app.active_tab { &self.font_semi } else { &self.font_small },
                if i == app.active_tab { t.text } else { t.dim },
                Align::Center,
            );
        }
    }

    fn draw_pane(
        &self,
        pane: &PaneState,
        rect: RectF,
        show_active_bar: bool,
        settings: &crate::settings::AppSettings,
        t: &Theme,
        now_unix: u64,
        dir_sizes: &HashMap<PathBuf, u64>,
        mx: f32,
        my: f32,
    ) {
        if show_active_bar {
            self.fill_rect(RectF { x: rect.x, y: rect.y, w: rect.w, h: 2.0 }, t.accent);
        }

        if let Some(err) = pane.error.as_ref() {
            self.draw_text(err, RectF { x: rect.x + 18.0, y: rect.y + 18.0, w: rect.w - 36.0, h: 24.0 }, &self.font_ui, t.dim, Align::Left);
            return;
        }

        let clip = D2D_RECT_F {
            left: rect.x,
            top: rect.y + if show_active_bar { 2.0 } else { 0.0 },
            right: rect.x + rect.w,
            bottom: rect.y + rect.h,
        };
        unsafe {
            self.rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
        }

        match pane.effective_mode(settings) {
            ViewMode::List => self.draw_list_view(pane, rect, settings, t, now_unix, dir_sizes, mx, my),
            ViewMode::Grid => self.draw_grid_view(pane, rect, settings.icon_size, t, mx, my),
        }

        let max_s = pane.max_scroll(rect, settings);
        if max_s > 0.0 {
            let track_top = rect.y + if pane.effective_mode(settings) == ViewMode::List { LIST_HEADER_H + 4.0 } else { 6.0 };
            let track_h = (rect.y + rect.h - track_top - 6.0).max(20.0);
            let total_h = pane.total_content_height(rect, settings).max(1.0);
            let thumb_h = ((track_h / total_h) * track_h).clamp(28.0, track_h);
            let ratio = (pane.scroll_y / max_s).clamp(0.0, 1.0);
            let thumb_y = track_top + ratio * (track_h - thumb_h);
            let thumb_rect = RectF { x: rect.x + rect.w - 9.0, y: thumb_y, w: 5.0, h: thumb_h };
            let hit = RectF { x: rect.x + rect.w - 14.0, y: track_top, w: 14.0, h: track_h };
            self.fill_round(thumb_rect, 2.5, if hit.contains(mx, my) { t.scroll_hover } else { t.scroll_thumb });
        }

        unsafe {
            self.rt.PopAxisAlignedClip();
        }
    }

    fn draw_list_view(
        &self,
        pane: &PaneState,
        rect: RectF,
        settings: &crate::settings::AppSettings,
        t: &Theme,
        now_unix: u64,
        dir_sizes: &HashMap<PathBuf, u64>,
        mx: f32,
        my: f32,
    ) {
        let hy = rect.y + 1.0;
        self.fill_rect(RectF { x: rect.x, y: hy, w: rect.w, h: LIST_HEADER_H }, t.view_bg);
        self.fill_rect(RectF { x: rect.x, y: hy + LIST_HEADER_H - 1.0, w: rect.w, h: 1.0 }, t.border);

        // Adaptive column visibility so narrow Split-View panes NEVER overlap!
        let show_size = rect.w >= 260.0;
        let show_date = rect.w >= 390.0;
        let show_age = rect.w >= 470.0;
        let show_time = rect.w >= 540.0;
        let show_type = rect.w >= 620.0;

        let mut cursor_x = rect.x + rect.w - 16.0;
        let col_gap = 10.0;

        let size_col = if show_size {
            let w = 80.0;
            cursor_x -= w;
            let x = cursor_x;
            cursor_x -= col_gap;
            Some((x, w))
        } else {
            None
        };
        let time_col = if show_time {
            let w = 46.0;
            cursor_x -= w;
            let x = cursor_x;
            cursor_x -= col_gap;
            Some((x, w))
        } else {
            None
        };
        let date_col = if show_date {
            let w = 82.0;
            cursor_x -= w;
            let x = cursor_x;
            cursor_x -= col_gap;
            Some((x, w))
        } else {
            None
        };
        let age_col = if show_age {
            let w = 54.0;
            cursor_x -= w;
            let x = cursor_x;
            cursor_x -= col_gap;
            Some((x, w))
        } else {
            None
        };
        let type_col = if show_type {
            let w = 52.0;
            cursor_x -= w;
            let x = cursor_x;
            cursor_x -= col_gap;
            Some((x, w))
        } else {
            None
        };

        let name_x = rect.x + 42.0;
        let name_w = (cursor_x - name_x).max(60.0);

        let arrow = if settings.sort_ascending { " ^" } else { " v" };
        let name_hdr = if settings.sort_by == SortField::Name { format!("Name{arrow}") } else { "Name".to_string() };
        let date_hdr = if settings.sort_by == SortField::Modified { format!("Modified{arrow}") } else { "Modified".to_string() };
        let size_hdr = if settings.sort_by == SortField::Size { format!("Size{arrow}") } else { "Size".to_string() };

        self.draw_text(&name_hdr, RectF { x: rect.x + 14.0, y: hy, w: name_w, h: LIST_HEADER_H }, &self.font_section, t.dim, Align::Left);
        if let Some((x, w)) = type_col {
            self.draw_text("Type", RectF { x, y: hy, w, h: LIST_HEADER_H }, &self.font_section, t.dim, Align::Center);
        }
        if let Some((x, w)) = age_col {
            self.draw_text("Age", RectF { x, y: hy, w, h: LIST_HEADER_H }, &self.font_section, t.dim, Align::Center);
        }
        if let Some((x, w)) = date_col {
            let hdr_w = w + time_col.map(|(_, tw)| tw + col_gap).unwrap_or(0.0);
            self.draw_text(&date_hdr, RectF { x, y: hy, w: hdr_w, h: LIST_HEADER_H }, &self.font_section, t.dim, Align::Left);
        }
        if let Some((x, w)) = size_col {
            self.draw_text(&size_hdr, RectF { x, y: hy, w, h: LIST_HEADER_H }, &self.font_section, t.dim, Align::Right);
        }

        let list_top = hy + LIST_HEADER_H;
        let visible_h = (rect.h - LIST_HEADER_H - 2.0).max(0.0);
        let first = (pane.scroll_y / ROW_H).floor().max(0.0) as usize;
        let count = ((visible_h / ROW_H).ceil() as usize) + 2;
        let end = (first + count).min(pane.filtered.len());

        let rows_clip = D2D_RECT_F {
            left: rect.x,
            top: list_top,
            right: rect.x + rect.w,
            bottom: rect.y + rect.h,
        };
        unsafe {
            self.rt.PushAxisAlignedClip(&rows_clip, D2D1_ANTIALIAS_MODE_ALIASED);
        }

        for f_idx in first..end {
            let entry = &pane.entries[pane.filtered[f_idx]];
            let ry = list_top + f_idx as f32 * ROW_H - pane.scroll_y;
            let row_rect = RectF { x: rect.x, y: ry, w: rect.w - 12.0, h: ROW_H };

            let is_sel = pane.is_selected(f_idx);
            let is_hov = row_rect.contains(mx, my);
            if is_sel {
                self.fill_rect(row_rect, t.accent_soft);
            } else if is_hov {
                self.fill_rect(row_rect, t.hover);
            } else if f_idx % 2 == 1 {
                self.fill_rect(row_rect, t.zebra_bg);
            }

            let ix = rect.x + 14.0;
            if entry.is_dir {
                self.draw_folder_icon(ix, ry + 7.5, 18.0, 15.0, t);
            } else {
                self.draw_file_icon(ix + 1.0, ry + 6.0, 14.0, 18.0, file_accent_color(entry.badge()));
            }

            self.draw_text(&entry.name, RectF { x: name_x, y: ry, w: name_w, h: ROW_H }, &self.font_ui, t.text, Align::Left);

            if let Some((x, w)) = type_col {
                self.draw_text(&entry.formatted_type(), RectF { x, y: ry, w, h: ROW_H }, &self.font_small, t.dim, Align::Center);
            }
            if let Some((x, w)) = age_col {
                let (age_lbl, bucket) = entry.formatted_age(now_unix);
                let b_idx = (bucket as usize).min(4);
                let pill = RectF { x: x + 2.0, y: ry + 4.0, w: w - 4.0, h: ROW_H - 8.0 };
                self.fill_round(pill, 4.0, t.age_bg[b_idx]);
                self.draw_text(&age_lbl, pill, &self.font_small, t.age_fg[b_idx], Align::Center);
            }
            let (date_str, time_str) = entry.formatted_date_time();
            if let Some((x, w)) = date_col {
                self.draw_text(&date_str, RectF { x, y: ry, w, h: ROW_H }, &self.font_small, t.text, Align::Left);
            }
            if let Some((x, w)) = time_col {
                self.draw_text(&time_str, RectF { x, y: ry, w, h: ROW_H }, &self.font_small, t.dim, Align::Left);
            }
            if let Some((x, w)) = size_col {
                let dir_sz = if entry.is_dir { dir_sizes.get(&entry.path).copied() } else { None };
                self.draw_text(&entry.formatted_size(dir_sz), RectF { x, y: ry, w, h: ROW_H }, &self.font_small, t.text, Align::Right);
            }
        }

        unsafe {
            self.rt.PopAxisAlignedClip();
        }
    }

    fn draw_grid_view(&self, pane: &PaneState, rect: RectF, icon_size: f32, t: &Theme, mx: f32, my: f32) {
        let cell_w = icon_size + 52.0;
        let cell_h = icon_size + 46.0;
        let cols = ((rect.w - 24.0) / cell_w).floor().max(1.0) as usize;
        let first_row = (pane.scroll_y / cell_h).floor().max(0.0) as usize;
        let vis_rows = ((rect.h / cell_h).ceil() as usize) + 2;
        let start = first_row * cols;
        let end = ((first_row + vis_rows) * cols).min(pane.filtered.len());

        for f_idx in start..end {
            let entry = &pane.entries[pane.filtered[f_idx]];
            let col = f_idx % cols;
            let row = f_idx / cols;
            let cx = rect.x + 10.0 + col as f32 * cell_w;
            let cy = rect.y + 10.0 + row as f32 * cell_h - pane.scroll_y;
            let cell = RectF { x: cx, y: cy, w: cell_w - 8.0, h: cell_h - 8.0 };

            if pane.is_selected(f_idx) {
                self.fill_round(cell, 10.0, t.accent_soft);
            } else if cell.contains(mx, my) {
                self.fill_round(cell, 10.0, t.hover);
            }

            let ix = cell.x + (cell.w - icon_size) * 0.5;
            let iy = cell.y + 8.0;
            if entry.is_dir {
                self.draw_folder_icon(ix, iy + icon_size * 0.1, icon_size, icon_size * 0.8, t);
            } else {
                let fw = icon_size * 0.74;
                self.draw_file_icon(ix + (icon_size - fw) * 0.5, iy + 2.0, fw, icon_size - 4.0, file_accent_color(entry.badge()));
            }

            self.draw_text(
                &entry.name,
                RectF { x: cell.x + 6.0, y: iy + icon_size + 4.0, w: cell.w - 12.0, h: 24.0 },
                &self.font_small,
                t.text,
                Align::Center,
            );
        }
    }

    fn draw_folder_icon(&self, x: f32, y: f32, w: f32, h: f32, t: &Theme) {
        let tab_w = w * 0.44;
        let tab_h = h * 0.24;
        let r = (h * 0.14).max(2.0);
        self.fill_round(RectF { x, y, w: tab_w, h: tab_h + r }, r, t.folder_back);
        self.fill_round(RectF { x, y: y + tab_h * 0.65, w, h: h - tab_h * 0.65 }, r, t.folder_back);
        let front_y = y + h * 0.26;
        self.fill_round(RectF { x, y: front_y, w, h: h - h * 0.26 }, r, t.folder_front);
        self.fill_rect(RectF { x: x + r, y: front_y, w: (w - r * 2.0).max(2.0), h: 1.0 }, t.folder_hi);
    }

    fn draw_file_icon(&self, x: f32, y: f32, w: f32, h: f32, color: D2D1_COLOR_F) {
        let r = (w * 0.15).max(1.8);
        self.fill_round(RectF { x, y, w, h }, r, D2D1_COLOR_F { r: color.r, g: color.g, b: color.b, a: 0.18 });
        self.stroke_round(RectF { x, y, w, h }, r, color);
        let lx = x + w * 0.22;
        let lw = w * 0.56;
        self.line(lx, y + h * 0.40, lx + lw, y + h * 0.40, color, 1.2);
        self.line(lx, y + h * 0.62, lx + lw * 0.72, y + h * 0.62, color, 1.2);
    }

    fn draw_info_panel(
        &self,
        app: &mut AppState,
        rect: RectF,
        t: &Theme,
        dir_sizes: &HashMap<PathBuf, u64>,
    ) {
        self.fill_rect(rect, t.sidebar_bg);
        self.fill_rect(RectF { x: rect.x, y: rect.y, w: 1.0, h: rect.h }, t.border);

        let x = rect.x + 16.0;
        let w = (rect.w - 32.0).max(40.0);
        let mut y = rect.y + 16.0;

        self.draw_text("PROPERTIES", RectF { x, y, w, h: 20.0 }, &self.font_section, t.dim, Align::Left);
        y += 28.0;

        if let Some(entry) = app.tab().active().selected_entry().cloned() {
            if entry.is_dir {
                self.draw_folder_icon(x, y, 44.0, 36.0, t);
            } else {
                self.draw_file_icon(x, y, 30.0, 38.0, file_accent_color(entry.badge()));
            }
            y += 48.0;
            self.draw_text(&entry.name, RectF { x, y, w, h: 24.0 }, &self.font_semi, t.text, Align::Left);
            y += 26.0;
            self.draw_text(&format!("Type: {}", entry.formatted_type()), RectF { x, y, w, h: 20.0 }, &self.font_small, t.dim, Align::Left);
            y += 20.0;
            let dsz = if entry.is_dir { dir_sizes.get(&entry.path).copied() } else { None };
            self.draw_text(&format!("Size: {}", entry.formatted_size(dsz)), RectF { x, y, w, h: 20.0 }, &self.font_small, t.dim, Align::Left);
            y += 20.0;
            self.draw_text(&format!("Modified: {}", entry.formatted_modified()), RectF { x, y, w, h: 20.0 }, &self.font_small, t.dim, Align::Left);
            y += 20.0;
            self.draw_text(&format!("Attributes: {}", entry.attributes_label()), RectF { x, y, w, h: 20.0 }, &self.font_small, t.dim, Align::Left);
            y += 24.0;

            if !app.info_snippet.is_empty() {
                for line in app.info_snippet.lines().take(4) {
                    self.draw_text(line, RectF { x, y, w, h: 16.0 }, &self.font_mono, t.text, Align::Left);
                    y += 16.0;
                }
                y += 10.0;
            }

            // Dynamic non-overlapping button position!
            let btn = RectF { x, y, w, h: 32.0 };
            app.sha_btn_rect = Some(btn);
            let hov = btn.contains(app.mouse_x, app.mouse_y);
            self.fill_round(btn, 16.0, if hov { t.hover_strong } else { t.pill_bg });
            self.draw_text("Calculate SHA-256", btn, &self.font_semi, t.text, Align::Center);
            if !app.sha_display.is_empty() {
                self.draw_text(&app.sha_display, RectF { x, y: btn.y + 38.0, w, h: 22.0 }, &self.font_mono, t.accent, Align::Left);
            }
        } else {
            self.draw_text("Select an item to inspect", RectF { x, y, w, h: 22.0 }, &self.font_small, t.dim, Align::Left);
        }
    }

    fn draw_filter_bar(&self, app: &AppState, rect: RectF, t: &Theme) {
        self.fill_rect(rect, t.header_bg);
        self.fill_rect(RectF { x: rect.x, y: rect.y, w: rect.w, h: 1.0 }, t.border);
        let pill = RectF { x: rect.x + 12.0, y: rect.y + 5.0, w: rect.w - 24.0, h: rect.h - 10.0 };
        self.fill_round(pill, 8.0, t.view_bg);
        if app.focus == FocusArea::FilterBar {
            self.stroke_round(pill, 8.0, t.accent);
        }
        self.draw_vec_icon(VecIcon::Search, pill.x + 16.0, pill.y + pill.h * 0.5, t.dim);
        let text = if app.filter_query.is_empty() {
            "Filter current folder… (Esc to close)".to_string()
        } else {
            format!("{}|", app.filter_query)
        };
        self.draw_text(
            &text,
            RectF { x: pill.x + 32.0, y: pill.y, w: pill.w - 42.0, h: pill.h },
            &self.font_ui,
            if app.filter_query.is_empty() { t.dim } else { t.text },
            Align::Left,
        );
    }

    fn draw_terminal(&self, app: &AppState, rect: RectF, t: &Theme) {
        self.fill_rect(rect, C_TERM_BG);
        self.fill_rect(RectF { x: rect.x, y: rect.y, w: rect.w, h: 2.0 }, if app.focus == FocusArea::Terminal { t.accent } else { t.border });
        self.draw_text("Terminal (ConPTY  •  F4 to hide, Tab captured)", RectF { x: rect.x + 12.0, y: rect.y + 2.0, w: rect.w - 24.0, h: 22.0 }, &self.font_small, rgb(0x9a, 0x99, 0x96), Align::Left);

        let Some(term) = app.terminal.as_ref() else {
            return;
        };
        let Ok(parser) = term.parser.lock() else {
            return;
        };
        let screen = parser.screen();
        let (rows, cols) = screen.size();
        let mut y = rect.y + 26.0;
        let line_h = 16.0;

        for r in 0..rows {
            if y + line_h > rect.y + rect.h {
                break;
            }
            let mut line = String::with_capacity(cols as usize);
            for c in 0..cols {
                if let Some(cell) = screen.cell(r, c) {
                    let s = cell.contents();
                    if s.is_empty() {
                        line.push(' ');
                    } else {
                        line.push_str(&s);
                    }
                }
            }
            let trimmed = line.trim_end();
            if !trimmed.is_empty() {
                self.draw_text(trimmed, RectF { x: rect.x + 10.0, y, w: rect.w - 20.0, h: line_h }, &self.font_mono, C_TERM_TEXT, Align::Left);
            }
            y += line_h;
        }

        if app.focus == FocusArea::Terminal {
            let (cr, cc) = screen.cursor_position();
            let cx = rect.x + 10.0 + cc as f32 * 7.6;
            let cy = rect.y + 26.0 + cr as f32 * line_h;
            if cy + line_h <= rect.y + rect.h {
                self.fill_rect(RectF { x: cx, y: cy, w: 7.5, h: line_h }, rgba(0x35, 0x84, 0xe4, 0.72));
            }
        }
    }

    fn draw_status_bar(&self, app: &AppState, rect: RectF, t: &Theme) {
        self.fill_rect(rect, t.header_bg);
        self.fill_rect(RectF { x: rect.x, y: rect.y, w: rect.w, h: 1.0 }, t.border);
        let pane = app.tab().active();
        let sel_count = pane.selected_set.len();
        let mut msg = if sel_count > 1 {
            format!("{} items  •  {} selected", pane.filtered.len(), sel_count)
        } else {
            format!("{} items", pane.filtered.len())
        };
        if !app.typeahead.is_empty() {
            msg.push_str(&format!("  •  Jump: “{}”", app.typeahead));
        }
        if pane.auto_list {
            msg.push_str(&format!("  •  Auto List (>{})", app.settings.auto_list_threshold));
        }
        if let Some(toast) = app.toast.as_ref() {
            msg.push_str(&format!("  •  {toast}"));
        }
        self.draw_text(&msg, RectF { x: rect.x + 14.0, y: rect.y, w: rect.w - 28.0, h: rect.h }, &self.font_small, t.dim, Align::Left);
    }

    fn draw_win_button(&self, rect: RectF, icon: VecIcon, is_close: bool, mx: f32, my: f32, t: &Theme) {
        let hov = rect.contains(mx, my);
        let bg = if hov && is_close {
            rgb(0xe0, 0x1b, 0x24)
        } else if hov {
            t.hover_strong
        } else {
            t.pill_bg
        };
        let fg = if hov && is_close {
            rgb(0xff, 0xff, 0xff)
        } else {
            t.text
        };
        self.fill_round(rect, rect.w * 0.5, bg);
        self.draw_vec_icon(icon, rect.x + rect.w * 0.5, rect.y + rect.h * 0.5, fg);
    }

    fn draw_vec_button(&self, rect: RectF, icon: VecIcon, active: bool, mx: f32, my: f32, t: &Theme) {
        if active {
            self.fill_round(rect, 7.0, t.accent_pill);
        } else if rect.contains(mx, my) {
            self.fill_round(rect, 7.0, t.hover_strong);
        }
        self.draw_vec_icon(
            icon,
            rect.x + rect.w * 0.5,
            rect.y + rect.h * 0.5,
            if active { t.accent } else { t.text },
        );
    }

    fn draw_vec_icon(&self, icon: VecIcon, cx: f32, cy: f32, color: D2D1_COLOR_F) {
        let s = 1.5;
        match icon {
            VecIcon::Plus => {
                self.line(cx - 5.0, cy, cx + 5.0, cy, color, s);
                self.line(cx, cy - 5.0, cx, cy + 5.0, color, s);
            }
            VecIcon::Back => {
                self.line(cx - 5.0, cy, cx + 5.0, cy, color, s);
                self.line(cx - 5.0, cy, cx - 1.0, cy - 4.0, color, s);
                self.line(cx - 5.0, cy, cx - 1.0, cy + 4.0, color, s);
            }
            VecIcon::Forward => {
                self.line(cx - 5.0, cy, cx + 5.0, cy, color, s);
                self.line(cx + 5.0, cy, cx + 1.0, cy - 4.0, color, s);
                self.line(cx + 5.0, cy, cx + 1.0, cy + 4.0, color, s);
            }
            VecIcon::Up => {
                self.line(cx, cy - 5.0, cx, cy + 5.0, color, s);
                self.line(cx, cy - 5.0, cx - 4.0, cy - 1.0, color, s);
                self.line(cx, cy - 5.0, cx + 4.0, cy - 1.0, color, s);
            }
            VecIcon::Chevron => {
                self.line(cx - 2.0, cy - 3.5, cx + 2.0, cy, color, 1.3);
                self.line(cx + 2.0, cy, cx - 2.0, cy + 3.5, color, 1.3);
            }
            VecIcon::Search => {
                self.circle(cx - 1.5, cy - 1.5, 4.2, color, s);
                self.line(cx + 1.8, cy + 1.8, cx + 5.5, cy + 5.5, color, s);
            }
            VecIcon::Terminal => {
                self.stroke_round(RectF { x: cx - 6.5, y: cy - 5.0, w: 13.0, h: 10.0 }, 2.0, color);
                self.line(cx - 4.0, cy - 2.0, cx - 1.5, cy, color, 1.3);
                self.line(cx - 1.5, cy, cx - 4.0, cy + 2.0, color, 1.3);
                self.line(cx, cy + 2.0, cx + 3.5, cy + 2.0, color, 1.3);
            }
            VecIcon::Split => {
                self.stroke_round(RectF { x: cx - 6.5, y: cy - 5.0, w: 13.0, h: 10.0 }, 2.0, color);
                self.line(cx, cy - 5.0, cx, cy + 5.0, color, 1.3);
            }
            VecIcon::Info => {
                self.circle(cx, cy, 6.0, color, 1.3);
                self.line(cx, cy - 1.0, cx, cy + 3.5, color, 1.5);
                self.fill_rect(RectF { x: cx - 0.8, y: cy - 3.5, w: 1.6, h: 1.6 }, color);
            }
            VecIcon::Sun => {
                self.circle(cx, cy, 3.2, color, 1.4);
                for (dx, dy) in [(0.0, -6.0), (0.0, 6.0), (-6.0, 0.0), (6.0, 0.0), (-4.2, -4.2), (4.2, 4.2), (-4.2, 4.2), (4.2, -4.2)] {
                    self.line(cx + dx * 0.72, cy + dy * 0.72, cx + dx, cy + dy, color, 1.3);
                }
            }
            VecIcon::Moon => {
                self.circle(cx, cy, 5.2, color, 1.4);
                self.line(cx + 1.0, cy - 4.0, cx - 2.0, cy + 4.0, color, 1.2);
            }
            VecIcon::Grid => {
                for (ox, oy) in [(-4.8, -4.8), (1.0, -4.8), (-4.8, 1.0), (1.0, 1.0)] {
                    self.stroke_round(RectF { x: cx + ox, y: cy + oy, w: 4.0, h: 4.0 }, 1.0, color);
                }
            }
            VecIcon::List => {
                for oy in [-4.0, 0.0, 4.0] {
                    self.line(cx - 5.5, cy + oy, cx + 5.5, cy + oy, color, s);
                }
            }
            VecIcon::Home => {
                self.line(cx - 6.0, cy - 0.5, cx, cy - 5.5, color, 1.4);
                self.line(cx, cy - 5.5, cx + 6.0, cy - 0.5, color, 1.4);
                self.stroke_round(RectF { x: cx - 4.2, y: cy - 1.0, w: 8.4, h: 6.5 }, 1.0, color);
            }
            VecIcon::Desktop => {
                self.stroke_round(RectF { x: cx - 6.0, y: cy - 5.0, w: 12.0, h: 8.0 }, 1.5, color);
                self.line(cx - 3.0, cy + 5.0, cx + 3.0, cy + 5.0, color, 1.4);
                self.line(cx, cy + 3.0, cx, cy + 5.0, color, 1.4);
            }
            VecIcon::Docs => {
                self.stroke_round(RectF { x: cx - 4.5, y: cy - 5.8, w: 9.0, h: 11.6 }, 1.5, color);
                self.line(cx - 2.3, cy - 1.5, cx + 2.3, cy - 1.5, color, 1.1);
                self.line(cx - 2.3, cy + 1.5, cx + 1.5, cy + 1.5, color, 1.1);
            }
            VecIcon::Downloads => {
                self.line(cx, cy - 5.5, cx, cy + 2.5, color, 1.4);
                self.line(cx - 3.2, cy - 0.5, cx, cy + 2.8, color, 1.4);
                self.line(cx + 3.2, cy - 0.5, cx, cy + 2.8, color, 1.4);
                self.line(cx - 5.0, cy + 5.0, cx + 5.0, cy + 5.0, color, 1.4);
            }
            VecIcon::Pictures => {
                self.stroke_round(RectF { x: cx - 6.0, y: cy - 4.8, w: 12.0, h: 9.6 }, 1.5, color);
                self.line(cx - 4.5, cy + 3.2, cx - 1.0, cy - 0.5, color, 1.2);
                self.line(cx - 1.0, cy - 0.5, cx + 1.5, cy + 2.0, color, 1.2);
                self.line(cx + 1.5, cy + 2.0, cx + 4.5, cy - 1.0, color, 1.2);
            }
            VecIcon::Music => {
                self.line(cx - 1.5, cy + 3.5, cx - 1.5, cy - 4.5, color, 1.4);
                self.line(cx - 1.5, cy - 4.5, cx + 4.5, cy - 5.5, color, 1.4);
                self.line(cx + 4.5, cy - 5.5, cx + 4.5, cy + 2.0, color, 1.4);
                self.circle(cx - 3.0, cy + 3.5, 1.8, color, 1.3);
                self.circle(cx + 3.0, cy + 2.0, 1.8, color, 1.3);
            }
            VecIcon::Videos => {
                self.stroke_round(RectF { x: cx - 6.0, y: cy - 4.8, w: 12.0, h: 9.6 }, 1.5, color);
                self.line(cx - 1.5, cy - 2.4, cx + 2.5, cy, color, 1.4);
                self.line(cx + 2.5, cy, cx - 1.5, cy + 2.4, color, 1.4);
                self.line(cx - 1.5, cy - 2.4, cx - 1.5, cy + 2.4, color, 1.4);
            }
            VecIcon::Pin => {
                self.circle(cx, cy - 2.0, 3.0, color, 1.4);
                self.line(cx, cy + 1.0, cx, cy + 6.0, color, 1.4);
            }
            VecIcon::Drive => {
                self.stroke_round(RectF { x: cx - 6.0, y: cy - 4.0, w: 12.0, h: 8.0 }, 2.0, color);
                self.line(cx - 6.0, cy + 1.0, cx + 6.0, cy + 1.0, color, 1.1);
                self.fill_rect(RectF { x: cx + 2.2, y: cy + 2.0, w: 2.0, h: 1.4 }, color);
            }
            VecIcon::WinMin => {
                self.line(cx - 4.5, cy, cx + 4.5, cy, color, 1.4);
            }
            VecIcon::WinMax => {
                self.stroke_round(RectF { x: cx - 4.2, y: cy - 4.2, w: 8.4, h: 8.4 }, 1.2, color);
            }
            VecIcon::WinClose => {
                self.line(cx - 4.0, cy - 4.0, cx + 4.0, cy + 4.0, color, 1.5);
                self.line(cx + 4.0, cy - 4.0, cx - 4.0, cy + 4.0, color, 1.5);
            }
        }
    }

    fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, color: D2D1_COLOR_F, width: f32) {
        unsafe {
            self.brush.SetColor(&color);
            self.rt.DrawLine(
                D2D_POINT_2F { x: x1, y: y1 },
                D2D_POINT_2F { x: x2, y: y2 },
                &self.brush,
                width,
                None,
            );
        }
    }

    fn circle(&self, cx: f32, cy: f32, r: f32, color: D2D1_COLOR_F, width: f32) {
        unsafe {
            self.brush.SetColor(&color);
            self.rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: r,
                    radiusY: r,
                },
                &self.brush,
                width,
                None,
            );
        }
    }

    fn fill_rect(&self, r: RectF, color: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&color);
            self.rt.FillRectangle(
                &D2D_RECT_F { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h },
                &self.brush,
            );
        }
    }

    fn fill_round(&self, r: RectF, rad: f32, color: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&color);
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h },
                    radiusX: rad,
                    radiusY: rad,
                },
                &self.brush,
            );
        }
    }

    fn stroke_round(&self, r: RectF, rad: f32, color: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&color);
            self.rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h },
                    radiusX: rad,
                    radiusY: rad,
                },
                &self.brush,
                1.3,
                None,
            );
        }
    }

    fn draw_text(&self, text: &str, r: RectF, fmt: &IDWriteTextFormat, color: D2D1_COLOR_F, align: Align) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let dwrite_align = match align {
            Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        };
        unsafe {
            let _ = fmt.SetTextAlignment(dwrite_align);
            self.brush.SetColor(&color);
            self.rt.DrawText(
                &wide,
                fmt,
                &D2D_RECT_F { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h },
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

fn file_accent_color(badge: &str) -> D2D1_COLOR_F {
    match badge {
        "IMG" => rgb(0x2e, 0xc2, 0x7e),
        "VID" => rgb(0x91, 0x41, 0xac),
        "AUD" => rgb(0xe6, 0x61, 0x00),
        "ZIP" => rgb(0xc6, 0x86, 0x00),
        "PDF" => rgb(0xe0, 0x1b, 0x24),
        "SRC" => rgb(0x35, 0x84, 0xe4),
        "EXE" => rgb(0x1c, 0x71, 0xd8),
        _ => rgb(0x77, 0x76, 0x7b),
    }
}
