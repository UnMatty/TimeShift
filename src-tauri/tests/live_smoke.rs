//! Живая проверка записи в «☀️ Сегодня» через Local REST API — только вручную:
//! `cargo test --ignored live_smoke -- --nocapture`.
//!
//! Читает конфиг приложения (`~/.timeshift/config.toml`), снимает копию заметки
//! и прогоняет обратимые правки тем же путём, что приложение (свежее чтение →
//! правка → запись), сверяя текст после каждого шага. Исходный текст заметки
//! восстанавливается в любом случае — успех, ошибка или паника внутри шагов
//! (шаги не паникуют: ошибки собираются в `Result`).

use chrono::Local;
use tauri::async_runtime::block_on;
use timeshift_lib::config::Config;
use timeshift_lib::vault::client::VaultClient;
use timeshift_lib::vault::today::{EditError, TodayDoc, TodayStatus};

const SMOKE_RESULT: &str = "проверка записи TimeShift — строка будет удалена";
const SMOKE_TASK: &str = "- [ ] TimeShift: проверка добавления задачи";
const SMOKE_EDIT: &str = "TimeShift: проверка правки задачи";

type StepResult = Result<(), String>;

async fn read(client: &VaultClient, path: &str) -> Result<String, String> {
    client
        .read_note(path)
        .await
        .map_err(|e| format!("чтение «{path}»: {e}"))
}

/// Свежее чтение → правка → запись; возвращает записанный текст.
async fn apply(
    client: &VaultClient,
    path: &str,
    edit: impl FnOnce(&mut TodayDoc) -> Result<(), EditError>,
) -> Result<String, String> {
    let raw = read(client, path).await?;
    let mut doc = TodayDoc::parse(&raw);
    edit(&mut doc).map_err(|e| format!("правка: {e}"))?;
    client
        .write_note(path, &doc.text())
        .await
        .map_err(|e| format!("запись «{path}»: {e}"))?;
    Ok(doc.text())
}

fn require(condition: bool, message: &str) -> StepResult {
    if condition {
        Ok(())
    } else {
        Err(message.to_string())
    }
}

