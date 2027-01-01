use crate::conpty::ConPtyTerminal;
use crate::fs_win::{self, FileEntry, UndoAction, UndoStack};
use crate::settings::{AppSettings, SortField, ViewMode};
use crate::watcher::DirWatcher;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, MessageBoxW, PostMessageW, SystemParametersInfoW,
    TrackPopupMenu, IDYES, MB_ICONWARNING, MB_YESNO, MF_SEPARATOR, MF_STRING,
    SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, WM_APP,
};

pub const WM_APP_SHA_DONE: u32 = WM_APP + 3;
pub const WM_APP_DIR_SIZES: u32 = WM_APP + 4;

pub const HEADER_H: f32 = 46.0;
pub const TABBAR_H: f32 = 30.0;
pub const STATUS_H: f32 = 26.0;
pub const FILTER_H: f32 = 38.0;
pub const TERM_H: f32 = 228.0;
pub const INFO_W: f32 = 272.0;
pub const ROW_H: f32 = 30.0;
pub const SIDEBAR_ROW_H: f32 = 28.0;
pub const LIST_HEADER_H: f32 = 28.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusArea {
    Pane,
    PathBar,
    FilterBar,
    Terminal,
}

#[derive(Debug, Clone, Copy)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    pub fn from_points(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        let min_x = x1.min(x2);
        let min_y = y1.min(y2);
        Self {
            x: min_x,
            y: min_y,
            w: (x1.max(x2) - min_x).abs(),
            h: (y1.max(y2) - min_y).abs(),
        }
    }

    pub fn intersects(&self, other: &RectF) -> bool {
        self.x < other.x + other.w
            && self.x + self.w > other.x
            && self.y < other.y + other.h
            && self.y + self.h > other.y
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DragSelect {
    pub is_right: bool,
    pub start_x: f32,
    pub start_y: f32,
    pub cur_x: f32,
    pub cur_y: f32,
    pub active: bool, // becomes true once dragged > 5 DIPs
}

impl DragSelect {
    pub fn rect(&self) -> RectF {
        RectF::from_points(self.start_x, self.start_y, self.cur_x, self.cur_y)
    }
}

pub struct PaneState {
    pub dir: PathBuf,
    pub entries: Vec<FileEntry>,
    pub filtered: Vec<usize>,
    pub selected: Option<usize>,       // primary / anchor index in `filtered`
    pub selected_set: HashSet<usize>,  // multi-selection indices in `filtered`
    pub scroll_y: f32,
    pub scroll_target_y: f32,
    pub scroll_tau: f32,
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
    pub auto_list: bool,
    pub error: Option<String>,
}

impl PaneState {
    pub fn new(dir: PathBuf, settings: &AppSettings) -> Self {
        let mut p = Self {
            dir,
            entries: Vec::new(),
            filtered: Vec::new(),
            selected: None,
            selected_set: HashSet::new(),
            scroll_y: 0.0,
            scroll_target_y: 0.0,
            scroll_tau: 0.085,
            back: Vec::new(),
            forward: Vec::new(),
            auto_list: false,
            error: None,
        };
        p.reload(settings, "");
        p
    }

    pub fn reload(&mut self, settings: &AppSettings, filter_query: &str) {
        self.reload_keep_scroll(settings, filter_query, false);
    }

    pub fn reload_keep_scroll(&mut self, settings: &AppSettings, filter_query: &str, keep_scroll: bool) {
        let prev_scroll = self.scroll_y;
        match fs_win::read_directory_fast(
            &self.dir,
            settings.show_hidden,
            settings.sort_by,
            settings.sort_ascending,
        ) {
            Ok(list) => {
                self.auto_list =
                    list.len() > settings.auto_list_threshold && settings.view_mode == ViewMode::Grid;
                self.entries = list;
                self.error = None;
            }
            Err(e) => {
                self.entries.clear();
                self.error = Some(e.to_string());
            }
        }
        self.apply_filter(filter_query);
        if keep_scroll {
            self.scroll_y = prev_scroll;
            self.scroll_target_y = prev_scroll;
        } else {
            self.scroll_y = 0.0;
            self.scroll_target_y = 0.0;
            self.clear_selection();
        }
    }

    pub fn clear_selection(&mut self) {
        self.selected = None;
        self.selected_set.clear();
    }

    pub fn select_single(&mut self, idx: usize) {
        self.selected = Some(idx);
        self.selected_set.clear();
        self.selected_set.insert(idx);
    }

    pub fn toggle_select(&mut self, idx: usize) {
        if !self.selected_set.remove(&idx) {
            self.selected_set.insert(idx);
            self.selected = Some(idx);
        } else if self.selected == Some(idx) {
            self.selected = self.selected_set.iter().next().copied();
        }
    }

    pub fn select_range(&mut self, target: usize) {
        let anchor = self.selected.unwrap_or(0);
        let lo = anchor.min(target);
        let hi = anchor.max(target);
        self.selected_set.clear();
        for i in lo..=hi {
            if i < self.filtered.len() {
                self.selected_set.insert(i);
            }
        }
        self.selected = Some(target);
    }

    pub fn select_all(&mut self) {
        self.selected_set.clear();
        for i in 0..self.filtered.len() {
            self.selected_set.insert(i);
        }
        if !self.filtered.is_empty() && self.selected.is_none() {
            self.selected = Some(0);
        }
    }

    pub fn is_selected(&self, idx: usize) -> bool {
        self.selected_set.contains(&idx) || self.selected == Some(idx)
    }

    pub fn selected_entries(&self) -> Vec<FileEntry> {
        if !self.selected_set.is_empty() {
            let mut idxs: Vec<usize> = self.selected_set.iter().copied().collect();
            idxs.sort_unstable();
            return idxs
                .into_iter()
                .filter_map(|f| self.filtered.get(f).and_then(|&e| self.entries.get(e)).cloned())
                .collect();
        }
        self.selected_entry().cloned().into_iter().collect()
    }

    pub fn apply_filter(&mut self, query: &str) {
        let q = query.to_lowercase();
        self.filtered.clear();
        for (idx, e) in self.entries.iter().enumerate() {
            if q.is_empty() || e.name_lower.contains(&q) {
                self.filtered.push(idx);
            }
        }
        let n = self.filtered.len();
        self.selected_set.retain(|&i| i < n);
        if let Some(sel) = self.selected {
            if sel >= n {
                self.selected = None;
            }
        }
    }

    pub fn selected_entry(&self) -> Option<&FileEntry> {
        let f_idx = self.selected?;
        let e_idx = *self.filtered.get(f_idx)?;
        self.entries.get(e_idx)
    }

    pub fn navigate(&mut self, dir: PathBuf, settings: &AppSettings, filter_query: &str) {
        if self.dir == dir {
            return;
        }
        self.back.push(self.dir.clone());
        self.forward.clear();
        self.dir = dir;
        self.reload(settings, filter_query);
    }

    pub fn go_back(&mut self, settings: &AppSettings, filter_query: &str) {
        if let Some(prev) = self.back.pop() {
            self.forward.push(self.dir.clone());
            self.dir = prev;
            self.reload(settings, filter_query);
        }
    }

    pub fn go_forward(&mut self, settings: &AppSettings, filter_query: &str) {
        if let Some(next) = self.forward.pop() {
            self.back.push(self.dir.clone());
            self.dir = next;
            self.reload(settings, filter_query);
        }
    }

    pub fn go_up(&mut self, settings: &AppSettings, filter_query: &str) {
        if let Some(parent) = self.dir.parent().map(|p| p.to_path_buf()) {
            self.navigate(parent, settings, filter_query);
        }
    }

    pub fn effective_mode(&self, settings: &AppSettings) -> ViewMode {
        if self.auto_list {
            ViewMode::List
        } else {
            settings.view_mode
        }
    }

    pub fn total_content_height(&self, rect: RectF, settings: &AppSettings) -> f32 {
        match self.effective_mode(settings) {
            ViewMode::List => self.filtered.len() as f32 * ROW_H,
            ViewMode::Grid => {
                let cell_w = settings.icon_size + 52.0;
                let cell_h = settings.icon_size + 46.0;
                let cols = ((rect.w - 24.0) / cell_w).floor().max(1.0) as usize;
                let rows = (self.filtered.len() + cols - 1) / cols;
                rows as f32 * cell_h + 16.0
            }
        }
    }

    pub fn max_scroll(&self, rect: RectF, settings: &AppSettings) -> f32 {
        let viewport = match self.effective_mode(settings) {
            ViewMode::List => (rect.h - LIST_HEADER_H - 4.0).max(1.0),
            ViewMode::Grid => (rect.h - 8.0).max(1.0),
        };
        (self.total_content_height(rect, settings) - viewport).max(0.0)
    }

    pub fn ensure_visible(&mut self, idx: usize, rect: RectF, settings: &AppSettings) {
        let max_s = self.max_scroll(rect, settings);
        let (item_top, item_bot, view_h) = match self.effective_mode(settings) {
            ViewMode::List => {
                let top = idx as f32 * ROW_H;
                (top, top + ROW_H, (rect.h - LIST_HEADER_H - 4.0).max(ROW_H))
            }
            ViewMode::Grid => {
                let cell_w = settings.icon_size + 52.0;
                let cell_h = settings.icon_size + 46.0;
                let cols = ((rect.w - 24.0) / cell_w).floor().max(1.0) as usize;
                let row = idx / cols;
                let top = row as f32 * cell_h;
                (top, top + cell_h, (rect.h - 8.0).max(cell_h))
            }
        };
        if item_top < self.scroll_target_y {
            self.scroll_target_y = item_top.clamp(0.0, max_s);
        } else if item_bot > self.scroll_target_y + view_h {
            self.scroll_target_y = (item_bot - view_h).clamp(0.0, max_s);
        }
    }

    pub fn step_scroll(&mut self, dt_secs: f32) -> bool {
        let diff = self.scroll_target_y - self.scroll_y;
        if diff.abs() < 0.25 {
            self.scroll_y = self.scroll_target_y;
            return false;
        }
        let tau = self.scroll_tau.max(0.012);
        let alpha = 1.0 - (-dt_secs / tau).exp();
        self.scroll_y += diff * alpha;
        true
    }
}

pub struct TabState {
    pub left: PaneState,
    pub right: Option<PaneState>,
    pub active_is_right: bool,
}

impl TabState {
    pub fn new(dir: PathBuf, settings: &AppSettings) -> Self {
        Self {
            left: PaneState::new(dir, settings),
            right: None,
            active_is_right: false,
        }
    }

    pub fn active(&self) -> &PaneState {
        if self.active_is_right {
            self.right.as_ref().unwrap_or(&self.left)
        } else {
            &self.left
        }
    }

    pub fn active_mut(&mut self) -> &mut PaneState {
        if self.active_is_right && self.right.is_some() {
            self.right.as_mut().unwrap()
        } else {
            &mut self.left
        }
    }

    pub fn other_dir(&self) -> Option<PathBuf> {
        if self.active_is_right {
            Some(self.left.dir.clone())
        } else {
            self.right.as_ref().map(|r| r.dir.clone())
        }
    }

    pub fn title(&self) -> String {
        let dir = &self.active().dir;
        dir.file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| dir.to_string_lossy().into_owned())
    }
}

