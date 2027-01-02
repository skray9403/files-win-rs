#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod archive;
mod conpty;
mod dialogs;
mod events;
mod file_obj;
mod file_ops;
mod fs_win;
mod pane;
mod renamer;
mod settings;
mod shell_ext;
mod thumbnails;
mod watcher;

use conpty::ConPtyTerminal;
use events::UiEvent;
use file_ops::{ConflictChoice, FileOpsQueue};
use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use pane::FilePane;
use settings::{AppSettings, SortField, ViewMode};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use thumbnails::ThumbnailService;

struct TabRecord {
    page: adw::TabPage,
    paned: gtk4::Paned,
    left: FilePane,
    right: Option<FilePane>,
    active_is_right: bool,
}

struct AppController {
    window: adw::ApplicationWindow,
    toast_overlay: adw::ToastOverlay,
    split_view: adw::OverlaySplitView,
    tab_view: adw::TabView,
    tab_bar: adw::TabBar,
    sidebar_list: gtk4::ListBox,
    back_btn: gtk4::Button,
    fwd_btn: gtk4::Button,
    up_btn: gtk4::Button,
    path_stack: gtk4::Stack,
    crumb_box: gtk4::Box,
    path_entry: gtk4::Entry,
    filter_revealer: gtk4::Revealer,
    filter_entry: gtk4::SearchEntry,
    term_revealer: gtk4::Revealer,
    term_view: gtk4::TextView,
    info_revealer: gtk4::Revealer,
    info_name: gtk4::Label,
    info_meta: gtk4::Label,
    info_sha_label: gtk4::Label,
    info_sha_btn: gtk4::Button,
    info_pic: gtk4::Picture,
    transfer_revealer: gtk4::Revealer,
    transfer_label: gtk4::Label,
    transfer_bar: gtk4::ProgressBar,
    transfer_pause_btn: gtk4::Button,
    conflict_box: gtk4::Box,
    conflict_label: gtk4::Label,
    status_label: gtk4::Label,
    view_btn: gtk4::Button,
    theme_btn: gtk4::Button,
    settings: AppSettings,
    tabs: Vec<TabRecord>,
    terminal: Option<ConPtyTerminal>,
    file_ops: FileOpsQueue,
    thumbs: Rc<RefCell<ThumbnailService>>,
    thumb_cache: Rc<RefCell<HashMap<PathBuf, gdk::MemoryTexture>>>,
    dir_sizes: Rc<RefCell<HashMap<PathBuf, u64>>>,
    quicklook_pic: Option<(PathBuf, gtk4::Picture)>,
    ui_tx: async_channel::Sender<UiEvent>,
    undo: fs_win::UndoStack,
}

fn configure_portable_gtk_env() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let share = dir.join("share");
            if share.exists() {
                std::env::set_var("XDG_DATA_DIRS", &share);
            }
            let schemas = share.join("glib-2.0").join("schemas");
            if schemas.exists() {
                std::env::set_var("GSETTINGS_SCHEMA_DIR", &schemas);
            }
            let loaders = dir
                .join("lib")
                .join("gdk-pixbuf-2.0")
                .join("2.10.0")
                .join("loaders.cache");
            if loaders.exists() {
                std::env::set_var("GDK_PIXBUF_MODULE_FILE", &loaders);
            }
            let fonts = dir.join("etc").join("fonts");
            if fonts.exists() {
                std::env::set_var("FONTCONFIG_PATH", &fonts);
            }
        }
    }
    if std::env::var_os("GSK_RENDERER").is_none() {
        std::env::set_var("GSK_RENDERER", "ngl");
    }
}

fn main() -> glib::ExitCode {
    configure_portable_gtk_env();

    let app = adw::Application::builder()
        .application_id("dev.skray.FilesWinRs")
        .build();

    app.connect_activate(build_ui);
    app.run_with_args::<&str>(&[])
}

