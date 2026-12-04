//! Кэш последнего успешного чтения «☀️ Сегодня»: пока Obsidian закрыт,
//! чеклист показывается из него — только для чтения.

use std::path::PathBuf;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedToday {
    /// День, в который заметка была прочитана.
    pub day: NaiveDate,
    pub text: String,
}

fn cache_path() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".timeshift").join("cache").join("today.json"))
}

pub fn read() -> Option<CachedToday> {
    let path = cache_path()?;
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Запись кэша — лучшее усилие: каталог может быть недоступен, это не ошибка.
pub fn write(day: NaiveDate, text: &str) {
    let Some(path) = cache_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(raw) = serde_json::to_string(&CachedToday {
        day,
        text: text.to_string(),
    }) {
        let _ = std::fs::write(path, raw);
    }
}
