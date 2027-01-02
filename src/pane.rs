use crate::archive::{self, ArchiveLocation};
use crate::events::UiEvent;
use crate::file_obj::FileObject;
use crate::fs_win::{self, FileEntry};
use crate::settings::{tag_name_to_id, AppSettings, SortField, ViewMode};
use crate::thumbnails;
use crate::watcher::DirWatcher;
use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::thread;

#[derive(Default)]
struct SmoothScrollState {
    target: f64,
    active: bool,
    last_frame_us: i64,
}

pub struct PaneModel {
    pub dir: PathBuf,
    pub archive: Option<ArchiveLocation>,
    pub back_stack: Vec<PathBuf>,
    pub fwd_stack: Vec<PathBuf>,
    pub entries: Vec<FileEntry>,
    pub error: Option<String>,
    pub auto_list: bool,
    pub watcher: Option<DirWatcher>,
}

#[derive(Clone)]
pub struct FilePane {
    pub root: gtk4::Box,
    pub stack: gtk4::Stack,
    pub list_scroll: gtk4::ScrolledWindow,
    pub grid_scroll: gtk4::ScrolledWindow,
    pub column_view: gtk4::ColumnView,
    pub grid_view: gtk4::GridView,
    pub status_page: adw::StatusPage,
    pub status_action_btn: gtk4::Button,
    pub archive_bar: gtk4::Box,
    pub archive_label: gtk4::Label,
    pub archive_extract_btn: gtk4::Button,
    pub archive_exit_btn: gtk4::Button,
    pub store: gio::ListStore,
    pub selection: gtk4::MultiSelection,
    pub model: Rc<RefCell<PaneModel>>,
    pub thumb_cache: Rc<RefCell<HashMap<PathBuf, gdk::MemoryTexture>>>,
    pub dir_sizes: Rc<RefCell<HashMap<PathBuf, u64>>>,
    list_scroll_anim: Rc<RefCell<SmoothScrollState>>,
    grid_scroll_anim: Rc<RefCell<SmoothScrollState>>,
    nav_anim: Rc<RefCell<Option<adw::TimedAnimation>>>,
}