fn build_ui(app: &adw::Application) {
    let initial_dir = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(fs_win::user_home);

    let settings = AppSettings::load();

    // Load CSS
    if let Some(display) = gdk::Display::default() {
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(include_str!("style.css"));
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    if let Some(gtk_settings) = gtk4::Settings::default() {
        gtk_settings.set_gtk_enable_animations(true);
    }
    let style_mgr = adw::StyleManager::default();
    style_mgr.set_color_scheme(if settings.dark_mode {
        adw::ColorScheme::ForceDark
    } else {
        adw::ColorScheme::ForceLight
    });

    let (ui_tx, ui_rx) = async_channel::unbounded::<UiEvent>();
    let file_ops = FileOpsQueue::new(ui_tx.clone());
    let thumbs = Rc::new(RefCell::new(ThumbnailService::new(ui_tx.clone())));
    let thumb_cache: Rc<RefCell<HashMap<PathBuf, gdk::MemoryTexture>>> =
        Rc::new(RefCell::new(HashMap::new()));
    let dir_sizes: Rc<RefCell<HashMap<PathBuf, u64>>> = Rc::new(RefCell::new(HashMap::new()));

    // Sidebar
    let sidebar_scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vexpand(true)
        .build();
    let sidebar_list = gtk4::ListBox::new();
    sidebar_list.add_css_class("navigation-sidebar");
    sidebar_scroll.set_child(Some(&sidebar_list));

    let sidebar_header = adw::HeaderBar::new();
    sidebar_header.set_show_end_title_buttons(false);
    sidebar_header.set_title_widget(Some(&gtk4::Label::builder().label("Files").css_classes(["title"]).build()));
    let new_tab_btn = gtk4::Button::builder()
        .icon_name("tab-new-symbolic")
        .tooltip_text("New Tab (Ctrl+T)")
        .build();
    sidebar_header.pack_end(&new_tab_btn);

    let sidebar_toolbar = adw::ToolbarView::new();
    sidebar_toolbar.add_top_bar(&sidebar_header);
    sidebar_toolbar.set_content(Some(&sidebar_scroll));

    // Main HeaderBar (true merged Libadwaita CSD)
    let header = adw::HeaderBar::new();
    let sidebar_btn = gtk4::ToggleButton::builder()
        .icon_name("sidebar-show-symbolic")
        .active(true)
        .tooltip_text("Toggle Sidebar")
        .build();
    let back_btn = gtk4::Button::builder()
        .icon_name("go-previous-symbolic")
        .tooltip_text("Back (Alt+Left)")
        .sensitive(false)
        .build();
    let fwd_btn = gtk4::Button::builder()
        .icon_name("go-next-symbolic")
        .tooltip_text("Forward (Alt+Right)")
        .sensitive(false)
        .build();
    let up_btn = gtk4::Button::builder()
        .icon_name("go-up-symbolic")
        .tooltip_text("Parent Folder (Backspace / Alt+Up)")
        .build();

    let nav_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    nav_box.add_css_class("linked");
    nav_box.append(&back_btn);
    nav_box.append(&fwd_btn);
    nav_box.append(&up_btn);

    header.pack_start(&sidebar_btn);
    header.pack_start(&nav_box);

    // Center Path Bar (Breadcrumbs <-> Editable Entry)
    let path_stack = gtk4::Stack::new();
    path_stack.set_hexpand(true);
    path_stack.set_transition_type(gtk4::StackTransitionType::Crossfade);
    path_stack.set_transition_duration(120);
    let crumb_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    crumb_box.add_css_class("linked");
    let crumb_scroll = gtk4::ScrolledWindow::builder()
        .vscrollbar_policy(gtk4::PolicyType::Never)
        .hscrollbar_policy(gtk4::PolicyType::Automatic)
        .hexpand(true)
        .child(&crumb_box)
        .build();
    let path_entry = gtk4::Entry::builder()
        .hexpand(true)
        .placeholder_text("Enter pathâ€¦")
        .build();
    path_stack.add_named(&crumb_scroll, Some("crumbs"));
    path_stack.add_named(&path_entry, Some("entry"));
    header.set_title_widget(Some(&path_stack));

    // Right HeaderBar action buttons (with native tooltips + shortcuts)
    let filter_btn = gtk4::ToggleButton::builder()
        .icon_name("system-search-symbolic")
        .tooltip_text("Quick Filter (Ctrl+Shift+I)")
        .build();
    let term_btn = gtk4::ToggleButton::builder()
        .icon_name("utilities-terminal-symbolic")
        .tooltip_text("Inline Terminal (F4)")
        .build();
    let split_btn = gtk4::ToggleButton::builder()
        .icon_name("view-dual-symbolic")
        .tooltip_text("Dual Split View (F3)")
        .build();
    let info_btn = gtk4::ToggleButton::builder()
        .icon_name("info-outline-symbolic")
        .tooltip_text("Info Panel (F9)")
        .build();
    let view_btn = gtk4::Button::builder()
        .icon_name(if settings.view_mode == ViewMode::Grid {
            "view-list-symbolic"
        } else {
            "view-grid-symbolic"
        })
        .tooltip_text("Switch List / Grid View")
        .build();
    let theme_btn = gtk4::Button::builder()
        .icon_name(if settings.dark_mode {
            "weather-clear-symbolic"
        } else {
            "weather-clear-night-symbolic"
        })
        .tooltip_text("Toggle Light / Dark Theme (Ctrl+Shift+T)")
        .build();

    header.pack_end(&theme_btn);
    header.pack_end(&view_btn);
    header.pack_end(&info_btn);
    header.pack_end(&split_btn);
    header.pack_end(&term_btn);
    header.pack_end(&filter_btn);

    // TabView + TabBar
    let tab_view = adw::TabView::new();
    let tab_bar = adw::TabBar::new();
    tab_bar.set_view(Some(&tab_view));
    tab_bar.set_autohide(true);

    // Info Panel (right drawer)
    let info_box = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    info_box.set_size_request(260, -1);
    info_box.set_margin_top(12);
    info_box.set_margin_bottom(12);
    info_box.set_margin_start(12);
    info_box.set_margin_end(12);

    let info_pic = gtk4::Picture::new();
    info_pic.set_size_request(220, 140);
    info_pic.set_can_shrink(true);
    let info_name = gtk4::Label::builder()
        .label("No selection")
        .xalign(0.0)
        .wrap(true)
        .css_classes(["title-4"])
        .build();
    let info_meta = gtk4::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label"])
        .build();
    let info_sha_btn = gtk4::Button::with_label("Compute SHA-256");
    let info_sha_label = gtk4::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .selectable(true)
        .css_classes(["mono-dim"])
        .build();
    info_box.append(&info_pic);
    info_box.append(&info_name);
    info_box.append(&info_meta);
    info_box.append(&info_sha_btn);
    info_box.append(&info_sha_label);

    let info_revealer = gtk4::Revealer::builder()
        .transition_type(gtk4::RevealerTransitionType::SlideLeft)
        .transition_duration(180)
        .reveal_child(false)
        .child(&info_box)
        .build();

    // Quick Filter Bar
    let filter_entry = gtk4::SearchEntry::builder()
        .placeholder_text("Filter items (or tag:red, tag:blueâ€¦) â€” Esc to close")
        .hexpand(true)
        .build();
    let filter_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    filter_bar.set_margin_top(6);
    filter_bar.set_margin_bottom(6);
    filter_bar.set_margin_start(10);
    filter_bar.set_margin_end(10);
    filter_bar.append(&filter_entry);
    let filter_revealer = gtk4::Revealer::builder()
        .transition_type(gtk4::RevealerTransitionType::SlideUp)
        .transition_duration(180)
        .reveal_child(false)
        .child(&filter_bar)
        .build();

    // Transfer Queue Drawer
    let transfer_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    transfer_box.add_css_class("transfer-card");
    let transfer_top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let transfer_label = gtk4::Label::builder()
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk4::pango::EllipsizeMode::Middle)
        .build();
    let transfer_pause_btn = gtk4::Button::with_label("Pause");
    let transfer_cancel_btn = gtk4::Button::with_label("Cancel");
    transfer_cancel_btn.add_css_class("destructive-action");
    transfer_top.append(&transfer_label);
    transfer_top.append(&transfer_pause_btn);
    transfer_top.append(&transfer_cancel_btn);

    let transfer_bar = gtk4::ProgressBar::new();

    let conflict_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    conflict_box.set_visible(false);
    let conflict_label = gtk4::Label::builder().xalign(0.0).hexpand(true).build();
    let conflict_rename_btn = gtk4::Button::with_label("Rename");
    let conflict_overwrite_btn = gtk4::Button::with_label("Overwrite");
    conflict_overwrite_btn.add_css_class("destructive-action");
    let conflict_skip_btn = gtk4::Button::with_label("Skip");
    conflict_box.append(&conflict_label);
    conflict_box.append(&conflict_rename_btn);
    conflict_box.append(&conflict_overwrite_btn);
    conflict_box.append(&conflict_skip_btn);

    transfer_box.append(&transfer_top);
    transfer_box.append(&transfer_bar);
    transfer_box.append(&conflict_box);
    let transfer_revealer = gtk4::Revealer::builder()
        .transition_type(gtk4::RevealerTransitionType::SlideUp)
        .transition_duration(180)
        .reveal_child(false)
        .child(&transfer_box)
        .build();

    // ConPTY Inline Terminal Drawer
    let term_view = gtk4::TextView::new();
    term_view.set_editable(false);
    term_view.set_monospace(true);
    term_view.add_css_class("terminal-view");
    let term_scroll = gtk4::ScrolledWindow::builder()
        .min_content_height(190)
        .child(&term_view)
        .build();
    let term_revealer = gtk4::Revealer::builder()
        .transition_type(gtk4::RevealerTransitionType::SlideUp)
        .transition_duration(180)
        .reveal_child(false)
        .child(&term_scroll)
        .build();

    // Status Bar
    let status_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    status_bar.add_css_class("status-bar");
    let status_label = gtk4::Label::builder()
        .xalign(0.0)
        .hexpand(true)
        .css_classes(["dim-label"])
        .build();
    status_bar.append(&status_label);

    // Center content assembly
    let main_hbox = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    main_hbox.set_vexpand(true);
    main_hbox.append(&tab_view);
    main_hbox.append(&info_revealer);

    let main_vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    main_vbox.append(&tab_bar);
    main_vbox.append(&main_hbox);
    main_vbox.append(&filter_revealer);
    main_vbox.append(&transfer_revealer);
    main_vbox.append(&term_revealer);
    main_vbox.append(&status_bar);

    let content_toolbar = adw::ToolbarView::new();
    content_toolbar.add_top_bar(&header);
    content_toolbar.set_content(Some(&main_vbox));

    let split_view = adw::OverlaySplitView::builder()
        .sidebar(&sidebar_toolbar)
        .content(&content_toolbar)
        .min_sidebar_width(180.0)
        .max_sidebar_width(320.0)
        .sidebar_width_fraction(0.20)
        .build();

    let toast_overlay = adw::ToastOverlay::new();
    toast_overlay.set_child(Some(&split_view));

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Files RS")
        .default_width(1360)
        .default_height(840)
        .content(&toast_overlay)
        .build();

    if settings.dark_mode {
        window.add_css_class("dark-theme");
    }

    let ctrl = Rc::new(RefCell::new(AppController {
        window: window.clone(),
        toast_overlay,
        split_view: split_view.clone(),
        tab_view: tab_view.clone(),
        tab_bar,
        sidebar_list: sidebar_list.clone(),
        back_btn: back_btn.clone(),
        fwd_btn: fwd_btn.clone(),
        up_btn: up_btn.clone(),
        path_stack: path_stack.clone(),
        crumb_box,
        path_entry: path_entry.clone(),
        filter_revealer: filter_revealer.clone(),
        filter_entry: filter_entry.clone(),
        term_revealer: term_revealer.clone(),
        term_view: term_view.clone(),
        info_revealer: info_revealer.clone(),
        info_name,
        info_meta,
        info_sha_label,
        info_sha_btn: info_sha_btn.clone(),
        info_pic,
        transfer_revealer,
        transfer_label,
        transfer_bar,
        transfer_pause_btn: transfer_pause_btn.clone(),
        conflict_box,
        conflict_label,
        status_label,
        view_btn: view_btn.clone(),
        theme_btn: theme_btn.clone(),
        settings,
        tabs: Vec::new(),
        terminal: None,
        file_ops: file_ops.clone(),
        thumbs,
        thumb_cache,
        dir_sizes,
        quicklook_pic: None,
        ui_tx: ui_tx.clone(),
        undo: fs_win::UndoStack::default(),
    }));

    // Sidebar toggle binding
    sidebar_btn
        .bind_property("active", &split_view, "show-sidebar")
        .bidirectional()
        .sync_create()
        .build();

    // Populate sidebar & open first tab
    rebuild_sidebar(&ctrl);
    open_new_tab(&ctrl, initial_dir);

    // Header button signals
    {
        let c = ctrl.clone();
        new_tab_btn.connect_clicked(move |_| {
            let dir = active_pane(&c).map(|p| p.dir()).unwrap_or_else(fs_win::user_home);
            open_new_tab(&c, dir);
        });
    }
    {
        let c = ctrl.clone();
        back_btn.connect_clicked(move |_| {
            if let Some(p) = active_pane(&c) {
                let (s, q, tx) = {
                    let b = c.borrow();
                    (b.settings.clone(), b.filter_entry.text().to_string(), b.ui_tx.clone())
                };
                p.go_back(&s, &q, &tx);
                sync_chrome(&c);
            }
        });
    }
    {
        let c = ctrl.clone();
        fwd_btn.connect_clicked(move |_| {
            if let Some(p) = active_pane(&c) {
                let (s, q, tx) = {
                    let b = c.borrow();
                    (b.settings.clone(), b.filter_entry.text().to_string(), b.ui_tx.clone())
                };
                p.go_forward(&s, &q, &tx);
                sync_chrome(&c);
            }
        });
    }
    {
        let c = ctrl.clone();
        up_btn.connect_clicked(move |_| {
            if let Some(p) = active_pane(&c) {
                let (s, q, tx) = {
                    let b = c.borrow();
                    (b.settings.clone(), b.filter_entry.text().to_string(), b.ui_tx.clone())
                };
                p.go_up(&s, &q, &tx);
                sync_chrome(&c);
            }
        });
    }
    {
        let c = ctrl.clone();
        path_entry.connect_activate(move |entry| {
            let p = PathBuf::from(entry.text().trim());
            if p.is_dir() {
                navigate_active(&c, p);
            } else {
                show_toast(&c, "Directory not found");
            }
            c.borrow().path_stack.set_visible_child_name("crumbs");
        });
    }
    {
        let c = ctrl.clone();
        filter_btn.connect_toggled(move |btn| {
            let open = btn.is_active();
            c.borrow().filter_revealer.set_reveal_child(open);
            if open {
                c.borrow().filter_entry.grab_focus();
            } else {
                c.borrow().filter_entry.set_text("");
            }
        });
    }
    {
        let c = ctrl.clone();
        filter_entry.connect_search_changed(move |entry| {
            let q = entry.text().to_string();
            let settings = c.borrow().settings.clone();
            if let Some(p) = active_pane(&c) {
                p.apply_filter(&settings, &q);
                sync_status(&c);
            }
        });
    }
    {
        let c = ctrl.clone();
        split_btn.connect_toggled(move |_| toggle_split(&c));
    }
    {
        let c = ctrl.clone();
        term_btn.connect_toggled(move |btn| toggle_terminal(&c, btn.is_active()));
    }
    {
        let c = ctrl.clone();
        info_btn.connect_toggled(move |btn| {
            c.borrow().info_revealer.set_reveal_child(btn.is_active());
            refresh_info_panel(&c);
        });
    }
    {
        let c = ctrl.clone();
        view_btn.connect_clicked(move |_| toggle_view_mode(&c));
    }
    {
        let c = ctrl.clone();
        theme_btn.connect_clicked(move |_| toggle_theme(&c));
    }
    {
        let c = ctrl.clone();
        info_sha_btn.connect_clicked(move |_| trigger_sha_for_selected(&c));
    }

    // Transfer queue buttons
    {
        let ops = file_ops.clone();
        transfer_pause_btn.connect_clicked(move |_| ops.toggle_pause());
    }
    {
        let ops = file_ops.clone();
        transfer_cancel_btn.connect_clicked(move |_| ops.cancel_current());
    }
    {
        let ops = file_ops.clone();
        conflict_rename_btn.connect_clicked(move |_| ops.resolve_conflict(ConflictChoice::Rename));
    }
    {
        let ops = file_ops.clone();
        conflict_overwrite_btn
            .connect_clicked(move |_| ops.resolve_conflict(ConflictChoice::Overwrite));
    }
    {
        let ops = file_ops.clone();
        conflict_skip_btn.connect_clicked(move |_| ops.resolve_conflict(ConflictChoice::Skip));
    }

    // Tab switching
    {
        let c = ctrl.clone();
        tab_view.connect_selected_page_notify(move |_| {
            sync_chrome(&c);
        });
    }

    // Terminal keyboard input
    {
        let c = ctrl.clone();
        let key_ctrl = gtk4::EventControllerKey::new();
        key_ctrl.connect_key_pressed(move |_, key, _, _| {
            let b = c.borrow();
            let Some(term) = b.terminal.as_ref() else {
                return glib::Propagation::Proceed;
            };
            match key {
                gdk::Key::Escape => {
                    drop(b);
                    if let Some(p) = active_pane(&c) {
                        p.column_view.grab_focus();
                    }
                    return glib::Propagation::Stop;
                }
                gdk::Key::Return | gdk::Key::KP_Enter => term.send_bytes(b"\r"),
                gdk::Key::BackSpace => term.send_bytes(b"\x7f"),
                gdk::Key::Tab => term.send_bytes(b"\t"),
                gdk::Key::Up => term.send_bytes(b"\x1b[A"),
                gdk::Key::Down => term.send_bytes(b"\x1b[B"),
                gdk::Key::Right => term.send_bytes(b"\x1b[C"),
                gdk::Key::Left => term.send_bytes(b"\x1b[D"),
                _ => {
                    if let Some(ch) = key.to_unicode() {
                        let mut buf = [0u8; 4];
                        term.send_bytes(ch.encode_utf8(&mut buf).as_bytes());
                    } else {
                        return glib::Propagation::Proceed;
                    }
                }
            }
            glib::Propagation::Stop
        });
        term_view.add_controller(key_ctrl);
    }

    // Window-wide keyboard shortcuts
    {
        let c = ctrl.clone();
        let fbtn = filter_btn.clone();
        let tbtn = term_btn.clone();
        let sbtn = split_btn.clone();
        let ibtn = info_btn.clone();
        let key_ctrl = gtk4::EventControllerKey::new();
        key_ctrl.connect_key_pressed(move |_, key, _, state| {
            let ctrl_down = state.contains(gdk::ModifierType::CONTROL_MASK);
            let shift_down = state.contains(gdk::ModifierType::SHIFT_MASK);
            let alt_down = state.contains(gdk::ModifierType::ALT_MASK);

            let in_text_entry = c.borrow().path_entry.has_focus()
                || c.borrow().filter_entry.has_focus()
                || c.borrow().term_view.has_focus();

            if key == gdk::Key::F3 {
                sbtn.set_active(!sbtn.is_active());
                return glib::Propagation::Stop;
            }
            if key == gdk::Key::F4 {
                tbtn.set_active(!tbtn.is_active());
                return glib::Propagation::Stop;
            }
            if key == gdk::Key::F5 {
                reload_active(&c);
                return glib::Propagation::Stop;
            }
            if key == gdk::Key::F9 {
                ibtn.set_active(!ibtn.is_active());
                return glib::Propagation::Stop;
            }
            if ctrl_down && shift_down && (key == gdk::Key::I || key == gdk::Key::i) {
                fbtn.set_active(!fbtn.is_active());
                return glib::Propagation::Stop;
            }
            if ctrl_down && shift_down && (key == gdk::Key::T || key == gdk::Key::t) {
                toggle_theme(&c);
                return glib::Propagation::Stop;
            }
            if ctrl_down && (key == gdk::Key::l || key == gdk::Key::L) {
                let dir_str = active_pane(&c)
                    .map(|p| p.dir().to_string_lossy().into_owned())
                    .unwrap_or_default();
                let b = c.borrow();
                b.path_entry.set_text(&dir_str);
                b.path_stack.set_visible_child_name("entry");
                b.path_entry.grab_focus();
                b.path_entry.select_region(0, -1);
                return glib::Propagation::Stop;
            }
            if ctrl_down && (key == gdk::Key::t || key == gdk::Key::T) {
                let dir = active_pane(&c).map(|p| p.dir()).unwrap_or_else(fs_win::user_home);
                open_new_tab(&c, dir);
                return glib::Propagation::Stop;
            }
            if ctrl_down && (key == gdk::Key::w || key == gdk::Key::W) {
                close_active_tab(&c);
                return glib::Propagation::Stop;
            }
            if ctrl_down && (key == gdk::Key::h || key == gdk::Key::H) {
                {
                    let mut b = c.borrow_mut();
                    b.settings.show_hidden = !b.settings.show_hidden;
                    b.settings.save();
                }
                reload_active(&c);
                return glib::Propagation::Stop;
            }

            if in_text_entry {
                if key == gdk::Key::Escape {
                    let b = c.borrow();
                    if b.path_entry.has_focus() {
                        b.path_stack.set_visible_child_name("crumbs");
                    } else if b.filter_entry.has_focus() {
                        drop(b);
                        fbtn.set_active(false);
                    }
                    return glib::Propagation::Stop;
                }
                return glib::Propagation::Proceed;
            }

            if key == gdk::Key::space {
                open_quicklook(&c);
                return glib::Propagation::Stop;
            }
            if key == gdk::Key::BackSpace || (alt_down && key == gdk::Key::Up) {
                if let Some(p) = active_pane(&c) {
                    let (s, q, tx) = {
                        let b = c.borrow();
                        (b.settings.clone(), b.filter_entry.text().to_string(), b.ui_tx.clone())
                    };
                    p.go_up(&s, &q, &tx);
                    sync_chrome(&c);
                }
                return glib::Propagation::Stop;
            }
            if alt_down && key == gdk::Key::Left {
                if let Some(p) = active_pane(&c) {
                    let (s, q, tx) = {
                        let b = c.borrow();
                        (b.settings.clone(), b.filter_entry.text().to_string(), b.ui_tx.clone())
                    };
                    p.go_back(&s, &q, &tx);
                    sync_chrome(&c);
                }
                return glib::Propagation::Stop;
            }
            if alt_down && key == gdk::Key::Right {
                if let Some(p) = active_pane(&c) {
                    let (s, q, tx) = {
                        let b = c.borrow();
                        (b.settings.clone(), b.filter_entry.text().to_string(), b.ui_tx.clone())
                    };
                    p.go_forward(&s, &q, &tx);
                    sync_chrome(&c);
                }
                return glib::Propagation::Stop;
            }
            if ctrl_down && (key == gdk::Key::r || key == gdk::Key::R) {
                open_batch_rename(&c);
                return glib::Propagation::Stop;
            }
            if ctrl_down && (key == gdk::Key::c || key == gdk::Key::C) {
                copy_or_cut_selected(&c, false);
                return glib::Propagation::Stop;
            }
            if ctrl_down && (key == gdk::Key::x || key == gdk::Key::X) {
                copy_or_cut_selected(&c, true);
                return glib::Propagation::Stop;
            }
            if ctrl_down && (key == gdk::Key::v || key == gdk::Key::V) {
                paste_from_clipboard(&c);
                return glib::Propagation::Stop;
            }
            if ctrl_down && (key == gdk::Key::z || key == gdk::Key::Z) {
                let msg = c.borrow_mut().undo.undo_last();
                if let Ok(Some(m)) = msg {
                    show_toast(&c, &m);
                    reload_active(&c);
                }
                return glib::Propagation::Stop;
            }
            if ctrl_down && key == gdk::Key::_1 {
                sort_active(&c, SortField::Name);
                return glib::Propagation::Stop;
            }
            if ctrl_down && key == gdk::Key::_2 {
                sort_active(&c, SortField::Size);
                return glib::Propagation::Stop;
            }
            if ctrl_down && key == gdk::Key::_3 {
                sort_active(&c, SortField::Modified);
                return glib::Propagation::Stop;
            }
            // Alt+0..6 color tags
            if alt_down {
                let tag = match key {
                    gdk::Key::_0 => Some(None),
                    gdk::Key::_1 => Some(Some(1)),
                    gdk::Key::_2 => Some(Some(2)),
                    gdk::Key::_3 => Some(Some(3)),
                    gdk::Key::_4 => Some(Some(4)),
                    gdk::Key::_5 => Some(Some(5)),
                    gdk::Key::_6 => Some(Some(6)),
                    _ => None,
                };
                if let Some(t) = tag {
                    apply_tag_to_selected(&c, t);
                    return glib::Propagation::Stop;
                }
            }

            glib::Propagation::Proceed
        });
        window.add_controller(key_ctrl);
    }

    // Zero-idle-CPU async event loop consuming background Win32 thread events on the GTK main thread
    {
        let c = ctrl.clone();
        glib::MainContext::default().spawn_local(async move {
            while let Ok(ev) = ui_rx.recv().await {
                handle_ui_event(&c, ev);
            }
        });
    }

    window.present();
}

