//! Remembers the last selected class/teacher/room between runs.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::api::TargetKind;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedTarget {
    pub kind: TargetKind,
    pub id: String,
    pub label: String,
}

fn path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("filc-tui").join("config.json"))
}

pub fn load() -> Option<SavedTarget> {
    let text = fs::read_to_string(path()?).ok()?;
    serde_json::from_str(&text).ok()
}

/// Best effort: failing to save the selection is not worth interrupting the UI.
pub fn save(target: &SavedTarget) {
    let Some(path) = path() else { return };
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string_pretty(target) {
        let _ = fs::write(path, json);
    }
}