impl FilePane {
    pub fn new(
        initial_dir: PathBuf,
        thumb_cache: Rc<RefCell<HashMap<PathBuf, gdk::MemoryTexture>>>,
        dir_sizes: Rc<RefCell<HashMap<PathBuf, u64>>>,
        on_request_thumb: Rc<dyn Fn(PathBuf, u32)>,
        on_drop_files: Rc<dyn Fn(Vec<PathBuf>, PathBuf, bool)>,
    ) -> Self {
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        root.set_hexpand(true);
        root.set_vexpand(true);

        let archive_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        archive_bar.set_margin_top(6);
        archive_bar.set_margin_bottom(6);
        archive_bar.set_margin_start(10);
        archive_bar.set_margin_end(10);
        archive_bar.set_visible(false);
        let archive_label = gtk4::Label::new(None);
        archive_label.set_xalign(0.0);
        archive_label.set_hexpand(true);
        archive_label.add_css_class("heading");
        let archive_extract_btn = gtk4::Button::with_label("Extract All Here");
        archive_extract_btn.add_css_class("suggested-action");
        let archive_exit_btn = gtk4::Button::with_label("Exit Archive");
        archive_bar.append(&archive_label);
        archive_bar.append(&archive_extract_btn);
        archive_bar.append(&archive_exit_btn);
        root.append(&archive_bar);

        let store = gio::ListStore::new::<FileObject>();
        let selection = gtk4::MultiSelection::new(Some(store.clone()));

        let column_view = build_column_view(&selection);
        let list_scroll = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .kinetic_scrolling(true)
            .child(&column_view)
            .build();
        let list_scroll_anim = attach_smooth_wheel_scroll(&list_scroll);

        let grid_view = build_grid_view(&selection, thumb_cache.clone(), on_request_thumb);
        let grid_scroll = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .kinetic_scrolling(true)
            .child(&grid_view)
            .build();
        let grid_scroll_anim = attach_smooth_wheel_scroll(&grid_scroll);

        let status_action_btn = gtk4::Button::with_label("Go Up");
        status_action_btn.set_halign(gtk4::Align::Center);
        status_action_btn.add_css_class("pill");
        let status_page = adw::StatusPage::builder()
            .icon_name("folder-symbolic")
            .title("Empty Folder")
            .description("There are no items in this location.")
            .child(&status_action_btn)
            .build();

        let stack = gtk4::Stack::new();
        stack.set_hexpand(true);
        stack.set_vexpand(true);
        stack.set_transition_type(gtk4::StackTransitionType::Crossfade);
        stack.set_transition_duration(200);
        stack.add_named(&list_scroll, Some("list"));
        stack.add_named(&grid_scroll, Some("grid"));
        stack.add_named(&status_page, Some("status"));
        root.append(&stack);

        let model = Rc::new(RefCell::new(PaneModel {
            dir: initial_dir,
            archive: None,
            back_stack: Vec::new(),
            fwd_stack: Vec::new(),
            entries: Vec::new(),
            error: None,
            auto_list: false,
            watcher: None,
        }));

        let drop_target = gtk4::DropTarget::new(
            gdk::FileList::static_type(),
            gdk::DragAction::COPY | gdk::DragAction::MOVE,
        );
        {
            let model_c = model.clone();
            drop_target.connect_drop(move |target, value, _, _| {
                if let Ok(fl) = value.get::<gdk::FileList>() {
                    let paths: Vec<PathBuf> = fl.files().into_iter().filter_map(|f| f.path()).collect();
                    if !paths.is_empty() {
                        let dest = model_c.borrow().dir.clone();
                        let is_move = target
                            .current_drop()
                            .map(|d| d.actions() == gdk::DragAction::MOVE)
                            .unwrap_or(false);
                        on_drop_files(paths, dest, is_move);
                        return true;
                    }
                }
                false
            });
        }
        root.add_controller(drop_target);

        Self {
            root,
            stack,
            list_scroll,
            grid_scroll,
            column_view,
            grid_view,
            status_page,
            status_action_btn,
            archive_bar,
            archive_label,
            archive_extract_btn,
            archive_exit_btn,
            store,
            selection,
            model,
            thumb_cache,
            dir_sizes,
            list_scroll_anim,
            grid_scroll_anim,
            nav_anim: Rc::new(RefCell::new(None)),
        }
    }

    pub fn dir(&self) -> PathBuf {
        self.model.borrow().dir.clone()
    }

    pub fn can_go_back(&self) -> bool {
        let m = self.model.borrow();
        !m.back_stack.is_empty() || m.archive.is_some()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.model.borrow().fwd_stack.is_empty()
    }

    pub fn can_go_up(&self) -> bool {
        let m = self.model.borrow();
        m.archive.is_some() || m.dir.parent().is_some()
    }

    fn reset_scroll_and_fade(&self) {
        self.list_scroll_anim.borrow_mut().active = false;
        self.grid_scroll_anim.borrow_mut().active = false;
        self.list_scroll.vadjustment().set_value(0.0);
        self.grid_scroll.vadjustment().set_value(0.0);

        // Keep the TimedAnimation alive in nav_anim so GTK never cancels it prematurely
        let target = adw::PropertyAnimationTarget::new(&self.stack, "opacity");
        let anim = adw::TimedAnimation::builder()
            .widget(&self.stack)
            .value_from(0.0)
            .value_to(1.0)
            .duration(200)
            .easing(adw::Easing::EaseOutCubic)
            .target(&target)
            .build();
        anim.play();
        *self.nav_anim.borrow_mut() = Some(anim);
    }