fn handle_ui_event(ctrl: &Rc<RefCell<AppController>>, ev: UiEvent) {
    match ev {
        UiEvent::FsChanged(changed_dir) => {
            let (s, q, tx) = {
                let b = ctrl.borrow();
                (b.settings.clone(), b.filter_entry.text().to_string(), b.ui_tx.clone())
            };
            let panes: Vec<FilePane> = {
                let b = ctrl.borrow();
                b.tabs
                    .iter()
                    .flat_map(|t| {
                        let mut v = vec![t.left.clone()];
                        if let Some(r) = t.right.clone() {
                            v.push(r);
                        }
                        v
                    })
                    .filter(|p| p.dir() == changed_dir && p.model.borrow().archive.is_none())
                    .collect()
            };
            for p in panes {
                p.reload(&s, &q, &tx);
            }
            sync_status(ctrl);
        }
        UiEvent::TermDirty => {
            let maybe_cd = {
                let b = ctrl.borrow();
                if let Some(term) = b.terminal.as_ref() {
                    let text = term.snapshot_text();
                    b.term_view.buffer().set_text(&text);
                    term.pending_cd.lock().ok().and_then(|mut g| g.take())
                } else {
                    None
                }
            };
            if let Some(dir) = maybe_cd {
                navigate_active(ctrl, dir);
            }
        }
        UiEvent::TermExited => {
            let mut b = ctrl.borrow_mut();
            b.terminal = None;
            b.term_revealer.set_reveal_child(false);
        }
        UiEvent::ThumbReady(pix) => {
            let tex = gdk::MemoryTexture::new(
                pix.width as i32,
                pix.height as i32,
                gdk::MemoryFormat::B8g8r8a8,
                &glib::Bytes::from_owned(pix.bgra),
                (pix.width * 4) as usize,
            );
            {
                let b = ctrl.borrow();
                let mut cache = b.thumb_cache.borrow_mut();
                if cache.len() > 256 {
                    cache.clear();
                }
                cache.insert(pix.path.clone(), tex.clone());
                if let Some((ref qp, ref pic)) = b.quicklook_pic {
                    if *qp == pix.path {
                        pic.set_paintable(Some(&tex));
                    }
                }
            }
            if !pix.is_quicklook {
                let panes: Vec<FilePane> = {
                    let b = ctrl.borrow();
                    b.tabs
                        .iter()
                        .flat_map(|t| {
                            let mut v = vec![t.left.clone()];
                            if let Some(r) = t.right.clone() {
                                v.push(r);
                            }
                            v
                        })
                        .collect()
                };
                for p in panes {
                    p.notify_thumb_ready(&pix.path);
                }
            }
        }
        UiEvent::OpProgress(p) => {
            let mut finished_msg = None;
            {
                let b = ctrl.borrow();
                b.transfer_revealer.set_reveal_child(p.active);
                if p.active {
                    let verb = if p.is_move { "Moving" } else { "Copying" };
                    let frac = if p.total_bytes > 0 {
                        (p.done_bytes as f64 / p.total_bytes as f64).clamp(0.0, 1.0)
                    } else {
                        (p.done_files as f64 / p.total_files.max(1) as f64).clamp(0.0, 1.0)
                    };
                    b.transfer_bar.set_fraction(frac);
                    b.transfer_label.set_text(&format!(
                        "{verb} ({}/{}) â€” {} ({}/{})",
                        p.done_files,
                        p.total_files,
                        p.current_name,
                        fs_win::format_bytes(p.done_bytes),
                        fs_win::format_bytes(p.total_bytes),
                    ));
                    b.transfer_pause_btn
                        .set_label(if p.paused { "Resume" } else { "Pause" });
                    if let Some(cname) = p.conflict_name.as_ref() {
                        b.conflict_label
                            .set_text(&format!("â€œ{cname}â€ already exists:"));
                        b.conflict_box.set_visible(true);
                    } else {
                        b.conflict_box.set_visible(false);
                    }
                } else {
                    b.conflict_box.set_visible(false);
                    finished_msg = p.last_message;
                }
            }
            if let Some(msg) = finished_msg {
                show_toast(ctrl, &msg);
                reload_active(ctrl);
            }
        }
        UiEvent::DirSizes(batch) => {
            {
                let b = ctrl.borrow();
                let mut map = b.dir_sizes.borrow_mut();
                for (p, sz) in &batch {
                    map.insert(p.clone(), *sz);
                }
            }
            let panes: Vec<FilePane> = {
                let b = ctrl.borrow();
                b.tabs
                    .iter()
                    .flat_map(|t| {
                        let mut v = vec![t.left.clone()];
                        if let Some(r) = t.right.clone() {
                            v.push(r);
                        }
                        v
                    })
                    .collect()
            };
            for p in panes {
                p.update_dir_sizes(&batch);
            }
        }
        UiEvent::ShaDone(_path, res) => {
            let b = ctrl.borrow();
            b.info_sha_btn.set_sensitive(true);
            b.info_sha_btn.set_label("Compute SHA-256");
            match res {
                Ok(hex) => b.info_sha_label.set_text(&format!("SHA-256:\n{hex}")),
                Err(e) => b.info_sha_label.set_text(&format!("Hash error: {e}")),
            }
        }
    }
}

