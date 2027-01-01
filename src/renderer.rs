use crate::app::{AppState, FocusArea, Layout, PaneState, RectF, SidebarItem, ROW_H};
use crate::settings::ViewMode;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_NO_WRAP,
};

const C_BG: D2D1_COLOR_F = rgb(0x1e, 0x1e, 0x22);
const C_SIDEBAR: D2D1_COLOR_F = rgb(0x25, 0x25, 0x2a);
const C_HEADER: D2D1_COLOR_F = rgb(0x2a, 0x2a, 0x30);
const C_BORDER: D2D1_COLOR_F = rgb(0x3a, 0x3a, 0x42);
const C_ACCENT: D2D1_COLOR_F = rgb(0x35, 0x84, 0xe4);
const C_SEL_BG: D2D1_COLOR_F = rgba(0x35, 0x84, 0xe4, 0.28);
const C_BTN_BG: D2D1_COLOR_F = rgb(0x34, 0x34, 0x3c);
const C_TEXT: D2D1_COLOR_F = rgb(0xf2, 0xf2, 0xf5);
const C_DIM: D2D1_COLOR_F = rgb(0x9a, 0x9a, 0xa6);
const C_DIR: D2D1_COLOR_F = rgb(0x62, 0xa0, 0xea);
const C_TERM_BG: D2D1_COLOR_F = rgb(0x14, 0x14, 0x18);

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
    font_bold: IDWriteTextFormat,
    font_small: IDWriteTextFormat,
    font_mono: IDWriteTextFormat,
    brush: ID2D1SolidColorBrush,
}

impl D2DRenderer {
    pub fn new(hwnd: HWND, width: u32, height: u32) -> windows::core::Result<Self> {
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
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };

        let make_font = |family: PCWSTR, size: f32, bold: bool| -> windows::core::Result<IDWriteTextFormat> {
            let weight = if bold {
                DWRITE_FONT_WEIGHT_BOLD
            } else {
                DWRITE_FONT_WEIGHT_NORMAL
            };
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

        let font_ui = make_font(w!("Segoe UI"), 13.0, false)?;
        let font_bold = make_font(w!("Segoe UI"), 11.5, true)?;
        let font_small = make_font(w!("Segoe UI"), 12.0, false)?;
        let font_mono = make_font(w!("Cascadia Mono"), 12.5, false)
            .or_else(|_| make_font(w!("Consolas"), 12.5, false))?;

        let brush = unsafe { rt.CreateSolidColorBrush(&C_TEXT, None)? };

        Ok(Self {
            _d2d: d2d,
            rt,
            _dwrite: dwrite,
            font_ui,
            font_bold,
            font_small,
            font_mono,
            brush,
        })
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
            self.rt.Clear(Some(&C_BG));
        }

        self.draw_sidebar(app, &layout);
        self.draw_header(app, &layout);
        self.draw_tabbar(app, &layout);