    pub fn navigate(
        &self,
        new_dir: PathBuf,
        settings: &AppSettings,
        filter_query: &str,
        ui_tx: &async_channel::Sender<UiEvent>,
    ) {
        {
            let mut m = self.model.borrow_mut();
            m.archive = None;
            if m.dir != new_dir {
                let prev = m.dir.clone();
                m.back_stack.push(prev);
                m.fwd_stack.clear();
                m.dir = new_dir;
            }
        }
        self.reload(settings, filter_query, ui_tx);
        self.reset_scroll_and_fade();
    }

    pub fn enter_archive(
        &self,
        archive_path: PathBuf,
        inner_dir: String,
        settings: &AppSettings,
        filter_query: &str,
        ui_tx: &async_channel::Sender<UiEvent>,
    ) {
        {
            let mut m = self.model.borrow_mut();
            m.archive = Some(ArchiveLocation {
                archive_path,
                inner_dir,
            });
            m.watcher = None;
        }
        self.reload(settings, filter_query, ui_tx);
        self.reset_scroll_and_fade();
    }

    pub fn go_back(
        &self,
        settings: &AppSettings,
        filter_query: &str,
        ui_tx: &async_channel::Sender<UiEvent>,
    ) {
        let changed = {
            let mut m = self.model.borrow_mut();
            if m.archive.is_some() {
                m.archive = None;
                true
            } else if let Some(prev) = m.back_stack.pop() {
                let cur = m.dir.clone();
                m.fwd_stack.push(cur);
                m.dir = prev;
                true
            } else {
                false
            }
        };
        if changed {
            self.reload(settings, filter_query, ui_tx);
            self.reset_scroll_and_fade();
        }
    }

    pub fn go_forward(
        &self,
        settings: &AppSettings,
        filter_query: &str,
        ui_tx: &async_channel::Sender<UiEvent>,
    ) {
        let changed = {
            let mut m = self.model.borrow_mut();
            if let Some(next) = m.fwd_stack.pop() {
                let cur = m.dir.clone();
                m.back_stack.push(cur);
                m.archive = None;
                m.dir = next;
                true
            } else {
                false
            }
        };
        if changed {
            self.reload(settings, filter_query, ui_tx);
            self.reset_scroll_and_fade();
        }
    }

    pub fn go_up(
        &self,
        settings: &AppSettings,
        filter_query: &str,
        ui_tx: &async_channel::Sender<UiEvent>,
    ) {
        let changed = {
            let mut m = self.model.borrow_mut();
            if let Some(arch) = m.archive.clone() {
                let trimmed = arch.inner_dir.trim_end_matches('/');
                if trimmed.is_empty() {
                    m.archive = None;
                } else if let Some(pos) = trimmed.rfind('/') {
                    m.archive = Some(ArchiveLocation {
                        archive_path: arch.archive_path,
                        inner_dir: trimmed[..pos].to_string(),
                    });
                } else {
                    m.archive = Some(ArchiveLocation {
                        archive_path: arch.archive_path,
                        inner_dir: String::new(),
                    });
                }
                true
            } else if let Some(parent) = m.dir.parent().map(|p| p.to_path_buf()) {
                let cur = m.dir.clone();
                m.back_stack.push(cur);
                m.fwd_stack.clear();
                m.dir = parent;
                true
            } else {
                false
            }
        };
        if changed {
            self.reload(settings, filter_query, ui_tx);
            self.reset_scroll_and_fade();
        }
    }