#[derive(Debug, Clone)]
pub struct SidebarItem {
    pub label: String,
    pub path: PathBuf,
    pub section: u8,
    pub rect: RectF,
}

#[derive(Debug, Clone)]
pub struct BreadcrumbCrumb {
    pub label: String,
    pub path: PathBuf,
    pub rect: RectF,
}

pub struct Layout {
    pub sidebar_rect: RectF,
    pub divider_rect: RectF,
    pub header_rect: RectF,
    pub tabbar_rect: RectF,
    pub left_pane_rect: RectF,
    pub right_pane_rect: Option<RectF>,
    pub info_rect: Option<RectF>,
    pub filter_rect: Option<RectF>,
    pub term_rect: Option<RectF>,
    pub status_rect: RectF,
    pub btn_back: RectF,
    pub btn_fwd: RectF,
    pub btn_up: RectF,
    pub path_rect: RectF,
    pub btn_filter: RectF,
    pub btn_term: RectF,
    pub btn_split: RectF,
    pub btn_info: RectF,
    pub btn_theme: RectF,
    pub btn_view: RectF,
    pub btn_new_tab: RectF,
    pub btn_min: RectF,
    pub btn_max: RectF,
    pub btn_close: RectF,
}

pub struct AppState {
    pub hwnd: HWND,
    pub dpi: f32,
    pub width: f32,
    pub height: f32,
    pub mouse_x: f32,
    pub mouse_y: f32,
    pub settings: AppSettings,
    pub undo: UndoStack,
    pub tabs: Vec<TabState>,
    pub active_tab: usize,
    pub focus: FocusArea,
    pub path_input: String,
    pub breadcrumbs: Vec<BreadcrumbCrumb>,
    pub filter_open: bool,
    pub filter_query: String,
    pub info_open: bool,
    pub term_open: bool,
    pub terminal: Option<ConPtyTerminal>,
    pub watcher: Option<DirWatcher>,
    pub places: Vec<(String, PathBuf)>,
    pub drives: Vec<PathBuf>,
    pub sidebar_items: Vec<SidebarItem>,
    pub sha_btn_rect: Option<RectF>,
    pub dragging_sidebar: bool,
    pub dragging_scrollbar: Option<bool>,
    pub drag_select: Option<DragSelect>,
    pub typeahead: String,
    pub typeahead_last_ms: u64,
    pub toast: Option<String>,
    pub sha_result: Arc<Mutex<Option<(PathBuf, String)>>>,
    pub sha_display: String,
    pub info_snippet: String,
    pub dir_sizes: Arc<Mutex<HashMap<PathBuf, u64>>>,
    pub size_scan_gen: Arc<AtomicU64>,
    pub last_click_time: u64,
    pub last_click_idx: Option<(bool, usize)>,
    pub animations_enabled: bool,
    pub last_anim_instant: Option<Instant>,
    pub is_animating: bool,
}

