// Вкладка «☀️ Сегодня» (v0.4): чеклист дня из заметки хранилища — единственного
// источника правды. Галочка, результат и новая задача сразу пишутся в заметку
// (Rust: прочитал → изменил → записал), список обновляется ответом команды.
// Строку задачи можно править и удалить, не открывая Obsidian.
import { useEffect, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, fmtClock, plural, taskKey } from "./api";
import type { PendingStart, SearchHit, Snapshot, TodayView, UiTask } from "./api";

const MARKERS: [string | null, string][] = [
  ["⏫", "срочно"],
  ["▲", "важно"],
  [null, "обычное"],
  ["⏬", "когда-нибудь"],
];

/// Запуск помидорки по задаче: короткий заголовок + точная строка; категория —
/// по секции («Рабочие…» — работа, «Личные…» — личное), иначе не задаётся.
export function focusForTask(task: UiTask, sectionHeader: string): PendingStart {
  const h = sectionHeader.toLowerCase();
  return {
    label: task.short,
    taskLine: task.line,
    category: h.startsWith("рабочие") ? "work" : h.startsWith("личные") ? "personal" : null,
  };
}

/// Правка чеклиста: true — записана; false — не получилось (ошибка уже показана,
/// список обновлён).
export type Mutate = (fn: () => Promise<TodayView>) => Promise<boolean>;

export function TodayTab({
  today,
  snap,
  refresh,
  mutate,
  startFocus,
  onOpenTimer,
  saveSessionNote,
  draft,
  onDraftSaved,
  onDraftClosed,
  notePrompt,
  onNotePromptDone,
}: {
  today: TodayView | null;
  snap: Snapshot;
  refresh: () => void;
  mutate: Mutate;
  startFocus: (p: PendingStart) => void;
  /// Открыть вкладку таймера: оттуда управляют идущей помидоркой.
  onOpenTimer: () => void;
  /// Заметка помидорки по задаче: пишет результат под задачу.
  saveSessionNote: (sessionId: string, text: string) => Promise<boolean>;
  /// Черновик задачи из парковки: форма открывается с текстом мысли.
  draft: { text: string; thoughtId: string } | null;
  /// Задача из мысли сохранена — мысль можно разобрать.
  onDraftSaved: () => void;
  /// Форма закрыта без задачи — мысль остаётся неразобранной.
  onDraftClosed: () => void;
  /// Помидорка по задаче завершилась — раскрыть поле заметки под этой задачей.
  notePrompt: { key: string; sessionId: string } | null;
  onNotePromptDone: () => void;
}) {
  const [formOpen, setFormOpen] = useState(draft !== null);
  // Только что отмеченная задача остаётся на месте, пока открыто поле результата.
  const [held, setHeld] = useState<{ key: string; pos: number } | null>(null);
  // Задача, чья строка открыта на правку (ключ строки). Редактор один: правка
  // другой задачи закрывает предыдущую.
  const [editing, setEditing] = useState<string | null>(null);
  useEffect(() => {
    if (draft) setFormOpen(true);
  }, [draft]);

  // Помидорка по задаче завершилась, а заметки нет — предложить её написать.
  const pending = new Map<string, string>();
  for (const s of snap.sessions) {
    if ((s.status === "completed" || s.status === "partial") && s.task_line && !s.note) {
      pending.set(taskKey(s.task_line), s.id);
    }
  }

  // Идущая помидорка по задаче: вместо ▶ на её строке живой отсчёт; ▶ на
  // остальных строках скрыт — таймер один.
  const focus = snap.phase.kind === "focus" ? snap.phase : null;
  const runningTask = snap.sessions.find((s) => s.id === focus?.session_id)?.task_line ?? null;
  const runningKey = focus && runningTask ? taskKey(runningTask) : null;

  const closeForm = (saved: boolean) => {
    setFormOpen(false);
    if (saved) onDraftSaved();
    else onDraftClosed();
  };

  if (!today) return <p className="muted">Загрузка…</p>;
  const readOnly = today.status !== "online";
  const status =
    today.status === "online"
      ? "Obsidian"
      : today.status === "cached"
        ? "Obsidian закрыт — только чтение"
        : "Obsidian не подключён";

  return (
    <>
      <div className="today-bar">
        <span className="counter">
          <b>{today.done}</b>
          <span className="muted"> из </span>
          <b>{today.total}</b>
        </span>
        <span className={`status ${today.status}`} title={today.status === "cached" ? "снимок от " + today.day : undefined}>
          {status}
        </span>
        {today.status !== "online" && (
          <button className="small-btn" onClick={refresh}>
            обновить
          </button>
        )}
        <span className="spacer" />
        {!readOnly && (
          <button className={formOpen ? "" : "primary"} onClick={() => (formOpen ? closeForm(false) : setFormOpen(true))}>
            ＋ Задача
          </button>
        )}
      </div>

      {formOpen && !readOnly && (
        <AddTaskForm
          today={today}
          initialText={draft?.text ?? ""}
          mutate={mutate}
          onSaved={() => closeForm(true)}
          onCancel={() => closeForm(false)}
        />
      )}

      {today.sections.length === 0 ? (
        <section className="card">
          <p className="muted">
            {today.status === "not_configured"
              ? "Чеклист — это заметка «☀️ Сегодня» в хранилище. Подключите Obsidian в настройках."
              : "В заметке пока нет ни одной строки с чекбоксом."}
          </p>
        </section>
      ) : (
        today.sections.map((section) => {
          const open = section.tasks.filter((t) => !t.done).length;
          return (
            <section key={section.header} className="sec">
              <h3 className="sec-h">
                <span>{section.display}</span>
                <span className="sec-count">
                  {open}/{section.tasks.length}
                </span>
              </h3>
              {orderTasks(section.tasks, held).map((task, index) => {
                const key = taskKey(task.line);
                return (
                  <TaskRow
                    key={key}
                    task={task}
                    index={index}
                    sectionHeader={section.header}
                    readOnly={readOnly}
                    mutate={mutate}
                    startFocus={startFocus}
                    onOpenTimer={onOpenTimer}
                    running={
                      focus && runningKey === key
                        ? { remaining: focus.planned_min * 60 - focus.elapsed_secs, paused: focus.paused }
                        : null
                    }
                    canStart={focus === null}
                    saveSessionNote={saveSessionNote}
                    pendingSession={pending.get(key) ?? null}
                    heldHere={held?.key === key}
                    onHeld={setHeld}
                    editing={editing === key}
                    onEdit={() => setEditing(key)}
                    onEditDone={() => setEditing(null)}
                    notePrompt={notePrompt?.key === key ? notePrompt : null}
                    onNotePromptDone={onNotePromptDone}
                  />
                );
              })}
            </section>
          );
        })
      )}
    </>
  );
}