    pub fn reload(
        &self,
        settings: &AppSettings,
        filter_query: &str,
        ui_tx: &async_channel::Sender<UiEvent>,
    ) {
        let (dir, arch) = {
            let m = self.model.borrow();
            (m.dir.clone(), m.archive.clone())
        };

        let result = if let Some(ref a) = arch {
            archive::list_archive_entries(&a.archive_path, &a.inner_dir)
        } else {
            fs_win::read_directory_fast(
                &dir,
                settings.show_hidden,
                settings.sort_by,
                settings.sort_ascending,
            )
        };

        let mut dirs_to_measure = Vec::new();
        {
            let mut m = self.model.borrow_mut();
            match result {
                Ok(list) => {
                    m.auto_list = list.len() > settings.auto_list_threshold;
                    if arch.is_none() {
                        let known = self.dir_sizes.borrow();
                        for e in &list {
                            if e.is_dir && !e.is_symlink && !known.contains_key(&e.path) {
                                dirs_to_measure.push(e.path.clone());
                            }
                        }
                    }
                    m.entries = list;
                    m.error = None;
                }
                Err(e) => {
                    m.entries.clear();
                    m.auto_list = false;
                    m.error = Some(e.to_string());
                }
            }

            if arch.is_none() {
                let need_new_watcher = m
                    .watcher
                    .as_ref()
                    .map(|w| w.dir() != m.dir.as_path())
                    .unwrap_or(true);
                if need_new_watcher {
                    m.watcher = DirWatcher::watch(&m.dir, ui_tx.clone());
                }
            }
        }

        if let Some(a) = arch {
            let fname = a
                .archive_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Archive");
            let label = if a.inner_dir.is_empty() {
                format!("Archive: {fname}")
            } else {
                format!("Archive: {fname} / {}", a.inner_dir)
            };
            self.archive_label.set_text(&label);
            self.archive_bar.set_visible(true);
        } else {
            self.archive_bar.set_visible(false);
        }

        self.apply_filter(settings, filter_query);

        if !dirs_to_measure.is_empty() {
            let tx = ui_tx.clone();
            thread::spawn(move || {
                let mut batch = Vec::new();
                for d in dirs_to_measure.into_iter().take(60) {
                    let sz = fs_win::folder_size_fast(&d, 4_000);
                    batch.push((d, sz));
                    if batch.len() >= 15 {
                        let _ = tx.send_blocking(UiEvent::DirSizes(std::mem::take(&mut batch)));
                    }
                }
                if !batch.is_empty() {
                    let _ = tx.send_blocking(UiEvent::DirSizes(batch));
                }
            });
        }
    }

    pub fn apply_filter(&self, settings: &AppSettings, query: &str) {
        let q = query.trim().to_lowercase();
        let tag_filter = q.strip_prefix("tag:").and_then(tag_name_to_id);
        let now_unix = fs_win::now_unix_secs();
        let sizes = self.dir_sizes.borrow();

        let (error_msg, auto_list, objects): (Option<String>, bool, Vec<FileObject>) = {
            let m = self.model.borrow();
            if let Some(err) = m.error.clone() {
                (Some(err), false, Vec::new())
            } else {
                let objs = m
                    .entries
                    .iter()
                    .filter(|e| {
                        if let Some(tid) = tag_filter {
                            settings.get_tag(&e.path) == Some(tid)
                        } else if q.is_empty() {
                            true
                        } else {
                            e.name_lower.contains(&q)
                        }
                    })
                    .map(|e| {
                        let ds = if e.is_dir {
                            sizes.get(&e.path).copied()
                        } else {
                            None
                        };
                        let tag = settings.get_tag(&e.path).unwrap_or(0);
                        FileObject::from_entry(e, now_unix, ds, tag)
                    })
                    .collect();
                (None, m.auto_list, objs)
            }
        };

        self.store.remove_all();
        if !objects.is_empty() {
            self.store.splice(0, 0, &objects);
        }

        if let Some(err) = error_msg {
            self.status_page.set_icon_name(Some("dialog-error-symbolic"));
            self.status_page.set_title("Cannot Open Folder");
            self.status_page.set_description(Some(&err));
            self.status_action_btn.set_label("Go Up");
            self.status_action_btn.set_visible(true);
            self.stack.set_visible_child_name("status");
        } else if self.store.n_items() == 0 {
            if !q.is_empty() {
                self.status_page.set_icon_name(Some("system-search-symbolic"));
                self.status_page.set_title("No Matching Items");
                self.status_page
                    .set_description(Some("Try a different filter or clear the search."));
                self.status_action_btn.set_label("Clear Filter");
                self.status_action_btn.set_visible(true);
            } else {
                self.status_page.set_icon_name(Some("folder-symbolic"));
                self.status_page.set_title("Empty Folder");
                self.status_page
                    .set_description(Some("Drop files here or create new items."));
                self.status_action_btn.set_visible(false);
            }
            self.stack.set_visible_child_name("status");
        } else {
            let mode = if auto_list {
                ViewMode::List
            } else {
                settings.view_mode
            };
            self.stack
                .set_visible_child_name(if mode == ViewMode::Grid { "grid" } else { "list" });
        }
    }