impl AppState {
    pub fn new(hwnd: HWND, dpi: f32, initial_dir: PathBuf) -> Self {
        let settings = AppSettings::load();
        let tab = TabState::new(initial_dir.clone(), &settings);
        let path_input = initial_dir.to_string_lossy().into_owned();
        let animations_enabled = query_windows_animations_enabled();
        let watcher = DirWatcher::watch(&initial_dir, hwnd);
        let s = Self {
            hwnd,
            dpi,
            width: 1240.0,
            height: 780.0,
            mouse_x: -1.0,
            mouse_y: -1.0,
            settings,
            undo: UndoStack::default(),
            tabs: vec![tab],
            active_tab: 0,
            focus: FocusArea::Pane,
            path_input,
            breadcrumbs: Vec::new(),
            filter_open: false,
            filter_query: String::new(),
            info_open: false,
            term_open: false,
            terminal: None,
            watcher,
            places: fs_win::default_places(),
            drives: fs_win::enumerate_drives(),
            sidebar_items: Vec::new(),
            sha_btn_rect: None,
            dragging_sidebar: false,
            dragging_scrollbar: None,
            drag_select: None,
            typeahead: String::new(),
            typeahead_last_ms: 0,
            toast: None,
            sha_result: Arc::new(Mutex::new(None)),
            sha_display: String::new(),
            info_snippet: String::new(),
            dir_sizes: Arc::new(Mutex::new(HashMap::new())),
            size_scan_gen: Arc::new(AtomicU64::new(0)),
            last_click_time: 0,
            last_click_idx: None,
            animations_enabled,
            last_anim_instant: None,
            is_animating: false,
        };
        s.apply_window_titlebar_theme();
        s.spawn_dir_size_scan();
        s
    }

