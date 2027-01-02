use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewMode {
    List,
    Grid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortField {
    Name,
    Size,
    Modified,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub dark_mode: bool,
    pub view_mode: ViewMode,
    pub show_hidden: bool,
    pub icon_size: f32,
    pub sidebar_width: f32,
    pub sort_by: SortField,
    pub sort_ascending: bool,
    pub auto_list_threshold: usize,
    pub pinned: Vec<String>,
    /// Color tags keyed by lowercase full path: 1=Red, 2=Orange, 3=Yellow, 4=Green, 5=Blue, 6=Purple
    pub tags: HashMap<String, u8>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            dark_mode: false,
            view_mode: ViewMode::List,
            show_hidden: false,
            icon_size: 56.0,
            sidebar_width: 215.0,
            sort_by: SortField::Name,
            sort_ascending: true,
            auto_list_threshold: 300,
            pinned: Vec::new(),
            tags: HashMap::new(),
        }
    }
}

impl AppSettings {
    pub fn config_path() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("USERPROFILE")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("C:\\"))
            });
        base.join("files-win-rs").join("settings.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .map(|mut cfg| {
                cfg.icon_size = cfg.icon_size.clamp(32.0, 128.0);
                cfg.sidebar_width = cfg.sidebar_width.clamp(150.0, 380.0);
                cfg
            })
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }

    pub fn toggle_pin(&mut self, target: &str) -> bool {
        if let Some(pos) = self
            .pinned
            .iter()
            .position(|p| p.eq_ignore_ascii_case(target))
        {
            self.pinned.remove(pos);
            self.save();
            false
        } else {
            self.pinned.push(target.to_string());
            self.save();
            true
        }
    }

    pub fn get_tag(&self, path: &Path) -> Option<u8> {
        let key = path.to_string_lossy().to_lowercase();
        self.tags.get(&key).copied().filter(|&v| (1..=6).contains(&v))
    }

    pub fn set_tag(&mut self, path: &Path, tag: Option<u8>) {
        let key = path.to_string_lossy().to_lowercase();
        match tag.filter(|&v| (1..=6).contains(&v)) {
            Some(v) => {
                self.tags.insert(key, v);
            }
            None => {
                self.tags.remove(&key);
            }
        }
        self.save();
    }
}

pub fn tag_name_to_id(name: &str) -> Option<u8> {
    match name.to_ascii_lowercase().as_str() {
        "red" | "1" => Some(1),
        "orange" | "2" => Some(2),
        "yellow" | "3" => Some(3),
        "green" | "4" => Some(4),
        "blue" | "5" => Some(5),
        "purple" | "violet" | "6" => Some(6),
        _ => None,
    }
}