    pub fn update_dir_sizes(&self, batch: &[(PathBuf, u64)]) {
        if batch.is_empty() {
            return;
        }
        let map: HashMap<&PathBuf, u64> = batch.iter().map(|(p, s)| (p, *s)).collect();
        let n = self.store.n_items();
        for i in 0..n {
            if let Some(obj) = self.store.item(i).and_downcast::<FileObject>() {
                let d = obj.data();
                if d.is_dir {
                    if let Some(&sz) = map.get(&d.path) {
                        obj.set_dir_size(sz);
                    }
                }
            }
        }
    }

    pub fn notify_thumb_ready(&self, path: &PathBuf) {
        let n = self.store.n_items();
        for i in 0..n {
            if let Some(obj) = self.store.item(i).and_downcast::<FileObject>() {
                if obj.data().path == *path {
                    obj.bump_thumb_rev();
                    break;
                }
            }
        }
    }

    pub fn selected_objects(&self) -> Vec<FileObject> {
        let mut out = Vec::new();
        let bitset = self.selection.selection();
        let (iter, mut pos) = gtk4::BitsetIter::init_first(&bitset).unzip();
        if let Some(mut it) = iter {
            while let Some(idx) = pos {
                if let Some(obj) = self.store.item(idx).and_downcast::<FileObject>() {
                    out.push(obj);
                }
                pos = it.next();
            }
        }
        out
    }

    pub fn primary_selected(&self) -> Option<FileObject> {
        self.selected_objects().into_iter().next()
    }

    pub fn sort_by(&self, field: SortField, settings: &mut AppSettings, filter_query: &str) {
        if settings.sort_by == field {
            settings.sort_ascending = !settings.sort_ascending;
        } else {
            settings.sort_by = field;
            settings.sort_ascending = true;
        }
        settings.save();
        {
            let mut m = self.model.borrow_mut();
            fs_win::sort_entries(&mut m.entries, settings.sort_by, settings.sort_ascending);
        }
        self.apply_filter(settings, filter_query);
    }
}

/// Frame-clock synced smooth wheel scrolling for Windows discrete mouse wheels.
fn attach_smooth_wheel_scroll(scrolled: &gtk4::ScrolledWindow) -> Rc<RefCell<SmoothScrollState>> {
    let state = Rc::new(RefCell::new(SmoothScrollState::default()));

    let ctrl = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::VERTICAL);
    ctrl.set_propagation_phase(gtk4::PropagationPhase::Capture);

    let st_scroll = state.clone();
    let sw_weak = scrolled.downgrade();
    ctrl.connect_scroll(move |ec, _dx, dy| {
        let Some(sw) = sw_weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        if dy.abs() < 0.001 {
            return glib::Propagation::Proceed;
        }

        // On Windows, discrete mouse wheel emits ScrollUnit::Wheel or integer dy (~±1.0);
        // Precision Touchpad emits ScrollUnit::Surface with fractional deltas.
        let is_touchpad = ec
            .current_event()
            .and_then(|e| e.downcast::<gdk::ScrollEvent>().ok())
            .map(|se| se.unit() == gdk::ScrollUnit::Surface)
            .unwrap_or(false);

        if is_touchpad {
            st_scroll.borrow_mut().active = false;
            return glib::Propagation::Proceed;
        }

        let vadj = sw.vadjustment();
        let max_v = (vadj.upper() - vadj.page_size()).max(0.0);
        let step = dy * 115.0;

        let mut st = st_scroll.borrow_mut();
        let base = if st.active { st.target } else { vadj.value() };
        st.target = (base + step).clamp(0.0, max_v);

        if !st.active {
            st.active = true;
            st.last_frame_us = 0;
            let st_tick = st_scroll.clone();
            sw.add_tick_callback(move |w, clock| {
                let Some(sw) = w.downcast_ref::<gtk4::ScrolledWindow>() else {
                    return glib::ControlFlow::Break;
                };
                let mut st = st_tick.borrow_mut();
                if !st.active {
                    return glib::ControlFlow::Break;
                }
                let now_us = clock.frame_time();
                let dt = if st.last_frame_us == 0 {
                    1.0 / 60.0
                } else {
                    ((now_us - st.last_frame_us) as f64 / 1_000_000.0).clamp(0.001, 0.05)
                };
                st.last_frame_us = now_us;

                let vadj = sw.vadjustment();
                let cur = vadj.value();
                let diff = st.target - cur;
                if diff.abs() < 0.5 {
                    vadj.set_value(st.target);
                    st.active = false;
                    return glib::ControlFlow::Break;
                }
                let alpha = 1.0 - (-dt / 0.085).exp();
                vadj.set_value(cur + diff * alpha);
                glib::ControlFlow::Continue
            });
        }
        glib::Propagation::Stop
    });

    scrolled.add_controller(ctrl);
    state
}

