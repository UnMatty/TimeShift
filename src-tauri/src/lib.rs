//! TimeShift — точка сборки: плагины, трей, хоткеи, тик-цикл. Поведение
//! «резидент»: закрытие окна прячет его, выход — из меню трея.

pub mod commands;
pub mod config;
pub mod timer;
pub mod vault;
pub mod wal;

use std::str::FromStr;
use std::time::Duration;

use chrono::Local;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent, Wry};
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_plugin_window_state::{AppHandleExt, StateFlags};

use commands::AppState;
use config::{Config, HotkeysConfig};
use timer::Timer;
use wal::Wal;
use wal::event::{BreakAction, PauseReason};

/// Хендлы пунктов меню трея — `commands::update_tray` включает их по фазе таймера.
pub struct TrayItems {
    pub start: MenuItem<Wry>,
    pub pause: MenuItem<Wry>,
    pub resume: MenuItem<Wry>,
    pub complete: MenuItem<Wry>,
    pub void_item: MenuItem<Wry>,
    pub start_break: MenuItem<Wry>,
    pub bank_break: MenuItem<Wry>,
    pub end_break: MenuItem<Wry>,
    pub skip: Submenu<Wry>,
    pub close_day: MenuItem<Wry>,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let config = Config::load();

    // Восстановление состояния дня из журнала: убийство процесса не теряет время.
    let mut timer = Timer::new(config.timer);
    let mut wal = Wal::open_default().expect("каталог журнала ~/.timeshift/wal");
    // Реилей прокатывает дни журнала (v0.3.1): без этого дневные данные
    // последнего дня журнала при перезапуске складывались в «сегодняшнее»
    // состояние — сессии показывали прошлый день.
    timer.begin_replay();
    match wal::read_all(wal.dir()) {
        Ok(playback) => {
            if playback.skipped_lines > 0 || playback.skipped_files > 0 {
                eprintln!(
                    "timeshift: в журнале пропущено строк: {} (оборванные записи или типы событий прежних версий), посторонних файлов: {}",
                    playback.skipped_lines, playback.skipped_files
                );
            }
            for record in &playback.events {
                timer.fold_replay(record);
            }
            println!(
                "timeshift: журнал проигран, событий: {}",
                playback.events.len()
            );
        }
        Err(e) => eprintln!("timeshift: журнал не прочитан ({e}); старт с пустого состояния"),
    }
    // После реилея таймер стоит на последнем дне журнала: если он старше
    // сегодняшнего — открываем новый день тем же путём, что и полночный тик
    // (незафиксированный банк сгорает событием). Рестарт в тот же день
    // и пустой журнал — пустые операции.
    for event in timer.tick_day_rollover(Local::now()) {
        if let Ok(record) = wal.append(event) {
            timer.fold(&record);
        }
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    let (today, park) = configured_hotkeys(app);
                    if Some(shortcut) == today.as_ref() {
                        show_tab(app, "today");
                    } else if Some(shortcut) == park.as_ref() {
                        show_tab(app, "parking");
                    }
                })
                .build(),
        )
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(window_state_flags())
                .build(),
        )
        .manage(AppState::new(timer, wal, config))
        .invoke_handler(tauri::generate_handler![
            commands::get_snapshot,
            commands::start_focus,
            commands::pause_focus,
            commands::resume_focus,
            commands::complete_focus,
            commands::void_session,
            commands::start_break,
            commands::start_bank_break,
            commands::skip_break,
            commands::end_break,
            commands::park_thought,
            commands::resolve_thought,
            commands::set_note,
            commands::set_category,
            commands::add_manual_session,
            commands::close_day,
            commands::today_load,
            commands::today_toggle,
            commands::today_add_result,
            commands::today_edit_result,
            commands::today_add_task,
            commands::today_edit_task,
            commands::today_remove_task,
            commands::vault_search,
            commands::get_settings,
            commands::save_settings,
            commands::set_always_on_top,
        ])
        .on_window_event(|window, event| {
            // Крестик прячет окно — приложение продолжает жить в меню-баре.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                // Позицию и размер — сразу на диск: плагин сам пишет файл только
                // при выходе приложения, а панель обычно именно прячут крестиком.
                let _ = window.app_handle().save_window_state(window_state_flags());
                window.hide().ok();
            }
        })
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            build_tray(app.handle())?;

            // Хоткеи и «поверх остальных» — из конфига; ошибка регистрации
            // (комбинация занята) видна на экране настроек, приложение работает.
            let state = app.state::<AppState>();
            let (hotkeys, always_on_top, autostart) = {
                let cfg = state.config.lock().expect("конфиг");
                (
                    cfg.hotkeys.clone(),
                    cfg.app.always_on_top,
                    cfg.app.autostart,
                )
            };
            let error = register_hotkeys(app.handle(), &hotkeys);
            if let Some(e) = &error {
                eprintln!("timeshift: хоткей не зарегистрирован: {e}");
            }
            *state.hotkey_error.lock().expect("ошибка хоткея") = error;
            if !always_on_top && let Some(window) = app.get_webview_window("main") {
                window.set_always_on_top(false).ok();
            }

            // Тик: автозавершение этапов, полночь, трей, события в UI.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move { tick_loop(handle).await });

            // Восстановить автозапуск из конфига.
            if autostart {
                use tauri_plugin_autostart::ManagerExt as _;
                app.autolaunch().enable().ok();
            }

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("ошибка запуска TimeShift");
}