fn create_wired_pane(ctrl: &Rc<RefCell<AppController>>, dir: PathBuf, is_right: bool) -> FilePane {
    let (thumb_cache, dir_sizes, ops) = {
        let b = ctrl.borrow();
        (b.thumb_cache.clone(), b.dir_sizes.clone(), b.file_ops.clone())
    };

    let thumbs_rc = ctrl.borrow().thumbs.clone();
    let on_thumb: Rc<dyn Fn(PathBuf, u32)> = Rc::new(move |p, sz| {
        thumbs_rc.borrow_mut().request(p, sz, false);
    });

    let on_drop: Rc<dyn Fn(Vec<PathBuf>, PathBuf, bool)> = Rc::new(move |srcs, dest, is_move| {
        ops.enqueue(srcs, dest, is_move);
    });

    let pane = FilePane::new(dir, thumb_cache, dir_sizes, on_thumb, on_drop);

    // Track active pane on click + reliable viewport-relative right-click context menu
    {
        let c_focus = ctrl.clone();
        let click_l = gtk4::GestureClick::builder()
            .button(1)
            .propagation_phase(gtk4::PropagationPhase::Capture)
            .build();
        click_l.connect_pressed(move |_, _, _, _| {
            set_active_pane_side(&c_focus, is_right);
        });
        pane.root.add_controller(click_l);

        let c_rclick = ctrl.clone();
        let p_clone = pane.clone();
        let click_r = gtk4::GestureClick::builder()
            .button(3)
            .propagation_phase(gtk4::PropagationPhase::Capture)
            .build();
        click_r.connect_pressed(move |gesture, _, x, y| {
            set_active_pane_side(&c_rclick, is_right);
            let shift = gesture
                .current_event_state()
                .contains(gdk::ModifierType::SHIFT_MASK);
            if shift {
                let target = p_clone
                    .primary_selected()
                    .map(|o| o.data().path)
                    .filter(|p| p.exists())
                    .unwrap_or_else(|| p_clone.dir());
                shell_ext::show_windows_shell_context_menu_at_cursor(&target);
                gesture.set_state(gtk4::EventSequenceState::Claimed);
                return;
            }
            show_pane_context_menu(&c_rclick, &p_clone, x, y);
            gesture.set_state(gtk4::EventSequenceState::Claimed);
        });
        pane.root.add_controller(click_r);
    }

    // Double-click / Enter activation
    {
        let c = ctrl.clone();
        let p = pane.clone();
        pane.column_view.connect_activate(move |_, pos| {
            set_active_pane_side(&c, is_right);
            activate_item(&c, &p, pos);
        });
    }
    {
        let c = ctrl.clone();
        let p = pane.clone();
        pane.grid_view.connect_activate(move |_, pos| {
            set_active_pane_side(&c, is_right);
            activate_item(&c, &p, pos);
        });
    }

    // Selection change -> refresh status & info panel
    {
        let c = ctrl.clone();
        pane.selection.connect_selection_changed(move |_, _, _| {
            sync_status(&c);
            refresh_info_panel(&c);
        });
    }

    // StatusPage recovery button ("Clear Filter" or "Go Up")
    {
        let c = ctrl.clone();
        let p = pane.clone();
        pane.status_action_btn.connect_clicked(move |btn| {
            if btn.label().as_deref() == Some("Clear Filter") {
                c.borrow().filter_entry.set_text("");
            } else {
                let (s, q, tx) = {
                    let b = c.borrow();
                    (b.settings.clone(), b.filter_entry.text().to_string(), b.ui_tx.clone())
                };
                p.go_up(&s, &q, &tx);
                sync_chrome(&c);
            }
        });
    }

    // Archive banner buttons
    {
        let c = ctrl.clone();
        let p = pane.clone();
        pane.archive_exit_btn.connect_clicked(move |_| {
            let (s, q, tx) = {
                let b = c.borrow();
                (b.settings.clone(), b.filter_entry.text().to_string(), b.ui_tx.clone())
            };
            p.model.borrow_mut().archive = None;
            p.reload(&s, &q, &tx);
            sync_chrome(&c);
        });
    }
    {
        let c = ctrl.clone();
        let p = pane.clone();
        pane.archive_extract_btn.connect_clicked(move |_| {
            let arch = p.model.borrow().archive.clone();
            let dest = p.dir();
            if let Some(a) = arch {
                match archive::extract_entire_archive(&a.archive_path, &dest) {
                    Ok(out) => show_toast(&c, &format!("Extracted to {}", out.display())),
                    Err(e) => show_toast(&c, &format!("Extract failed: {e}")),
                }
            }
        });
    }

    pane
}

