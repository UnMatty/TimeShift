//! «☀️ Сегодня» — чеклист дня и единственный источник правды о задачах (v0.4).
//!
//! `TodayDoc` — заметка как редактируемая модель: разбор по строкам и правки,
//! возвращающие новый текст заметки. Чистые функции — ни журнала, ни сети
//! здесь нет; команда читает свежую заметку, правит и записывает её целиком
//! («прочитал → изменил → записал»).
//!
//! Контракт формата:
//! - секция — строка `## Заголовок`;
//! - задача — `- [ ] …` / `- [x] …`; строки без чекбокса в чеклист не входят;
//! - результат задачи — подстрока `  - 📝 …` под строкой задачи (отступ задачи
//!   плюс два пробела); прочие сдвинутые строки под задачей — контекст,
//!   приложение их не трогает;
//! - секции «Встречи» и «Дедлайны» — не чеклист, скрыты.
//!
//! Ключ любой правки — точная строка заметки (без завершающих пробелов).
//! Строка не нашлась — заметка изменилась в Obsidian, правка отменяется,
//! а UI обновляет список и повторяет действие уже по новой строке.

use chrono::NaiveDate;
use serde::Serialize;

use crate::wal::event::Category;

/// Отметка строки результата в заметке.
pub const RESULT_MARK: &str = "📝 ";

/// Маркеры приоритета из конвенции хранилища.
pub const MARKERS: [char; 5] = ['⏫', '▲', '⚡', '🌱', '⏬'];

/// Ошибка правки: заметка изменилась между чтением и действием.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error("строка не найдена в «☀️ Сегодня» — заметка изменилась, список обновлён")]
    LineNotFound,
    #[error("в «☀️ Сегодня» нет секции «{0}» — список обновлён")]
    SectionNotFound(String),
}

/// Заметка как редактируемая модель.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TodayDoc {
    lines: Vec<String>,
    /// Перевод строки в конце добавляемых строк: `\r`, если заметка в CRLF.
    eol: &'static str,
}

/// Секция заметки (`## Заголовок`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// Текст заголовка без `## ` — ключ для добавления задачи.
    pub header: String,
    /// Скрытая секция («Встречи», «Дедлайны»): в чеклист не входит.
    pub excluded: bool,
    index: usize,
}

/// Строка результата под задачей.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultLine {
    /// Точная строка заметки.
    pub line: String,
    /// Текст без `- 📝 `.
    pub text: String,
    index: usize,
}

/// Задача — строка с чекбоксом и её подстроки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    /// Точная строка заметки — ключ для правок.
    pub line: String,
    pub done: bool,
    pub marker: Option<char>,
    /// Текст задачи без чекбокса и маркера.
    pub text: String,
    /// Индекс секции; `None` — задачи до первого заголовка.
    pub section: Option<usize>,
    pub results: Vec<ResultLine>,
    /// Прочие сдвинутые строки под задачей (контекст) — как есть в заметке.
    pub context: Vec<String>,
    index: usize,
}