async fn steps(client: &VaultClient, path: &str, original: &str) -> StepResult {
    let today = Local::now().date_naive();

    // 0. Поиск для поля «связь»: самая частая буква — заметки в хранилище точно есть.
    let found = client
        .search("о", 20)
        .await
        .map_err(|e| format!("поиск: {e}"))?;
    println!("поиск: заметок в ответе — {}", found.len());
    require(!found.is_empty(), "поиск по хранилищу вернул пустой список")?;
    println!(
        "поиск: из них не-заметок — {}",
        found.iter().filter(|f| !f.ends_with(".md")).count()
    );

    // 1. Снимок реальной заметки — глазами проверить разбор и короткие заголовки.
    let view = TodayDoc::parse(original).view(TodayStatus::Online, today);
    println!(
        "«{path}»: отмечено {} из {}, секций с задачами — {}",
        view.done,
        view.total,
        view.sections.len()
    );
    for section in &view.sections {
        println!("  ## {}", section.display);
        for task in section.tasks.iter().take(6) {
            println!(
                "    [{}] {}{}{}",
                if task.done { "x" } else { " " },
                task.short,
                if task.due.is_some() { "  (до)" } else { "" },
                if task.results.is_empty() {
                    String::new()
                } else {
                    format!("  📝×{}", task.results.len())
                }
            );
        }
    }
    require(
        view.total > 0,
        "в заметке не нашлось ни одной задачи с чекбоксом",
    )?;

    // 2. Галочка: снять и вернуть.
    let structure = TodayDoc::parse(original).structure();
    let closed = structure
        .tasks
        .iter()
        .find(|t| t.done)
        .ok_or("нужна хотя бы одна закрытая задача")?;
    let undone_line = if let Some(rest) = closed.line.strip_prefix("- [x] ") {
        format!("- [ ] {rest}")
    } else {
        closed.line.replacen("- [X]", "- [ ]", 1)
    };
    let after_unset = apply(client, path, move |doc| doc.set_done(&closed.line, false)).await?;
    require(
        after_unset.contains(&undone_line) && !after_unset.contains(&closed.line),
        "после снятия галочки строка не изменилась",
    )?;
    let after_reset = apply(client, path, |doc| doc.set_done(&undone_line, true)).await?;
    require(
        after_reset == original,
        "галочка туда-обратно изменила заметку",
    )?;
    println!("галочка: снята и возвращена, текст совпадает с исходным");

    // 3. Результат: дописать под первую задачу и удалить подстроку.
    let target = structure
        .tasks
        .iter()
        .find(|t| !t.line.starts_with(' '))
        .ok_or("нужна задача")?;
    let target_line = target.line.clone();
    let with_result = apply(client, path, |doc| {
        doc.add_result(&target_line, SMOKE_RESULT)
    })
    .await?;
    let result_line = TodayDoc::parse(&with_result)
        .structure()
        .tasks
        .iter()
        .find(|t| t.line == target_line)
        .and_then(|t| {
            t.results
                .iter()
                .find(|r| r.text == SMOKE_RESULT)
                .map(|r| r.line.clone())
        })
        .ok_or("подстрока результата не нашлась после записи")?;
    require(
        with_result.contains(&result_line),
        "результат не записался под задачу",
    )?;
    let after_remove = apply(client, path, |doc| doc.edit_result(&result_line, "")).await?;
    require(
        after_remove == original,
        "после удаления подстроки результат остался след",
    )?;
    println!("результат: дописан и удалён, текст совпадает с исходным");

    // 4. Правка задачи: новый маркер и текст при прежней галочке; правка
    //    обратно возвращает исходный текст байт-в-байт.
    let edited_line = format!(
        "- [{}] ⏫ {SMOKE_EDIT}",
        if target.done { "x" } else { " " }
    );
    let after_edit = apply(client, path, |doc| {
        doc.edit_task(&target_line, Some('⏫'), SMOKE_EDIT)
            .map(|_| ())
    })
    .await?;
    require(
        after_edit.contains(&edited_line) && !after_edit.contains(&target_line),
        "правка задачи не изменила строку",
    )?;
    let (marker, text) = (target.marker, target.text.clone());
    let after_revert = apply(client, path, move |doc| {
        doc.edit_task(&edited_line, marker, &text).map(|_| ())
    })
    .await?;
    require(
        after_revert == original,
        "правка задачи туда-обратно изменила заметку",
    )?;
    println!("правка задачи: изменена и возвращена, текст совпадает с исходным");

    // 5. Новая задача: в конец первой секции; проверка секции, затем задача
    //    удаляется тем же путём, что удаляет приложение. Ожидание — те же две
    //    правки в памяти: живой шаг проверяет запись и чтение, а логику правок
    //    проверяют юнит-тесты.
    let section = structure
        .sections
        .iter()
        .find(|s| !s.excluded)
        .ok_or("в заметке нет ни одной секции")?;
    let header = section.header.clone();
    let with_task = apply(client, path, |doc| {
        doc.add_task(&header, SMOKE_TASK).map(|_| ())
    })
    .await?;
    let added_section = TodayDoc::parse(&with_task)
        .structure()
        .tasks
        .iter()
        .find(|t| t.line == SMOKE_TASK)
        .and_then(|t| t.section)
        .ok_or("новая задача не нашлась в заметке")?;
    let expected_index = TodayDoc::parse(original)
        .structure()
        .sections
        .iter()
        .position(|s| s.header == header)
        .ok_or("секция-цель исчезла")?;
    require(
        added_section == expected_index,
        "новая задача попала не в ту секцию",
    )?;
    let expected = {
        let mut doc = TodayDoc::parse(original);
        doc.add_task(&header, SMOKE_TASK)
            .map_err(|e| format!("add_task в памяти: {e}"))?;
        doc.remove_task(SMOKE_TASK)
            .map_err(|e| format!("remove_task в памяти: {e}"))?;
        doc.text()
    };
    let after_delete = apply(client, path, |doc| doc.remove_task(SMOKE_TASK)).await?;
    require(
        after_delete == expected,
        "после удаления новой задачи заметка отличается от ожидаемой",
    )?;
    println!(
        "задача: добавлена в секцию «{header}» и удалена{}",
        if expected == original {
            ", текст совпадает с исходным"
        } else {
            ""
        }
    );

    Ok(())
}

#[test]
#[ignore]
fn live_smoke_reversible_edits() {
    let cfg = Config::load();
    assert!(
        cfg.vault.is_active(),
        "модуль Obsidian не настроен в ~/.timeshift/config.toml — живая проверка невозможна"
    );
    let url = cfg.vault.api_url.clone().expect("api_url");
    let key = cfg.vault.api_key.clone().expect("api_key");
    let path = cfg.vault.today_path.clone();
    let client = VaultClient::new(&url, &key).expect("клиент хранилища");

    // Исходник читаем один раз и держим до восстановления.
    let original = block_on(async {
        match client.read_note(&path).await {
            Ok(text) => text,
            Err(e) => panic!("Obsidian должен быть запущен с плагином Local REST API: {e}"),
        }
    });

    let outcome = block_on(steps(&client, &path, &original));

    // Восстановление — в любом случае, до разбора итогов.
    let restored = block_on(async { client.write_note(&path, &original).await.is_ok() });
    let final_text = block_on(read(&client, &path));
    assert!(restored, "не удалось восстановить исходный текст заметки");
    assert_eq!(
        final_text.as_deref(),
        Ok(original.as_str()),
        "заметка после проверки отличается от исходной"
    );

    match outcome {
        Ok(()) => println!("live smoke: все шаги пройдены, заметка байт-в-байт прежняя"),
        Err(e) => panic!("live smoke: шаг не пройден — {e}; заметка восстановлена"),
    }
}