fn open_new_tab(ctrl: &Rc<RefCell<AppController>>, dir: PathBuf) {
    let pane = create_wired_pane(ctrl, dir.clone(), false);
    let (s, q, tx) = {
        let b = ctrl.borrow();
        (b.settings.clone(), b.filter_entry.text().to_string(), b.ui_tx.clone())
    };
    pane.reload(&s, &q, &tx);

    let paned = gtk4::Paned::new(gtk4::Orientation::Horizontal);
    paned.set_start_child(Some(&pane.root));
    paned.set_wide_handle(true);

    let title = dir
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| dir.to_string_lossy().into_owned());

    let tv = ctrl.borrow().tab_view.clone();
    let page = tv.append(&paned);
    page.set_title(&title);
    tv.set_selected_page(&page);

    ctrl.borrow_mut().tabs.push(TabRecord {
        page,
        paned,
        left: pane,
        right: None,
        active_is_right: false,
    });
    sync_chrome(ctrl);
}

fn close_active_tab(ctrl: &Rc<RefCell<AppController>>) {
    let mut b = ctrl.borrow_mut();
    if b.tabs.len() <= 1 {
        return;
    }
    let Some(sel) = b.tab_view.selected_page() else {
        return;
    };
    if let Some(idx) = b.tabs.iter().position(|t| t.page == sel) {
        let rec = b.tabs.remove(idx);
        b.tab_view.close_page(&rec.page);
    }
    drop(b);
    sync_chrome(ctrl);
}