/// Что помним об окне между запусками: позицию, размер, разворот и рамку.
/// Видимость не восстанавливаем: панель либо открыта, либо спрятана в трей.
fn window_state_flags() -> StateFlags {
    StateFlags::POSITION | StateFlags::SIZE | StateFlags::MAXIMIZED | StateFlags::DECORATIONS
}

/// Оба хоткея из конфига в разобранном виде; нераспознанная комбинация — None
/// (ошибка регистрации уже показана в настройках, здесь просто не срабатывает).
fn configured_hotkeys(app: &AppHandle) -> (Option<Shortcut>, Option<Shortcut>) {
    let state = app.state::<AppState>();
    let cfg = state.config.lock().expect("конфиг");
    (
        Shortcut::from_str(&cfg.hotkeys.today).ok(),
        Shortcut::from_str(&cfg.hotkeys.park).ok(),
    )
}

/// Регистрирует оба хоткея из конфига (прежние снимаются). Возвращает текст
/// первой ошибки — комбинация занята другим приложением или не распознана.
pub fn register_hotkeys(app: &AppHandle, cfg: &HotkeysConfig) -> Option<String> {
    let manager = app.global_shortcut();
    let _ = manager.unregister_all();
    let mut first_error = None;
    for spec in [&cfg.today, &cfg.park] {
        let outcome = Shortcut::from_str(spec)
            .map_err(|e| e.to_string())
            .and_then(|sc| manager.register(sc).map_err(|e| e.to_string()));
        if let Err(e) = outcome {
            first_error.get_or_insert_with(|| format!("«{spec}» — {e}"));
        }
    }
    first_error
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let item = |id: &str, text: &str| -> tauri::Result<MenuItem<tauri::Wry>> {
        MenuItem::with_id(app, id, text, true, None::<&str>)
    };

    let open_today = item("open_today", "☀️ Сегодня")?;
    let start = item("start_focus", "🍅 Начать помидорку")?;
    let pause = item("pause", "⏸ Пауза")?;
    let resume = item("resume", "▶️ Продолжить")?;
    let complete = item("complete", "✅ Завершить помидорку")?;
    let void_item = item("void", "✕ Отменить помидорку")?;
    let start_break = item("start_break", "☕ Старт перерыва")?;
    let bank_break = item("bank_break", "🛌 Перерыв на весь банк")?;
    let end_break = item("end_break", "⏹ Закончить перерыв")?;
    // Три варианта скипа — под одним подменю, чтобы не загромождать меню.
    let skip_short = item("skip_short", "в банк (короткий)")?;
    let skip_long = item("skip_long", "в банк (длинный)")?;
    let skip_plain = item("skip_plain", "просто пропустить")?;
    let skip = Submenu::with_items(
        app,
        "⏭ Не отдыхать",
        true,
        &[&skip_short, &skip_long, &skip_plain],
    )?;
    let park = item("park", "💭 Мысль на парковку")?;
    let close_day = item("close_day", "🌙 Закончить день")?;
    let quit = item("quit", "Выход")?;

    let menu = Menu::with_items(
        app,
        &[
            &open_today,
            &PredefinedMenuItem::separator(app)?,
            &start,
            &pause,
            &resume,
            &complete,
            &void_item,
            &PredefinedMenuItem::separator(app)?,
            &start_break,
            &bank_break,
            &end_break,
            &skip,
            &PredefinedMenuItem::separator(app)?,
            &park,
            &close_day,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;

    let tray = TrayIconBuilder::with_id("main-tray")
        .icon(
            app.default_window_icon()
                .expect("иконка приложения")
                .clone(),
        )
        .menu(&menu)
        // Левый клик открывает панель, меню — по правому.
        .show_menu_on_left_click(false)
        .title("◦")
        .on_menu_event(|app, event| on_tray_event(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_tab(tray.app_handle(), "today");
            }
        })
        .build(app)?;
    let _ = app.state::<AppState>().tray.set(tray);
    let _ = app.state::<AppState>().tray_items.set(TrayItems {
        start,
        pause,
        resume,
        complete,
        void_item,
        start_break,
        bank_break,
        end_break,
        skip,
        close_day,
    });
    Ok(())
}

/// Обработка пунктов меню трея — те же операции, что и команды окна.
fn on_tray_event(app: &AppHandle, id: &str) {
    match id {
        "open_today" => show_tab(app, "today"),
        "start_focus" => {
            commands::start_focus(app.clone(), None, None, false, None, None).ok();
        }
        "pause" => {
            commands::pause_focus(app.clone()).ok();
        }
        "resume" => {
            // Из трея продолжаем с нейтральной причиной — уточнить можно в окне.
            commands::resume_focus(app.clone(), PauseReason::Internal).ok();
        }
        "complete" => {
            commands::complete_focus(app.clone()).ok();
        }
        "void" => {
            commands::void_session(app.clone(), Some("аннулировано из трея".into())).ok();
        }
        "start_break" => {
            commands::start_break(app.clone(), None, false).ok();
        }
        "bank_break" => {
            commands::start_bank_break(app.clone(), None, false).ok();
        }
        "end_break" => {
            commands::end_break(app.clone()).ok();
        }
        "skip_short" => {
            commands::skip_break(app.clone(), BreakAction::SkipToShort).ok();
        }
        "skip_long" => {
            commands::skip_break(app.clone(), BreakAction::SkipToLong).ok();
        }
        "skip_plain" => {
            commands::skip_break(app.clone(), BreakAction::SkipPlain).ok();
        }
        "park" => show_tab(app, "parking"),
        "close_day" => {
            commands::close_day(app.clone()).ok();
        }
        "quit" => {
            app.exit(0);
        }
        _ => {}
    }
}

/// Показать панель на нужной вкладке (`today` | `parking`) — событие ловит UI.
fn show_tab(app: &AppHandle, tab: &str) {
    show_main(app);
    app.emit("show-tab", tab).ok();
}

fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        window.show().ok();
        window.set_focus().ok();
    }
}

