//! Слой Tauri-команд: валидация операции → события в WAL → fold →
//! снимок в UI. Один и тот же `run_op` используют и команды окна, и меню трея.

use std::sync::{Mutex, OnceLock};

use chrono::{Local, NaiveTime};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use uuid::Uuid;

use crate::config::{Config, TimerConfig};
use crate::timer::{OpError, PhaseView, SessionStatus, Snapshot, Timer};
use crate::vault::cache;
use crate::vault::client::{SearchHit, VaultClient, VaultError, rank_notes};
use crate::vault::today::{
    EditError, MARKERS, TodayDoc, TodayStatus, TodayView, compose_task_line, is_date, wiki_link_for,
};
use crate::wal::Wal;
use crate::wal::event::{WalRecord, *};

const VAULT_OFFLINE: &str = "Obsidian недоступен — проверьте, что он запущен";

/// Общее состояние приложения.
pub struct AppState {
    pub timer: Mutex<Timer>,
    pub wal: Mutex<Wal>,
    pub config: Mutex<Config>,
    /// Хендл иконки трея для обновления заголовка (ставится в setup).
    pub tray: OnceLock<tauri::tray::TrayIcon>,
    /// Правки «☀️ Сегодня» — по одной: чтение, изменение и запись не перебегают друг друга.
    pub vault_lock: tokio::sync::Mutex<()>,
    /// Хендлы пунктов меню трея (ставится в setup) — включаются по фазе таймера.
    pub tray_items: OnceLock<crate::TrayItems>,
    /// Какой хоткей не зарегистрировался (занят другим приложением или
    /// не распознан) — показывается на экране настроек.
    pub hotkey_error: Mutex<Option<String>>,
}

impl AppState {
    pub fn new(timer: Timer, wal: Wal, config: Config) -> Self {
        Self {
            timer: Mutex::new(timer),
            wal: Mutex::new(wal),
            config: Mutex::new(config),
            tray: OnceLock::new(),
            vault_lock: tokio::sync::Mutex::new(()),
            tray_items: OnceLock::new(),
            hotkey_error: Mutex::new(None),
        }
    }
}

/// Ошибка команды в UI: структурированная (нужен ответ на вопрос о разрыве)
/// или текстовая.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CmdError {
    /// Большой разрыв между этапами — UI должен спросить «где был?» (FR-4).
    GapNeeded {
        minutes: i64,
    },
    Message {
        text: String,
    },
}

impl CmdError {
    /// Текст ошибки для показа владельцу.
    pub fn message(self) -> String {
        match self {
            CmdError::GapNeeded { minutes } => format!("разрыв {minutes} мин — нужна причина"),
            CmdError::Message { text } => text,
        }
    }
}

impl From<OpError> for CmdError {
    fn from(e: OpError) -> Self {
        match e {
            OpError::NeedGap { minutes } => CmdError::GapNeeded { minutes },
            other => CmdError::Message {
                text: other.to_string(),
            },
        }
    }
}

/// Исполняет операцию: события → WAL → fold → снимок. Общая для окна и трея.
pub fn run_op<F>(app: &AppHandle, op: F) -> Result<Snapshot, CmdError>
where
    F: FnOnce(&Timer) -> Result<Vec<Event>, OpError>,
{
    let state = app.state::<AppState>();
    let events = op(&state.timer.lock().expect("таймер"))?;

    let mut records = Vec::with_capacity(events.len());
    {
        let mut wal = state.wal.lock().expect("журнал");
        for event in events {
            records.push(wal.append(event).map_err(|e| CmdError::Message {
                text: e.to_string(),
            })?);
        }
    }
    let snapshot = {
        let mut timer = state.timer.lock().expect("таймер");
        for record in &records {
            timer.fold(record);
        }
        timer.snapshot(Local::now())
    };

    notify_side_effects(app, &records);
    app.emit("tick", &snapshot).ok();
    update_tray(app, &snapshot);
    Ok(snapshot)
}

