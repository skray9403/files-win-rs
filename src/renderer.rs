use crate::app::{
    AppState, BreadcrumbCrumb, FocusArea, Layout, PaneState, RectF, SidebarItem, LIST_HEADER_H,
    ROW_H, SIDEBAR_ROW_H,
};
use crate::settings::{SortField, ViewMode};
use std::path::PathBuf;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_NO_WRAP,
};

// Authentic GNOME 48+ Libadwaita Dark palette
const C_VIEW_BG: D2D1_COLOR_F = rgb(0x1d, 0x1d, 0x20);
const C_SIDEBAR_BG: D2D1_COLOR_F = rgb(0x24, 0x24, 0x28);
const C_HEADER_BG: D2D1_COLOR_F = rgb(0x24, 0x24, 0x28);
const C_PILL_BG: D2D1_COLOR_F = rgb(0x30, 0x30, 0x36);
const C_BORDER: D2D1_COLOR_F = rgb(0x33, 0x33, 0x3a);
const C_ACCENT: D2D1_COLOR_F = rgb(0x35, 0x84, 0xe4);
const C_ACCENT_SOFT: D2D1_COLOR_F = rgba(0x35, 0x84, 0xe4, 0.28);
const C_ACCENT_PILL: D2D1_COLOR_F = rgba(0x35, 0x84, 0xe4, 0.22);
const C_HOVER: D2D1_COLOR_F = rgba(0xff, 0xff, 0xff, 0.065);
const C_HOVER_STRONG: D2D1_COLOR_F = rgba(0xff, 0xff, 0xff, 0.11);
const C_TEXT: D2D1_COLOR_F = rgb(0xf2, 0xf2, 0xf5);
const C_DIM: D2D1_COLOR_F = rgb(0x9a, 0x99, 0x96);
const C_FOLDER_BACK: D2D1_COLOR_F = rgb(0x35, 0x84, 0xe4);
const C_FOLDER_FRONT: D2D1_COLOR_F = rgb(0x62, 0xa0, 0xea);
const C_FOLDER_HI: D2D1_COLOR_F = rgb(0x99, 0xc1, 0xf1);
const C_TERM_BG: D2D1_COLOR_F = rgb(0x16, 0x16, 0x1a);
const C_SCROLL_THUMB: D2D1_COLOR_F = rgba(0xff, 0xff, 0xff, 0.24);
const C_SCROLL_HOVER: D2D1_COLOR_F = rgba(0xff, 0xff, 0xff, 0.42);

// Windows 11 Segoe Fluent Icons codepoints (built into Windows 11, 0 KB overhead)
const IC_PLUS: &str = "\u{E710}";
const IC_BACK: &str = "\u{E72B}";
const IC_FWD: &str = "\u{E72A}";
const IC_UP: &str = "\u{E74A}";
const IC_SEARCH: &str = "\u{E721}";
const IC_TERM: &str = "\u{E756}";
const IC_SPLIT: &str = "\u{E8A0}";
const IC_INFO: &str = "\u{E946}";
const IC_GRID: &str = "\u{F0E2}";
const IC_LIST: &str = "\u{EA37}";
const IC_HOME: &str = "\u{E80F}";
const IC_DESKTOP: &str = "\u{E7F4}";
const IC_DOCS: &str = "\u{E8A5}";
const IC_DOWNLOADS: &str = "\u{E896}";
const IC_PICTURES: &str = "\u{E8B9}";
const IC_MUSIC: &str = "\u{EC4F}";
const IC_VIDEOS: &str = "\u{E714}";
const IC_PIN: &str = "\u{E718}";
const IC_DRIVE: &str = "\u{EDA2}";
const IC_CHEVRON: &str = "\u{E76C}";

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