fn build_column_view(selection: &gtk4::MultiSelection) -> gtk4::ColumnView {
    let cv = gtk4::ColumnView::new(Some(selection.clone()));
    cv.add_css_class("files-columnview");
    cv.set_show_row_separators(false);
    cv.set_show_column_separators(false);
    cv.set_enable_rubberband(true);

    // 1. Name
    let name_factory = gtk4::SignalListItemFactory::new();
    name_factory.connect_setup(|_, li| {
        let li = li.downcast_ref::<gtk4::ListItem>().unwrap();
        let h = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let icon = gtk4::Image::new();
        icon.set_pixel_size(16);
        let dot = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        dot.add_css_class("tag-dot");
        dot.set_valign(gtk4::Align::Center);
        dot.set_visible(false);
        let lbl = gtk4::Label::new(None);
        lbl.set_xalign(0.0);
        lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        lbl.set_hexpand(true);
        h.append(&icon);
        h.append(&dot);
        h.append(&lbl);
        li.set_child(Some(&h));
    });
    name_factory.connect_bind(|_, li| {
        let li = li.downcast_ref::<gtk4::ListItem>().unwrap();
        let obj = li.item().and_downcast::<FileObject>().unwrap();
        let d = obj.data();
        let h = li.child().and_downcast::<gtk4::Box>().unwrap();
        let icon = h.first_child().and_downcast::<gtk4::Image>().unwrap();
        let dot = icon.next_sibling().and_downcast::<gtk4::Box>().unwrap();
        let lbl = dot.next_sibling().and_downcast::<gtk4::Label>().unwrap();
        icon.set_icon_name(Some(&d.icon_name));
        if d.is_dir {
            icon.add_css_class("folder-icon");
        } else {
            icon.remove_css_class("folder-icon");
        }
        for tid in 1..=6 {
            dot.remove_css_class(&format!("tag-{tid}"));
        }
        if (1..=6).contains(&d.tag_id) {
            dot.add_css_class(&format!("tag-{}", d.tag_id));
            dot.set_visible(true);
        } else {
            dot.set_visible(false);
        }
        lbl.set_text(&d.name);
    });
    let name_col = gtk4::ColumnViewColumn::new(Some("Name"), Some(name_factory));
    name_col.set_expand(true);
    name_col.set_resizable(true);
    cv.append_column(&name_col);

    // 2. Type
    let type_col = make_text_column("Type", 64, 0.5, true, |d| d.type_label);
    cv.append_column(&type_col);

    // 3. Age pill
    let age_factory = gtk4::SignalListItemFactory::new();
    age_factory.connect_setup(|_, li| {
        let li = li.downcast_ref::<gtk4::ListItem>().unwrap();
        let lbl = gtk4::Label::new(None);
        lbl.add_css_class("age-pill");
        lbl.set_halign(gtk4::Align::Center);
        li.set_child(Some(&lbl));
    });
    age_factory.connect_bind(|_, li| {
        let li = li.downcast_ref::<gtk4::ListItem>().unwrap();
        let obj = li.item().and_downcast::<FileObject>().unwrap();
        let d = obj.data();
        let lbl = li.child().and_downcast::<gtk4::Label>().unwrap();
        for b in 0..=4 {
            lbl.remove_css_class(&format!("age-{b}"));
        }
        lbl.add_css_class(&format!("age-{}", d.age_bucket.min(4)));
        lbl.set_text(&d.age_label);
    });
    let age_col = gtk4::ColumnViewColumn::new(Some("Age"), Some(age_factory));
    age_col.set_fixed_width(68);
    cv.append_column(&age_col);

    // 4. Date
    let date_col = make_text_column("Modified", 92, 0.0, true, |d| d.date_label);
    cv.append_column(&date_col);

    // 5. Time
    let time_col = make_text_column("Time", 56, 0.0, true, |d| d.time_label);
    cv.append_column(&time_col);

    // 6. Size (property-bound)
    let size_factory = gtk4::SignalListItemFactory::new();
    size_factory.connect_setup(|_, li| {
        let li = li.downcast_ref::<gtk4::ListItem>().unwrap();
        let lbl = gtk4::Label::new(None);
        lbl.set_xalign(1.0);
        lbl.add_css_class("mono-dim");
        li.set_child(Some(&lbl));
    });
    size_factory.connect_bind(|_, li| {
        let li = li.downcast_ref::<gtk4::ListItem>().unwrap();
        let obj = li.item().and_downcast::<FileObject>().unwrap();
        let lbl = li.child().and_downcast::<gtk4::Label>().unwrap();
        let binding = obj
            .bind_property("size-label", &lbl, "label")
            .sync_create()
            .build();
        unsafe {
            li.set_data("size-bind", binding);
        }
    });
    size_factory.connect_unbind(|_, li| {
        let li = li.downcast_ref::<gtk4::ListItem>().unwrap();
        unsafe {
            if let Some(binding) = li.steal_data::<glib::Binding>("size-bind") {
                binding.unbind();
            }
        }
    });
    let size_col = gtk4::ColumnViewColumn::new(Some("Size"), Some(size_factory));
    size_col.set_fixed_width(86);
    size_col.set_resizable(true);
    cv.append_column(&size_col);

    cv
}

