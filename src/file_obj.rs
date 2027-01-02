use crate::fs_win::{format_bytes, FileEntry};
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;

#[derive(Debug, Clone, Default)]
pub struct FileRowData {
    pub name: String,
    pub name_lower: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub type_label: String,
    pub age_label: String,
    pub age_bucket: u8,
    pub date_label: String,
    pub time_label: String,
    pub size_label: String,
    pub size_bytes: u64,
    pub modified_ft: u64,
    pub icon_name: String,
    pub tag_id: u8,
    pub attributes_label: String,
}

mod imp {
    use super::*;
    use glib::Properties;

    #[derive(Default, Properties)]
    #[properties(wrapper_type = super::FileObject)]
    pub struct FileObject {
        pub data: RefCell<FileRowData>,
        #[property(get, set)]
        pub size_label: RefCell<String>,
        #[property(get, set)]
        pub thumb_rev: Cell<u32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FileObject {
        const NAME: &'static str = "FilesWinRsFileObject";
        type Type = super::FileObject;
    }

    #[glib::derived_properties]
    impl ObjectImpl for FileObject {}
}

glib::wrapper! {
    pub struct FileObject(ObjectSubclass<imp::FileObject>);
}

impl FileObject {
    pub fn from_entry(
        entry: &FileEntry,
        now_unix: u64,
        dir_size: Option<u64>,
        tag_id: u8,
    ) -> Self {
        let obj: Self = glib::Object::new();
        let (age_label, age_bucket) = entry.formatted_age(now_unix);
        let (date_label, time_label) = entry.formatted_date_time();
        let icon_name = icon_for_entry(entry).to_string();
        let size_bytes = if entry.is_dir {
            dir_size.unwrap_or(0)
        } else {
            entry.size
        };
        let size_str = entry.formatted_size(dir_size);
        let data = FileRowData {
            name: entry.name.clone(),
            name_lower: entry.name_lower.clone(),
            path: entry.path.clone(),
            is_dir: entry.is_dir,
            type_label: entry.formatted_type(),
            age_label,
            age_bucket,
            date_label,
            time_label,
            size_label: size_str.clone(),
            size_bytes,
            modified_ft: entry.modified_ft,
            icon_name,
            tag_id,
            attributes_label: entry.attributes_label(),
        };
        *obj.imp().data.borrow_mut() = data;
        obj.set_size_label(size_str);
        obj
    }

    pub fn data(&self) -> FileRowData {
        self.imp().data.borrow().clone()
    }

    pub fn set_dir_size(&self, bytes: u64) {
        let formatted = format_bytes(bytes);
        {
            let mut d = self.imp().data.borrow_mut();
            d.size_bytes = bytes;
            d.size_label = formatted.clone();
        }
        self.set_size_label(formatted);
    }

    pub fn bump_thumb_rev(&self) {
        self.set_thumb_rev(self.thumb_rev().wrapping_add(1));
    }
}

pub fn icon_for_entry(entry: &FileEntry) -> &'static str {
    if entry.is_dir {
        return "folder-symbolic";
    }
    match entry.badge() {
        "IMG" => "image-x-generic-symbolic",
        "VID" => "video-x-generic-symbolic",
        "AUD" => "audio-x-generic-symbolic",
        "ZIP" => "package-x-generic-symbolic",
        "PDF" => "application-pdf-symbolic",
        "EXE" => "application-x-executable-symbolic",
        "SRC" => "text-x-script-symbolic",
        _ => "text-x-generic-symbolic",
    }
}