/// Секундный цикл: автозавершение этапов, смена суток, трей, события в UI.
async fn tick_loop(app: AppHandle) {
    let mut prev_break_running = false;
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let now = Local::now();

        let events = {
            let state = app.state::<AppState>();
            let mut timer = state.timer.lock().expect("таймер");
            let mut events = timer.tick(now);
            events.extend(timer.tick_day_rollover(now));
            events
        };
        if !events.is_empty() {
            let state = app.state::<AppState>();
            let mut records = Vec::with_capacity(events.len());
            {
                let mut wal = state.wal.lock().expect("журнал");
                for event in events {
                    if let Ok(record) = wal.append(event) {
                        records.push(record);
                    }
                }
            }
            {
                let mut timer = state.timer.lock().expect("таймер");
                for record in &records {
                    timer.fold(record);
                }
            }
            commands::notify_side_effects(&app, &records);
        }

        let snap = {
            let state = app.state::<AppState>();
            state.timer.lock().expect("таймер").snapshot(now)
        };

        // Окончание перерыва по тику — мягкое уведомление (FR-28).
        let break_running = matches!(snap.phase, timer::PhaseView::Break { .. });
        if prev_break_running && !break_running {
            commands::notify_break_over(&app);
        }
        prev_break_running = break_running;

        app.emit("tick", &snap).ok();
        commands::update_tray(&app, &snap);
    }
}