fn make_text_column(
    title: &str,
    width: i32,
    xalign: f32,
    mono: bool,
    extract: fn(crate::file_obj::FileRowData) -> String,
) -> gtk4::ColumnViewColumn {
    let factory = gtk4::SignalListItemFactory::new();
    factory.connect_setup(move |_, li| {
        let li = li.downcast_ref::<gtk4::ListItem>().unwrap();
        let lbl = gtk4::Label::new(None);
        lbl.set_xalign(xalign);
        if mono {
            lbl.add_css_class("mono-dim");
        }
        li.set_child(Some(&lbl));
    });
    factory.connect_bind(move |_, li| {
        let li = li.downcast_ref::<gtk4::ListItem>().unwrap();
        let obj = li.item().and_downcast::<FileObject>().unwrap();
        let lbl = li.child().and_downcast::<gtk4::Label>().unwrap();
        lbl.set_text(&extract(obj.data()));
    });
    let col = gtk4::ColumnViewColumn::new(Some(title), Some(factory));
    col.set_fixed_width(width);
    col.set_resizable(true);
    col
}

fn build_grid_view(
    selection: &gtk4::MultiSelection,
    thumb_cache: Rc<RefCell<HashMap<PathBuf, gdk::MemoryTexture>>>,
    on_request_thumb: Rc<dyn Fn(PathBuf, u32)>,
) -> gtk4::GridView {
    let factory = gtk4::SignalListItemFactory::new();
    factory.connect_setup(|_, li| {
        let li = li.downcast_ref::<gtk4::ListItem>().unwrap();
        let vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        vbox.add_css_class("grid-tile");
        vbox.set_size_request(116, 118);
        vbox.set_halign(gtk4::Align::Center);

        // Stack between crisp aspect-preserving Picture (thumbnail) and symbolic Image (fallback/folder)
        let media = gtk4::Stack::new();
        media.set_size_request(88, 72);
        media.set_halign(gtk4::Align::Center);
        media.set_transition_type(gtk4::StackTransitionType::Crossfade);
        media.set_transition_duration(120);

        let icon = gtk4::Image::new();
        icon.set_pixel_size(56);
        let pic = gtk4::Picture::new();
        pic.set_can_shrink(true);
        pic.set_content_fit(gtk4::ContentFit::Contain);
        pic.set_size_request(88, 72);

        media.add_named(&icon, Some("icon"));
        media.add_named(&pic, Some("pic"));

        let lbl = gtk4::Label::new(None);
        lbl.set_max_width_chars(14);
        lbl.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        lbl.set_justify(gtk4::Justification::Center);

        vbox.append(&media);
        vbox.append(&lbl);
        li.set_child(Some(&vbox));
    });

    let tc_bind = thumb_cache.clone();
    factory.connect_bind(move |_, li| {
        let li = li.downcast_ref::<gtk4::ListItem>().unwrap();
        let obj = li.item().and_downcast::<FileObject>().unwrap();
        let d = obj.data();
        let vbox = li.child().and_downcast::<gtk4::Box>().unwrap();
        let media = vbox.first_child().and_downcast::<gtk4::Stack>().unwrap();
        let lbl = media.next_sibling().and_downcast::<gtk4::Label>().unwrap();
        let icon = media.child_by_name("icon").and_downcast::<gtk4::Image>().unwrap();
        let pic = media.child_by_name("pic").and_downcast::<gtk4::Picture>().unwrap();

        icon.set_icon_name(Some(&d.icon_name));
        if d.is_dir {
            icon.add_css_class("folder-icon");
        } else {
            icon.remove_css_class("folder-icon");
        }

        if !d.is_dir && thumbnails::is_thumb_candidate(&d.path) {
            if let Some(tex) = tc_bind.borrow().get(&d.path) {
                pic.set_paintable(Some(tex));
                media.set_visible_child_name("pic");
            } else {
                pic.set_paintable(gdk::Paintable::NONE);
                media.set_visible_child_name("icon");
                on_request_thumb(d.path.clone(), 160);
            }
        } else {
            pic.set_paintable(gdk::Paintable::NONE);
            media.set_visible_child_name("icon");
        }
        lbl.set_text(&d.name);

        // Live in-place thumbnail update when background IShellItemImageFactory finishes (zero items_changed!)
        let tc_sig = tc_bind.clone();
        let p_sig = d.path.clone();
        let media_w = media.downgrade();
        let pic_w = pic.downgrade();
        let sig_id = obj.connect_notify_local(Some("thumb-rev"), move |_, _| {
            if let (Some(m), Some(p)) = (media_w.upgrade(), pic_w.upgrade()) {
                if let Some(tex) = tc_sig.borrow().get(&p_sig) {
                    p.set_paintable(Some(tex));
                    m.set_visible_child_name("pic");
                }
            }
        });
        unsafe {
            li.set_data("thumb-sig", sig_id);
        }
    });

    factory.connect_unbind(|_, li| {
        let li = li.downcast_ref::<gtk4::ListItem>().unwrap();
        if let Some(obj) = li.item().and_downcast::<FileObject>() {
            unsafe {
                if let Some(sig_id) = li.steal_data::<glib::SignalHandlerId>("thumb-sig") {
                    obj.disconnect(sig_id);
                }
            }
        }
    });

    let gv = gtk4::GridView::new(Some(selection.clone()), Some(factory));
    gv.set_min_columns(2);
    gv.set_max_columns(12);
    gv.set_enable_rubberband(true);
    gv
}