/// Уведомления, привязанные к событиям (PRD FR-27…29).
/// Публичная: тик вызывает её же для своих событий.
pub fn notify_side_effects(app: &AppHandle, records: &[WalRecord]) {
    for record in records {
        match &record.event {
            Event::SessionCompleted(e) => {
                let (planned, next_break) = {
                    let state = app.state::<AppState>();
                    let timer = state.timer.lock().expect("таймер");
                    let planned = timer
                        .sessions
                        .iter()
                        .find(|s| s.id == e.session_id)
                        .map(|s| s.planned_min)
                        .unwrap_or(25);
                    (planned, timer.proposed_break())
                };
                let break_hint = match next_break {
                    Some(p) if p.kind == BreakKind::Long => {
                        format!("длинный перерыв {} мин", p.duration_min)
                    }
                    Some(p) => format!("перерыв {} мин", p.duration_min),
                    None => "перерыв".into(),
                };
                notify(
                    app,
                    "🍅 Помидорка завершена",
                    &format!("Помидорка {planned} мин — готово. Пора на {break_hint}."),
                );
            }
            Event::BreakEvent(e)
                if e.action == BreakAction::Taken
                    && e.kind == BreakKind::Long
                    && e.spend_min.unwrap_or(0) == 0 =>
            {
                // Долгий перерыв заслуживает настойчивого напоминания
                // (запись «разрыв = отдых» со spend_min > 0 — не про отдых
                // у экрана; Some(0) — обычный перерыв с v0.3.3, None — легаси).
                notify(
                    app,
                    "☕ Длинный перерыв",
                    &format!("{} минут. Отойди от экрана.", e.duration_min),
                );
            }
            Event::DayClosed(e) => {
                notify(
                    app,
                    "🌙 День закрыт",
                    &format!(
                        "Банк отдыха сгорел: {} мин. Завтра — новый день.",
                        e.burned_min
                    ),
                );
            }
            _ => {}
        }
    }
}

/// Мягкое уведомление об окончании перерыва (FR-28) — из тика и end_break.
pub fn notify_break_over(app: &AppHandle) {
    notify(
        app,
        "Перерыв окончен",
        "Возвращаемся. Старт следующей помидорки — за тобой.",
    );
}

/// Напоминание о накопленном банке отдыха при старте фокуса (FR-29).
pub fn maybe_notify_bank(app: &AppHandle) {
    let state = app.state::<AppState>();
    let bank = state.timer.lock().expect("таймер").bank_min();
    if bank >= 15 {
        notify(
            app,
            &format!("У тебя в банке отдыха лежит {bank} минут"),
            "Нерастраченный отдых — потрать его на перерыве.",
        );
    }
}

pub(crate) fn notify(app: &AppHandle, title: &str, body: &str) {
    use tauri_plugin_notification::NotificationExt;
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .ok();
}

/// Обновляет заголовок иконки в меню-баре и включает в меню только действия,
/// уместные в текущей фазе таймера.
pub fn update_tray(app: &AppHandle, snap: &Snapshot) {
    let state = app.state::<AppState>();
    let Some(tray) = state.tray.get() else { return };
    let title = match &snap.phase {
        PhaseView::Idle => "◦".into(),
        PhaseView::Focus {
            planned_min,
            elapsed_secs,
            paused,
            ..
        } => {
            let remaining = (planned_min * 60 - elapsed_secs).max(0);
            let mark = if *paused { "⏸" } else { "🍅" };
            format!("{mark} {}:{:02}", remaining / 60, remaining % 60)
        }
        PhaseView::Break {
            break_kind,
            remaining_secs,
            ..
        } => {
            let mark = match break_kind {
                BreakKind::Long => "☕",
                BreakKind::Bank => "🛌",
                BreakKind::Short => "💬",
            };
            format!("{mark} {}:{:02}", remaining_secs / 60, remaining_secs % 60)
        }
    };
    tray.set_title(Some(title.as_str())).ok();

    let Some(items) = state.tray_items.get() else {
        return;
    };
    let idle = matches!(snap.phase, PhaseView::Idle);
    let focus = matches!(snap.phase, PhaseView::Focus { .. });
    let paused = matches!(snap.phase, PhaseView::Focus { paused: true, .. });
    let break_running = matches!(snap.phase, PhaseView::Break { .. });
    let _ = items.start.set_enabled(idle);
    let _ = items.pause.set_enabled(focus && !paused);
    let _ = items.resume.set_enabled(paused);
    let _ = items.complete.set_enabled(focus);
    let _ = items.void_item.set_enabled(focus);
    let _ = items.start_break.set_enabled(idle);
    let _ = items.bank_break.set_enabled(idle && snap.bank_min > 0);
    let _ = items.end_break.set_enabled(break_running);
    let _ = items
        .skip
        .set_enabled(idle && snap.proposed_break.is_some());
    let _ = items.close_day.set_enabled(idle && !snap.day_closed);
}