fn active_tab_index(b: &AppController) -> Option<usize> {
    let sel = b.tab_view.selected_page()?;
    b.tabs.iter().position(|t| t.page == sel)
}

fn active_pane(ctrl: &Rc<RefCell<AppController>>) -> Option<FilePane> {
    let b = ctrl.borrow();
    let idx = active_tab_index(&b)?;
    let t = &b.tabs[idx];
    if t.active_is_right {
        t.right.clone().or_else(|| Some(t.left.clone()))
    } else {
        Some(t.left.clone())
    }
}

fn other_pane_dir(ctrl: &Rc<RefCell<AppController>>) -> Option<PathBuf> {
    let b = ctrl.borrow();
    let idx = active_tab_index(&b)?;
    let t = &b.tabs[idx];
    let r = t.right.as_ref()?;
    if t.active_is_right {
        Some(t.left.dir())
    } else {
        Some(r.dir())
    }
}

fn set_active_pane_side(ctrl: &Rc<RefCell<AppController>>, is_right: bool) {
    {
        let mut b = ctrl.borrow_mut();
        if let Some(idx) = active_tab_index(&b) {
            if b.tabs[idx].right.is_some() {
                b.tabs[idx].active_is_right = is_right;
            } else {
                b.tabs[idx].active_is_right = false;
            }
        }
    }
    sync_chrome(ctrl);
}

fn navigate_active(ctrl: &Rc<RefCell<AppController>>, dir: PathBuf) {
    if let Some(p) = active_pane(ctrl) {
        let (s, q, tx) = {
            let b = ctrl.borrow();
            (b.settings.clone(), b.filter_entry.text().to_string(), b.ui_tx.clone())
        };
        p.navigate(dir.clone(), &s, &q, &tx);
        if let Some(term) = ctrl.borrow_mut().terminal.as_mut() {
            term.sync_dir(&dir);
        }
        sync_chrome(ctrl);
    }
}

fn reload_active(ctrl: &Rc<RefCell<AppController>>) {
    if let Some(p) = active_pane(ctrl) {
        let (s, q, tx) = {
            let b = ctrl.borrow();
            (b.settings.clone(), b.filter_entry.text().to_string(), b.ui_tx.clone())
        };
        p.reload(&s, &q, &tx);
        sync_chrome(ctrl);
    }
}

fn activate_item(ctrl: &Rc<RefCell<AppController>>, pane: &FilePane, pos: u32) {
    let Some(obj) = pane.store.item(pos).and_downcast::<file_obj::FileObject>() else {
        return;
    };
    let d = obj.data();
    let arch = pane.model.borrow().archive.clone();
    let (s, q, tx) = {
        let b = ctrl.borrow();
        (b.settings.clone(), b.filter_entry.text().to_string(), b.ui_tx.clone())
    };

    if let Some(a) = arch {
        if d.is_dir {
            pane.enter_archive(a.archive_path, d.path.to_string_lossy().into_owned(), &s, &q, &tx);
            sync_chrome(ctrl);
        } else {
            let inner = d.path.to_string_lossy().replace('\\', "/");
            match archive::extract_archive_file_to_temp(&a.archive_path, &inner) {
                Ok(tmp) => fs_win::open_default(&tmp),
                Err(e) => show_toast(ctrl, &format!("Open failed: {e}")),
            }
        }
        return;
    }

    if d.is_dir {
        pane.navigate(d.path.clone(), &s, &q, &tx);
        if let Some(term) = ctrl.borrow_mut().terminal.as_mut() {
            term.sync_dir(&d.path);
        }
        sync_chrome(ctrl);
    } else if archive::is_archive(&d.path) {
        pane.enter_archive(d.path, String::new(), &s, &q, &tx);
        sync_chrome(ctrl);
    } else {
        fs_win::open_default(&d.path);
    }
}

fn toggle_split(ctrl: &Rc<RefCell<AppController>>) {
    let maybe_new_dir = {
        let mut b = ctrl.borrow_mut();
        let Some(idx) = active_tab_index(&b) else {
            return;
        };
        if b.tabs[idx].right.is_some() {
            b.tabs[idx].paned.set_end_child(gtk4::Widget::NONE);
            b.tabs[idx].right = None;
            b.tabs[idx].active_is_right = false;
            None
        } else {
            Some((idx, b.tabs[idx].left.dir()))
        }
    };

    if let Some((idx, dir)) = maybe_new_dir {
        let rpane = create_wired_pane(ctrl, dir, true);
        let (s, q, tx) = {
            let b = ctrl.borrow();
            (b.settings.clone(), b.filter_entry.text().to_string(), b.ui_tx.clone())
        };
        rpane.reload(&s, &q, &tx);
        let mut b = ctrl.borrow_mut();
        b.tabs[idx].paned.set_end_child(Some(&rpane.root));
        b.tabs[idx].right = Some(rpane);
    }
    sync_chrome(ctrl);
}

fn toggle_terminal(ctrl: &Rc<RefCell<AppController>>, open: bool) {
    let dir = active_pane(ctrl)
        .map(|p| p.dir())
        .unwrap_or_else(fs_win::user_home);
    let mut b = ctrl.borrow_mut();
    b.term_revealer.set_reveal_child(open);
    if open {
        if b.terminal.is_none() {
            match ConPtyTerminal::spawn(&dir, 100, 12, b.ui_tx.clone()) {
                Ok(t) => b.terminal = Some(t),
                Err(e) => {
                    drop(b);
                    show_toast(ctrl, &format!("Terminal error: {e}"));
                    return;
                }
            }
        }
        b.term_view.grab_focus();
    }
}

fn toggle_view_mode(ctrl: &Rc<RefCell<AppController>>) {
    let (settings, q) = {
        let mut b = ctrl.borrow_mut();
        b.settings.view_mode = match b.settings.view_mode {
            ViewMode::List => ViewMode::Grid,
            ViewMode::Grid => ViewMode::List,
        };
        b.settings.save();
        b.view_btn.set_icon_name(if b.settings.view_mode == ViewMode::Grid {
            "view-list-symbolic"
        } else {
            "view-grid-symbolic"
        });
        (b.settings.clone(), b.filter_entry.text().to_string())
    };
    let panes: Vec<FilePane> = {
        let b = ctrl.borrow();
        b.tabs
            .iter()
            .flat_map(|t| {
                let mut v = vec![t.left.clone()];
                if let Some(r) = t.right.clone() {
                    v.push(r);
                }
                v
            })
            .collect()
    };
    for p in panes {
        p.apply_filter(&settings, &q);
    }
}

fn toggle_theme(ctrl: &Rc<RefCell<AppController>>) {
    let dark = {
        let mut b = ctrl.borrow_mut();
        b.settings.dark_mode = !b.settings.dark_mode;
        b.settings.save();
        b.theme_btn.set_icon_name(if b.settings.dark_mode {
            "weather-clear-symbolic"
        } else {
            "weather-clear-night-symbolic"
        });
        if b.settings.dark_mode {
            b.window.add_css_class("dark-theme");
        } else {
            b.window.remove_css_class("dark-theme");
        }
        b.settings.dark_mode
    };
    adw::StyleManager::default().set_color_scheme(if dark {
        adw::ColorScheme::ForceDark
    } else {
        adw::ColorScheme::ForceLight
    });
}

fn sort_active(ctrl: &Rc<RefCell<AppController>>, field: SortField) {
    if let Some(p) = active_pane(ctrl) {
        let q = ctrl.borrow().filter_entry.text().to_string();
        let mut b = ctrl.borrow_mut();
        p.sort_by(field, &mut b.settings, &q);
    }
}