        let active_right = app.tab().active_is_right;
        self.draw_pane(&app.tab().left, layout.left_pane_rect, !active_right, &app.settings);
        if let (Some(rpane), Some(rrect)) = (app.tab().right.as_ref(), layout.right_pane_rect) {
            self.draw_pane(rpane, rrect, active_right, &app.settings);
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
        self.fill_rect(sr, C_SIDEBAR);
        self.fill_rect(RectF { x: sr.w - 1.0, y: 0.0, w: 1.0, h: sr.h }, C_BORDER);

        self.draw_text("Files RS", RectF { x: 12.0, y: 0.0, w: sr.w - 52.0, h: 42.0 }, &self.font_bold, C_TEXT, false);
        self.draw_button(layout.btn_new_tab, "+", false);

        app.sidebar_items.clear();
        let mut y = 46.0;
        let row_w = sr.w - 12.0;

        self.draw_text("PLACES", RectF { x: 12.0, y, w: row_w, h: 20.0 }, &self.font_bold, C_DIM, false);
        y += 22.0;
        for (name, path) in &app.places {
            let rect = RectF { x: 6.0, y, w: row_w, h: ROW_H };
            if app.tab().active().dir == *path {
                self.fill_round(rect, 6.0, C_SEL_BG);
            }
            self.draw_text(name, RectF { x: 14.0, y, w: row_w - 14.0, h: ROW_H }, &self.font_ui, C_TEXT, false);
            app.sidebar_items.push(SidebarItem { label: name.clone(), path: path.clone(), section: 0, rect });
            y += ROW_H + 1.0;
        }

        y += 8.0;
        self.draw_text("PINNED", RectF { x: 12.0, y, w: row_w, h: 20.0 }, &self.font_bold, C_DIM, false);
        y += 22.0;
        if app.settings.pinned.is_empty() {
            self.draw_text("Right-click item to pin", RectF { x: 14.0, y, w: row_w - 14.0, h: 22.0 }, &self.font_small, C_DIM, false);
            y += 24.0;
        } else {
            for item in &app.settings.pinned {
                let path = std::path::PathBuf::from(item);
                let label = path.file_name().and_then(|n| n.to_str()).unwrap_or(item).to_string();
                let rect = RectF { x: 6.0, y, w: row_w, h: ROW_H };
                self.draw_text(&label, RectF { x: 14.0, y, w: row_w - 14.0, h: ROW_H }, &self.font_ui, C_TEXT, false);
                app.sidebar_items.push(SidebarItem { label, path, section: 1, rect });
                y += ROW_H + 1.0;
            }
        }

        y += 8.0;
        self.draw_text("DRIVES", RectF { x: 12.0, y, w: row_w, h: 20.0 }, &self.font_bold, C_DIM, false);
        y += 22.0;
        for drv in &app.drives {
            let label = format!("Drive {}", drv.to_string_lossy());
            let rect = RectF { x: 6.0, y, w: row_w, h: ROW_H };
            if app.tab().active().dir == *drv {
                self.fill_round(rect, 6.0, C_SEL_BG);
            }
            self.draw_text(&label, RectF { x: 14.0, y, w: row_w - 14.0, h: ROW_H }, &self.font_ui, C_TEXT, false);
            app.sidebar_items.push(SidebarItem { label, path: drv.clone(), section: 2, rect });
            y += ROW_H + 1.0;
        }
    }

    fn draw_header(&self, app: &AppState, layout: &Layout) {
        self.fill_rect(layout.header_rect, C_HEADER);
        self.fill_rect(RectF { x: layout.header_rect.x, y: layout.header_rect.h - 1.0, w: layout.header_rect.w, h: 1.0 }, C_BORDER);

        self.draw_button(layout.btn_back, "<", false);
        self.draw_button(layout.btn_fwd, ">", false);
        self.draw_button(layout.btn_up, "^", false);

        let path_bg = if app.focus == FocusArea::PathBar { C_BG } else { C_BTN_BG };
        self.fill_round(layout.path_rect, 6.0, path_bg);
        if app.focus == FocusArea::PathBar {
            self.stroke_round(layout.path_rect, 6.0, C_ACCENT);
        }
        let path_display = if app.focus == FocusArea::PathBar {
            format!("{}|", app.path_input)
        } else {
            app.path_input.clone()
        };
        self.draw_text(
            &path_display,
            RectF { x: layout.path_rect.x + 8.0, y: layout.path_rect.y, w: layout.path_rect.w - 16.0, h: layout.path_rect.h },
            &self.font_ui,
            C_TEXT,
            false,
        );

        self.draw_button(layout.btn_filter, "/", app.filter_open);
        self.draw_button(layout.btn_term, ">_", app.term_open);
        self.draw_button(layout.btn_split, "||", app.tab().right.is_some());
        self.draw_button(layout.btn_info, "i", app.info_open);
        let view_lbl = match app.settings.view_mode {
            ViewMode::List => "G",
            ViewMode::Grid => "L",
        };
        self.draw_button(layout.btn_view, view_lbl, false);
    }