// ---------------------------------------------------------------------------
// Команды
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_snapshot(app: AppHandle) -> Snapshot {
    let state = app.state::<AppState>();
    state.timer.lock().expect("таймер").snapshot(Local::now())
}

/// `task_line` — точная строка задачи в «☀️ Сегодня», если помидорка идёт
/// по задаче чеклиста (v0.4); `label` — подпись (для задачи — короткий заголовок).
#[tauri::command]
pub fn start_focus(
    app: AppHandle,
    label: Option<String>,
    gap_reason: Option<String>,
    gap_as_rest: bool,
    category: Option<Category>,
    task_line: Option<String>,
) -> Result<Snapshot, CmdError> {
    let snap = run_op(&app, |t| {
        t.op_start_focus(
            Local::now(),
            label,
            task_line,
            gap_reason,
            gap_as_rest,
            category,
        )
    })?;
    maybe_notify_bank(&app);
    Ok(snap)
}

#[tauri::command]
pub fn pause_focus(app: AppHandle) -> Result<Snapshot, CmdError> {
    run_op(&app, |t| t.op_pause_focus())
}

#[tauri::command]
pub fn resume_focus(app: AppHandle, reason: PauseReason) -> Result<Snapshot, CmdError> {
    run_op(&app, |t| t.op_resume_focus(reason))
}

#[tauri::command]
pub fn complete_focus(app: AppHandle) -> Result<Snapshot, CmdError> {
    run_op(&app, |t| t.op_complete_focus(Local::now()))
}

#[tauri::command]
pub fn void_session(app: AppHandle, reason: Option<String>) -> Result<Snapshot, CmdError> {
    run_op(&app, |t| t.op_void_focus(reason))
}

#[tauri::command]
pub fn start_break(
    app: AppHandle,
    gap_reason: Option<String>,
    gap_as_rest: bool,
) -> Result<Snapshot, CmdError> {
    run_op(&app, |t| {
        t.op_start_break(Local::now(), gap_reason, gap_as_rest)
    })
}

/// «Отдохнуть весь накопленный банк» (v0.1.1).
#[tauri::command]
pub fn start_bank_break(
    app: AppHandle,
    gap_reason: Option<String>,
    gap_as_rest: bool,
) -> Result<Snapshot, CmdError> {
    run_op(&app, |t| {
        t.op_start_bank_break(Local::now(), gap_reason, gap_as_rest)
    })
}

#[tauri::command]
pub fn skip_break(app: AppHandle, action: BreakAction) -> Result<Snapshot, CmdError> {
    run_op(&app, |t| t.op_skip_break(action))
}

#[tauri::command]
pub fn end_break(app: AppHandle) -> Result<Snapshot, CmdError> {
    {
        let state = app.state::<AppState>();
        let mut timer = state.timer.lock().expect("таймер");
        timer.op_end_break(Local::now()).map_err(CmdError::from)?;
    }
    notify_break_over(&app);
    let snap = get_snapshot(app.clone());
    app.emit("tick", &snap).ok();
    update_tray(&app, &snap);
    Ok(snap)
}

#[tauri::command]
pub fn park_thought(app: AppHandle, text: String) -> Result<Snapshot, CmdError> {
    run_op(&app, |t| t.op_park_thought(text))
}

#[tauri::command]
pub fn resolve_thought(
    app: AppHandle,
    thought_id: Uuid,
    resolution: ThoughtResolution,
) -> Result<Snapshot, CmdError> {
    run_op(&app, |t| t.op_resolve_thought(thought_id, resolution))
}

/// Заметка «что сделано» и исход записи результата в «☀️ Сегодня».
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct NoteOutcome {
    pub snap: Snapshot,
    /// Почему результат не попал под задачу — заметка всё равно сохранена у помидорки.
    pub notice: Option<String>,
}