// ---------------------------------------------------------------------------
// Модель для UI
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TodayStatus {
    /// Заметка только что прочитана.
    Online,
    /// Obsidian недоступен — показан последний успешный снимок, только чтение.
    Cached,
    /// Модуль Obsidian не настроен.
    NotConfigured,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct JiraLink {
    pub key: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct UiResult {
    pub line: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct UiTask {
    pub line: String,
    pub done: bool,
    pub marker: Option<String>,
    /// Полный текст без чекбокса и маркера.
    pub text: String,
    /// Короткий заголовок (первая фраза, без ссылок-хвостов).
    pub short: String,
    /// Отображаемые имена вики-связей (алиас или имя заметки).
    pub links: Vec<String>,
    pub jira: Vec<JiraLink>,
    /// Срок `ГГГГ-ММ-ДД` из «(до …)».
    pub due: Option<String>,
    pub overdue: bool,
    pub results: Vec<UiResult>,
    /// Прочие подстроки под задачей (контекст).
    pub context: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct UiSection {
    /// Заголовок без `## ` — ключ для добавления задачи; пустой — задачи до
    /// первого заголовка.
    pub header: String,
    /// Заголовок без разметки ссылок.
    pub display: String,
    pub tasks: Vec<UiTask>,
}

/// Секция, куда можно добавить задачу.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct UiTarget {
    /// Заголовок без `## ` — ключ для `add_task`.
    pub header: String,
    pub display: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct TodayView {
    pub status: TodayStatus,
    /// Дата снимка: сегодня для online, дата кэша для cached.
    pub day: NaiveDate,
    pub done: usize,
    pub total: usize,
    /// Хеш текста заметки — UI пропускает обновление, если ничего не изменилось.
    pub hash: String,
    /// Секции с задачами; в каждой незакрытые сверху, закрытые внизу.
    pub sections: Vec<UiSection>,
    /// Все нескрытые секции заметки — включая пустые: сюда добавляются задачи.
    pub targets: Vec<UiTarget>,
}

// ---------------------------------------------------------------------------
// Разбор
// ---------------------------------------------------------------------------

impl TodayDoc {
    pub fn parse(text: &str) -> Self {
        Self {
            lines: text.split('\n').map(str::to_string).collect(),
            eol: if text.contains("\r\n") { "\r" } else { "" },
        }
    }

    /// Текст заметки после правок.
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn is_empty(&self) -> bool {
        self.structure().tasks.is_empty()
    }

    /// Секции и задачи заметки со своими позициями.
    pub fn structure(&self) -> Structure {
        let mut sections: Vec<Section> = Vec::new();
        let mut tasks: Vec<Task> = Vec::new();
        let mut section: Option<usize> = None;
        let mut current: Option<usize> = None;

        for (idx, raw) in self.lines.iter().enumerate() {
            let line = raw.trim_end();
            let body = line.trim_start();
            if line.len() == body.len() {
                // Строка без отступа.
                if let Some(h) = body.strip_prefix("## ") {
                    sections.push(Section {
                        header: h.trim().to_string(),
                        excluded: is_excluded(h),
                        index: idx,
                    });
                    section = Some(sections.len() - 1);
                    current = None;
                } else if let Some((done, marker, text)) = parse_task_line(line) {
                    current = Some(tasks.len());
                    tasks.push(Task {
                        line: line.to_string(),
                        done,
                        marker,
                        text: text.to_string(),
                        section,
                        results: Vec::new(),
                        context: Vec::new(),
                        index: idx,
                    });
                } else if !line.trim().is_empty() {
                    // Любой другой текст верхнего уровня закрывает блок задачи;
                    // пустая строка — нет (в «рыхлом» списке подстроки идут после неё).
                    current = None;
                }
                continue;
            }
            // Сдвинутая строка: вложенная задача с чекбоксом, результат
            // текущей задачи или её контекст.
            if let Some((done, marker, text)) = parse_task_line(body) {
                current = Some(tasks.len());
                tasks.push(Task {
                    line: line.to_string(),
                    done,
                    marker,
                    text: text.to_string(),
                    section,
                    results: Vec::new(),
                    context: Vec::new(),
                    index: idx,
                });
                continue;
            }
            if let Some(t) = current {
                if let Some(text) = body
                    .strip_prefix("- ")
                    .and_then(|r| r.strip_prefix(RESULT_MARK))
                {
                    tasks[t].results.push(ResultLine {
                        line: line.to_string(),
                        text: text.trim().to_string(),
                        index: idx,
                    });
                } else {
                    tasks[t].context.push(line.trim().to_string());
                }
            }
        }
        Structure { sections, tasks }
    }

    fn find_line(&self, key: &str) -> Option<usize> {
        self.lines.iter().position(|l| l.trim_end() == key)
    }

    // -----------------------------------------------------------------------
    // Правки
    // -----------------------------------------------------------------------

    /// Поставить или снять галочку; уже стоящее состояние — без изменений.
    pub fn set_done(&mut self, line: &str, done: bool) -> Result<(), EditError> {
        let idx = self.find_line(line).ok_or(EditError::LineNotFound)?;
        let original = self.lines[idx].trim_end().to_string();
        parse_task_line(original.trim_start()).ok_or(EditError::LineNotFound)?;
        let open = original.find("- [").expect("чекбокс");
        let close = original[open..]
            .find(']')
            .expect("закрывающая скобка чекбокса")
            + open;
        let mut updated = String::with_capacity(original.len() + self.eol.len());
        updated.push_str(&original[..open + 3]);
        updated.push(if done { 'x' } else { ' ' });
        updated.push_str(&original[close..]);
        updated.push_str(self.eol);
        self.lines[idx] = updated;
        Ok(())
    }

    /// Правка задачи: новый маркер и текст при прежних галочке и отступе;
    /// подстроки задачи не трогаются. Возвращает точную строку, в которую
    /// превратилась задача, — по ней помидорки перецепляются на новую строку.
    pub fn edit_task(
        &mut self,
        line: &str,
        marker: Option<char>,
        text: &str,
    ) -> Result<String, EditError> {
        let idx = self.find_line(line).ok_or(EditError::LineNotFound)?;
        let original = self.lines[idx].trim_end();
        let (done, _, _) = parse_task_line(original.trim_start()).ok_or(EditError::LineNotFound)?;
        let indent = &original[..indent_of(original)];
        let updated = format!(
            "{indent}- [{}] {}{text}{eol}",
            if done { 'x' } else { ' ' },
            marker.map(|m| format!("{m} ")).unwrap_or_default(),
            eol = self.eol,
        );
        self.lines[idx] = updated;
        Ok(self.lines[idx].trim_end().to_string())
    }

    /// Удалить задачу вместе с её блоком — подстроками результата и контекста:
    /// оставь их в заметке, они пристроились бы к предыдущей задаче. Соседние
    /// строки и пустые строки-разделители остаются; из двух пустых строк подряд,
    /// образовавшихся на месте блока, остаётся одна.
    pub fn remove_task(&mut self, line: &str) -> Result<(), EditError> {
        let idx = self.find_line(line).ok_or(EditError::LineNotFound)?;
        parse_task_line(self.lines[idx].trim_start()).ok_or(EditError::LineNotFound)?;
        // Конец блока — как в `structure`: за задачей идут сдвинутые строки без
        // чекбокса, пусть и после пустых строк; задача с любым отступом или
        // строка верхнего уровня — уже чужие.
        let mut end = idx + 1;
        for k in idx + 1..self.lines.len() {
            let l = self.lines[k].trim_end();
            if l.is_empty() {
                continue;
            }
            if !l.starts_with(char::is_whitespace) || parse_task_line(l.trim_start()).is_some() {
                break;
            }
            end = k + 1;
        }
        self.lines.drain(idx..end);
        if idx > 0
            && self.lines.get(idx).is_some_and(|l| l.trim().is_empty())
            && self.lines[idx - 1].trim().is_empty()
        {
            self.lines.remove(idx);
        }
        Ok(())
    }

    /// Дописать результат под задачу: после её подстрок, перед следующей
    /// строкей верхнего уровня. Многострочный текст — по подстроке на строку.
    pub fn add_result(&mut self, task_line: &str, text: &str) -> Result<(), EditError> {
        let task = self.task(task_line)?;
        let at = self.continuation_end(task.index);
        let new = self.result_lines(task.index, text);
        for (n, line) in new.into_iter().enumerate() {
            self.lines.insert(at + n, line);
        }
        Ok(())
    }

    /// Заменить строку результата; пустый текст удаляет подстроку.
    pub fn edit_result(&mut self, old_line: &str, text: &str) -> Result<(), EditError> {
        let structure = self.structure();
        let owner = structure
            .tasks
            .iter()
            .find(|t| t.results.iter().any(|r| r.line == old_line))
            .ok_or(EditError::LineNotFound)?;
        let result = owner
            .results
            .iter()
            .find(|r| r.line == old_line)
            .expect("владелец найден по этой строке");
        let new = self.result_lines(owner.index, text);
        self.lines.splice(result.index..result.index + 1, new);
        Ok(())
    }

    /// Заметка помидорки по задаче: заменяет прежние результаты этой сессии
    /// (`old` — тексты строк, записанные прошлым сохранением) новым текстом;
    /// если прежних строк в заметке нет (кто-то их убрал) — результат дописывается.
    pub fn replace_results(
        &mut self,
        task_line: &str,
        old: &[String],
        text: &str,
    ) -> Result<(), EditError> {
        let task = self.task(task_line)?;
        if !old.is_empty() {
            let positions: Vec<usize> = task
                .results
                .iter()
                .filter(|r| old.contains(&r.text))
                .map(|r| r.index)
                .collect();
            if positions.len() == old.len() {
                let new = self.result_lines(task.index, text);
                let first = positions[0];
                // Убираем старые строки с конца, чтобы индексы не поехали.
                for idx in positions.iter().rev() {
                    self.lines.remove(*idx);
                }
                for (n, line) in new.into_iter().enumerate() {
                    self.lines.insert(first + n, line);
                }
                return Ok(());
            }
        }
        self.add_result(task_line, text)
    }

    /// Добавить задачу в конец секции. Одиночный пустой маркер списка
    /// («- » — заготовка шаблона) заменяется новой строкой.
    pub fn add_task(&mut self, header: &str, line: &str) -> Result<String, EditError> {
        let structure = self.structure();
        let section = structure
            .sections
            .iter()
            .find(|s| s.header == header.trim())
            .ok_or_else(|| EditError::SectionNotFound(header.to_string()))?;
        let start = section.index + 1;
        let mut end = self.lines.len();
        for (idx, raw) in self.lines.iter().enumerate().skip(start) {
            let l = raw.trim_end();
            if l.starts_with("## ") || l.starts_with("# ") {
                end = idx;
                break;
            }
        }
        // Последняя непустая строка секции.
        let mut last = end;
        while last > start && self.lines[last - 1].trim().is_empty() {
            last -= 1;
        }
        let line = format!("{line}{}", self.eol);
        if last > start && self.lines[last - 1].trim() == "-" {
            self.lines[last - 1] = line.clone();
        } else {
            self.lines.insert(last, line.clone());
        }
        Ok(line.trim_end().to_string())
    }

    fn task(&self, task_line: &str) -> Result<Task, EditError> {
        self.structure()
            .tasks
            .into_iter()
            .find(|t| t.line == task_line)
            .ok_or(EditError::LineNotFound)
    }

    /// Первая строка после блока задачи: конец её подстрок.
    fn continuation_end(&self, task_idx: usize) -> usize {
        let mut k = task_idx + 1;
        while k < self.lines.len() {
            let l = &self.lines[k];
            if l.trim().is_empty() || !l.starts_with(char::is_whitespace) {
                break;
            }
            k += 1;
        }
        k
    }

    /// Строки результата для задачи: отступ задачи плюс два пробела.
    fn result_lines(&self, task_idx: usize, text: &str) -> Vec<String> {
        let indent = indent_of(self.lines[task_idx].trim_end()) + 2;
        text.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| format!("{}- {RESULT_MARK}{l}{}", " ".repeat(indent), self.eol))
            .collect()
    }

    // -----------------------------------------------------------------------
    // Снимок для UI
    // -----------------------------------------------------------------------

    pub fn view(&self, status: TodayStatus, day: NaiveDate) -> TodayView {
        let structure = self.structure();
        let mut sections: Vec<UiSection> = Vec::new();
        let mut done = 0;
        let mut total = 0;

        let mut add_section = |section_idx: Option<usize>, header: &str, display: String| {
            let tasks: Vec<&Task> = structure
                .tasks
                .iter()
                .filter(|t| t.section == section_idx)
                .collect();
            if tasks.is_empty() {
                return;
            }
            total += tasks.len();
            // Незакрытые — в порядке заметки, закрытые — вниз секции.
            let (open, closed): (Vec<&Task>, Vec<&Task>) = tasks.into_iter().partition(|t| !t.done);
            done += closed.len();
            sections.push(UiSection {
                header: header.to_string(),
                display,
                tasks: open
                    .into_iter()
                    .chain(closed)
                    .map(|t| ui_task(t, day))
                    .collect(),
            });
        };
        // Задачи до первого заголовка — секция «Без секции».
        add_section(None, "", "Без секции".into());
        for (idx, section) in structure.sections.iter().enumerate() {
            if !section.excluded {
                add_section(Some(idx), &section.header, plain_text(&section.header));
            }
        }

        TodayView {
            status,
            day,
            done,
            total,
            hash: fnv1a(&self.text()),
            sections,
            targets: structure
                .sections
                .iter()
                .filter(|s| !s.excluded)
                .map(|s| UiTarget {
                    header: s.header.clone(),
                    display: plain_text(&s.header),
                })
                .collect(),
        }
    }
}

/// Секции и задачи заметки — результат `structure()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Structure {
    pub sections: Vec<Section>,
    pub tasks: Vec<Task>,
}

// ---------------------------------------------------------------------------
// Элементы формата
// ---------------------------------------------------------------------------

/// `- [ ] текст` / `- [x] текст` → (готово, маркер, текст). Остальные строки — None.
fn parse_task_line(line: &str) -> Option<(bool, Option<char>, &str)> {
    let rest = line.strip_prefix("- [")?;
    let (state, after) = rest.split_once(']')?;
    let done = match state {
        " " => false,
        "x" | "X" => true,
        _ => return None,
    };
    let (marker, text) = split_marker(after.trim_start());
    Some((done, marker, text.trim()))
}

/// Секции-исключения: «Встречи», «Дедлайны» и производные.
fn is_excluded(header: &str) -> bool {
    let h = header.to_lowercase();
    h.contains("встреч") || h.contains("дедлайн")
}

/// Категория таймера по заголовку секции: «Рабочие…» — работа, «Личные…» —
/// личное; для прочих секций категория не угадывается.
pub fn guess_category(header: &str) -> Option<Category> {
    let h = header.to_lowercase();
    if h.starts_with("рабочие") {
        Some(Category::Work)
    } else if h.starts_with("личные") {
        Some(Category::Personal)
    } else {
        None
    }
}

/// Отделяет приоритетный маркер от текста задачи.
fn split_marker(body: &str) -> (Option<char>, &str) {
    let mut chars = body.chars();
    match chars.next() {
        Some(c) if MARKERS.contains(&c) => (Some(c), chars.as_str().trim_start()),
        _ => (None, body),
    }
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Строка новой задачи по конвенции хранилища:
/// `- [ ] {маркер }текст[[связь]] (до ГГГГ-ММ-ДД)`.
pub fn compose_task_line(
    marker: Option<&str>,
    text: &str,
    link: Option<&str>,
    due: Option<&str>,
) -> String {
    let mut line = String::from("- [ ] ");
    if let Some(m) = marker.map(str::trim).filter(|m| !m.is_empty()) {
        line.push_str(m);
        line.push(' ');
    }
    line.push_str(text.trim());
    if let Some(l) = link.map(str::trim).filter(|l| !l.is_empty()) {
        line.push_str(&format!(" [[{l}]]"));
    }
    if let Some(d) = due.map(str::trim).filter(|d| !d.is_empty()) {
        line.push_str(&format!(" (до {d})"));
    }
    line
}

/// Вики-связь для строки задачи: полный путь заметки с алиасом-именем, если
/// заметка лежит в папке, — как в «Сегодня»; для заметки верхнего уровня просто имя.
pub fn wiki_link_for(path: &str) -> String {
    let path = path.trim().trim_end_matches(".md");
    match path.rsplit_once('/') {
        Some((_, name)) if !name.is_empty() => format!("{path}|{name}"),
        _ => path.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Текст без разметки, короткий заголовок, бейджи, срок
// ---------------------------------------------------------------------------

/// Базовое имя заметки по пути: «Заметки/Дом и быт» → «Дом и быт».
fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path).trim()
}

/// Текст без разметки ссылок: markdown-ссылки → подпись, вики-ссылки → алиас
/// или имя заметки.
pub fn plain_text(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("[[") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        match after.find("]]") {
            Some(j) => {
                let inner = &after[..j];
                let (target, alias) = match inner.split_once('|') {
                    Some((t, a)) => (t, a.trim()),
                    None => (inner, ""),
                };
                out.push_str(if alias.is_empty() {
                    basename(target)
                } else {
                    alias
                });
                rest = &after[j + 2..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    markdown_links_to_labels(&out)
}

/// `[подпись](url)` → подпись; работает по границам символов.
fn markdown_links_to_labels(s: &str) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < s.len() {
        if s[i..].starts_with('[')
            && let Some(close) = s[i..].find("](")
            && let Some(end) = s[i + close + 2..].find(')')
            && !s[i + 1..i + close].contains(['[', ']', '\n'])
        {
            out.push_str(&s[i + 1..i + close]);
            i += close + 2 + end + 1;
            continue;
        }
        let ch = s[i..].chars().next().expect("граница символа");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Убирает верхнеуровневые скобочные группы, начинающиеся с «до » — срок
/// уходит из заголовка в поле `due`.
fn strip_due(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '(' {
            let mut lower = chars[i + 1..].iter().flat_map(|c| c.to_lowercase());
            let due =
                lower.next() == Some('д') && lower.next() == Some('о') && lower.next() == Some(' ');
            if due {
                let mut depth = 1;
                let mut j = i + 1;
                while j < chars.len() {
                    match chars[j] {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                i = j + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Срок из «(до ГГГГ-ММ-ДД…)»: только дата, остальное содержимое не входит.
pub fn extract_due(text: &str) -> Option<String> {
    let start = text.find("(до ")? + "(до ".len();
    let rest = &text[start..];
    let end = rest.find([',', ')', ';']).unwrap_or(rest.len());
    let due = rest[..end].trim();
    is_date(due).then(|| due.to_string())
}

/// Дата в виде `ГГГГ-ММ-ДД` — срок в строке задачи.
pub fn is_date(s: &str) -> bool {
    s.len() == 10
        && s.as_bytes().get(4) == Some(&b'-')
        && s.as_bytes().get(7) == Some(&b'-')
        && s.bytes().all(|b| b == b'-' || b.is_ascii_digit())
}

/// Замыкающие вики-связи — контекст задачи (проект, область), а не её суть:
/// в заголовок не входят. Но только ссылки на саму заметку — без алиаса или с
/// алиасом, равным имени заметки. Падежный алиас («с [[Иван Соколов|
/// Иваном Соколовым]]») — часть фразы, она остаётся словами заголовка.
fn strip_trailing_links(s: &str) -> &str {
    let mut s = s.trim_end();
    while let Some(inner) = s.strip_suffix("]]") {
        let Some(open) = inner.rfind("[[") else { break };
        let raw = &s[..open];
        let standalone =
            raw.trim_end().is_empty() || raw.ends_with(char::is_whitespace) || raw.ends_with('(');
        // `raw` кончается прямо перед «[[» — сама ссылка начинается в `s[open..]`.
        let link = &s[open + 2..s.len() - 2];
        let plain_reference = match link.split_once('|') {
            Some((target, alias)) => alias.trim() == basename(target),
            None => true,
        };
        if !standalone || !plain_reference {
            break;
        }
        s = raw.trim_end();
        // « ([[…]])» — скобочная группа только со ссылкой уходит целиком.
        if let Some(up) = s.strip_suffix('(')
            && (up.trim_end().is_empty() || up.ends_with(char::is_whitespace))
        {
            s = up.trim_end();
        }
    }
    s
}

/// Короткий заголовок для списка: первая фраза до « — » или «; », без срока,
/// без замыкающих вики-связей, с подписями вместо ссылок; до 90 знаков.
pub fn short_title(text: &str) -> String {
    let s = strip_due(text);
    let head_end = [" — ", "; "].iter().filter_map(|sep| s.find(sep)).min();
    let head = match head_end {
        Some(i) if s[..i].trim().chars().count() >= 8 => &s[..i],
        _ => s.as_str(),
    };
    // Замыкающие «(…)» и вики-связи — контекст (срок, «горит с …», проект):
    // убираем их по очереди, пока голова не кончится на словах задачи.
    let mut head = head.trim();
    for _ in 0..3 {
        let next = strip_trailing_links(strip_trailing_paren(head));
        if next == head {
            break;
        }
        head = next;
    }
    let title = plain_text(head);
    let title = title.trim().trim_end_matches([',', ';', ':', '.']).trim();
    cap(title, 90)
}

/// Замыкающая скобочная группа верхнего уровня: «… [[Дом и быт]] (горит с …)».
fn strip_trailing_paren(s: &str) -> &str {
    let Some(inner) = s.strip_suffix(')') else {
        return s;
    };
    let mut depth = 0usize;
    for (i, ch) in inner.char_indices().rev() {
        match ch {
            ')' => depth += 1,
            '(' => {
                if depth == 0 {
                    let raw = &s[..i];
                    let before = raw.trim_end();
                    return if before.is_empty() || raw.ends_with(char::is_whitespace) {
                        before
                    } else {
                        s
                    };
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    s
}

fn cap(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut end = max;
    while end > 0 && (!s.is_char_boundary(end) || !s[..end].ends_with(char::is_whitespace)) {
        end -= 1;
    }
    if end == 0 {
        return s.to_string();
    }
    format!("{}…", s[..end].trim_end())
}

/// Отображаемые имена вики-связей в порядке появления, без повторов.
pub fn wiki_links(text: &str) -> Vec<String> {
    let mut links: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("[[") {
        let after = &rest[i + 2..];
        let Some(j) = after.find("]]") else { break };
        let inner = &after[..j];
        let name = match inner.split_once('|') {
            Some((_, alias)) => alias.trim().to_string(),
            None => basename(inner).to_string(),
        };
        if !name.is_empty() && !links.contains(&name) {
            links.push(name);
        }
        rest = &after[j + 2..];
    }
    links
}

/// Jira-ключи в тексте: в markdown-ссылке — вместе с адресом.
pub fn jira_refs(text: &str) -> Vec<JiraLink> {
    let mut refs: Vec<JiraLink> = Vec::new();
    let mut push = |key: &str, url: Option<String>| {
        if !refs.iter().any(|r| r.key == key) {
            refs.push(JiraLink {
                key: key.to_string(),
                url,
            });
        }
    };
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with('[')
            && let Some(close) = text[i..].find("](")
            && let Some(end) = text[i + close + 2..].find(')')
        {
            let label = &text[i + 1..i + close];
            if !label.contains(['[', ']', '\n']) {
                if is_jira_key(label) {
                    push(
                        label,
                        Some(text[i + close + 2..i + close + 2 + end].to_string()),
                    );
                }
                i += close + 2 + end + 1;
                continue;
            }
        }
        let ch = text[i..].chars().next().expect("граница символа");
        i += ch.len_utf8();
    }
    // Ключи без ссылки — отдельным проходом по «словам».
    for word in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')) {
        if is_jira_key(word) {
            push(word, None);
        }
    }
    refs
}

fn is_jira_key(s: &str) -> bool {
    let Some((project, number)) = s.split_once('-') else {
        return false;
    };
    let letter = |c: char| c.is_ascii_uppercase();
    project.chars().next().is_some_and(letter)
        && !project.is_empty()
        && project
            .chars()
            .all(|c| letter(c) || c.is_ascii_digit() || c == '_')
        && !number.is_empty()
        && number.chars().all(|c| c.is_ascii_digit())
}

fn ui_task(t: &Task, today: NaiveDate) -> UiTask {
    let due = extract_due(&t.text);
    let today_text = today.format("%Y-%m-%d").to_string();
    UiTask {
        line: t.line.clone(),
        done: t.done,
        marker: t.marker.map(String::from),
        short: short_title(&t.text),
        links: wiki_links(&t.text),
        jira: jira_refs(&t.text),
        overdue: due.as_deref().is_some_and(|d| *d < *today_text),
        due,
        results: t
            .results
            .iter()
            .map(|r| UiResult {
                line: r.line.clone(),
                text: r.text.clone(),
            })
            .collect(),
        context: t.context.clone(),
        text: t.text.clone(),
    }
}

/// FNV-1a — хеш текста заметки для сравнения снимков без лишних перерисовок.
fn fnv1a(s: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in s.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: NaiveDate = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();

    /// Синтетическая заметка в реальном формате «☀️ Сегодня» — без рабочих текстов.
    const SAMPLE: &str = "---\ntags: [сегодня]\n---\n# ☀️ Сегодня — 2026-12-03 (чт)\n\nВступительный абзац.\n\n## Личные MIT (1–3)\n- [ ] ⏫ Починить кран на даче [[Дом и быт]] (горит с 2026-09-28)\n- [ ] ▲ Выпустить видеоролик [[Заметки/Проекты/Канал|Канал]] (до 2026-10-25, истёк — решить и сделать)\n- [x] ▲ Записать аудиоурок — сценарий, запись, обложка [[Канал]]\n  - 📝 записали урок 12\n  контекст: микрофон занят\n\n## Рабочие ⏫/▲ из [[Задачи/Бэклог|Бэклог]]\n- [x] ▲ Подготовиться к обзору проекта — страница: [Confluence](https://conf.example/pages/1); контекст DEMO-44036 [[Процессы/Разработка|Разработка]] (до 2026-12-02, просрочено)\n- [ ] ▲ Согласовать с заказчиком [DEMO-42079](https://jira.example/browse/DEMO-42079) «Новый отчёт» — задача в тестировании [[Процессы/Разработка|Разработка]]\n- [x] Ответить на вопросы бухгалтерии ([[Анна Петрова]])\n  - 📝 ответил на 5 вопросов\n  - 📝 бухгалтерия подтвердила срок\n- просто пункт без чекбокса\n\n## 🌱 Развитие дня\n- одна мысль для развития на неделе\n\n## Встречи\n- [x] дейлик (не задача)\n\n## Дедлайны\n- просрочено: вопросы бухгалтерии\n\n## Быт\n- \n\n## Ежедневные ритуалы\n- [ ] Прочитать одну статью из закладок — рабочее\n";

    const WORK: &str = "Рабочие ⏫/▲ из [[Задачи/Бэклог|Бэклог]]";

    const KRAN: &str = "- [ ] ⏫ Починить кран на даче [[Дом и быт]] (горит с 2026-09-28)";
    const LESSON: &str = "- [x] ▲ Записать аудиоурок — сценарий, запись, обложка [[Канал]]";
    const QUESTIONS: &str = "- [x] Ответить на вопросы бухгалтерии ([[Анна Петрова]])";

    fn around(doc: &TodayDoc, needle: &str, before: usize, after: usize) -> Vec<String> {
        let text = doc.text();
        let lines: Vec<&str> = text.split('\n').collect();
        let i = lines
            .iter()
            .position(|l| l.contains(needle))
            .expect("строка есть");
        lines[i.saturating_sub(before)..=(i + after).min(lines.len() - 1)]
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    #[test]
    fn parses_sections_tasks_and_results() {
        let doc = TodayDoc::parse(SAMPLE);
        let st = doc.structure();
        let headers: Vec<&str> = st.sections.iter().map(|s| s.header.as_str()).collect();
        assert_eq!(
            headers,
            vec![
                "Личные MIT (1–3)",
                WORK,
                "🌱 Развитие дня",
                "Встречи",
                "Дедлайны",
                "Быт",
                "Ежедневные ритуалы"
            ]
        );
        assert!(
            st.sections
                .iter()
                .filter(|s| s.excluded)
                .map(|s| s.header.as_str())
                .eq(["Встречи", "Дедлайны"])
        );
        assert_eq!(
            st.tasks.len(),
            8,
            "3 MIT + 3 рабочих + 1 во «Встречах» + 1 ритуал; пункты без чекбокса — мимо"
        );

        let podcast = st.tasks.iter().find(|t| t.line == LESSON).unwrap();
        assert!(podcast.done);
        assert_eq!(podcast.marker, Some('▲'));
        assert_eq!(
            podcast
                .results
                .iter()
                .map(|r| r.text.as_str())
                .collect::<Vec<_>>(),
            vec!["записали урок 12"]
        );
        assert_eq!(podcast.context, vec!["контекст: микрофон занят"]);

        let meet = st
            .tasks
            .iter()
            .find(|t| t.text.starts_with("Подготовиться"))
            .unwrap();
        assert_eq!(
            meet.text,
            "Подготовиться к обзору проекта — страница: [Confluence](https://conf.example/pages/1); контекст DEMO-44036 [[Процессы/Разработка|Разработка]] (до 2026-12-02, просрочено)"
        );
        assert_eq!(meet.section, Some(1));

        let hr = st.tasks.iter().find(|t| t.line == QUESTIONS).unwrap();
        assert_eq!(hr.results.len(), 2, "обе подстроки — результаты задачи");
    }

    #[test]
    fn view_hides_excluded_sections_and_puts_done_last() {
        let view = TodayDoc::parse(SAMPLE).view(TodayStatus::Online, DAY);
        let names: Vec<&str> = view.sections.iter().map(|s| s.header.as_str()).collect();
        assert_eq!(
            names,
            vec!["Личные MIT (1–3)", WORK, "Ежедневные ритуалы"],
            "Встречи и Дедлайны скрыты, пустые секции не показываются"
        );
        assert_eq!(
            view.display_names(),
            vec![
                "Личные MIT (1–3)",
                "Рабочие ⏫/▲ из Бэклог",
                "Ежедневные ритуалы"
            ]
        );
        assert_eq!(
            (view.done, view.total),
            (3, 7),
            "задача из «Встреч» в счёт не идёт"
        );
        // Куда можно добавить задачу: все секции кроме скрытых, и пустые тоже.
        let targets: Vec<&str> = view.targets.iter().map(|t| t.header.as_str()).collect();
        assert_eq!(
            targets,
            vec![
                "Личные MIT (1–3)",
                WORK,
                "🌱 Развитие дня",
                "Быт",
                "Ежедневные ритуалы"
            ]
        );
        assert!(
            view.targets
                .iter()
                .all(|t| t.display != t.header || !t.header.contains("[[")),
            "заголовок без разметки"
        );

        let work = &view.sections[1];
        let shorts: Vec<&str> = work.tasks.iter().map(|t| t.short.as_str()).collect();
        assert_eq!(
            shorts,
            vec![
                "Согласовать с заказчиком DEMO-42079 «Новый отчёт»",
                "Подготовиться к обзору проекта",
                "Ответить на вопросы бухгалтерии"
            ],
            "незакрытые — в порядке заметки, закрытые — вниз"
        );
        assert!(
            view.sections
                .iter()
                .flat_map(|s| &s.tasks)
                .all(|t| !t.text.contains("без чекбокса"))
        );
    }

    trait DisplayNames {
        fn display_names(&self) -> Vec<&str>;
    }
    impl DisplayNames for TodayView {
        fn display_names(&self) -> Vec<&str> {
            self.sections.iter().map(|s| s.display.as_str()).collect()
        }
    }

    #[test]
    fn short_titles_drop_context_keep_the_action() {
        let cases = [
            (KRAN, "Починить кран на даче"),
            (
                "- [ ] ▲ Выпустить видеоролик [[Заметки/Проекты/Канал|Канал]] (до 2026-10-25, истёк — решить и сделать)",
                "Выпустить видеоролик",
            ),
            (LESSON, "Записать аудиоурок"),
            (QUESTIONS, "Ответить на вопросы бухгалтерии"),
            (
                "- [ ] ▲ Согласовать с заказчиком [DEMO-42079](https://jira.example/browse/DEMO-42079) «Новый отчёт» — задача в тестировании [[Процессы/Разработка|Разработка]]",
                "Согласовать с заказчиком DEMO-42079 «Новый отчёт»",
            ),
            (
                "- [ ] Прочитать одну статью из закладок — рабочее",
                "Прочитать одну статью из закладок",
            ),
            // Короткая голова до тире — не обрезаем.
            (
                "- [ ] Дедлайн — закрыть спринт до вечера",
                "Дедлайн — закрыть спринт до вечера",
            ),
            // Падежный алиас — часть фразы, ссылка остаётся словами; ссылка на
            // заметку с алиасом-именем в конце — контекст, срезается.
            (
                "- [x] Согласовать отпуск с [[Сотрудники/Профили/Иван Соколов|Иваном Соколовым]] — детали в профиле [[Сотрудники/Команда|Команда]]",
                "Согласовать отпуск с Иваном Соколовым",
            ),
        ];
        for (line, expected) in cases {
            let (_, _, text) = parse_task_line(line).unwrap();
            assert_eq!(short_title(text), expected, "строка: {line}");
        }
        // Лимит длины — по границе слова, с многоточием.
        let long = "О organise ".repeat(12);
        let title = short_title(long.trim());
        assert!(
            title.chars().count() <= 91 && title.ends_with('…'),
            "{title}"
        );
    }

    #[test]
    fn badges_and_due() {
        let view = TodayDoc::parse(SAMPLE).view(TodayStatus::Online, DAY);
        let all: Vec<&UiTask> = view.sections.iter().flat_map(|s| s.tasks.iter()).collect();
        let review = all
            .iter()
            .find(|t| t.short.starts_with("Согласовать"))
            .unwrap();
        assert_eq!(
            review.jira,
            vec![JiraLink {
                key: "DEMO-42079".into(),
                url: Some("https://jira.example/browse/DEMO-42079".into())
            }]
        );
        assert_eq!(review.links, vec!["Разработка"]);
        assert_eq!(review.due, None);

        let meet = all
            .iter()
            .find(|t| t.short.starts_with("Подготовиться"))
            .unwrap();
        assert_eq!(
            meet.jira,
            vec![JiraLink {
                key: "DEMO-44036".into(),
                url: None
            }],
            "ключ без ссылки"
        );
        assert_eq!(meet.due.as_deref(), Some("2026-12-02"));
        assert!(meet.overdue, "срок вчера");

        let cross = all
            .iter()
            .find(|t| t.short.starts_with("Выпустить"))
            .unwrap();
        assert_eq!(cross.due.as_deref(), Some("2026-10-25"));
        assert_eq!(cross.links, vec!["Канал"]);
        let hr = all
            .iter()
            .find(|t| t.short.starts_with("Ответить"))
            .unwrap();
        assert_eq!(
            hr.results
                .iter()
                .map(|r| r.text.as_str())
                .collect::<Vec<_>>(),
            vec!["ответил на 5 вопросов", "бухгалтерия подтвердила срок"]
        );
    }

    #[test]
    fn set_done_roundtrip_restores_the_note() {
        let mut doc = TodayDoc::parse(SAMPLE);
        doc.set_done(KRAN, true).unwrap();
        assert!(doc.text().contains("- [x] ⏫ Починить кран на даче"));
        doc.set_done(LESSON, false).unwrap();
        assert!(doc.text().contains("- [ ] ▲ Записать аудиоурок"));
        assert!(
            doc.text()
                .contains("- [ ] ▲ Записать аудиоурок — сценарий, запись, обложка [[Канал]]")
        );
        doc.set_done(
            "- [ ] ▲ Записать аудиоурок — сценарий, запись, обложка [[Канал]]",
            true,
        )
        .unwrap();
        doc.set_done(
            "- [x] ⏫ Починить кран на даче [[Дом и быт]] (горит с 2026-09-28)",
            false,
        )
        .unwrap();
        assert_eq!(
            doc.text(),
            SAMPLE,
            "галочка туда-обратно не меняет ни байта"
        );

        let before = TodayDoc::parse(SAMPLE);
        let mut same = TodayDoc::parse(SAMPLE);
        same.set_done(QUESTIONS, true).unwrap();
        assert_eq!(
            same.text(),
            before.text(),
            "уже стоящая галочка — без изменений"
        );
    }

    #[test]
    fn edit_task_keeps_checkbox_and_leaves_sublines_alone() {
        let mut doc = TodayDoc::parse(SAMPLE);
        // Открытая задача: новый маркер и текст.
        let line = doc
            .edit_task(KRAN, Some('▲'), "Починить кран на кухне")
            .unwrap();
        assert_eq!(line, "- [ ] ▲ Починить кран на кухне");
        // Закрытая: галочка при правке сохраняется, результат и контекст — под ней.
        let line = doc.edit_task(LESSON, None, "Записать аудиоурок").unwrap();
        assert_eq!(line, "- [x] Записать аудиоурок");
        assert_eq!(
            around(&doc, "Записать аудиоурок", 0, 2),
            vec![
                "- [x] Записать аудиоурок",
                "  - 📝 записали урок 12",
                "  контекст: микрофон занят"
            ]
        );
        assert_eq!(
            doc.view(TodayStatus::Online, DAY).done,
            3,
            "галочки не изменились"
        );

        // Правка обратно — заметка байт-в-байт прежняя.
        doc.edit_task(
            "- [ ] ▲ Починить кран на кухне",
            Some('⏫'),
            "Починить кран на даче [[Дом и быт]] (горит с 2026-09-28)",
        )
        .unwrap();
        doc.edit_task(
            "- [x] Записать аудиоурок",
            Some('▲'),
            "Записать аудиоурок — сценарий, запись, обложка [[Канал]]",
        )
        .unwrap();
        assert_eq!(doc.text(), SAMPLE);

        // Отступ вложенной задачи сохраняется.
        let mut nested = TodayDoc::parse("## Список\n- [ ] родитель\n  - [ ] подзадача\n");
        let line = nested
            .edit_task("  - [ ] подзадача", Some('⏫'), "новый текст")
            .unwrap();
        assert_eq!(line, "  - [ ] ⏫ новый текст");
        assert_eq!(
            nested.text(),
            "## Список\n- [ ] родитель\n  - [ ] ⏫ новый текст\n"
        );

        // CRLF: правленая строка получает тот же перевод строки.
        let mut crlf = TodayDoc::parse(&SAMPLE.replace('\n', "\r\n"));
        let line = crlf.edit_task(KRAN, None, "текст").unwrap();
        assert_eq!(line, "- [ ] текст");
        assert!(
            !crlf.text().replace("\r\n", "").contains('\n'),
            "голых LF не появилось"
        );
    }

    #[test]
    fn remove_task_takes_its_block_and_leaves_neighbours() {
        // Результаты уходят вместе с задачей, строки вокруг — на месте.
        let mut doc = TodayDoc::parse(SAMPLE);
        doc.remove_task(QUESTIONS).unwrap();
        assert_eq!(
            around(&doc, "DEMO-42079", 0, 2),
            vec![
                "- [ ] ▲ Согласовать с заказчиком [DEMO-42079](https://jira.example/browse/DEMO-42079) «Новый отчёт» — задача в тестировании [[Процессы/Разработка|Разработка]]",
                "- просто пункт без чекбокса",
                ""
            ]
        );
        assert!(!doc.text().contains("Ответить на вопросы"));
        assert!(!doc.text().contains("подтвердила срок"));
        let view = doc.view(TodayStatus::Online, DAY);
        assert_eq!((view.done, view.total), (2, 6));

        // Результат и контекст под задачей — тоже её блок; пустая строка перед
        // следующей секцией остаётся.
        let mut doc = TodayDoc::parse(SAMPLE);
        doc.remove_task(LESSON).unwrap();
        assert_eq!(
            around(&doc, "Выпустить видеоролик", 0, 2),
            vec![
                "- [ ] ▲ Выпустить видеоролик [[Заметки/Проекты/Канал|Канал]] (до 2026-10-25, истёк — решить и сделать)",
                "",
                "## Рабочие ⏫/▲ из [[Задачи/Бэклог|Бэклог]]"
            ]
        );

        // У задачи без подстрок уходит только её строка.
        let mut doc = TodayDoc::parse(SAMPLE);
        doc.remove_task(KRAN).unwrap();
        assert_eq!(doc.text(), SAMPLE.replacen(&format!("{KRAN}\n"), "", 1));
    }

    #[test]
    fn remove_task_undoes_add_task() {
        let mut doc = TodayDoc::parse(SAMPLE);
        let added = doc
            .add_task(WORK, "- [ ] TimeShift: проверка добавления задачи")
            .unwrap();
        assert_ne!(doc.text(), SAMPLE);
        doc.remove_task(&added).unwrap();
        assert_eq!(doc.text(), SAMPLE, "добавили и удалили — заметка прежняя");

        // Секция с заготовкой «- » после этого остаётся без заготовки: новая
        // строка встала на её место.
        let mut doc = TodayDoc::parse(SAMPLE);
        let added = doc.add_task("Быт", "- [ ] Купить лампочку").unwrap();
        doc.remove_task(&added).unwrap();
        assert_eq!(doc.text(), SAMPLE.replace("## Быт\n- \n", "## Быт\n"));
    }

    #[test]
    fn remove_task_in_a_loose_list_keeps_single_blank_lines() {
        const LOOSE: &str = "## Список\n- [ ] первая\n\n- [x] вторая\n  - 📝 итог\n\n- [ ] третья\n\n## Дальше\n- [ ] четвёртая\n";
        // В середине списка: блок с результатом и одна из двух пустых строк.
        let mut doc = TodayDoc::parse(LOOSE);
        doc.remove_task("- [x] вторая").unwrap();
        assert_eq!(
            doc.text(),
            "## Список\n- [ ] первая\n\n- [ ] третья\n\n## Дальше\n- [ ] четвёртая\n"
        );
        // Последняя в секции: пустая строка перед заголовком остаётся.
        doc.remove_task("- [ ] третья").unwrap();
        assert_eq!(
            doc.text(),
            "## Список\n- [ ] первая\n\n## Дальше\n- [ ] четвёртая\n"
        );
        // Последняя в заметке: завершающий перевод строки остаётся.
        doc.remove_task("- [ ] четвёртая").unwrap();
        assert_eq!(doc.text(), "## Список\n- [ ] первая\n\n## Дальше\n");
        // Первая в секции: заголовок не прилипает к следующей задаче.
        let mut doc = TodayDoc::parse(LOOSE);
        doc.remove_task("- [ ] первая").unwrap();
        assert_eq!(
            doc.text(),
            "## Список\n\n- [x] вторая\n  - 📝 итог\n\n- [ ] третья\n\n## Дальше\n- [ ] четвёртая\n"
        );

        // Подстрока после пустой строки — как в `structure`, тоже блок задачи.
        let mut doc = TodayDoc::parse("- [ ] первая\n\n  - 📝 итог\n- [ ] вторая\n");
        doc.remove_task("- [ ] первая").unwrap();
        assert_eq!(doc.text(), "- [ ] вторая\n");

        // Вложенная задача — отдельная задача: остаётся, когда удаляют родителя.
        let mut doc =
            TodayDoc::parse("- [ ] родитель\n  - [ ] подзадача\n    - 📝 итог\n- [ ] хвост\n");
        doc.remove_task("- [ ] родитель").unwrap();
        assert_eq!(
            doc.text(),
            "  - [ ] подзадача\n    - 📝 итог\n- [ ] хвост\n"
        );
        doc.remove_task("  - [ ] подзадача").unwrap();
        assert_eq!(doc.text(), "- [ ] хвост\n");
    }

    #[test]
    fn edits_reject_lines_that_are_not_tasks_or_results() {
        let mut doc = TodayDoc::parse(SAMPLE);
        assert_eq!(doc.set_done("## Быт", true), Err(EditError::LineNotFound));
        assert_eq!(
            doc.set_done("  - 📝 записали урок 12", true),
            Err(EditError::LineNotFound),
            "подстрока — не задача"
        );
        assert_eq!(
            doc.set_done("нет такой строки", true),
            Err(EditError::LineNotFound)
        );
        assert_eq!(
            doc.add_result("нет такой строки", "текст"),
            Err(EditError::LineNotFound)
        );
        assert_eq!(
            doc.edit_result(KRAN, "текст"),
            Err(EditError::LineNotFound),
            "задача — не результат"
        );
        assert_eq!(
            doc.replace_results("нет такой", &[], "текст"),
            Err(EditError::LineNotFound)
        );
        assert_eq!(
            doc.edit_task("## Быт", None, "текст"),
            Err(EditError::LineNotFound)
        );
        assert_eq!(doc.remove_task("## Быт"), Err(EditError::LineNotFound));
        assert_eq!(
            doc.remove_task("  - 📝 записали урок 12"),
            Err(EditError::LineNotFound),
            "подстрока — не задача"
        );
        assert_eq!(doc.text(), SAMPLE, "неудачные правки заметку не трогают");
    }

    #[test]
    fn add_result_goes_after_the_task_block() {
        let mut doc = TodayDoc::parse(SAMPLE);
        // У задачи уже есть результат и строка контекста — новый результат после них.
        doc.add_result(LESSON, "второй результат").unwrap();
        assert_eq!(
            around(&doc, "Записать аудиоурок", 0, 3),
            vec![
                LESSON,
                "  - 📝 записали урок 12",
                "  контекст: микрофон занят",
                "  - 📝 второй результат"
            ]
        );
        // У задачи нет подстрок — сразу под ней; многострочный текст — по строке.
        doc.add_result(KRAN, "строка один\n\n  строка два  ")
            .unwrap();
        assert_eq!(
            around(&doc, "Починить кран", 0, 2),
            vec![KRAN, "  - 📝 строка один", "  - 📝 строка два"]
        );
        // Пустой текст ничего не добавляет.
        let before = doc.text();
        doc.add_result(KRAN, "  \n ").unwrap();
        assert_eq!(doc.text(), before);
    }

    #[test]
    fn edit_result_replaces_in_place_and_empty_removes() {
        let mut doc = TodayDoc::parse(SAMPLE);
        doc.edit_result("  - 📝 записали урок 12", "выпуск 12 и 13")
            .unwrap();
        assert_eq!(
            around(&doc, "Записать аудиоурок", 0, 2),
            vec![
                LESSON,
                "  - 📝 выпуск 12 и 13",
                "  контекст: микрофон занят"
            ]
        );
        doc.edit_result("  - 📝 выпуск 12 и 13", "").unwrap();
        assert_eq!(
            around(&doc, "Записать аудиоурок", 0, 1),
            vec![LESSON, "  контекст: микрофон занят"]
        );
        // Многострочная правка одной подстроки — несколькими строками.
        doc.edit_result("  - 📝 ответил на 5 вопросов", "на пять\nи письмо")
            .unwrap();
        assert_eq!(
            around(&doc, "Ответить на вопросы", 0, 3),
            vec![
                QUESTIONS,
                "  - 📝 на пять",
                "  - 📝 и письмо",
                "  - 📝 бухгалтерия подтвердила срок"
            ]
        );
    }

    #[test]
    fn replace_results_swaps_session_lines_or_appends() {
        let mut doc = TodayDoc::parse(SAMPLE);
        // `old` — тексты результатов прошлой записи, без отступа и «- 📝».
        let old = vec!["ответил на 5 вопросов".to_string()];
        doc.replace_results(QUESTIONS, &old, "ответил на 6\nотправил в бухгалтерию")
            .unwrap();
        assert_eq!(
            around(&doc, "Ответить на вопросы", 0, 3),
            vec![
                QUESTIONS,
                "  - 📝 ответил на 6",
                "  - 📝 отправил в бухгалтерию",
                "  - 📝 бухгалтерия подтвердила срок"
            ],
            "прежние строки заменяются на месте"
        );
        // Прежних строк в заметке нет — результат дописывается в конец блока.
        let gone = vec!["этой строки уже нет".to_string()];
        doc.replace_results(QUESTIONS, &gone, "новый итог").unwrap();
        assert_eq!(
            around(&doc, "бухгалтерия подтвердила срок", 0, 1),
            vec!["  - 📝 бухгалтерия подтвердила срок", "  - 📝 новый итог"]
        );
        // Пустой текст удаляет прежние строки сессии.
        doc.replace_results(QUESTIONS, &["новый итог".to_string()], "")
            .unwrap();
        assert!(!doc.text().contains("новый итог"));
    }

    #[test]
    fn add_task_appends_to_section_end() {
        let mut doc = TodayDoc::parse(SAMPLE);
        let added = doc
            .add_task(WORK, "- [ ] ▲ Новая задача [[Разработка]]")
            .unwrap();
        assert_eq!(added, "- [ ] ▲ Новая задача [[Разработка]]");
        assert_eq!(
            around(&doc, "просто пункт без чекбокса", 1, 2),
            vec![
                "  - 📝 бухгалтерия подтвердила срок",
                "- просто пункт без чекбокса",
                "- [ ] ▲ Новая задача [[Разработка]]",
                ""
            ],
            "в конец секции, перед пустой строкой и следующим заголовком"
        );
        assert!(
            doc.text()
                .contains("- [ ] ▲ Новая задача [[Разработка]]\n\n## 🌱 Развитие дня")
        );
        assert_eq!(doc.structure().tasks.len(), 9);
        assert_eq!(
            doc.structure()
                .tasks
                .iter()
                .find(|t| t.line == added)
                .unwrap()
                .section,
            Some(1)
        );
    }

    #[test]
    fn add_task_replaces_empty_template_bullet_and_fills_last_section() {
        let mut doc = TodayDoc::parse(SAMPLE);
        doc.add_task("Быт", "- [ ] Купить лампочку").unwrap();
        assert!(
            doc.text()
                .contains("## Быт\n- [ ] Купить лампочку\n\n## Ежедневные ритуалы"),
            "«- » — заготовка шаблона"
        );
        doc.add_task("Ежедневные ритуалы", "- [ ] Записать расходы")
            .unwrap();
        assert!(
            doc.text().ends_with("- [ ] Записать расходы\n"),
            "в последней секции — перед завершающим переводом строки"
        );
        assert_eq!(
            doc.text().matches("- \n").count(),
            0,
            "пустых маркеров не осталось"
        );
    }

    #[test]
    fn add_task_rejects_unknown_section() {
        let mut doc = TodayDoc::parse(SAMPLE);
        assert_eq!(
            doc.add_task("Нет такой секции", "- [ ] x"),
            Err(EditError::SectionNotFound("Нет такой секции".into()))
        );
        assert_eq!(doc.text(), SAMPLE);
    }

    #[test]
    fn nested_task_results_are_indented_deeper() {
        let text = "## Список\n- [ ] родитель\n  - [ ] подзадача\n  продолжение\n\n## Дальше\n";
        let mut doc = TodayDoc::parse(text);
        doc.add_result("  - [ ] подзадача", "итог").unwrap();
        // Результат — после блока сдвинутых строк, идущих за задачей.
        assert_eq!(
            doc.text(),
            "## Список\n- [ ] родитель\n  - [ ] подзадача\n  продолжение\n    - 📝 итог\n\n## Дальше\n"
        );
    }

    #[test]
    fn text_roundtrip_preserves_bytes_and_line_endings() {
        assert_eq!(TodayDoc::parse(SAMPLE).text(), SAMPLE);
        let no_newline = SAMPLE.trim_end();
        assert_eq!(TodayDoc::parse(no_newline).text(), no_newline);

        let crlf = SAMPLE.replace('\n', "\r\n");
        let mut doc = TodayDoc::parse(&crlf);
        assert_eq!(doc.text(), crlf);
        doc.add_result(QUESTIONS, "в CRLF").unwrap();
        let out = doc.text();
        assert!(
            out.contains("  - 📝 в CRLF\r\n"),
            "новая строка получает тот же перевод строки"
        );
        assert!(
            !out.replace("\r\n", "").contains('\n'),
            "голых LF не появилось"
        );
        doc.set_done(KRAN, true).unwrap();
        assert!(
            doc.text()
                .contains("- [x] ⏫ Починить кран на даче [[Дом и быт]] (горит с 2026-09-28)\r\n")
        );
        doc.remove_task(QUESTIONS).unwrap();
        assert!(
            !doc.text().replace("\r\n", "").contains('\n'),
            "после удаления — тоже без голых LF"
        );
    }

    #[test]
    fn compose_task_line_follows_the_convention() {
        assert_eq!(
            compose_task_line(Some("▲"), "Текст", None, None),
            "- [ ] ▲ Текст"
        );
        assert_eq!(
            compose_task_line(None, " Текст ", Some("Разработка"), Some("2026-12-05")),
            "- [ ] Текст [[Разработка]] (до 2026-12-05)"
        );
        assert_eq!(
            compose_task_line(Some("  "), "Текст", Some(" "), None),
            "- [ ] Текст",
            "пустые поля не оставляют следов"
        );
        assert_eq!(
            wiki_link_for("Заметки/Области/Дом и быт.md"),
            "Заметки/Области/Дом и быт|Дом и быт"
        );
        assert_eq!(wiki_link_for("Дом и быт"), "Дом и быт");
        assert_eq!(wiki_link_for("папка/"), "папка/");
    }

    #[test]
    fn category_is_guessed_only_from_obvious_headers() {
        assert_eq!(
            guess_category("Рабочие ⏫/▲ из [[Задачи/Бэклог|Бэклог]]"),
            Some(Category::Work)
        );
        assert_eq!(guess_category("Личные MIT (1–3)"), Some(Category::Personal));
        assert_eq!(
            guess_category("Ежедневные ритуалы"),
            None,
            "секция не угадывается — категорию не подставляем"
        );
    }

    #[test]
    fn hash_tracks_text_and_tasks_before_a_header_are_kept() {
        let a = TodayDoc::parse(SAMPLE).view(TodayStatus::Online, DAY);
        let mut doc = TodayDoc::parse(SAMPLE);
        doc.set_done(KRAN, true).unwrap();
        let b = doc.view(TodayStatus::Online, DAY);
        assert_ne!(a.hash, b.hash);
        assert_eq!((b.done, b.total), (4, 7));

        let loose = "- [ ] задача до первого заголовка\n\n## Секция\n- [x] готово\n";
        let view = TodayDoc::parse(loose).view(TodayStatus::Online, DAY);
        assert_eq!(view.display_names(), vec!["Без секции", "Секция"]);
        assert_eq!((view.done, view.total), (1, 2));
    }

    #[test]
    fn empty_and_headerless_notes() {
        let view = TodayDoc::parse("# ☀️ Сегодня\n\nПусто, агент ещё не собрал.\n")
            .view(TodayStatus::Online, DAY);
        assert!(view.sections.is_empty() && view.total == 0);
        assert!(TodayDoc::parse("").is_empty());
        assert_eq!(TodayDoc::parse("").text(), "");
    }
}