fn open_quicklook(ctrl: &Rc<RefCell<AppController>>) {
    let Some(p) = active_pane(ctrl) else {
        return;
    };
    let Some(obj) = p.primary_selected() else {
        return;
    };
    let d = obj.data();
    if d.is_dir || !d.path.exists() {
        return;
    }
    let (win, cached, tx) = {
        let b = ctrl.borrow();
        let cached = b.thumb_cache.borrow().get(&d.path).cloned();
        (b.window.clone(), cached, b.ui_tx.clone())
    };
    let tx_sha = tx.clone();
    let pic = dialogs::show_quicklook_dialog(&win, d.path.clone(), cached, tx, move |path| {
        let tx_bg = tx_sha.clone();
        std::thread::spawn(move || {
            let res = fs_win::calculate_sha256_cng(&path);
            let _ = tx_bg.send_blocking(UiEvent::ShaDone(path, res));
        });
    });
    ctrl.borrow_mut().quicklook_pic = Some((d.path, pic));
}

fn open_batch_rename(ctrl: &Rc<RefCell<AppController>>) {
    let Some(p) = active_pane(ctrl) else {
        return;
    };
    let targets: Vec<PathBuf> = p
        .selected_objects()
        .into_iter()
        .map(|o| o.data().path)
        .filter(|path| path.exists())
        .collect();
    if targets.is_empty() {
        show_toast(ctrl, "Select one or more items to batch rename");
        return;
    }
    let win = ctrl.borrow().window.clone();
    let c = ctrl.clone();
    dialogs::show_batch_rename_dialog(&win, targets, move |count, err| {
        if let Some(e) = err {
            show_toast(&c, &e);
        } else {
            show_toast(&c, &format!("Renamed {count} item(s)"));
        }
        reload_active(&c);
    });
}

fn copy_or_cut_selected(ctrl: &Rc<RefCell<AppController>>, cut: bool) {
    let Some(p) = active_pane(ctrl) else {
        return;
    };
    let paths: Vec<PathBuf> = p
        .selected_objects()
        .into_iter()
        .map(|o| o.data().path)
        .filter(|path| path.exists())
        .collect();
    if shell_ext::copy_paths_to_clipboard(&paths, cut) {
        let verb = if cut { "Cut" } else { "Copied" };
        show_toast(ctrl, &format!("{verb} {} item(s) to clipboard", paths.len()));
    }
}

fn paste_from_clipboard(ctrl: &Rc<RefCell<AppController>>) {
    let Some(p) = active_pane(ctrl) else {
        return;
    };
    if let Some((paths, is_move)) = shell_ext::read_paths_from_clipboard() {
        let dest = p.dir();
        ctrl.borrow().file_ops.enqueue(paths, dest, is_move);
    }
}

fn apply_tag_to_selected(ctrl: &Rc<RefCell<AppController>>, tag: Option<u8>) {
    let Some(p) = active_pane(ctrl) else {
        return;
    };
    let paths: Vec<PathBuf> = p
        .selected_objects()
        .into_iter()
        .map(|o| o.data().path)
        .collect();
    if paths.is_empty() {
        return;
    }
    let (s, q) = {
        let mut b = ctrl.borrow_mut();
        for path in &paths {
            b.settings.set_tag(path, tag);
        }
        (b.settings.clone(), b.filter_entry.text().to_string())
    };
    p.apply_filter(&s, &q);
}

fn trigger_sha_for_selected(ctrl: &Rc<RefCell<AppController>>) {
    let Some(p) = active_pane(ctrl) else {
        return;
    };
    let Some(obj) = p.primary_selected() else {
        return;
    };
    let d = obj.data();
    if d.is_dir || !d.path.exists() {
        return;
    }
    let tx = {
        let b = ctrl.borrow();
        b.info_sha_btn.set_sensitive(false);
        b.info_sha_btn.set_label("Hashingâ€¦");
        b.ui_tx.clone()
    };
    let path = d.path;
    std::thread::spawn(move || {
        let res = fs_win::calculate_sha256_cng(&path);
        let _ = tx.send_blocking(UiEvent::ShaDone(path, res));
    });
}

fn show_pane_context_menu(
    ctrl: &Rc<RefCell<AppController>>,
    pane: &FilePane,
    x: f64,
    y: f64,
) {
    let selected = pane.selected_objects();
    let first_data = selected.first().map(|o| o.data());
    let paths: Vec<PathBuf> = selected.iter().map(|o| o.data().path).collect();
    let other_dir = other_pane_dir(ctrl);

    let pop_box = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    pop_box.set_margin_top(6);
    pop_box.set_margin_bottom(6);
    pop_box.set_margin_start(6);
    pop_box.set_margin_end(6);

    let popover = gtk4::Popover::builder()
        .child(&pop_box)
        .has_arrow(false)
        .pointing_to(&gdk::Rectangle::new(x as i32, y as i32, 1, 1))
        .build();
    popover.set_parent(&pane.root);
    popover.connect_closed(|p| {
        p.unparent();
    });

    let add_item = |label: &str, f: Box<dyn Fn()>| {
        let btn = gtk4::Button::builder()
            .label(label)
            .halign(gtk4::Align::Fill)
            .css_classes(["flat"])
            .build();
        if let Some(child) = btn.child().and_downcast::<gtk4::Label>() {
            child.set_xalign(0.0);
        }
        let pop = popover.clone();
        btn.connect_clicked(move |_| {
            pop.popdown();
            f();
        });
        pop_box.append(&btn);
    };

    if let Some(ref fd) = first_data {
        let p = fd.path.clone();
        add_item("Open", Box::new(move || fs_win::open_default(&p)));
        let c = ctrl.clone();
        add_item("Quick Look (Space)", Box::new(move || open_quicklook(&c)));
        if let Some(odir) = other_dir {
            let ops = ctrl.borrow().file_ops.clone();
            let ps = paths.clone();
            let d = odir.clone();
            add_item(
                "Copy to Other Pane",
                Box::new(move || ops.enqueue(ps.clone(), d.clone(), false)),
            );
            let ops2 = ctrl.borrow().file_ops.clone();
            let ps2 = paths.clone();
            add_item(
                "Move to Other Pane",
                Box::new(move || ops2.enqueue(ps2.clone(), odir.clone(), true)),
            );
        }
        let c = ctrl.clone();
        add_item("Copy (Ctrl+C)", Box::new(move || copy_or_cut_selected(&c, false)));
        let c = ctrl.clone();
        add_item("Cut (Ctrl+X)", Box::new(move || copy_or_cut_selected(&c, true)));
        let c = ctrl.clone();
        add_item("Batch Regex Rename... (Ctrl+R)", Box::new(move || open_batch_rename(&c)));
        if archive::is_archive(&fd.path) {
            let c = ctrl.clone();
            let ap = fd.path.clone();
            let dest = pane.dir();
            add_item(
                "Extract Archive Here",
                Box::new(move || match archive::extract_entire_archive(&ap, &dest) {
                    Ok(out) => {
                        show_toast(&c, &format!("Extracted to {}", out.display()));
                        reload_active(&c);
                    }
                    Err(e) => show_toast(&c, &format!("Extract failed: {e}")),
                }),
            );
        }
        let c = ctrl.clone();
        let target = fd.path.to_string_lossy().into_owned();
        add_item(
            "Pin / Unpin in Sidebar",
            Box::new(move || {
                let pinned = c.borrow_mut().settings.toggle_pin(&target);
                rebuild_sidebar(&c);
                show_toast(&c, if pinned { "Pinned to sidebar" } else { "Unpinned" });
            }),
        );
    }

    {
        let c = ctrl.clone();
        add_item("Paste (Ctrl+V)", Box::new(move || paste_from_clipboard(&c)));
    }
    {
        let c = ctrl.clone();
        add_item("Refresh (F5)", Box::new(move || reload_active(&c)));
    }

    if first_data.is_some() {
        let tag_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        tag_row.set_margin_top(4);
        tag_row.set_margin_bottom(4);
        tag_row.set_halign(gtk4::Align::Center);
        for (tid, tip) in [
            (1u8, "Red Tag (Alt+1)"),
            (2, "Orange Tag (Alt+2)"),
            (3, "Yellow Tag (Alt+3)"),
            (4, "Green Tag (Alt+4)"),
            (5, "Blue Tag (Alt+5)"),
            (6, "Purple Tag (Alt+6)"),
        ] {
            let dot = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            dot.add_css_class("tag-dot");
            dot.add_css_class(&format!("tag-{tid}"));
            let tb = gtk4::Button::builder()
                .child(&dot)
                .tooltip_text(tip)
                .css_classes(["flat", "circular"])
                .build();
            let c = ctrl.clone();
            let pop = popover.clone();
            tb.connect_clicked(move |_| {
                pop.popdown();
                apply_tag_to_selected(&c, Some(tid));
            });
            tag_row.append(&tb);
        }
        let clr = gtk4::Button::builder()
            .label("x")
            .tooltip_text("Clear Tag (Alt+0)")
            .css_classes(["flat", "circular"])
            .build();
        {
            let c = ctrl.clone();
            let pop = popover.clone();
            clr.connect_clicked(move |_| {
                pop.popdown();
                apply_tag_to_selected(&c, None);
            });
        }
        tag_row.append(&clr);
        pop_box.append(&tag_row);

        let c = ctrl.clone();
        let ps = paths.clone();
        add_item(
            "Move to Recycle Bin",
            Box::new(move || {
                let mut ok = 0;
                for p in &ps {
                    if fs_win::trash_path(p).is_ok() {
                        ok += 1;
                    }
                }
                show_toast(&c, &format!("Moved {ok} item(s) to Recycle Bin"));
                reload_active(&c);
            }),
        );
    }

    {
        let p = first_data
            .as_ref()
            .map(|d| d.path.clone())
            .unwrap_or_else(|| pane.dir());
        add_item(
            "Windows Explorer Menu... (Shift+RClick)",
            Box::new(move || {
                shell_ext::show_windows_shell_context_menu_at_cursor(&p);
            }),
        );
    }

    popover.popup();
}