/// Заметка помидорки. Если помидорка шла по задаче чеклиста, текст дописывается
/// результатом под задачу в «☀️ Сегодня»; повторное сохранение заменяет прежние
/// строки этой сессии.
#[tauri::command]
pub async fn set_note(
    app: AppHandle,
    session_id: Uuid,
    note: String,
) -> Result<NoteOutcome, CmdError> {
    // Что было у сессии до правки: задача и прежний текст — по нему в заметке
    // находятся строки прошлой записи.
    let (task_line, old_note) = {
        let state = app.state::<AppState>();
        let timer = state.timer.lock().expect("таймер");
        timer
            .sessions
            .iter()
            .find(|s| s.id == session_id)
            .map(|s| (s.task_line.clone(), s.note.clone()))
            .ok_or(OpError::UnknownSession)?
    };
    let snap = run_op(&app, |t| t.op_set_note(session_id, note.clone()))?;
    let Some(line) = task_line else {
        return Ok(NoteOutcome { snap, notice: None });
    };
    let old: Vec<String> = old_note
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect();
    let notice = match edit_today(&app, move |doc| doc.replace_results(&line, &old, &note)).await {
        Ok(_) => None,
        Err(TodayEditError::Edit(EditError::LineNotFound)) => {
            Some("Задачи уже нет в «☀️ Сегодня» — заметка сохранена у помидорки".into())
        }
        Err(other) => Some(format!(
            "Результат не записан в «☀️ Сегодня» ({}) — заметка сохранена у помидорки",
            CmdError::from(other).message()
        )),
    };
    Ok(NoteOutcome { snap, notice })
}

#[tauri::command]
pub fn set_category(
    app: AppHandle,
    session_id: Uuid,
    category: Category,
) -> Result<Snapshot, CmdError> {
    run_op(&app, |t| t.op_set_category(session_id, category))
}

/// Ручная до-логировка: время передаётся как «ЧЧ:ММ» сегодняшнего дня.
#[tauri::command]
pub fn add_manual_session(
    app: AppHandle,
    started_at: String,
    minutes: i64,
    label: Option<String>,
    note: Option<String>,
    category: Option<Category>,
) -> Result<Snapshot, CmdError> {
    use chrono::TimeZone as _;
    let time = NaiveTime::parse_from_str(&started_at, "%H:%M").map_err(|_| CmdError::Message {
        text: "время в формате ЧЧ:ММ".into(),
    })?;
    let naive = Local::now().date_naive().and_time(time);
    let start = Local
        .from_local_datetime(&naive)
        .single()
        .ok_or_else(|| CmdError::Message {
            text: "некорректное локальное время".into(),
        })?;
    run_op(&app, |t| {
        t.op_add_manual_session(start, minutes, label, note, category)
    })
}

#[tauri::command]
pub fn close_day(app: AppHandle) -> Result<Snapshot, CmdError> {
    run_op(&app, |t| t.op_close_day())
}

// ---------------------------------------------------------------------------
// Чеклист «☀️ Сегодня» (v0.4): заметка — единственный источник правды о задачах.
// Каждая правка — свежее чтение → изменение → запись под одним замком.
// ---------------------------------------------------------------------------

impl From<VaultError> for CmdError {
    fn from(e: VaultError) -> Self {
        let text = match &e {
            VaultError::Transport(_) => VAULT_OFFLINE.into(),
            other => other.to_string(),
        };
        CmdError::Message { text }
    }
}

/// Ошибка правки чеклиста: `Edit` значит «заметка изменилась, действие отменено»,
/// остальное — хранилище недоступно или не настроено.
enum TodayEditError {
    Vault(VaultError),
    Edit(EditError),
    Inactive,
    NoPath,
}

impl From<TodayEditError> for CmdError {
    fn from(e: TodayEditError) -> Self {
        let text = match e {
            TodayEditError::Vault(VaultError::Transport(_)) => VAULT_OFFLINE.into(),
            TodayEditError::Vault(other) => other.to_string(),
            TodayEditError::Edit(e) => e.to_string(),
            TodayEditError::Inactive => "модуль Obsidian выключен в настройках".into(),
            TodayEditError::NoPath => "не задан путь заметки чеклиста в настройках".into(),
        };
        CmdError::Message { text }
    }
}

fn vault_is_active(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    state.config.lock().expect("конфиг").vault.is_active()
}