    fn draw_tabbar(&self, app: &AppState, layout: &Layout) {
        if layout.tabbar_rect.h <= 0.0 {
            return;
        }
        self.fill_rect(layout.tabbar_rect, C_SIDEBAR);
        let n = app.tabs.len().max(1) as f32;
        let tw = (layout.tabbar_rect.w / n).min(200.0);
        for (i, tab) in app.tabs.iter().enumerate() {
            let r = RectF { x: layout.tabbar_rect.x + i as f32 * tw, y: layout.tabbar_rect.y, w: tw - 1.0, h: layout.tabbar_rect.h };
            if i == app.active_tab {
                self.fill_rect(r, C_BG);
                self.fill_rect(RectF { x: r.x, y: r.y, w: r.w, h: 2.0 }, C_ACCENT);
            }
            self.draw_text(
                &tab.title(),
                RectF { x: r.x + 10.0, y: r.y, w: r.w - 16.0, h: r.h },
                &self.font_small,
                if i == app.active_tab { C_TEXT } else { C_DIM },
                false,
            );
        }
    }

    fn draw_pane(&self, pane: &PaneState, rect: RectF, active: bool, settings: &crate::settings::AppSettings) {
        if active {
            self.fill_rect(RectF { x: rect.x, y: rect.y, w: rect.w, h: 2.0 }, C_ACCENT);
        }

        if let Some(err) = pane.error.as_ref() {
            self.draw_text(err, RectF { x: rect.x + 14.0, y: rect.y + 14.0, w: rect.w - 28.0, h: 24.0 }, &self.font_ui, C_DIM, false);
            return;
        }

        let clip = D2D_RECT_F { left: rect.x, top: rect.y + 2.0, right: rect.x + rect.w, bottom: rect.y + rect.h };
        unsafe {
            self.rt.PushAxisAlignedClip(&clip, windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED);
        }

        match pane.effective_mode(settings) {
            ViewMode::List => self.draw_list_view(pane, rect),
            ViewMode::Grid => self.draw_grid_view(pane, rect, settings.icon_size),
        }

        unsafe {
            self.rt.PopAxisAlignedClip();
        }
    }

    fn draw_list_view(&self, pane: &PaneState, rect: RectF) {
        let header_h = 24.0;
        let hy = rect.y + 2.0;
        self.fill_rect(RectF { x: rect.x, y: hy, w: rect.w, h: header_h }, C_SIDEBAR);

        let mod_w = 132.0;
        let size_w = 88.0;
        let name_w = (rect.w - mod_w - size_w - 24.0).max(80.0);

        self.draw_text("Name", RectF { x: rect.x + 12.0, y: hy, w: name_w, h: header_h }, &self.font_bold, C_DIM, false);
        self.draw_text("Size", RectF { x: rect.x + 12.0 + name_w, y: hy, w: size_w, h: header_h }, &self.font_bold, C_DIM, true);
        self.draw_text("Modified", RectF { x: rect.x + 18.0 + name_w + size_w, y: hy, w: mod_w, h: header_h }, &self.font_bold, C_DIM, false);

        let list_top = hy + header_h;
        let visible_h = (rect.h - header_h - 2.0).max(0.0);
        let first = (pane.scroll_y / ROW_H).floor().max(0.0) as usize;
        let count = ((visible_h / ROW_H).ceil() as usize) + 2;
        let end = (first + count).min(pane.filtered.len());

        for f_idx in first..end {
            let entry = &pane.entries[pane.filtered[f_idx]];
            let ry = list_top + f_idx as f32 * ROW_H - pane.scroll_y;
            let row_rect = RectF { x: rect.x + 4.0, y: ry, w: rect.w - 8.0, h: ROW_H - 1.0 };

            if pane.selected == Some(f_idx) {
                self.fill_round(row_rect, 5.0, C_SEL_BG);
            }

            let badge_color = if entry.is_dir { C_DIR } else { C_DIM };
            self.draw_text(entry.badge(), RectF { x: rect.x + 10.0, y: ry, w: 32.0, h: ROW_H }, &self.font_bold, badge_color, false);
            self.draw_text(&entry.name, RectF { x: rect.x + 44.0, y: ry, w: (name_w - 32.0).max(40.0), h: ROW_H }, &self.font_ui, C_TEXT, false);
            self.draw_text(&entry.formatted_size(), RectF { x: rect.x + 12.0 + name_w, y: ry, w: size_w, h: ROW_H }, &self.font_small, C_DIM, true);
            self.draw_text(&entry.formatted_modified(), RectF { x: rect.x + 18.0 + name_w + size_w, y: ry, w: mod_w, h: ROW_H }, &self.font_small, C_DIM, false);
        }
    }

