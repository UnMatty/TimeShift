//! Конфиг приложения: `~/.timeshift/config.toml`.
//!
//! Секреты (ключ Obsidian) живут только в этом файле — в репозиторий не
//! попадают. Все поля имеют значения по умолчанию: свежая установка сразу
//! работает с таймером и парковкой; для чеклиста достаточно задать
//! `[vault] api_url` и `api_key`.
//!
//! Неизвестные секции игнорируются: в конфиге, оставшемся от версий до v0.4,
//! может лежать `[db]` (реплики журнала) — приложение его не читает.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub timer: TimerConfig,
    #[serde(default)]
    pub vault: VaultConfig,
    #[serde(default)]
    pub hotkeys: HotkeysConfig,
    #[serde(default)]
    pub app: AppConfig,
}

/// Длительности помидорки (PRD FR-1): классика 25/5/15, длинный после 4-х.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct TimerConfig {
    #[serde(default = "default_focus")]
    pub focus_min: i64,
    #[serde(default = "default_short")]
    pub short_break_min: i64,
    #[serde(default = "default_long")]
    pub long_break_min: i64,
    #[serde(default = "default_long_every")]
    pub long_every: u32,
    /// Порог разрыва между этапами для ретро-вопроса (PRD FR-4).
    #[serde(default = "default_gap")]
    pub gap_threshold_min: i64,
}

impl Default for TimerConfig {
    fn default() -> Self {
        Self {
            focus_min: default_focus(),
            short_break_min: default_short(),
            long_break_min: default_long(),
            long_every: default_long_every(),
            gap_threshold_min: default_gap(),
        }
    }
}

fn default_focus() -> i64 {
    25
}
fn default_short() -> i64 {
    5
}
fn default_long() -> i64 {
    15
}
fn default_long_every() -> u32 {
    4
}
fn default_gap() -> i64 {
    10
}

/// Доступ к хранилищу Obsidian через Local REST API.
///
/// Чеклист «☀️ Сегодня» — единственный источник правды о задачах дня, поэтому
/// без настроенного модуля чеклист недоступен (только для чтения из кэша),
/// а таймер и парковка работают как прежде.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultConfig {
    /// Тумблер модуля: false выключает жёстко, даже при наличии ключей.
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub api_url: Option<String>,
    /// Bearer-ключ плагина. Живёт в этом же файле; переезд в Keychain —
    /// отдельный шаг по решению владельца.
    #[serde(default)]
    pub api_key: Option<String>,
    /// Заметка дневного чеклиста (путь в хранилище).
    #[serde(default = "default_today_path")]
    pub today_path: String,
}

impl Default for VaultConfig {
    fn default() -> Self {
        // Derived Default дал бы enabled = false и выключил бы Obsidian
        // у всех после первого сохранения конфига.
        Self {
            enabled: true,
            api_url: None,
            api_key: None,
            today_path: default_today_path(),
        }
    }
}

impl VaultConfig {
    /// Модуль активен: включён и настроен.
    pub fn is_active(&self) -> bool {
        self.enabled && self.api_url.is_some() && self.api_key.is_some()
    }
}

fn default_true() -> bool {
    true
}

fn default_today_path() -> String {
    "☀️ Сегодня.md".into()
}

/// Глобальные хоткеи в формате Tauri (`CmdOrCtrl+Alt+Space`), v0.4.
/// Оба настраиваются на экране «Настройки».
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeysConfig {
    /// Открыть панель на чеклисте «☀️ Сегодня».
    #[serde(default = "default_hotkey_today")]
    pub today: String,
    /// Открыть парковку мыслей.
    #[serde(default = "default_hotkey_park")]
    pub park: String,
}

impl Default for HotkeysConfig {
    fn default() -> Self {
        Self {
            today: default_hotkey_today(),
            park: default_hotkey_park(),
        }
    }
}

// Комбинации через Alt: Cmd+Shift+Space и Cmd+Shift+P заняты в VS Code
// (подсказка параметров, палитра команд), Cmd+Shift+P — ещё и в Obsidian.
fn default_hotkey_today() -> String {
    "CmdOrCtrl+Alt+Space".into()
}
fn default_hotkey_park() -> String {
    "CmdOrCtrl+Alt+P".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub autostart: bool,
    /// Панель поверх остальных окон.
    #[serde(default = "default_true")]
    pub always_on_top: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            autostart: false,
            always_on_top: true,
        }
    }
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        dirs::home_dir().map(|h| h.join(".timeshift").join("config.toml"))
    }

    /// Читает конфиг; отсутствующий файл заменяется дефолтами (запись — через `save`).
    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        match std::fs::read_to_string(&path) {
            Ok(raw) => toml::from_str(&raw).unwrap_or_else(|e| {
                eprintln!(
                    "timeshift: не удалось разобрать {}: {e}; использую дефолты",
                    path.display()
                );
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path().ok_or("не найден домашний каталог")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let raw = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, raw).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_defaults_to_enabled_and_today_path() {
        let cfg = VaultConfig::default();
        assert!(cfg.enabled);
        assert!(!cfg.is_active(), "без ключей не активен");
        assert_eq!(cfg.today_path, "☀️ Сегодня.md");
    }

    #[test]
    fn vault_disabled_even_with_keys() {
        let cfg: VaultConfig = toml::from_str(
            r#"enabled = false
api_url = "https://127.0.0.1:27124"
api_key = "secret""#,
        )
        .expect("выключенный vault");
        assert!(!cfg.is_active());
    }

    #[test]
    fn vault_today_path_is_configurable() {
        let cfg: VaultConfig =
            toml::from_str(r#"today_path = "00 Inbox/черновик.md""#).expect("путь");
        assert_eq!(cfg.today_path, "00 Inbox/черновик.md");
        assert!(cfg.enabled, "остальные поля — дефолты");
    }

    #[test]
    fn hotkeys_and_window_have_defaults() {
        let cfg = Config::default();
        assert_eq!(cfg.hotkeys.today, "CmdOrCtrl+Alt+Space");
        assert_eq!(cfg.hotkeys.park, "CmdOrCtrl+Alt+P");
        assert!(cfg.app.always_on_top);
        assert!(!cfg.app.autostart);
    }

    #[test]
    fn hotkeys_roundtrip_through_toml() {
        let cfg: Config = toml::from_str(
            r#"[hotkeys]
today = "CmdOrCtrl+Shift+Space"
park = "CmdOrCtrl+Shift+P"

[app]
always_on_top = false
"#,
        )
        .expect("round-trip");
        assert_eq!(cfg.hotkeys.park, "CmdOrCtrl+Shift+P");
        assert_eq!(cfg.hotkeys.today, "CmdOrCtrl+Shift+Space");
        assert!(!cfg.app.always_on_top);
        // Частичный конфиг: отсутствующее поле получает дефолт.
        let partial: HotkeysConfig = toml::from_str(r#"park = "CmdOrCtrl+Shift+P""#).unwrap();
        assert_eq!(partial.today, "CmdOrCtrl+Alt+Space");
    }

    #[test]
    fn legacy_db_section_is_ignored() {
        // Конфиг версий до v0.4 с репликой Postgres читается, секция `[db]` не мешает.
        let cfg: Config = toml::from_str(
            r#"[db]
backend = "postgres"
url = "postgresql://timeshift@localhost:5432/timeshift"

[vault]
enabled = true
api_url = "https://127.0.0.1:27124"
api_key = "secret"
"#,
        )
        .expect("легаси-конфиг");
        assert!(cfg.vault.is_active());
        assert_eq!(cfg.timer.focus_min, 25);
    }
}