/// Клиент хранилища из текущего конфига. Модуль выключен или не настроен —
/// внятная ошибка.
pub fn vault_client(app: &AppHandle) -> Result<VaultClient, CmdError> {
    let state = app.state::<AppState>();
    let cfg = state.config.lock().expect("конфиг");
    if !cfg.vault.enabled {
        return Err(CmdError::Message {
            text: "модуль Obsidian выключен в настройках".into(),
        });
    }
    let url = cfg
        .vault
        .api_url
        .as_deref()
        .ok_or_else(|| CmdError::Message {
            text: "хранилище не настроено: нет api_url в ~/.timeshift/config.toml".into(),
        })?;
    let key = cfg
        .vault
        .api_key
        .as_deref()
        .ok_or_else(|| CmdError::Message {
            text: "хранилище не настроено: нет api_key в ~/.timeshift/config.toml".into(),
        })?;
    VaultClient::new(url, key).map_err(|e| CmdError::Message { text: e })
}

fn today_path(app: &AppHandle) -> Result<String, TodayEditError> {
    let state = app.state::<AppState>();
    let path = state
        .config
        .lock()
        .expect("конфиг")
        .vault
        .today_path
        .trim()
        .to_string();
    if path.is_empty() {
        Err(TodayEditError::NoPath)
    } else {
        Ok(path)
    }
}

/// Свежее чтение заметки; пока Obsidian закрыт — последний успешный снимок
/// из кэша, только для чтения.
async fn load_today(app: &AppHandle) -> Result<TodayView, CmdError> {
    if !vault_is_active(app) {
        let day = Local::now().date_naive();
        return Ok(TodayDoc::parse("").view(TodayStatus::NotConfigured, day));
    }
    let client = vault_client(app)?;
    let path = today_path(app)?;
    let state = app.state::<AppState>();
    let _guard = state.vault_lock.lock().await;
    let view = match client.read_note(&path).await {
        Ok(text) => {
            let day = Local::now().date_naive();
            cache::write(day, &text);
            TodayDoc::parse(&text).view(TodayStatus::Online, day)
        }
        Err(VaultError::Transport(_)) => match cache::read() {
            Some(cached) => TodayDoc::parse(&cached.text).view(TodayStatus::Cached, cached.day),
            None => {
                return Err(CmdError::Message {
                    text: VAULT_OFFLINE.into(),
                });
            }
        },
        Err(other) => return Err(other.into()),
    };
    Ok(view)
}

/// Прочитать → изменить → записать; возвращает результат правки и снимок уже
/// записанной заметки.
async fn edit_today<F, T>(app: &AppHandle, edit: F) -> Result<(TodayView, T), TodayEditError>
where
    F: FnOnce(&mut TodayDoc) -> Result<T, EditError>,
{
    if !vault_is_active(app) {
        return Err(TodayEditError::Inactive);
    }
    let client = vault_client(app).map_err(|_| TodayEditError::Inactive)?;
    let path = today_path(app)?;
    let state = app.state::<AppState>();
    let _guard = state.vault_lock.lock().await;
    // Свежее чтение обязательно: заметку мог переписать Obsidian или агент.
    let raw = client
        .read_note(&path)
        .await
        .map_err(TodayEditError::Vault)?;
    let mut doc = TodayDoc::parse(&raw);
    let edited = edit(&mut doc).map_err(TodayEditError::Edit)?;
    client
        .write_note(&path, &doc.text())
        .await
        .map_err(TodayEditError::Vault)?;
    let day = Local::now().date_naive();
    cache::write(day, &doc.text());
    Ok((doc.view(TodayStatus::Online, day), edited))
}

/// Текст в одну строку: для поля результата и строки задачи.
fn single_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Маркер задачи из интерфейса: в конвенции только ⏫ ▲ ⚡ 🌱 ⏬, чужое не пишем.
fn task_marker(marker: Option<String>) -> Option<char> {
    let marker = marker?;
    let mut chars = marker.trim().chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if MARKERS.contains(&c) => Some(c),
        _ => None,
    }
}

#[tauri::command]
pub async fn today_load(app: AppHandle) -> Result<TodayView, CmdError> {
    load_today(&app).await
}

/// Галочка: `done` — целевое состояние, а не «переключить».
#[tauri::command]
pub async fn today_toggle(
    app: AppHandle,
    task_line: String,
    done: bool,
) -> Result<TodayView, CmdError> {
    edit_today(&app, move |doc| doc.set_done(&task_line, done))
        .await
        .map(|(view, _)| view)
        .map_err(CmdError::from)
}

#[tauri::command]
pub async fn today_add_result(
    app: AppHandle,
    task_line: String,
    text: String,
) -> Result<TodayView, CmdError> {
    let text = single_line(&text);
    if text.is_empty() {
        return Err(CmdError::Message {
            text: "пустой результат".into(),
        });
    }
    edit_today(&app, move |doc| doc.add_result(&task_line, &text))
        .await
        .map(|(view, _)| view)
        .map_err(CmdError::from)
}