    fn draw_grid_view(&self, pane: &PaneState, rect: RectF, icon_size: f32) {
        let cell_w = icon_size + 48.0;
        let cell_h = icon_size + 42.0;
        let cols = ((rect.w - 16.0) / cell_w).floor().max(1.0) as usize;
        let first_row = (pane.scroll_y / cell_h).floor().max(0.0) as usize;
        let vis_rows = ((rect.h / cell_h).ceil() as usize) + 2;
        let start = first_row * cols;
        let end = ((first_row + vis_rows) * cols).min(pane.filtered.len());

        for f_idx in start..end {
            let entry = &pane.entries[pane.filtered[f_idx]];
            let col = f_idx % cols;
            let row = f_idx / cols;
            let cx = rect.x + 8.0 + col as f32 * cell_w;
            let cy = rect.y + 8.0 + row as f32 * cell_h - pane.scroll_y;
            let cell = RectF { x: cx, y: cy, w: cell_w - 6.0, h: cell_h - 6.0 };

            if pane.selected == Some(f_idx) {
                self.fill_round(cell, 8.0, C_SEL_BG);
            }

            let icon_rect = RectF { x: cell.x + (cell.w - icon_size) * 0.5, y: cell.y + 6.0, w: icon_size, h: icon_size };
            self.fill_round(icon_rect, 8.0, if entry.is_dir { rgba(0x62, 0xa0, 0xea, 0.22) } else { C_BTN_BG });
            self.draw_text(entry.badge(), icon_rect, &self.font_bold, if entry.is_dir { C_DIR } else { C_TEXT }, false);
            self.draw_text(&entry.name, RectF { x: cell.x + 4.0, y: icon_rect.y + icon_size + 4.0, w: cell.w - 8.0, h: 24.0 }, &self.font_small, C_TEXT, false);
        }
    }

    fn draw_info_panel(&self, app: &AppState, rect: RectF, sha_btn: Option<RectF>) {
        self.fill_rect(rect, C_SIDEBAR);
        self.fill_rect(RectF { x: rect.x, y: rect.y, w: 1.0, h: rect.h }, C_BORDER);

        let x = rect.x + 12.0;
        let w = rect.w - 24.0;
        let mut y = rect.y + 14.0;

        self.draw_text("PREVIEW & INFO", RectF { x, y, w, h: 20.0 }, &self.font_bold, C_DIM, false);
        y += 28.0;

        if let Some(entry) = app.tab().active().selected_entry() {
            self.draw_text(&entry.name, RectF { x, y, w, h: 24.0 }, &self.font_bold, C_TEXT, false);
            y += 26.0;
            self.draw_text(&format!("Type: {}", if entry.is_dir { "Folder" } else { entry.badge() }), RectF { x, y, w, h: 20.0 }, &self.font_small, C_DIM, false);
            y += 20.0;
            self.draw_text(&format!("Size: {}", entry.formatted_size()), RectF { x, y, w, h: 20.0 }, &self.font_small, C_DIM, false);
            y += 20.0;
            self.draw_text(&format!("Modified: {}", entry.formatted_modified()), RectF { x, y, w, h: 20.0 }, &self.font_small, C_DIM, false);
            y += 20.0;
            self.draw_text(&format!("Attrs: {}", entry.attributes_label()), RectF { x, y, w, h: 20.0 }, &self.font_small, C_DIM, false);
            y += 24.0;

            if !app.info_snippet.is_empty() {
                for line in app.info_snippet.lines().take(5) {
                    self.draw_text(line, RectF { x, y, w, h: 16.0 }, &self.font_mono, C_TEXT, false);
                    y += 16.0;
                }
            }

            if let Some(btn) = sha_btn {
                self.draw_button(btn, "Calculate SHA-256 (CNG)", false);
                if !app.sha_display.is_empty() {
                    self.draw_text(&app.sha_display, RectF { x, y: btn.y + 34.0, w, h: 22.0 }, &self.font_mono, C_ACCENT, false);
                }
            }
        } else {
            self.draw_text("No item selected", RectF { x, y, w, h: 22.0 }, &self.font_small, C_DIM, false);
        }
    }