/// Отмеченная задача уезжает вниз секции; пока у неё открыто поле результата,
/// она остаётся на прежнем месте — строка не прыгает из-под курсора.
function orderTasks(tasks: UiTask[], held: { key: string; pos: number } | null): UiTask[] {
  const list = [...tasks];
  if (!held) return list;
  const idx = list.findIndex((t) => taskKey(t.line) === held.key);
  if (idx < 0) return list;
  const [item] = list.splice(idx, 1);
  const openCount = list.filter((t) => !t.done).length;
  list.splice(Math.min(held.pos, openCount), 0, item);
  return list;
}

type FieldMode =
  | { kind: "add" }
  | { kind: "edit"; line: string; initial: string }
  | { kind: "session"; sessionId: string };

function TaskRow({
  task,
  index,
  sectionHeader,
  readOnly,
  mutate,
  startFocus,
  onOpenTimer,
  running,
  canStart,
  saveSessionNote,
  pendingSession,
  heldHere,
  onHeld,
  editing,
  onEdit,
  onEditDone,
  notePrompt,
  onNotePromptDone,
}: {
  task: UiTask;
  index: number;
  sectionHeader: string;
  readOnly: boolean;
  mutate: Mutate;
  startFocus: (p: PendingStart) => void;
  onOpenTimer: () => void;
  /// По этой задаче сейчас идёт помидорка: сколько секунд осталось и не на паузе ли она.
  running: { remaining: number; paused: boolean } | null;
  /// Помидорку можно запустить (сейчас ничего не идёт).
  canStart: boolean;
  saveSessionNote: (sessionId: string, text: string) => Promise<boolean>;
  /// Завершённая помидорка по этой задаче без заметки (идентификатор сессии).
  pendingSession: string | null;
  heldHere: boolean;
  onHeld: (h: { key: string; pos: number } | null) => void;
  /// Строка задачи открыта на правку.
  editing: boolean;
  onEdit: () => void;
  onEditDone: () => void;
  notePrompt: { key: string; sessionId: string } | null;
  onNotePromptDone: () => void;
}) {
  const key = taskKey(task.line);
  const [expanded, setExpanded] = useState(false);
  const [field, setField] = useState<FieldMode | null>(null);
  // Удаление — в два шага: первый клик по × открывает вопрос под строкой.
  const [confirmDelete, setConfirmDelete] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  // Пока сохраняется результат, поле не закрывается по blur.
  const saving = useRef(false);
  // Задержка закрытия по blur общая для поля и галочки строки: успешная галочка
  // её отменяет, иначе поле, открытое по галочке, закрывалось бы само.
  const blurTimer = useRef<number | undefined>(undefined);

  // Помидорка по задаче завершилась при видимой панели: раскрыть и подвести поле.
  useEffect(() => {
    if (!notePrompt) return;
    setExpanded(true);
    setField({ kind: "session", sessionId: notePrompt.sessionId });
    rootRef.current?.scrollIntoView({ block: "nearest", behavior: "smooth" });
    onNotePromptDone();
    // Реагируем только на появление запроса.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [notePrompt]);

  const closeField = () => {
    window.clearTimeout(blurTimer.current);
    saving.current = false;
    setField(null);
    if (heldHere) onHeld(null);
  };

  const save = async (text: string) => {
    if (!field || saving.current) return;
    saving.current = true;
    if (field.kind === "session") {
      await saveSessionNote(field.sessionId, text);
    } else if (field.kind === "edit") {
      await mutate(() => api.todayEditResult(field.line, text));
    } else if (text) {
      await mutate(() => api.todayAddResult(task.line, text));
    }
    closeField();
  };

  const tick = async (checked: boolean) => {
    const ok = await mutate(() => api.todayToggle(task.line, checked));
    if (!ok) return;
    // Клик по галочке снимает фокус с открытого поля — отменяем отложенное закрытие.
    window.clearTimeout(blurTimer.current);
    if (checked) {
      onHeld({ key, pos: index });
      setField({ kind: "add" });
    } else if (field) {
      // Галочку сняли — поле результата под строкой больше ни к чему.
      closeField();
    }
  };

  const openEditor = () => {
    closeField();
    setExpanded(false);
    setConfirmDelete(false);
    onEdit();
  };

  const remove = async () => {
    const ok = await mutate(() => api.todayRemoveTask(task.line));
    // Не вышло (хранилище недоступно, по задаче идёт помидорка) — причина уже
    // показана; вопрос убираем, чтобы не висел.
    setConfirmDelete(false);
    if (ok && heldHere) onHeld(null);
  };

  const startBtn = running ? "live" : !task.done && !readOnly && canStart ? "start" : null;
  const resultsWord = plural(task.results.length, ["запись результата", "записи результата", "записей результата"]);

  return (
    <div ref={rootRef} className={`task ${task.done ? "done" : ""} ${editing || confirmDelete ? "busy" : ""}`}>
      <div className="task-line">
        <input
          type="checkbox"
          checked={task.done}
          disabled={readOnly}
          title={readOnly ? "Obsidian недоступен — только чтение" : undefined}
          onChange={(e) => void tick(e.currentTarget.checked)}
        />
        <button className="task-title" onClick={() => setExpanded(!expanded)} title="полный текст">
          {task.short}
        </button>
        {(startBtn || !readOnly) && (
          <span className="task-actions">
            {!readOnly && (
              <span className="task-tools">
                <button className="row-btn" title="править задачу" onClick={openEditor}>
                  ✎
                </button>
                <button
                  className="row-btn"
                  title={
                    running
                      ? "По задаче идёт помидорка — сначала завершите или отмените её"
                      : "удалить задачу"
                  }
                  disabled={!!running}
                  onClick={() => {
                    closeField();
                    setConfirmDelete(true);
                  }}
                >
                  ×
                </button>
              </span>
            )}
            {startBtn === "live" && running && (
              <button
                className={running.paused ? "row-btn live paused" : "row-btn live"}
                title="Помидорка по задаче идёт — открыть таймер"
                onClick={onOpenTimer}
              >
                🍅 {fmtClock(running.remaining)}
              </button>
            )}
            {startBtn === "start" && (
              <button
                className="row-btn"
                title="помидорка по задаче"
                onClick={() => startFocus(focusForTask(task, sectionHeader))}
              >
                ▶
              </button>
            )}
          </span>
        )}
      </div>

      {editing && <EditTaskForm task={task} mutate={mutate} onDone={onEditDone} />}

      {!editing && (
        <>
          {(task.jira.length > 0 || task.due || task.links.length > 0) && (
            <div className="task-badges">
              {task.jira.map((j) =>
                j.url ? (
                  <button
                    key={j.key}
                    className="badge link"
                    title={j.url}
                    onClick={() => void openUrl(j.url ?? "").catch(() => undefined)}
                  >
                    {j.key}
                  </button>
                ) : (
                  <span key={j.key} className="badge">
                    {j.key}
                  </span>
                ),
              )}
              {task.due && (
                <span className={task.overdue ? "badge warn" : "badge"} title="срок">
                  {task.overdue ? "⚠ " : ""}до {fmtDue(task.due)}
                </span>
              )}
              {task.links.slice(0, 2).map((l) => (
                <span key={l} className="badge dim">
                  {l}
                </span>
              ))}
              {task.links.length > 2 && <span className="badge dim">+{task.links.length - 2}</span>}
            </div>
          )}

          {task.results.map((r) => (
            <div key={r.line} className="result">
              <span className="result-mark">📝</span>
              <button
                className="result-text"
                title="править результат"
                disabled={readOnly}
                onClick={() => setField({ kind: "edit", line: r.line, initial: r.text })}
              >
                {r.text}
              </button>
              {!readOnly && (
                <button
                  className="row-btn x"
                  title="удалить результат"
                  onClick={() => void mutate(() => api.todayEditResult(r.line, ""))}
                >
                  ×
                </button>
              )}
            </div>
          ))}

          {!confirmDelete && (
            <>
              {!task.done && pendingSession && !field && (
                <button className="note-chip" onClick={() => setField({ kind: "session", sessionId: pendingSession })}>
                  📝 что сделано за помидорку?
                </button>
              )}

              {field && (
                <ResultField
                  // Другой режим или другая подстрока — новое поле без чужого черновика.
                  key={field.kind === "edit" ? `edit:${field.line}` : field.kind}
                  blurTimer={blurTimer}
                  initial={field.kind === "edit" ? field.initial : ""}
                  placeholder={field.kind === "session" ? "что сделано за помидорку" : "что получилось"}
                  onClose={closeField}
                  onSave={save}
                />
              )}

              {expanded && (
                <div className="task-full">
                  <p>{task.text}</p>
                  {task.context.map((c, i) => (
                    <p key={i} className="muted small">
                      {c}
                    </p>
                  ))}
                  {!readOnly && !field && (
                    <button className="small-btn" onClick={() => setField({ kind: "add" })}>
                      ＋ результат
                    </button>
                  )}
                </div>
              )}
            </>
          )}
        </>
      )}

      {confirmDelete && (
        <div className="ask">
          <span>Удалить задачу?</span>
          {task.results.length > 0 && (
            <p className="muted small">Вместе с ней из заметки уйдут {resultsWord}.</p>
          )}
          <div className="row">
            <button className="danger" onClick={() => void remove()}>
              Удалить
            </button>
            <button onClick={() => setConfirmDelete(false)}>Отмена</button>
          </div>
        </div>
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Правка строки задачи
// ---------------------------------------------------------------------------

/// В поле — тот же текст, что стоит в строке заметки: разобрать строку на
/// «текст / связь / срок» без потерь нельзя (срок в середине фразы, связи с
/// падежными алиасами), поэтому правится она как есть; маркер — чипами.
/// Enter — сохранить, Esc — отмена.
function EditTaskForm({
  task,
  mutate,
  onDone,
}: {
  task: UiTask;
  mutate: Mutate;
  /// Форма закрыта: сохранена или отменена.
  onDone: () => void;
}) {
  const [text, setText] = useState(task.text);
  const [marker, setMarker] = useState<string | null>(task.marker);
  // Повторный клик по «Сохранить» не шлёт вторую правку.
  const saving = useRef(false);
  const field = useRef<HTMLTextAreaElement>(null);
  const root = useRef<HTMLElement>(null);
  // Маркер не из этого списка (⚡, 🌱) остаётся выбранным, пока его не сменят.
  const extra = MARKERS.some(([m]) => m === task.marker) ? null : task.marker;
  const options: [string | null, string][] = extra
    ? [...MARKERS, [extra, "маркер из заметки"]]
    : MARKERS;

  // Высота поля — по тексту: длинная строка видна целиком, а не прокручивается.
  const fit = () => {
    const el = field.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight + el.offsetHeight - el.clientHeight}px`;
  };

  useEffect(() => {
    // Курсор — в конец: дописать уточнение приходится чаще, чем набирать заново.
    const el = field.current;
    el?.focus();
    el?.setSelectionRange(el.value.length, el.value.length);
    fit();
    // Форма целиком в поле зрения, даже у нижнего края панели.
    const frame = requestAnimationFrame(() => root.current?.scrollIntoView({ block: "nearest" }));
    // Реагируем только на появление формы.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    return () => cancelAnimationFrame(frame);
  }, []);

  const trimmed = text.trim();
  const canSave = trimmed.length > 0 && (trimmed !== task.text || marker !== task.marker);

  const save = async () => {
    if (!canSave || saving.current) return;
    saving.current = true;
    const ok = await mutate(() => api.todayEditTask(task.line, marker, text));
    // Не записалось (хранилище недоступно, строку изменили в Obsidian) — форма
    // остаётся с набранным текстом, причина уже показана.
    if (ok) onDone();
    saving.current = false;
  };

  return (
    <section ref={root} className="task-edit">
      <div className="chips">
        {options.map(([m, title]) => (
          <button
            key={title}
            type="button"
            className={marker === m ? "chip active" : "chip"}
            title={title}
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => setMarker(m)}
          >
            {m ?? "—"}
          </button>
        ))}
      </div>
      <textarea
        ref={field}
        rows={2}
        placeholder="текст задачи"
        value={text}
        onChange={(e) => {
          setText(e.currentTarget.value);
          fit();
        }}
        onKeyDown={(e) => {
          // Строка задачи в заметке одна: Enter сохраняет, Shift+Enter — перенос.
          if (e.key === "Enter" && !e.shiftKey) {
            e.preventDefault();
            void save();
          }
          if (e.key === "Escape") onDone();
        }}
      />
      <div className="row">
        <button className="primary" disabled={!canSave} onMouseDown={(e) => e.preventDefault()} onClick={() => void save()}>
          Сохранить
        </button>
        <button onMouseDown={(e) => e.preventDefault()} onClick={onDone}>
          Отмена
        </button>
      </div>
    </section>
  );
}

function fmtDue(due: string): string {
  // ГГГГ-ММ-ДД → ДД.ММ
  return due.length === 10 ? `${due.slice(8, 10)}.${due.slice(5, 7)}` : due;
}

/// Поле результата под строкой задачи: Enter — сохранить, Esc или уход из
/// поля — без результата.
function ResultField({
  blurTimer,
  initial,
  placeholder,
  onClose,
  onSave,
}: {
  /// Таймер отложенного закрытия по blur — принадлежит строке задачи.
  blurTimer: { current: number | undefined };
  initial: string;
  placeholder: string;
  onClose: () => void;
  onSave: (text: string) => Promise<void>;
}) {
  const [text, setText] = useState(initial);
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    ref.current?.focus();
  }, []);
  // Поле ушло (пересоздалось в другом режиме или закрылось) — закрывать нечего.
  useEffect(() => () => window.clearTimeout(blurTimer.current), [blurTimer]);
  // Клик по кнопке «✓» сначала отнимает фокус — закрываем поле с задержкой,
  // чтобы нажатие успело сработать (mousedown на кнопке фокус не отнимает).
  return (
    <div className="result-field">
      <span className="result-mark">📝</span>
      <input
        ref={ref}
        placeholder={placeholder}
        value={text}
        onChange={(e) => setText(e.currentTarget.value)}
        onBlur={() => {
          blurTimer.current = window.setTimeout(onClose, 180);
        }}
        onFocus={() => window.clearTimeout(blurTimer.current)}
        onKeyDown={(e) => {
          if (e.key === "Enter") void onSave(text.trim());
          if (e.key === "Escape") onClose();
        }}
      />
      <button
        className="row-btn"
        title="сохранить"
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => void onSave(text.trim())}
      >
        ✓
      </button>
    </div>
  );
}

// ---------------------------------------------------------------------------
// Форма добавления задачи: строку по конвенции собирает приложение.
// ---------------------------------------------------------------------------

function localDate(): string {
  const d = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/// Зеркало `compose_task_line` в Rust — строка показывается до сохранения.
function composeLine(marker: string | null, text: string, link: string | null, due: string | null): string {
  let line = "- [ ] ";
  if (marker) line += `${marker} `;
  line += text;
  if (link) {
    const path = link.replace(/\.md$/, "").trim();
    const name = path.split("/").pop() || path;
    line += ` [[${path.includes("/") ? `${path}|${name}` : path}]]`;
  }
  if (due) line += ` (до ${due})`;
  return line;
}

/// Поиск заметки для поля «связь»: запрос с задержкой 250 мс, до 8 вариантов.
function useNoteSearch() {
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<SearchHit[]>([]);
  useEffect(() => {
    const q = query.trim();
    if (q.length < 2) {
      setHits([]);
      return;
    }
    let alive = true;
    const timer = window.setTimeout(() => {
      api
        .vaultSearch(q)
        .then((found) => {
          if (alive) setHits(found.slice(0, 8));
        })
        .catch(() => {
          if (alive) setHits([]);
        });
    }, 250);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [query]);
  return { query, setQuery, hits };
}

function AddTaskForm({
  today,
  initialText,
  mutate,
  onSaved,
  onCancel,
}: {
  today: TodayView;
  initialText: string;
  mutate: Mutate;
  /// Задача записана в заметку.
  onSaved: () => void;
  /// Форма закрыта без задачи.
  onCancel: () => void;
}) {
  const targets = today.targets;
  const defaultHeader = targets.find((t) => t.header.toLowerCase().startsWith("рабочие"))?.header ?? targets[0]?.header ?? "";
  const [text, setText] = useState(initialText);
  const [marker, setMarker] = useState<string | null>(null);
  const [link, setLink] = useState<SearchHit | null>(null);
  const [due, setDue] = useState("");
  const [section, setSection] = useState(defaultHeader);
  const search = useNoteSearch();

  const openHere = today.sections.find((s) => s.header === section)?.tasks.filter((t) => !t.done).length ?? 0;
  // Мягкие предупреждения — не блокируют.
  const warnings: string[] = [];
  if (/личные mit/i.test(section) && openHere >= 3) {
    warnings.push(`в «Личных MIT» уже ${openHere} незакрытых — конвенция держит их в пределах трёх`);
  }
  if (due && due < localDate()) warnings.push("срок в прошлом");

  const canSave = text.trim().length > 0 && section !== "";
  const preview = composeLine(marker, text.trim(), link?.path ?? null, due || null);
  const save = async () => {
    if (!canSave) return;
    const ok = await mutate(() => api.todayAddTask(section, marker, text.trim(), link?.path ?? null, due || null));
    if (ok) onSaved();
  };

  return (
    <section className="card form">
      {targets.length === 0 ? (
        <p className="muted">В заметке нет ни одной секции `## …` — добавить задачу некуда.</p>
      ) : (
        <>
          <input
            className="grow"
            autoFocus
            placeholder="что сделать"
            value={text}
            onChange={(e) => setText(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void save();
              if (e.key === "Escape") onCancel();
            }}
          />
          <div className="chips">
            {MARKERS.map(([m, title]) => (
              <button
                key={title}
                className={marker === m ? "chip active" : "chip"}
                title={title}
                onClick={() => setMarker(m)}
              >
                {m ?? "—"}
              </button>
            ))}
          </div>

          {link ? (
            <span className="chip active">
              🔗 {link.title}
              <button className="x" title="убрать связь" onClick={() => setLink(null)}>
                ×
              </button>
            </span>
          ) : (
            <div className="search">
              <input
                placeholder="связь с заметкой хранилища — начните печатать"
                value={search.query}
                onChange={(e) => search.setQuery(e.currentTarget.value)}
              />
              {search.hits.length > 0 && (
                <div className="hits">
                  {search.hits.map((h) => (
                    <button key={h.path} className="hit" title={h.path} onClick={() => setLink(h)}>
                      {h.title}
                    </button>
                  ))}
                </div>
              )}
            </div>
          )}

          <div className="row">
            <label className="setting">
              <span>срок</span>
              <input type="date" value={due} onChange={(e) => setDue(e.currentTarget.value)} />
            </label>
            <label className="setting">
              <span>секция</span>
              <select value={section} onChange={(e) => setSection(e.currentTarget.value)}>
                {targets.map((t) => (
                  <option key={t.header} value={t.header}>
                    {t.display}
                  </option>
                ))}
              </select>
            </label>
          </div>

          <p className="preview" title="так строка появится в заметке">
            {preview}
          </p>
          {warnings.map((w) => (
            <p key={w} className="warn small">
              {w}
            </p>
          ))}

          <div className="row">
            <button className="primary" disabled={!canSave} onClick={() => void save()}>
              Добавить
            </button>
            <button onClick={onCancel}>Отмена</button>
          </div>
        </>
      )}
    </section>
  );
}