/// Пустой текст удаляет подстроку результата.
#[tauri::command]
pub async fn today_edit_result(
    app: AppHandle,
    old_line: String,
    text: String,
) -> Result<TodayView, CmdError> {
    let text = single_line(&text);
    edit_today(&app, move |doc| doc.edit_result(&old_line, &text))
        .await
        .map(|(view, _)| view)
        .map_err(CmdError::from)
}

/// Строку задачи по конвенции собирает приложение: `- [ ] {маркер }текст[[связь]] (до ГГГГ-ММ-ДД)`.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn today_add_task(
    app: AppHandle,
    section: String,
    marker: Option<String>,
    text: String,
    link: Option<String>,
    due: Option<String>,
) -> Result<TodayView, CmdError> {
    let text = single_line(&text);
    if text.is_empty() {
        return Err(CmdError::Message {
            text: "пустая задача".into(),
        });
    }
    let due = due.map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
    if let Some(d) = due.as_deref()
        && !is_date(d)
    {
        return Err(CmdError::Message {
            text: format!("срок в формате ГГГГ-ММ-ДД, получено «{d}»"),
        });
    }
    let marker = task_marker(marker).map(String::from);
    let link = link.map(|l| wiki_link_for(&l));
    let line = compose_task_line(marker.as_deref(), &text, link.as_deref(), due.as_deref());
    edit_today(&app, move |doc| doc.add_task(&section, &line))
        .await
        .map(|(view, _)| view)
        .map_err(CmdError::from)
}

/// Правка задачи: маркер и текст при прежней галочке. Помидорки, шедшие по
/// старой строке, перецепляются на новую.
#[tauri::command]
pub async fn today_edit_task(
    app: AppHandle,
    task_line: String,
    marker: Option<String>,
    text: String,
) -> Result<TodayView, CmdError> {
    let text = single_line(&text);
    if text.is_empty() {
        return Err(CmdError::Message {
            text: "пустая задача".into(),
        });
    }
    let marker = task_marker(marker);
    let old_line = task_line.clone();
    let (view, new_line) = edit_today(&app, move |doc| doc.edit_task(&task_line, marker, &text))
        .await
        .map_err(CmdError::from)?;
    // Заметка уже записана — сбой журнала правку не отменяет: без события
    // помидорки просто остались бы на старой строке.
    run_op(&app, |t| Ok(t.op_rename_task_line(&old_line, &new_line))).ok();
    Ok(view)
}

/// Удаление задачи вместе с её подстроками. По задаче не должна идти
/// помидорка: её отсчёт и заметка остались бы без строки в заметке.
#[tauri::command]
pub async fn today_remove_task(app: AppHandle, task_line: String) -> Result<TodayView, CmdError> {
    let busy = {
        let state = app.state::<AppState>();
        let timer = state.timer.lock().expect("таймер");
        timer.sessions.iter().any(|s| {
            s.status == SessionStatus::Running && s.task_line.as_deref() == Some(task_line.as_str())
        })
    };
    if busy {
        return Err(CmdError::Message {
            text: "по задаче идёт помидорка — сначала завершите или отмените её".into(),
        });
    }
    edit_today(&app, move |doc| doc.remove_task(&task_line))
        .await
        .map(|(view, _)| view)
        .map_err(CmdError::from)
}

/// Варианты для поля «связь»: встроенный поиск Obsidian, ранжированный по имени заметки.
#[tauri::command]
pub async fn vault_search(app: AppHandle, query: String) -> Result<Vec<SearchHit>, CmdError> {
    let query = query.trim().to_string();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let client = vault_client(&app)?;
    let files = client.search(&query, 20).await?;
    Ok(rank_notes(files, &query))
}

// ---------------------------------------------------------------------------
// Настройки
// ---------------------------------------------------------------------------

/// Настройки для UI. Ключи живут в config.toml; в UI отдаются, чтобы поле
/// можно было отредактировать (ключ Obsidian — ввод закрытый).
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct SettingsDto {
    pub timer: TimerConfig,
    pub autostart: bool,
    pub always_on_top: bool,
    pub hotkey_today: String,
    pub hotkey_park: String,
    /// Какой хоткей не зарегистрировался (занят другим приложением или не распознан).
    pub hotkey_error: Option<String>,
    pub vault_enabled: bool,
    pub vault_api_url: Option<String>,
    pub vault_api_key: Option<String>,
    pub vault_today_path: String,
    pub vault_active: bool,
}