pub struct D2DRenderer {
    _d2d: ID2D1Factory,
    rt: ID2D1HwndRenderTarget,
    _dwrite: IDWriteFactory,
    font_ui: IDWriteTextFormat,
    font_semi: IDWriteTextFormat,
    font_section: IDWriteTextFormat,
    font_small: IDWriteTextFormat,
    font_mono: IDWriteTextFormat,
    font_icon: IDWriteTextFormat,
    font_icon_sm: IDWriteTextFormat,
    font_icon_lg: IDWriteTextFormat,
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
                         weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT|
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
            }
            Ok(fmt)
        };

        let ui_family = w!("Segoe UI Variable Text");
        let font_ui = make_font(ui_family, 13.5, DWRITE_FONT_WEIGHT_NORMAL)
            .or_else(|_| make_font(w!("Segoe UI"), 13.5, DWRITE_FONT_WEIGHT_NORMAL))?;
        let font_semi = make_font(ui_family, 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)
            .or_else(|_| make_font(w!("Segoe UI"), 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD))?;
        let font_section = make_font(ui_family, 11.0, DWRITE_FONT_WEIGHT_BOLD)
            .or_else(|_| make_font(w!("Segoe UI"), 11.0, DWRITE_FONT_WEIGHT_BOLD))?;
        let font_small = make_font(ui_family, 12.0, DWRITE_FONT_WEIGHT_NORMAL)
            .or_else(|_| make_font(w!("Segoe UI"), 12.0, DWRITE_FONT_WEIGHT_NORMAL))?;
        let font_mono = make_font(w!("Cascadia Mono"), 12.5, DWRITE_FONT_WEIGHT_NORMAL)
            .or_else(|_| make_font(w!("Consolas"), 12.5, DWRITE_FONT_WEIGHT_NORMAL))?;

        let icon_family = w!("Segoe Fluent Icons");
        let font_icon = make_font(icon_family, 14.5, DWRITE_FONT_WEIGHT_NORMAL)
            .or_else(|_| make_font(w!("Segoe MDL2 Assets"), 14.5, DWRITE_FONT_WEIGHT_NORMAL))?;
        let font_icon_sm = make_font(icon_family, 11.0, DWRITE_FONT_WEIGHT_NORMAL)
            .or_else(|_| make_font(w!("Segoe MDL2 Assets"), 11.0, DWRITE_FONT_WEIGHT_NORMAL))?;
        let font_icon_lg = make_font(icon_family, 28.0, DWRITE_FONT_WEIGHT_NORMAL)
            .or_else(|_| make_font(w!("Segoe MDL2 Assets"), 28.0, DWRITE_FONT_WEIGHT_NORMAL))?;

        let brush = unsafe { rt.CreateSolidColorBrush(&C_TEXT, None)? };

        Ok(Self {
            _d2d: d2d,
            rt,
            _dwrite: dwrite,
            font_ui,
            font_semi,
            font_section,
            font_small,
            font_mono,
            font_icon,
            font_icon_sm,
            font_icon_lg,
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
        let layout = app.compute_layout();
        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&C_VIEW_BG));
        }

        self.draw_sidebar(app, &layout);
        self.draw_header(app, &layout);
        self.draw_tabbar(app, &layout);

        let is_split = app.tab().right.is_some();
        let active_right = app.tab().active_is_right;
        self.draw_pane(
            &app.tab().left,
            layout.left_pane_rect,
            is_split && !active_right,
            &app.settings,
            app.mouse_x,
            app.mouse_y,
        );
        if let (Some(rpane), Some(rrect)) = (app.tab().right.as_ref(), layout.right_pane_rect) {
            self.draw_pane(
                rpane,
                rrect,
                is_split && active_right,
                &app.settings,
                app.mouse_x,
                app.mouse_y,
            );
            self.fill_rect(RectF { x: rrect.x, y: rrect.y, w: 1.0, h: rrect.h }, C_BORDER);
        }

        if let Some(ir) = layout.info_rect {
            self.draw_info_panel(app, ir, layout.sha_btn_rect);
        }
        if let Some(fr) = layout.filter_rect {
            self.draw_filter_bar(app, fr);
        }
        if let Some(tr) = layout.term_rect {
            self.draw_terminal(app, tr);
        }
        self.draw_status_bar(app, layout.status_rect);

        unsafe {
            let _ = self.rt.EndDraw(None, None);
        }
    }

    fn draw_sidebar(&self, app: &mut AppState, layout: &Layout) {
        let sr = layout.sidebar_rect;
        self.fill_rect(sr, C_SIDEBAR_BG);
        self.fill_rect(RectF { x: sr.w - 1.0, y: 0.0, w: 1.0, h: sr.h }, C_BORDER);

        // Libadwaita sidebar header
        self.draw_text(
            "Files",
            RectF { x: 16.0, y: 0.0, w: sr.w - 60.0, h: 46.0 },
            &self.font_semi,
            C_TEXT,
            Align::Left,
        );
        self.draw_icon_button(layout.btn_new_tab, IC_PLUS, false, app.mouse_x, app.mouse_y);

        app.sidebar_items.clear();
        let mut y = 48.0;
        let row_w = sr.w - 16.0;

        // PLACES
        self.draw_text(
            "PLACES",
            RectF { x: 16.0, y, w: row_w, h: 20.0 },
            &self.font_section,
            C_DIM,
            Align::Left,
        );
        y += 22.0;

        for (name, path) in &app.places {
            let icon = match name.as_str() {
                "Home" => IC_HOME,
                "Desktop" => IC_DESKTOP,
                "Documents" => IC_DOCS,
                "Downloads" => IC_DOWNLOADS,
                "Pictures" => IC_PICTURES,
                "Music" => IC_MUSIC,
                "Videos" => IC_VIDEOS,
                _ => IC_DOCS,
            };
            let rect = RectF { x: 8.0, y, w: row_w, h: SIDEBAR_ROW_H };
            let active = app.tab().active().dir == *path;
            let hovered = rect.contains(app.mouse_x, app.mouse_y);
            if active {
                self.fill_round(rect, 7.0, C_ACCENT_SOFT);
            } else if hovered {
                self.fill_round(rect, 7.0, C_HOVER);
            }
            self.draw_text(
                icon,
                RectF { x: 16.0, y, w: 20.0, h: SIDEBAR_ROW_H },
                &self.font_icon,
                if active { C_TEXT } else { C_DIM },
                Align::Center,
            );
            self.draw_text(
                name,
                RectF { x: 42.0, y, w: row_w - 38.0, h: SIDEBAR_ROW_H },
                &self.font_ui,
                C_TEXT,
                Align::Left,
            );
            app.sidebar_items.push(SidebarItem {
                label: name.clone(),
                icon,
                path: path.clone(),
                section: 0,
                rect,
            });
            y += SIDEBAR_ROW_H + 2.0;
        }

        // PINNED
        y += 10.0;
        self.draw_text(
            "PINNED",
            RectF { x: 16.0, y, w: row_w, h: 20.0 },
            &self.font_section,
            C_DIM,
            Align::Left,
        );
        y += 22.0;

        if app.settings.pinned.is_empty() {
            self.draw_text(
                "Right-click any item to pin",
                RectF { x: 16.0, y, w: row_w - 12.0, h: 22.0 },
                &self.font_small,
                C_DIM,
                Align::Left,
            );
            y += 24.0;
        } else {
            for item in &app.settings.pinned {
                let path = PathBuf::from(item);
                let label = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(item)
                    .to_string();
                let rect = RectF { x: 8.0, y, w: row_w, h: SIDEBAR_ROW_H };
                let hovered = rect.contains(app.mouse_x, app.mouse_y);
                if hovered {
                    self.fill_round(rect, 7.0, C_HOVER);
                }
                self.draw_text(
                    IC_PIN,
                    RectF { x: 16.0, y, w: 20.0, h: SIDEBAR_ROW_H },
                    &self.font_icon,
                    C_FOLDER_FRONT,
                    Align::Center,
                );
                self.draw_text(
                    &label,
                    RectF { x: 42.0, y, w: row_w - 38.0, h: SIDEBAR_ROW_H },
                    &self.font_ui,
                    C_TEXT,
                    Align::Left,
                );
                app.sidebar_items.push(SidebarItem {
                    label,
                    icon: IC_PIN,
                    path,
                    section: 1,
                    rect,
                });
                y += SIDEBAR_ROW_H + 2.0;
            }
        }

        // DRIVES
        y += 10.0;
        self.draw_text(
            "DRIVES",
            RectF { x: 16.0, y, w: row_w, h: 20.0 },
            &self.font_section,
            C_DIM,
            Align::Left,
        );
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
            let hovered = rect.contains(app.mouse_x, app.mouse_y);
            if active {
                self.fill_round(rect, 7.0, C_ACCENT_SOFT);
            } else if hovered {
                self.fill_round(rect, 7.0, C_HOVER);
            }
            self.draw_text(
                IC_DRIVE,
                RectF { x: 16.0, y, w: 20.0, h: SIDEBAR_ROW_H },
                &self.font_icon,
                if active { C_TEXT } else { C_DIM },
                Align::Center,
            );
            self.draw_text(
                &label,
                RectF { x: 42.0, y, w: row_w - 38.0, h: SIDEBAR_ROW_H },
                &self.font_ui,
                C_TEXT,
                Align::Left,
            );
            app.sidebar_items.push(SidebarItem {
                label,
                icon: IC_DRIVE,
                path: drv.clone(),
                section: 2,
                rect,
            });
            y += SIDEBAR_ROW_H + 2.0;
        }
    }

    fn draw_header(&self, app: &mut AppState, layout: &Layout) {
        self.fill_rect(layout.header_rect, C_HEADER_BG);
        self.fill_rect(
            RectF {
                x: layout.header_rect.x,
                y: layout.header_rect.h - 1.0,
                w: layout.header_rect.w,
                h: 1.0,
            },
            C_BORDER,
        );

        let mx = app.mouse_x;
        let my = app.mouse_y;

        self.draw_icon_button(layout.btn_back, IC_BACK, false, mx, my);
        self.draw_icon_button(layout.btn_fwd, IC_FWD, false, mx, my);
        self.draw_icon_button(layout.btn_up, IC_UP, false, mx, my);

        // Adwaita Breadcrumb Pill Bar (switches to editable text on Ctrl+L or empty click)
        let pr = layout.path_rect;
        if app.focus == FocusArea::PathBar {
            self.fill_round(pr, 8.0, C_VIEW_BG);
            self.stroke_round(pr, 8.0, C_ACCENT);
            let txt = format!("{}|", app.path_input);
            self.draw_text(
                &txt,
                RectF { x: pr.x + 12.0, y: pr.y, w: pr.w - 24.0, h: pr.h },
                &self.font_ui,
                C_TEXT,
                Align::Left,
            );
            app.breadcrumbs.clear();
        } else {
            self.fill_round(pr, 8.0, C_PILL_BG);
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
            // Show tail segments if path is deep
            let start_idx = parts.len().saturating_sub(5);
            let mut cx = pr.x + 8.0;
            let max_x = pr.x + pr.w - 10.0;
            for (idx, (label, path)) in parts.into_iter().enumerate().skip(start_idx) {
                if idx > start_idx {
                    if cx + 16.0 > max_x {
                        break;
                    }
                    self.draw_text(
                        IC_CHEVRON,
                        RectF { x: cx, y: pr.y, w: 14.0, h: pr.h },
                        &self.font_icon_sm,
                        C_DIM,
                        Align::Center,
                    );
                    cx += 15.0;
                }
                let seg_w = ((label.chars().count() as f32 * 7.6) + 16.0).clamp(32.0, 180.0);
                if cx + seg_w > max_x {
                    break;
                }
                let seg_rect = RectF { x: cx, y: pr.y + 3.0, w: seg_w, h: pr.h - 6.0 };
                let is_last = idx + 1 == start_idx + (dir.components().count().saturating_sub(start_idx)).max(1);
                if seg_rect.contains(mx, my) {
                    self.fill_round(seg_rect, 6.0, C_HOVER_STRONG);
                }
                self.draw_text(
                    &label,
                    RectF { x: seg_rect.x + 8.0, y: seg_rect.y, w: seg_rect.w - 16.0, h: seg_rect.h },
                    if is_last { &self.font_semi } else { &self.font_ui },
                    if is_last { C_TEXT } else { C_DIM },
                    Align::Left,
                );
                app.breadcrumbs.push(BreadcrumbCrumb { label, path, rect: seg_rect });
                cx += seg_w + 2.0;
            }
        }

        self.draw_icon_button(layout.btn_filter, IC_SEARCH, app.filter_open, mx, my);
        self.draw_icon_button(layout.btn_term, IC_TERM, app.term_open, mx, my);
        self.draw_icon_button(layout.btn_split, IC_SPLIT, app.tab().right.is_some(), mx, my);
        self.draw_icon_button(layout.btn_info, IC_INFO, app.info_open, mx, my);
        let view_ic = match app.settings.view_mode {
            ViewMode::List => IC_GRID,
            ViewMode::Grid => IC_LIST,
        };
        self.draw_icon_button(layout.btn_view, view_ic, false, mx, my);
    }

    fn draw_tabbar(&self, app: &AppState, layout: &Layout) {
        if layout.tabbar_rect.h <= 0.0 {
            return;
        }
        self.fill_rect(layout.tabbar_rect, C_SIDEBAR_BG);
        self.fill_rect(
            RectF {
                x: layout.tabbar_rect.x,
                y: layout.tabbar_rect.y + layout.tabbar_rect.h - 1.0,
                w: layout.tabbar_rect.w,
                h: 1.0,
            },
            C_BORDER,
        );
        let n = app.tabs.len().max(1) as f32;
        let tw = (layout.tabbar_rect.w / n).min(210.0);
        for (i, tab) in app.tabs.iter().enumerate() {
            let r = RectF {
                x: layout.tabbar_rect.x + i as f32 * tw + 4.0,
                y: layout.tabbar_rect.y + 3.0,
                w: tw - 8.0,
                h: layout.tabbar_rect.h - 6.0,
            };
            if i == app.active_tab {
                self.fill_round(r, 6.0, C_PILL_BG);
            } else if r.contains(app.mouse_x, app.mouse_y) {
                self.fill_round(r, 6.0, C_HOVER);
            }
            self.draw_text(
                &tab.title(),
                RectF { x: r.x + 10.0, y: r.y, w: r.w - 20.0, h: r.h },
                if i == app.active_tab { &self.font_semi } else { &self.font_small },
                if i == app.active_tab { C_TEXT } else { C_DIM },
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
        mx: f32,
        my: f32,
    ) {
        if show_active_bar {
            self.fill_rect(RectF { x: rect.x, y: rect.y, w: rect.w, h: 2.0 }, C_ACCENT);
        }

        if let Some(err) = pane.error.as_ref() {
            self.draw_text(
                err,
                RectF { x: rect.x + 18.0, y: rect.y + 18.0, w: rect.w - 36.0, h: 24.0 },
                &self.font_ui,
                C_DIM,
                Align::Left,
            );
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
            ViewMode::List => self.draw_list_view(pane, rect, settings, mx, my),
            ViewMode::Grid => self.draw_grid_view(pane, rect, settings.icon_size, mx, my),
        }

        // Overlay scrollbar thumb
        let max_s = pane.max_scroll(rect, settings);
        if max_s > 0.0 {
            let track_top = rect.y + if pane.effective_mode(settings) == ViewMode::List { LIST_HEADER_H + 4.0 } else { 6.0 };
            let track_h = (rect.y + rect.h - track_top - 6.0).max(20.0);
            let total_h = pane.total_content_height(rect, settings).max(1.0);
            let thumb_h = ((track_h / total_h) * track_h).clamp(28.0, track_h);
            let ratio = (pane.scroll_y / max_s).clamp(0.0, 1.0);
            let thumb_y = track_top + ratio * (track_h - thumb_h);
            let thumb_rect = RectF {
                x: rect.x + rect.w - 9.0,
                y: thumb_y,
                w: 5.0,
                h: thumb_h,
            };
            let hit = RectF { x: rect.x + rect.w - 14.0, y: track_top, w: 14.0, h: track_h };
            self.fill_round(
                thumb_rect,
                2.5,
                if hit.contains(mx, my) { C_SCROLL_HOVER } else { C_SCROLL_THUMB },
            );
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
        mx: f32,
        my: f32,
    ) {
        let hy = rect.y + 2.0;
        self.fill_rect(RectF { x: rect.x, y: hy, w: rect.w, h: LIST_HEADER_H }, C_VIEW_BG);
        self.fill_rect(RectF { x: rect.x + 12.0, y: hy + LIST_HEADER_H - 1.0, w: rect.w - 24.0, h: 1.0 }, C_BORDER);

        let mod_w = 136.0;
        let size_w = 92.0;
        let name_w = (rect.w - mod_w - size_w - 44.0).max(100.0);

        let arrow = if settings.sort_ascending { " ▴" } else { " ▾" };
        let name_hdr = if settings.sort_by == SortField::Name { format!("Name{arrow}") } else { "Name".to_string() };
        let size_hdr = if settings.sort_by == SortField::Size { format!("Size{arrow}") } else { "Size".to_string() };
        let mod_hdr = if settings.sort_by == SortField::Modified { format!("Modified{arrow}") } else { "Modified".to_string() };

        self.draw_text(&name_hdr, RectF { x: rect.x + 18.0, y: hy, w: name_w, h: LIST_HEADER_H }, &self.font_section, C_DIM, Align::Left);
        self.draw_text(&size_hdr, RectF { x: rect.x + 18.0 + name_w, y: hy, w: size_w, h: LIST_HEADER_H }, &self.font_section, C_DIM, Align::Right);
        self.draw_text(&mod_hdr, RectF { x: rect.x + 30.0 + name_w + size_w, y: hy, w: mod_w, h: LIST_HEADER_H }, &self.font_section, C_DIM, Align::Left);

        let list_top = hy + LIST_HEADER_H + 2.0;
        let visible_h = (rect.h - LIST_HEADER_H - 4.0).max(0.0);
        let first = (pane.scroll_y / ROW_H).floor().max(0.0) as usize;
        let count = ((visible_h / ROW_H).ceil() as usize) + 2;
        let end = (first + count).min(pane.filtered.len());

        for f_idx in first..end {
            let entry = &pane.entries[pane.filtered[f_idx]];
            let ry = list_top + f_idx as f32 * ROW_H - pane.scroll_y;
            let row_rect = RectF { x: rect.x + 8.0, y: ry + 1.0, w: rect.w - 22.0, h: ROW_H - 2.0 };

            let is_sel = pane.selected == Some(f_idx);
            let is_hov = row_rect.contains(mx, my);
            if is_sel {
                self.fill_round(row_rect, 7.0, C_ACCENT_SOFT);
            } else if is_hov {
                self.fill_round(row_rect, 7.0, C_HOVER);
            }

            // Crisp Adwaita blue vector folder OR color-coded Segoe Fluent file icon
            let ix = rect.x + 18.0;
            if entry.is_dir {
                self.draw_folder_icon(ix, ry + 8.5, 18.0, 15.0);
            } else {
                let (glyph, color) = file_icon_and_color(entry.badge());
                self.draw_text(
                    glyph,
                    RectF { x: ix - 1.0, y: ry, w: 20.0, h: ROW_H },
                    &self.font_icon,
                    color,
                    Align::Center,
                );
            }

            self.draw_text(
                &entry.name,
                RectF { x: rect.x + 46.0, y: ry, w: (name_w - 28.0).max(40.0), h: ROW_H },
                &self.font_ui,
                C_TEXT,
                Align::Left,
            );
            self.draw_text(
                &entry.formatted_size(),
                RectF { x: rect.x + 18.0 + name_w, y: ry, w: size_w, h: ROW_H },
                &self.font_small,
                C_DIM,
                Align::Right,
            );
            self.draw_text(
                &entry.formatted_modified(),
                RectF { x: rect.x + 30.0 + name_w + size_w, y: ry, w: mod_w, h: ROW_H },
                &self.font_small,
                C_DIM,
                Align::Left,
            );
        }
    }

    fn draw_grid_view(&self, pane: &PaneState, rect: RectF, icon_size: f32, mx: f32, my: f32) {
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

            if pane.selected == Some(f_idx) {
                self.fill_round(cell, 10.0, C_ACCENT_SOFT);
            } else if cell.contains(mx, my) {
                self.fill_round(cell, 10.0, C_HOVER);
            }

            let ix = cell.x + (cell.w - icon_size) * 0.5;
            let iy = cell.y + 8.0;
            if entry.is_dir {
                self.draw_folder_icon(ix, iy + icon_size * 0.1, icon_size, icon_size * 0.8);
            } else {
                let (glyph, color) = file_icon_and_color(entry.badge());
                self.fill_round(RectF { x: ix, y: iy, w: icon_size, h: icon_size }, 10.0, C_PILL_BG);
                self.draw_text(glyph, RectF { x: ix, y: iy, w: icon_size, h: icon_size }, &self.font_icon_lg, color, Align::Center);
            }

            self.draw_text(
                &entry.name,
                RectF { x: cell.x + 6.0, y: iy + icon_size + 4.0, w: cell.w - 12.0, h: 24.0 },
                &self.font_small,
                C_TEXT,
                Align::Center,
            );
        }
    }

    fn draw_folder_icon(&self, x: f32, y: f32, w: f32, h: f32) {
        let tab_w = w * 0.44;
        let tab_h = h * 0.24;
        let r = (h * 0.14).max(2.0);
        // Folder back tab + body
        self.fill_round(RectF { x, y, w: tab_w, h: tab_h + r }, r, C_FOLDER_BACK);
        self.fill_round(RectF { x, y: y + tab_h * 0.65, w, h: h - tab_h * 0.65 }, r, C_FOLDER_BACK);
        // Front flap (Adwaita lighter blue)
        let front_y = y + h * 0.26;
        self.fill_round(RectF { x, y: front_y, w, h: h - h * 0.26 }, r, C_FOLDER_FRONT);
        // Crisp 1px top highlight
        self.fill_rect(RectF { x: x + r, y: front_y, w: (w - r * 2.0).max(2.0), h: 1.0 }, C_FOLDER_HI);
    }

    fn draw_info_panel(&self, app: &AppState, rect: RectF, sha_btn: Option<RectF>) {
        self.fill_rect(rect, C_SIDEBAR_BG);
        self.fill_rect(RectF { x: rect.x, y: rect.y, w: 1.0, h: rect.h }, C_BORDER);

        let x = rect.x + 16.0;
        let w = rect.w - 32.0;
        let mut y = rect.y + 16.0;

        self.draw_text("PROPERTIES", RectF { x, y, w, h: 20.0 }, &self.font_section, C_DIM, Align::Left);
        y += 28.0;

        if let Some(entry) = app.tab().active().selected_entry() {
            if entry.is_dir {
                self.draw_folder_icon(x, y, 44.0, 36.0);
            } else {
                let (glyph, color) = file_icon_and_color(entry.badge());
                self.draw_text(glyph, RectF { x, y, w: 40.0, h: 40.0 }, &self.font_icon_lg, color, Align::Left);
            }
            y += 48.0;
            self.draw_text(&entry.name, RectF { x, y, w, h: 24.0 }, &self.font_semi, C_TEXT, Align::Left);
            y += 26.0;
            self.draw_text(&format!("Type: {}", if entry.is_dir { "Folder" } else { entry.badge() }), RectF { x, y, w, h: 20.0 }, &self.font_small, C_DIM, Align::Left);
            y += 20.0;
            self.draw_text(&format!("Size: {}", entry.formatted_size()), RectF { x, y, w, h: 20.0 }, &self.font_small, C_DIM, Align::Left);
            y += 20.0;
            self.draw_text(&format!("Modified: {}", entry.formatted_modified()), RectF { x, y, w, h: 20.0 }, &self.font_small, C_DIM, Align::Left);
            y += 20.0;
            self.draw_text(&format!("Attributes: {}", entry.attributes_label()), RectF { x, y, w, h: 20.0 }, &self.font_small, C_DIM, Align::Left);
            y += 24.0;

            if !app.info_snippet.is_empty() {
                for line in app.info_snippet.lines().take(4) {
                    self.draw_text(line, RectF { x, y, w, h: 16.0 }, &self.font_mono, C_TEXT, Align::Left);
                    y += 16.0;
                }
            }

            if let Some(btn) = sha_btn {
                let hov = btn.contains(app.mouse_x, app.mouse_y);
                self.fill_round(btn, 16.0, if hov { C_HOVER_STRONG } else { C_PILL_BG });
                self.draw_text("Calculate SHA-256", btn, &self.font_semi, C_TEXT, Align::Center);
                if !app.sha_display.is_empty() {
                    self.draw_text(&app.sha_display, RectF { x, y: btn.y + 40.0, w, h: 22.0 }, &self.font_mono, C_FOLDER_FRONT, Align::Left);
                }
            }
        } else {
            self.draw_text("Select an item to inspect", RectF { x, y, w, h: 22.0 }, &self.font_small, C_DIM, Align::Left);
        }
    }

    fn draw_filter_bar(&self, app: &AppState, rect: RectF) {
        self.fill_rect(rect, C_HEADER_BG);
        self.fill_rect(RectF { x: rect.x, y: rect.y, w: rect.w, h: 1.0 }, C_BORDER);
        let pill = RectF { x: rect.x + 12.0, y: rect.y + 5.0, w: rect.w - 24.0, h: rect.h - 10.0 };
        self.fill_round(pill, 8.0, C_VIEW_BG);
        if app.focus == FocusArea::FilterBar {
            self.stroke_round(pill, 8.0, C_ACCENT);
        }
        self.draw_text(IC_SEARCH, RectF { x: pill.x + 8.0, y: pill.y, w: 20.0, h: pill.h }, &self.font_icon_sm, C_DIM, Align::Center);
        let text = if app.filter_query.is_empty() {
            "Filter current folder… (Esc to close)".to_string()
        } else {
            format!("{}|", app.filter_query)
        };
        self.draw_text(
            &text,
            RectF { x: pill.x + 32.0, y: pill.y, w: pill.w - 42.0, h: pill.h },
            &self.font_ui,
            if app.filter_query.is_empty() { C_DIM } else { C_TEXT },
            Align::Left,
        );
    }

    fn draw_terminal(&self, app: &AppState, rect: RectF) {
        self.fill_rect(rect, C_TERM_BG);
        self.fill_rect(
            RectF { x: rect.x, y: rect.y, w: rect.w, h: 2.0 },
            if app.focus == FocusArea::Terminal { C_ACCENT } else { C_BORDER },
        );
        self.draw_text(
            "Terminal (ConPTY  •  F4 to hide, Tab captured)",
            RectF { x: rect.x + 12.0, y: rect.y + 2.0, w: rect.w - 24.0, h: 22.0 },
            &self.font_small,
            C_DIM,
            Align::Left,
        );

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
                self.draw_text(
                    trimmed,
                    RectF { x: rect.x + 10.0, y, w: rect.w - 20.0, h: line_h },
                    &self.font_mono,
                    C_TEXT,
                    Align::Left,
                );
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

    fn draw_status_bar(&self, app: &AppState, rect: RectF) {
        self.fill_rect(rect, C_HEADER_BG);
        self.fill_rect(RectF { x: rect.x, y: rect.y, w: rect.w, h: 1.0 }, C_BORDER);
        let pane = app.tab().active();
        let mut msg = format!("{} items", pane.filtered.len());
        if pane.auto_list {
            msg.push_str(&format!("  •  Auto List (>{})", app.settings.auto_list_threshold));
        }
        if let Some(toast) = app.toast.as_ref() {
            msg.push_str(&format!("  •  {toast}"));
        }
        self.draw_text(
            &msg,
            RectF { x: rect.x + 14.0, y: rect.y, w: rect.w - 28.0, h: rect.h },
            &self.font_small,
            C_DIM,
            Align::Left,
        );
    }

    fn draw_icon_button(&self, rect: RectF, glyph: &str, active: bool, mx: f32, my: f32) {
        let hovered = rect.contains(mx, my);
        if active {
            self.fill_round(rect, 7.0, C_ACCENT_PILL);
        } else if hovered {
            self.fill_round(rect, 7.0, C_HOVER_STRONG);
        }
        self.draw_text(
            glyph,
            rect,
            &self.font_icon,
            if active { C_FOLDER_FRONT } else { C_TEXT },
            Align::Center,
        );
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
                1.5,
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

#[derive(Clone, Copy)]
enum Align {
    Left,
    Center,
    Right,
}

fn file_icon_and_color(badge: &str) -> (&'static str, D2D1_COLOR_F) {
    match badge {
        "IMG" => ("\u{E91B}", rgb(0x8f, 0xf0, 0xa4)), // Photo — Adwaita green
        "VID" => ("\u{E714}", rgb(0xdc, 0x8a, 0xdd)), // Video — Adwaita purple
        "AUD" => ("\u{EC4F}", rgb(0xff, 0xa3, 0x48)), // Audio — Adwaita orange
        "ZIP" => ("\u{F012}", rgb(0xf6, 0xd3, 0x2d)), // Archive — Adwaita yellow
        "PDF" => ("\u{EA90}", rgb(0xf6, 0x61, 0x51)), // PDF — Adwaita red
        "SRC" => ("\u{E943}", rgb(0x62, 0xa0, 0xea)), // Code — Adwaita blue
        "EXE" => ("\u{E756}", rgb(0x99, 0xc1, 0xf1)), // Executable — light blue
        _ => ("\u{E8A5}", rgb(0xc0, 0xbf, 0xbc)),     // Document — Adwaita neutral
    }
}