    fn draw_filter_bar(&self, app: &AppState, rect: RectF) {
        self.fill_rect(rect, C_HEADER);
        self.fill_rect(RectF { x: rect.x, y: rect.y, w: rect.w, h: 1.0 }, C_BORDER);
        let text = if app.filter_query.is_empty() {
            "Filter current folder… (Esc to close)".to_string()
        } else {
            format!("Filter: {}|", app.filter_query)
        };
        self.draw_text(&text, RectF { x: rect.x + 12.0, y: rect.y, w: rect.w - 24.0, h: rect.h }, &self.font_ui, if app.filter_query.is_empty() { C_DIM } else { C_TEXT }, false);
    }

    fn draw_terminal(&self, app: &AppState, rect: RectF) {
        self.fill_rect(rect, C_TERM_BG);
        self.fill_rect(RectF { x: rect.x, y: rect.y, w: rect.w, h: 2.0 }, if app.focus == FocusArea::Terminal { C_ACCENT } else { C_BORDER });
        self.draw_text("Inline Terminal (ConPTY — F4 to hide, Tab captured)", RectF { x: rect.x + 10.0, y: rect.y + 2.0, w: rect.w - 20.0, h: 20.0 }, &self.font_small, C_DIM, false);

        let Some(term) = app.terminal.as_ref() else {
            return;
        };
        let Ok(parser) = term.parser.lock() else {
            return;
        };
        let screen = parser.screen();
        let (rows, cols) = screen.size();
        let mut y = rect.y + 24.0;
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
                self.draw_text(trimmed, RectF { x: rect.x + 8.0, y, w: rect.w - 16.0, h: line_h }, &self.font_mono, C_TEXT, false);
            }
            y += line_h;
        }

        if app.focus == FocusArea::Terminal {
            let (cr, cc) = screen.cursor_position();
            let cx = rect.x + 8.0 + cc as f32 * 7.6;
            let cy = rect.y + 24.0 + cr as f32 * line_h;
            if cy + line_h <= rect.y + rect.h {
                self.fill_rect(RectF { x: cx, y: cy, w: 7.5, h: line_h }, rgba(0x35, 0x84, 0xe4, 0.7));
            }
        }
    }

    fn draw_status_bar(&self, app: &AppState, rect: RectF) {
        self.fill_rect(rect, C_HEADER);
        self.fill_rect(RectF { x: rect.x, y: rect.y, w: rect.w, h: 1.0 }, C_BORDER);
        let pane = app.tab().active();
        let mut msg = format!("{} items", pane.filtered.len());
        if pane.auto_list {
            msg.push_str(&format!("  •  Auto List (>{})", app.settings.auto_list_threshold));
        }
        if let Some(toast) = app.toast.as_ref() {
            msg.push_str(&format!("  •  {toast}"));
        }
        self.draw_text(&msg, RectF { x: rect.x + 10.0, y: rect.y, w: rect.w - 20.0, h: rect.h }, &self.font_small, C_DIM, false);
    }

    fn draw_button(&self, rect: RectF, label: &str, active: bool) {
        self.fill_round(rect, 6.0, if active { C_ACCENT } else { C_BTN_BG });
        self.draw_text(label, RectF { x: rect.x + 6.0, y: rect.y, w: rect.w - 12.0, h: rect.h }, &self.font_bold, C_TEXT, false);
    }

    fn fill_rect(&self, r: RectF, color: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&color);
            self.rt.FillRectangle(&D2D_RECT_F { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h }, &self.brush);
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

    fn draw_text(&self, text: &str, r: RectF, fmt: &IDWriteTextFormat, color: D2D1_COLOR_F, align_right: bool) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let _ = fmt.SetTextAlignment(if align_right { DWRITE_TEXT_ALIGNMENT_TRAILING } else { DWRITE_TEXT_ALIGNMENT_LEADING });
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