pub fn settings_dto(app: &AppHandle) -> SettingsDto {
    let state = app.state::<AppState>();
    let config = state.config.lock().expect("конфиг");
    SettingsDto {
        timer: config.timer,
        autostart: config.app.autostart,
        always_on_top: config.app.always_on_top,
        hotkey_today: config.hotkeys.today.clone(),
        hotkey_park: config.hotkeys.park.clone(),
        hotkey_error: state.hotkey_error.lock().expect("ошибка хоткея").clone(),
        vault_enabled: config.vault.enabled,
        vault_api_url: config.vault.api_url.clone(),
        vault_api_key: config.vault.api_key.clone(),
        vault_today_path: config.vault.today_path.clone(),
        vault_active: config.vault.is_active(),
    }
}

#[tauri::command]
pub fn get_settings(app: AppHandle) -> SettingsDto {
    settings_dto(&app)
}

fn apply_always_on_top(app: &AppHandle, on: bool) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_always_on_top(on);
    }
}

/// Кнопка 📌 в шапке панели: «поверх остальных окон» сразу и в конфиг.
#[tauri::command]
pub fn set_always_on_top(app: AppHandle, on: bool) -> Result<SettingsDto, CmdError> {
    {
        let state = app.state::<AppState>();
        let mut config = state.config.lock().expect("конфиг");
        config.app.always_on_top = on;
        config.save().map_err(|e| CmdError::Message {
            text: format!("не удалось сохранить конфиг: {e}"),
        })?;
    }
    apply_always_on_top(&app, on);
    Ok(settings_dto(&app))
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn save_settings(
    app: AppHandle,
    focus_min: i64,
    short_break_min: i64,
    long_break_min: i64,
    long_every: u32,
    gap_threshold_min: i64,
    autostart: bool,
    always_on_top: bool,
    hotkey_today: String,
    hotkey_park: String,
    vault_enabled: bool,
    vault_api_url: Option<String>,
    vault_api_key: Option<String>,
    vault_today_path: String,
) -> Result<SettingsDto, CmdError> {
    let state = app.state::<AppState>();
    {
        let mut config = state.config.lock().expect("конфиг");
        config.timer = TimerConfig {
            focus_min: focus_min.max(1),
            short_break_min: short_break_min.max(1),
            long_break_min: long_break_min.max(1),
            long_every: long_every.max(2),
            gap_threshold_min: gap_threshold_min.max(1),
        };
        config.app.autostart = autostart;
        config.app.always_on_top = always_on_top;
        // Пустая строка в поле = дефолтная комбинация.
        config.hotkeys.today = if hotkey_today.trim().is_empty() {
            crate::config::HotkeysConfig::default().today
        } else {
            hotkey_today.trim().to_string()
        };
        config.hotkeys.park = if hotkey_park.trim().is_empty() {
            crate::config::HotkeysConfig::default().park
        } else {
            hotkey_park.trim().to_string()
        };
        // Obsidian: пустая строка в поле = очистить значение.
        config.vault.enabled = vault_enabled;
        config.vault.api_url = vault_api_url.filter(|s| !s.trim().is_empty());
        config.vault.api_key = vault_api_key.filter(|s| !s.trim().is_empty());
        config.vault.today_path = if vault_today_path.trim().is_empty() {
            "☀️ Сегодня.md".into()
        } else {
            vault_today_path.trim().to_string()
        };
        config.save().map_err(|e| CmdError::Message {
            text: format!("не удалось сохранить конфиг: {e}"),
        })?;
        state.timer.lock().expect("таймер").cfg = config.timer;
    }
    let hotkey_error = crate::register_hotkeys(&app, &state.config.lock().expect("конфиг").hotkeys);
    *state.hotkey_error.lock().expect("ошибка хоткея") = hotkey_error;
    apply_always_on_top(&app, always_on_top);

    #[cfg(target_os = "macos")]
    {
        use tauri_plugin_autostart::ManagerExt as _;
        if autostart {
            app.autolaunch().enable().ok();
        } else {
            app.autolaunch().disable().ok();
        }
    }

    Ok(settings_dto(&app))
}
