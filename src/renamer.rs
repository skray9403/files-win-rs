use regex_lite::Regex;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct RenamePreviewRow {
    pub old_name: String,
    pub new_name: String,
    pub changed: bool,
    pub conflict: bool,
}

#[derive(Debug, Clone, Default)]
pub struct BatchRenameState {
    pub open: bool,
    pub find: String,
    pub replace: String,
    pub focus_replace: bool,
    pub targets: Vec<PathBuf>,
    pub preview: Vec<RenamePreviewRow>,
    pub regex_error: Option<String>,
}

impl BatchRenameState {
    pub fn open_for(&mut self, targets: Vec<PathBuf>) {
        self.open = true;
        self.targets = targets;
        self.find.clear();
        self.replace.clear();
        self.focus_replace = false;
        self.regex_error = None;
        self.recompute_preview();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.targets.clear();
        self.preview.clear();
        self.regex_error = None;
    }

    pub fn recompute_preview(&mut self) {
        self.preview.clear();
        self.regex_error = None;

        let compiled = if self.find.is_empty() {
            None
        } else {
            match Regex::new(&self.find) {
                Ok(r) => Some(r),
                Err(e) => {
                    self.regex_error = Some(e.to_string());
                    None
                }
            }
        };

        let mut seen_lower: HashSet<String> = HashSet::new();
        for (idx, path) in self.targets.iter().enumerate() {
            let old_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            let new_name = if let Some(re) = compiled.as_ref() {
                let rep = self
                    .replace
                    .replace("{nn}", &format!("{:02}", idx + 1))
                    .replace("{n}", &(idx + 1).to_string());
                re.replace_all(&old_name, rep.as_str()).into_owned()
            } else {
                old_name.clone()
            };

            let invalid = new_name.is_empty()
                || new_name.contains('\\')
                || new_name.contains('/')
                || new_name.contains(':')
                || new_name.contains('*')
                || new_name.contains('?')
                || new_name.contains('"')
                || new_name.contains('<')
                || new_name.contains('>')
                || new_name.contains('|');

            let lower = new_name.to_lowercase();
            let dup = !seen_lower.insert(lower);
            let changed = new_name != old_name;
            let conflict = invalid || dup;
            self.preview.push(RenamePreviewRow {
                old_name,
                new_name,
                changed,
                conflict,
            });
        }
    }

    pub fn has_conflicts(&self) -> bool {
        self.regex_error.is_some() || self.preview.iter().any(|r| r.conflict)
    }

    pub fn apply(&self) -> (usize, Option<String>) {
        if self.has_conflicts() {
            return (0, Some("Resolve rename conflicts first".to_string()));
        }
        let mut renamed = 0usize;
        let mut err_msg = None;
        for (path, row) in self.targets.iter().zip(self.preview.iter()) {
            if !row.changed {
                continue;
            }
            let Some(parent) = path.parent() else {
                continue;
            };
            let dest = parent.join(&row.new_name);
            if dest.exists() && !row.old_name.eq_ignore_ascii_case(&row.new_name) {
                err_msg = Some(format!("Target already exists: {}", row.new_name));
                continue;
            }
            match fs::rename(path, &dest) {
                Ok(()) => renamed += 1,
                Err(e) => err_msg = Some(e.to_string()),
            }
        }
        (renamed, err_msg)
    }
}