    pub fn update_watcher(&mut self) {
        let dir = self.tab().active().dir.clone();
        if self.watcher.as_ref().map(|w| w.dir() == dir.as_path()).unwrap_or(false) {
            return;
        }
        self.watcher = DirWatcher::watch(&dir, self.hwnd);
    }

    pub fn on_fs_changed(&mut self) {
        let cfg = self.settings.clone();
        let fq = self.filter_query.clone();
        let tab = self.tab_mut();
        tab.left.reload_keep_scroll(&cfg, &fq, true);
        if let Some(r) = tab.right.as_mut() {
            r.reload_keep_scroll(&cfg, &fq, true);
        }
    }

    pub fn apply_window_titlebar_theme(&self) {
        let dark = BOOL(if self.settings.dark_mode { 1 } else { 0 });
        unsafe {
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const _ as *const core::ffi::c_void,
                core::mem::size_of::<BOOL>() as u32,
            );
        }
    }

    pub fn toggle_theme(&mut self) {
        self.settings.dark_mode = !self.settings.dark_mode;
        self.settings.save();
        self.apply_window_titlebar_theme();
    }

    pub fn spawn_dir_size_scan(&self) {
        let dirs: Vec<PathBuf> = self
            .tab()
            .active()
            .entries
            .iter()
            .filter(|e| e.is_dir && !e.is_symlink)
            .take(80)
            .map(|e| e.path.clone())
            .collect();
        if dirs.is_empty() {
            return;
        }
        let gen = self.size_scan_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let gen_arc = self.size_scan_gen.clone();
        let map_arc = self.dir_sizes.clone();
        let hwnd_raw = self.hwnd.0 as usize;

        thread::spawn(move || {
            for (i, d) in dirs.into_iter().enumerate() {
                if gen_arc.load(Ordering::Relaxed) != gen {
                    return;
                }
                let already = map_arc.lock().ok().map(|m| m.contains_key(&d)).unwrap_or(false);
                if already {
                    continue;
                }
                let sz = fs_win::folder_size_fast(&d, 15_000);
                if let Ok(mut m) = map_arc.lock() {
                    m.insert(d, sz);
                }
                if i < 6 || i % 4 == 0 {
                    unsafe {
                        let _ = PostMessageW(
                            HWND(hwnd_raw as *mut _),
                            WM_APP_DIR_SIZES,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            }
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd_raw as *mut _),
                    WM_APP_DIR_SIZES,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
    }

    pub fn tab(&self) -> &TabState {
        &self.tabs[self.active_tab]
    }

    pub fn tab_mut(&mut self) -> &mut TabState {
        &mut self.tabs[self.active_tab]
    }

    pub fn compute_layout(&self) -> Layout {
        let sw = self.settings.sidebar_width.clamp(150.0, 380.0);
        let sidebar_rect = RectF { x: 0.0, y: 0.0, w: sw, h: self.height };
        let divider_rect = RectF { x: sw - 3.0, y: 0.0, w: 6.0, h: self.height };

        let cx = sw;
        let cw = (self.width - sw).max(200.0);
        let header_rect = RectF { x: cx, y: 0.0, w: cw, h: HEADER_H };
        let tabbar_h = if self.tabs.len() > 1 { TABBAR_H } else { 0.0 };
        let tabbar_rect = RectF { x: cx, y: HEADER_H, w: cw, h: tabbar_h };

        let mut bottom_y = self.height - STATUS_H;
        let status_rect = RectF { x: cx, y: bottom_y, w: cw, h: STATUS_H };

        let term_rect = if self.term_open {
            bottom_y -= TERM_H;
            Some(RectF { x: cx, y: bottom_y, w: cw, h: TERM_H })
        } else {
            None
        };

        let filter_rect = if self.filter_open {
            bottom_y -= FILTER_H;
            Some(RectF { x: cx, y: bottom_y, w: cw, h: FILTER_H })
        } else {
            None
        };

        let content_top = HEADER_H + tabbar_h;
        let content_h = (bottom_y - content_top).max(60.0);

        let (panes_w, info_rect) = if self.info_open {
            let iw = INFO_W.min(cw * 0.4);
            let ir = RectF { x: cx + cw - iw, y: content_top, w: iw, h: content_h };
            (cw - iw, Some(ir))
        } else {
            (cw, None)
        };

        let (left_pane_rect, right_pane_rect) = if self.tab().right.is_some() {
            let half = (panes_w * 0.5).floor();
            (
                RectF { x: cx, y: content_top, w: half, h: content_h },
                Some(RectF { x: cx + half, y: content_top, w: panes_w - half, h: content_h }),
            )
        } else {
            (RectF { x: cx, y: content_top, w: panes_w, h: content_h }, None)
        };

        let by = 7.0;
        let bh = 32.0;
        let bw = 32.0;
        let btn_back = RectF { x: cx + 10.0, y: by, w: bw, h: bh };
        let btn_fwd = RectF { x: cx + 44.0, y: by, w: bw, h: bh };
        let btn_up = RectF { x: cx + 78.0, y: by, w: bw, h: bh };

        let right_edge = cx + cw - 10.0;
        let wbw = 28.0;
        let wby = 9.0;
        let btn_close = RectF { x: right_edge - wbw, y: wby, w: wbw, h: wbw };
        let btn_max = RectF { x: btn_close.x - 34.0, y: wby, w: wbw, h: wbw };
        let btn_min = RectF { x: btn_max.x - 34.0, y: wby, w: wbw, h: wbw };

        let btn_view = RectF { x: btn_min.x - 42.0, y: by, w: bw, h: bh };
        let btn_theme = RectF { x: btn_view.x - 36.0, y: by, w: bw, h: bh };
        let btn_info = RectF { x: btn_theme.x - 36.0, y: by, w: bw, h: bh };
        let btn_split = RectF { x: btn_info.x - 36.0, y: by, w: bw, h: bh };
        let btn_term = RectF { x: btn_split.x - 36.0, y: by, w: bw, h: bh };
        let btn_filter = RectF { x: btn_term.x - 36.0, y: by, w: bw, h: bh };

        let path_x = btn_up.x + bw + 12.0;
        let path_w = (btn_filter.x - 12.0 - path_x).max(100.0);
        let path_rect = RectF { x: path_x, y: by, w: path_w, h: bh };

        let btn_new_tab = RectF { x: sw - 40.0, y: by, w: bw, h: bh };

        Layout {
            sidebar_rect,
            divider_rect,
            header_rect,
            tabbar_rect,
            left_pane_rect,
            right_pane_rect,
            info_rect,
            filter_rect,
            term_rect,
            status_rect,
            btn_back,
            btn_fwd,
            btn_up,
            path_rect,
            btn_filter,
            btn_term,
            btn_split,
            btn_info,
            btn_theme,
            btn_view,
            btn_new_tab,
            btn_min,
            btn_max,
            btn_close,
        }
    }

    pub fn sync_path_and_terminal(&mut self) {
        let dir = self.tab().active().dir.clone();
        self.path_input = dir.to_string_lossy().into_owned();
        if self.term_open {
            if let Some(term) = self.terminal.as_mut() {
                term.sync_dir(&dir);
            }
        }
        self.refresh_info_snippet();
        self.update_watcher();
        self.spawn_dir_size_scan();
    }

    pub fn refresh_info_snippet(&mut self) {
        self.sha_display.clear();
        self.info_snippet.clear();
        let Some(entry) = self.tab().active().selected_entry().cloned() else {
            return;
        };
        if entry.is_dir || entry.size > 2 * 1024 * 1024 {
            return;
        }
        if let Ok(bytes) = read_head(&entry.path, 1200) {
            if !bytes.contains(&0) {
                self.info_snippet = String::from_utf8_lossy(&bytes).into_owned();
            }
        }
    }

    pub fn update_drag_selection(&mut self) {
        let Some(ds) = self.drag_select else {
            return;
        };
        if !ds.active {
            return;
        }
        let layout = self.compute_layout();
        let rect = if ds.is_right {
            layout.right_pane_rect.unwrap_or(layout.left_pane_rect)
        } else {
            layout.left_pane_rect
        };
        let drag_r = ds.rect();
        let settings = self.settings.clone();
        let tab = self.tab_mut();
        tab.active_is_right = ds.is_right;
        let pane = if ds.is_right {
            tab.right.as_mut().unwrap_or(&mut tab.left)
        } else {
            &mut tab.left
        };

        pane.selected_set.clear();
        let mut first_hit = None;

        match pane.effective_mode(&settings) {
            ViewMode::List => {
                let list_top = rect.y + LIST_HEADER_H + 1.0;
                let n = pane.filtered.len();
                for f_idx in 0..n {
                    let ry = list_top + f_idx as f32 * ROW_H - pane.scroll_y;
                    if ry + ROW_H < rect.y || ry > rect.y + rect.h {
                        continue;
                    }
                    let row_r = RectF { x: rect.x, y: ry, w: rect.w - 12.0, h: ROW_H };
                    if drag_r.intersects(&row_r) {
                        pane.selected_set.insert(f_idx);
                        if first_hit.is_none() {
                            first_hit = Some(f_idx);
                        }
                    }
                }
            }
            ViewMode::Grid => {
                let cell_w = settings.icon_size + 52.0;
                let cell_h = settings.icon_size + 46.0;
                let cols = ((rect.w - 24.0) / cell_w).floor().max(1.0) as usize;
                for f_idx in 0..pane.filtered.len() {
                    let col = f_idx % cols;
                    let row = f_idx / cols;
                    let cx = rect.x + 10.0 + col as f32 * cell_w;
                    let cy = rect.y + 10.0 + row as f32 * cell_h - pane.scroll_y;
                    if cy + cell_h < rect.y || cy > rect.y + rect.h {
                        continue;
                    }
                    let cell_r = RectF { x: cx, y: cy, w: cell_w - 8.0, h: cell_h - 8.0 };
                    if drag_r.intersects(&cell_r) {
                        pane.selected_set.insert(f_idx);
                        if first_hit.is_none() {
                            first_hit = Some(f_idx);
                        }
                    }
                }
            }
        }
        pane.selected = first_hit;
    }

    /// Keyboard type-ahead in active pane: jumps to matching item and auto-scrolls smoothly.
    pub fn handle_typeahead_char(&mut self, ch: char, now_ms: u64) -> bool {
        if now_ms.saturating_sub(self.typeahead_last_ms) > 900 {
            self.typeahead.clear();
        }
        self.typeahead_last_ms = now_ms;
        self.typeahead.push(ch.to_ascii_lowercase());

        let q = self.typeahead.clone();
        let layout = self.compute_layout();
        let is_right = self.tab().active_is_right;
        let rect = if is_right {
            layout.right_pane_rect.unwrap_or(layout.left_pane_rect)
        } else {
            layout.left_pane_rect
        };
        let settings = self.settings.clone();
        let anim_on = self.animations_enabled;

        let pane = self.tab_mut().active_mut();
        let matched = pane
            .filtered
            .iter()
            .enumerate()
            .find(|(_, &e_idx)| pane.entries[e_idx].name_lower.starts_with(&q))
            .or_else(|| {
                pane.filtered
                    .iter()
                    .enumerate()
                    .find(|(_, &e_idx)| pane.entries[e_idx].name_lower.contains(&q))
            })
            .map(|(f_idx, _)| f_idx);

        if let Some(idx) = matched {
            pane.select_single(idx);
            pane.ensure_visible(idx, rect, &settings);
            if !anim_on {
                pane.scroll_y = pane.scroll_target_y;
            }
            let need = anim_on && (pane.scroll_target_y - pane.scroll_y).abs() > 0.5;
            self.refresh_info_snippet();
            return need;
        }
        false
    }

    pub fn toggle_split(&mut self) {
        let cfg = self.settings.clone();
        let fq = self.filter_query.clone();
        let tab = self.tab_mut();
        if tab.right.is_some() {
            tab.right = None;
            tab.active_is_right = false;
        } else {
            let dir = tab.left.dir.clone();
            tab.right = Some(PaneState::new(dir, &cfg));
            tab.active_is_right = true;
            if !fq.is_empty() {
                if let Some(r) = tab.right.as_mut() {
                    r.apply_filter(&fq);
                }
            }
        }
        self.sync_path_and_terminal();
    }

    pub fn toggle_terminal(&mut self) {
        self.term_open = !self.term_open;
        if self.term_open {
            let dir = self.tab().active().dir.clone();
            let layout = self.compute_layout();
            let (cols, rows) = term_grid_dims(layout.term_rect.unwrap());
            if self.terminal.is_none() {
                match ConPtyTerminal::spawn(&dir, cols, rows, self.hwnd) {
                    Ok(t) => self.terminal = Some(t),
                    Err(e) => {
                        self.toast = Some(e);
                        self.term_open = false;
                        return;
                    }
                }
            } else if let Some(t) = self.terminal.as_mut() {
                t.resize(cols, rows);
                t.sync_dir(&dir);
            }
            self.focus = FocusArea::Terminal;
        } else if self.focus == FocusArea::Terminal {
            self.focus = FocusArea::Pane;
        }
    }

    pub fn toggle_filter(&mut self) {
        self.filter_open = !self.filter_open;
        if self.filter_open {
            self.focus = FocusArea::FilterBar;
        } else {
            self.filter_query.clear();
            self.apply_filter_to_active_tab();
            self.focus = FocusArea::Pane;
        }
    }

    pub fn apply_filter_to_active_tab(&mut self) {
        let q = self.filter_query.clone();
        let tab = self.tab_mut();
        tab.left.apply_filter(&q);
        if let Some(r) = tab.right.as_mut() {
            r.apply_filter(&q);
        }
    }

    pub fn toggle_view_mode(&mut self) {
        self.settings.view_mode = match self.settings.view_mode {
            ViewMode::List => ViewMode::Grid,
            ViewMode::Grid => ViewMode::List,
        };
        self.settings.save();
        self.reload_all_tabs();
    }

    pub fn adjust_zoom(&mut self, delta: Option<f32>) {
        self.settings.icon_size = match delta {
            Some(d) => (self.settings.icon_size + d).clamp(32.0, 128.0),
            None => 56.0,
        };
        self.settings.save();
    }

    pub fn toggle_hidden(&mut self) {
        self.settings.show_hidden = !self.settings.show_hidden;
        self.settings.save();
        self.reload_all_tabs();
    }

    pub fn cycle_sort(&mut self, field: SortField) {
        if self.settings.sort_by == field {
            self.settings.sort_ascending = !self.settings.sort_ascending;
        } else {
            self.settings.sort_by = field;
            self.settings.sort_ascending = true;
        }
        self.settings.save();
        self.reload_all_tabs();
    }

    pub fn reload_all_tabs(&mut self) {
        let cfg = self.settings.clone();
        let fq = self.filter_query.clone();
        for tab in &mut self.tabs {
            tab.left.reload(&cfg, &fq);
            if let Some(r) = tab.right.as_mut() {
                r.reload(&cfg, &fq);
            }
        }
        self.spawn_dir_size_scan();
    }

    pub fn open_new_tab(&mut self, dir: PathBuf) {
        let tab = TabState::new(dir, &self.settings);
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
        self.sync_path_and_terminal();
    }

    pub fn close_active_tab(&mut self) {
        if self.tabs.len() <= 1 {
            return;
        }
        self.tabs.remove(self.active_tab);
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        }
        self.sync_path_and_terminal();
    }

    pub fn open_in_split(&mut self, path: PathBuf) {
        let target = if path.is_dir() {
            path
        } else {
            path.parent().map(|p| p.to_path_buf()).unwrap_or(path)
        };
        let cfg = self.settings.clone();
        let fq = self.filter_query.clone();
        let tab = self.tab_mut();
        if tab.right.is_none() {
            tab.right = Some(PaneState::new(target, &cfg));
            tab.active_is_right = true;
        } else if tab.active_is_right {
            tab.left.navigate(target, &cfg, &fq);
            tab.active_is_right = false;
        } else if let Some(r) = tab.right.as_mut() {
            r.navigate(target, &cfg, &fq);
            tab.active_is_right = true;
        }
        self.sync_path_and_terminal();
    }

    pub fn trigger_sha256(&mut self) {
        let Some(entry) = self.tab().active().selected_entry().cloned() else {
            return;
        };
        if entry.is_dir {
            self.sha_display = "Folders do not have a SHA-256 hash".to_string();
            return;
        }
        self.sha_display = "Calculating (CNG)…".to_string();
        let slot = self.sha_result.clone();
        let hwnd_raw = self.hwnd.0 as usize;
        let path = entry.path;
        thread::spawn(move || {
            let res = fs_win::calculate_sha256_cng(&path).unwrap_or_else(|e| e);
            if let Ok(mut g) = slot.lock() {
                *g = Some((path, res));
            }
            unsafe {
                let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_APP_SHA_DONE, WPARAM(0), LPARAM(0));
            }
        });
    }

    pub fn poll_background_results(&mut self) {
        let pending_dir = self
            .terminal
            .as_ref()
            .and_then(|term| term.pending_cd.lock().ok().and_then(|mut g| g.take()));
        if let Some(dir) = pending_dir {
            let cfg = self.settings.clone();
            let fq = self.filter_query.clone();
            self.tab_mut().active_mut().navigate(dir, &cfg, &fq);
            self.path_input = self.tab().active().dir.to_string_lossy().into_owned();
            self.update_watcher();
            self.spawn_dir_size_scan();
        }
        if let Ok(mut g) = self.sha_result.lock() {
            if let Some((_, hash)) = g.take() {
                self.sha_display = hash;
            }
        }
    }

    pub fn apply_context_menu_cmd(&mut self, cmd: i32, entries: Vec<FileEntry>) -> Vec<PathBuf> {
        let Some(primary) = entries.first().cloned() else {
            return Vec::new();
        };
        match cmd {
            1 => self.activate_entry(primary),
            2 => self.open_in_split(primary.path),
            3 => {
                let s = primary.path.to_string_lossy().into_owned();
                let pinned = self.settings.toggle_pin(&s);
                self.toast = Some(if pinned {
                    "Pinned to Sidebar".to_string()
                } else {
                    "Unpinned from Sidebar".to_string()
                });
            }
            4 => self.copy_or_move_many(entries.into_iter().map(|e| e.path).collect(), false),
            5 => self.copy_or_move_many(entries.into_iter().map(|e| e.path).collect(), true),
            6 => self.duplicate_selected(),
            7 => match fs_win::create_symlink_for(&primary.path) {
                Ok(link) => {
                    self.undo.push(UndoAction::Created { path: link });
                    self.reload_all_tabs();
                    self.toast = Some("Created symlink".to_string());
                }
                Err(e) => self.toast = Some(format!("Symlink failed (enable Developer Mode): {e}")),
            },
            8 => {
                let mut ok_count = 0usize;
                for e in &entries {
                    if fs_win::trash_path(&e.path).is_ok() {
                        ok_count += 1;
                    }
                }
                self.reload_all_tabs();
                self.toast = Some(format!("Moved {ok_count} item(s) to Recycle Bin"));
            }
            9 => return entries.into_iter().map(|e| e.path).collect(),
            _ => {}
        }
        Vec::new()
    }

    pub fn execute_permanent_delete_many(&mut self, paths: Vec<PathBuf>) {
        let mut deleted = 0usize;
        for p in paths {
            if fs_win::permanent_delete(&p).is_ok() {
                deleted += 1;
            }
        }
        self.reload_all_tabs();
        self.toast = Some(format!("Permanently deleted {deleted} item(s)"));
    }

    pub fn activate_entry(&mut self, entry: FileEntry) {
        if entry.is_dir {
            let cfg = self.settings.clone();
            let fq = self.filter_query.clone();
            self.tab_mut().active_mut().navigate(entry.path, &cfg, &fq);
            self.sync_path_and_terminal();
        } else {
            fs_win::open_default(&entry.path);
        }
    }

    pub fn copy_or_move_many(&mut self, srcs: Vec<PathBuf>, is_move: bool) {
        let Some(dest_dir) = self.tab().other_dir() else {
            self.toast = Some("Open Split View (F3) first".to_string());
            return;
        };
        let mut count = 0usize;
        for src in srcs {
            let res = if is_move {
                fs_win::move_to_dir(&src, &dest_dir).map(|dest| {
                    self.undo.push(UndoAction::Move { from: src, to: dest });
                })
            } else {
                fs_win::copy_recursive(&src, &dest_dir).map(|dest| {
                    self.undo.push(UndoAction::Created { path: dest });
                })
            };
            if res.is_ok() {
                count += 1;
            }
        }
        self.reload_all_tabs();
        self.toast = Some(format!(
            "{} {count} item(s) to other pane",
            if is_move { "Moved" } else { "Copied" }
        ));
    }

    pub fn duplicate_selected(&mut self) {
        let Some(entry) = self.tab().active().selected_entry().cloned() else {
            return;
        };
        match fs_win::duplicate_path(&entry.path) {
            Ok(dest) => {
                self.undo.push(UndoAction::Created { path: dest });
                self.reload_all_tabs();
                self.toast = Some("Duplicated item".to_string());
            }
            Err(e) => self.toast = Some(format!("Duplicate failed: {e}")),
        }
    }

    pub fn undo_last(&mut self) {
        match self.undo.undo_last() {
            Ok(Some(msg)) => {
                self.reload_all_tabs();
                self.toast = Some(msg);
            }
            Ok(None) => self.toast = Some("Nothing to undo".to_string()),
            Err(e) => self.toast = Some(format!("Undo failed: {e}")),
        }
    }
}

pub fn run_modal_context_menu(hwnd: HWND, x_phys: i32, y_phys: i32, count: usize) -> i32 {
    let mut pt = POINT { x: x_phys, y: y_phys };
    unsafe {
        let _ = ClientToScreen(hwnd, &mut pt);
        let Ok(hmenu) = CreatePopupMenu() else {
            return 0;
        };
        let add = |id: usize, label: &str| {
            let w: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
            let _ = AppendMenuW(hmenu, MF_STRING, id, PCWSTR(w.as_ptr()));
        };
        let suffix = if count > 1 { format!(" ({count} items)") } else { String::new() };
        add(1, "Open");
        add(2, "Open in Split View");
        add(3, "Pin / Unpin in Sidebar");
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
        add(4, &format!("Copy to Other Pane{suffix}"));
        add(5, &format!("Move to Other Pane{suffix}"));
        add(6, "Duplicate (Ctrl+Shift+D)");
        add(7, "Create Symlink");
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
        add(8, &format!("Move to Recycle Bin{suffix}"));
        add(9, &format!("Delete Permanently{suffix} (Shift+Del)…"));

        let chosen = TrackPopupMenu(
            hmenu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );
        let _ = DestroyMenu(hmenu);
        chosen.0
    }
}

pub fn run_modal_confirm_delete_many(hwnd: HWND, paths: &[PathBuf]) -> bool {
    let msg_text = if paths.len() == 1 {
        let name = paths[0].file_name().and_then(|n| n.to_str()).unwrap_or("item");
        format!("Permanently delete “{name}”?\nThis skips the Recycle Bin and cannot be undone.")
    } else {
        format!(
            "Permanently delete {} selected items?\nThis skips the Recycle Bin and cannot be undone.",
            paths.len()
        )
    };
    let msg: Vec<u16> = msg_text.encode_utf16().chain(std::iter::once(0)).collect();
    let title: Vec<u16> = "Delete Permanently"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let resp = unsafe {
        MessageBoxW(
            hwnd,
            PCWSTR(msg.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_YESNO | MB_ICONWARNING,
        )
    };
    resp == IDYES
}

fn query_windows_animations_enabled() -> bool {
    let mut enabled: BOOL = BOOL(1);
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut enabled as *mut _ as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if ok.is_ok() {
        enabled.as_bool()
    } else {
        true
    }
}

pub fn term_grid_dims(rect: RectF) -> (u16, u16) {
    let cols = ((rect.w - 16.0) / 7.8).floor().max(20.0) as u16;
    let rows = ((rect.h - 28.0) / 16.0).floor().max(4.0) as u16;
    (cols, rows)
}

fn read_head(path: &std::path::Path, max_bytes: usize) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; max_bytes];
    let n = f.read(&mut buf)?;
    buf.truncate(n);
    Ok(buf)
}