fn rebuild_sidebar(ctrl: &Rc<RefCell<AppController>>) {
    let list = ctrl.borrow().sidebar_list.clone();
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }

    let add_heading = |title: &str| {
        let lbl = gtk4::Label::builder()
            .label(title)
            .xalign(0.0)
            .css_classes(["sidebar-heading"])
            .build();
        let row = gtk4::ListBoxRow::builder()
            .selectable(false)
            .activatable(false)
            .child(&lbl)
            .build();
        list.append(&row);
    };

    let add_nav_row = |label: &str, icon_name: &str, target: PathBuf| {
        let h = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        h.set_margin_top(5);
        h.set_margin_bottom(5);
        h.set_margin_start(8);
        h.set_margin_end(8);
        let icon = gtk4::Image::from_icon_name(icon_name);
        let lbl = gtk4::Label::builder()
            .label(label)
            .xalign(0.0)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build();
        h.append(&icon);
        h.append(&lbl);
        let row = gtk4::ListBoxRow::builder().child(&h).build();
        let c = ctrl.clone();
        let click = gtk4::GestureClick::new();
        click.connect_released(move |_, _, _, _| {
            if target.is_dir() {
                navigate_active(&c, target.clone());
            } else {
                fs_win::open_default(&target);
            }
        });
        row.add_controller(click);
        list.append(&row);
    };

    add_heading("PLACES");
    for (name, path) in fs_win::default_places() {
        let icon = match name.as_str() {
            "Home" => "user-home-symbolic",
            "Desktop" => "user-desktop-symbolic",
            "Documents" => "folder-documents-symbolic",
            "Downloads" => "folder-download-symbolic",
            "Pictures" => "folder-pictures-symbolic",
            "Music" => "folder-music-symbolic",
            "Videos" => "folder-videos-symbolic",
            _ => "folder-symbolic",
        };
        add_nav_row(&name, icon, path);
    }

    let pinned = ctrl.borrow().settings.pinned.clone();
    if !pinned.is_empty() {
        add_heading("PINNED");
        for item in pinned {
            let p = PathBuf::from(&item);
            let label = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&item)
                .to_string();
            add_nav_row(&label, "view-pin-symbolic", p);
        }
    }

    add_heading("DRIVES");
    for drv in fs_win::enumerate_drives() {
        let label = format!("Drive {}", drv.to_string_lossy());
        add_nav_row(&label, "drive-harddisk-symbolic", drv);
    }
}

fn sync_chrome(ctrl: &Rc<RefCell<AppController>>) {
    let Some(pane) = active_pane(ctrl) else {
        return;
    };
    let dir = pane.dir();
    {
        let b = ctrl.borrow();
        b.back_btn.set_sensitive(pane.can_go_back());
        b.fwd_btn.set_sensitive(pane.can_go_forward());
        b.up_btn.set_sensitive(pane.can_go_up());

        if let Some(idx) = active_tab_index(&b) {
            let title = dir
                .file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| dir.to_string_lossy().into_owned());
            b.tabs[idx].page.set_title(&title);
        }

        // Rebuild clickable breadcrumbs
        while let Some(child) = b.crumb_box.first_child() {
            b.crumb_box.remove(&child);
        }
        let mut acc = PathBuf::new();
        for comp in dir.components() {
            acc.push(comp.as_os_str());
            let label = comp.as_os_str().to_string_lossy().replace('\\', "");
            if label.is_empty() {
                continue;
            }
            let btn = gtk4::Button::with_label(&label);
            let target = acc.clone();
            let c = ctrl.clone();
            btn.connect_clicked(move |_| navigate_active(&c, target.clone()));
            b.crumb_box.append(&btn);
        }
    }
    sync_status(ctrl);
    refresh_info_panel(ctrl);
}

fn sync_status(ctrl: &Rc<RefCell<AppController>>) {
    let Some(pane) = active_pane(ctrl) else {
        return;
    };
    let total = pane.store.n_items();
    let sel = pane.selected_objects().len();
    let auto_list = pane.model.borrow().auto_list;
    let mut text = if sel > 1 {
        format!("{total} items  â€¢  {sel} selected")
    } else {
        format!("{total} items")
    };
    if auto_list {
        text.push_str("  â€¢  Auto List");
    }
    ctrl.borrow().status_label.set_text(&text);
}

fn refresh_info_panel(ctrl: &Rc<RefCell<AppController>>) {
    let b = ctrl.borrow();
    if !b.info_revealer.reveals_child() {
        return;
    }
    drop(b);
    let Some(pane) = active_pane(ctrl) else {
        return;
    };
    let Some(obj) = pane.primary_selected() else {
        let b = ctrl.borrow();
        b.info_name.set_text("No selection");
        b.info_meta.set_text("");
        b.info_sha_label.set_text("");
        b.info_pic.set_paintable(gdk::Paintable::NONE);
        return;
    };
    let d = obj.data();
    let b = ctrl.borrow();
    b.info_name.set_text(&d.name);
    b.info_meta.set_text(&format!(
        "Type: {}\nSize: {}\nModified: {} {}\nAttributes: {}",
        d.type_label, d.size_label, d.date_label, d.time_label, d.attributes_label
    ));
    b.info_sha_label.set_text("");
    b.info_sha_btn.set_visible(!d.is_dir);
    let cached_tex = b.thumb_cache.borrow().get(&d.path).cloned();
    if let Some(tex) = cached_tex {
        b.info_pic.set_paintable(Some(&tex));
    } else {
        b.info_pic.set_paintable(gdk::Paintable::NONE);
        if !d.is_dir && thumbnails::is_thumb_candidate(&d.path) {
            let p = d.path.clone();
            drop(b);
            ctrl.borrow().thumbs.borrow_mut().request(p, 256, false);
        }
    }
}

fn show_toast(ctrl: &Rc<RefCell<AppController>>, msg: &str) {
    let toast = adw::Toast::builder().title(msg).timeout(3).build();
    ctrl.borrow().toast_overlay.add_toast(toast);
}