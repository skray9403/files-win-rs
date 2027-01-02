use crate::events::UiEvent;
use crate::fs_win;
use crate::renamer::BatchRenameState;
use crate::thumbnails;
use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

/// Opens a Spacebar Quick Look preview dialog (shell thumbnail/image/PDF/Office OR monospace text/code + metadata).
pub fn show_quicklook_dialog(
    parent: &adw::ApplicationWindow,
    path: PathBuf,
    cached_texture: Option<gdk::MemoryTexture>,
    ui_tx: async_channel::Sender<UiEvent>,
    on_sha_request: impl Fn(PathBuf) + 'static,
) -> gtk4::Picture {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Preview")
        .to_string();

    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let header = adw::HeaderBar::new();
    let title = adw::WindowTitle::new(&name, &path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
    header.set_title_widget(Some(&title));

    let open_btn = gtk4::Button::with_label("Open");
    open_btn.add_css_class("suggested-action");
    let open_path = path.clone();
    open_btn.connect_clicked(move |_| {
        fs_win::open_default(&open_path);
    });
    header.pack_end(&open_btn);
    root.append(&header);

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    body.set_margin_top(12);
    body.set_margin_bottom(12);
    body.set_margin_start(14);
    body.set_margin_end(14);
    body.set_vexpand(true);

    let picture = gtk4::Picture::new();
    picture.set_can_shrink(true);
    picture.set_vexpand(true);
    picture.set_hexpand(true);

    if thumbnails::is_code_or_text(&path) {
        let scrolled = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .hexpand(true)
            .build();
        let tv = gtk4::TextView::new();
        tv.set_editable(false);
        tv.set_monospace(true);
        tv.add_css_class("code-preview");
        let text = match fs::read(&path) {
            Ok(bytes) => {
                let slice = &bytes[..bytes.len().min(32 * 1024)];
                String::from_utf8_lossy(slice).into_owned()
            }
            Err(e) => format!("Unable to read file: {e}"),
        };
        tv.buffer().set_text(&text);
        scrolled.set_child(Some(&tv));
        body.append(&scrolled);
    } else {
        if let Some(tex) = cached_texture {
            picture.set_paintable(Some(&tex));
        } else {
            // Request high-res preview on background thread
            let p_bg = path.clone();
            let tx_bg = ui_tx.clone();
            std::thread::spawn(move || {
                let mut svc = thumbnails::ThumbnailService::new(tx_bg);
                svc.request(p_bg, 640, true);
                std::thread::sleep(std::time::Duration::from_millis(800));
            });
        }
        body.append(&picture);
    }

    // Metadata footer bar
    let meta_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    let meta_text = match fs::metadata(&path) {
        Ok(m) => format!(
            "Size: {}   •   Path: {}",
            fs_win::format_bytes(m.len()),
            path.display()
        ),
        Err(_) => path.display().to_string(),
    };
    let meta_lbl = gtk4::Label::new(Some(&meta_text));
    meta_lbl.add_css_class("dim-label");
    meta_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
    meta_lbl.set_hexpand(true);
    meta_lbl.set_xalign(0.0);

    let sha_btn = gtk4::Button::with_label("Compute SHA-256");
    let sha_path = path.clone();
    sha_btn.connect_clicked(move |btn| {
        btn.set_sensitive(false);
        btn.set_label("Hashing…");
        on_sha_request(sha_path.clone());
    });

    meta_row.append(&meta_lbl);
    meta_row.append(&sha_btn);
    body.append(&meta_row);

    root.append(&body);

    let dialog = adw::Dialog::builder()
        .title(&name)
        .content_width(760)
        .content_height(560)
        .child(&root)
        .build();

    let key_ctrl = gtk4::EventControllerKey::new();
    let dlg_weak = dialog.downgrade();
    key_ctrl.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::space || key == gdk::Key::Escape {
            if let Some(d) = dlg_weak.upgrade() {
                d.close();
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    root.add_controller(key_ctrl);

    dialog.present(Some(parent));
    picture
}

/// Opens the Batch Regex Renamer dialog (`Ctrl+R`).
pub fn show_batch_rename_dialog(
    parent: &adw::ApplicationWindow,
    targets: Vec<PathBuf>,
    on_applied: impl Fn(usize, Option<String>) + 'static,
) {
    let state = Rc::new(RefCell::new(BatchRenameState::default()));
    state.borrow_mut().open_for(targets);

    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new(
        "Batch Regex Rename",
        "Supports $1/$2 capture groups and {n}/{nn} counters",
    )));
    root.append(&header);

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    body.set_margin_top(12);
    body.set_margin_bottom(12);
    body.set_margin_start(14);
    body.set_margin_end(14);

    let find_entry = gtk4::Entry::builder()
        .placeholder_text("Find (Regex), e.g. ^IMG_(\\d+)")
        .build();
    let replace_entry = gtk4::Entry::builder()
        .placeholder_text("Replace with, e.g. Photo_{nn}_$1")
        .build();

    let err_label = gtk4::Label::new(None);
    err_label.add_css_class("rename-conflict");
    err_label.set_xalign(0.0);
    err_label.set_visible(false);

    let list_box = gtk4::ListBox::new();
    list_box.add_css_class("boxed-list");
    list_box.set_selection_mode(gtk4::SelectionMode::None);

    let scrolled = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .min_content_height(260)
        .child(&list_box)
        .build();

    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    actions.set_halign(gtk4::Align::End);
    let cancel_btn = gtk4::Button::with_label("Cancel");
    let apply_btn = gtk4::Button::with_label("Rename");
    apply_btn.add_css_class("suggested-action");
    actions.append(&cancel_btn);
    actions.append(&apply_btn);

    body.append(&find_entry);
    body.append(&replace_entry);
    body.append(&err_label);
    body.append(&scrolled);
    body.append(&actions);
    root.append(&body);

    let dialog = adw::Dialog::builder()
        .title("Batch Regex Rename")
        .content_width(640)
        .content_height(500)
        .child(&root)
        .build();

    let rebuild_preview = {
        let state = state.clone();
        let list_box = list_box.clone();
        let err_label = err_label.clone();
        let apply_btn = apply_btn.clone();
        move || {
            while let Some(child) = list_box.first_child() {
                list_box.remove(&child);
            }
            let st = state.borrow();
            if let Some(err) = st.regex_error.as_ref() {
                err_label.set_text(&format!("Regex error: {err}"));
                err_label.set_visible(true);
            } else {
                err_label.set_visible(false);
            }
            apply_btn.set_sensitive(!st.has_conflicts() && st.preview.iter().any(|r| r.changed));
            for row in st.preview.iter().take(200) {
                let h = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                h.set_margin_top(5);
                h.set_margin_bottom(5);
                h.set_margin_start(10);
                h.set_margin_end(10);

                let old_lbl = gtk4::Label::new(Some(&row.old_name));
                old_lbl.set_xalign(0.0);
                old_lbl.set_hexpand(true);
                old_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);

                let arrow = gtk4::Label::new(Some("→"));
                arrow.add_css_class("dim-label");

                let new_lbl = gtk4::Label::new(Some(&row.new_name));
                new_lbl.set_xalign(0.0);
                new_lbl.set_hexpand(true);
                new_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
                if row.conflict {
                    new_lbl.add_css_class("rename-conflict");
                } else if row.changed {
                    new_lbl.add_css_class("rename-changed");
                } else {
                    new_lbl.add_css_class("dim-label");
                }

                h.append(&old_lbl);
                h.append(&arrow);
                h.append(&new_lbl);
                list_box.append(&h);
            }
        }
    };

    rebuild_preview();

    {
        let state = state.clone();
        let rebuild = rebuild_preview.clone();
        find_entry.connect_changed(move |e| {
            let mut st = state.borrow_mut();
            st.find = e.text().to_string();
            st.recompute_preview();
            drop(st);
            rebuild();
        });
    }
    {
        let state = state.clone();
        let rebuild = rebuild_preview.clone();
        replace_entry.connect_changed(move |e| {
            let mut st = state.borrow_mut();
            st.replace = e.text().to_string();
            st.recompute_preview();
            drop(st);
            rebuild();
        });
    }
    {
        let dlg = dialog.clone();
        cancel_btn.connect_clicked(move |_| { dlg.close(); });
    }
    {
        let state = state.clone();
        let dlg = dialog.clone();
        apply_btn.connect_clicked(move |_| {
            let (count, err) = state.borrow().apply();
            on_applied(count, err);
            dlg.close();
        });
    }

    dialog.present(Some(parent));
    find_entry.grab_focus();
}
