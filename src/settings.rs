use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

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
        if let Some(pos) = self.pinned.iter().position(|p| p.eq_ignore_ascii_case(target)) {
            self.pinned.remove(pos);
            self.save();
            false
        } else {
            self.pinned.push(target.to_string());
            self.save();
            true
        }
    }
}
