// Вкладка «Таймер» (v0.4): помидорка как отдельная функция — этапы, банк
// отдыха, разрывы, скипы, дневник дня, помидорка без таймера, «Закончить день».
// Экран построен вокруг кольца с отсчётом: в каждом состоянии одно основное
// действие, остальное появляется, только когда нужно.
// Старт по задаче чеклиста и подтверждение скипа перерыва — в оболочке (App).
import { useEffect, useState } from "react";
import type { FormEvent, ReactNode } from "react";
import {
  api,
  breakIcon,
  BREAK_KIND_LABEL,
  CATEGORY_LABEL,
  errorText,
  fmtClock,
  fmtDur,
  fmtTime,
  PAUSE_REASON_LABEL,
  plural,
  STATUS_LABEL,
} from "./api";
import type {
  Category,
  PauseReason,
  PendingStart,
  Run,
  Settings,
  Snapshot,
  UiBreakEvent,
  UiGap,
  UiSession,
} from "./api";

/// Заметка помидорки: сохраняет и сообщает исход записи результата под задачу.
export type SaveNote = (sessionId: string, text: string) => Promise<boolean>;

const MIN: [string, string, string] = ["минута", "минуты", "минут"];
const POMODORO: [string, string, string] = ["помидорка", "помидорки", "помидорок"];

export function TimerTab({
  snap,
  run,
  setSnap,
  startFocus,
  saveNote,
  timer,
}: {
  snap: Snapshot;
  run: Run;
  /// Снимок после действий, которые обрабатывают ошибки внутри вкладки.
  setSnap: (s: Snapshot) => void;
  startFocus: (p: PendingStart) => void;
  saveNote: SaveNote;
  /// Настройки таймера: длительность на пустом кольце и серия до длинного
  /// перерыва. `null`, пока настройки не прочитаны.
  timer: Settings["timer"] | null;
}) {
  const [manualOpen, setManualOpen] = useState(false);
  // Закрытие дня сжигает банк безвозвратно — спрашиваем, только если терять есть что.
  const [closeAsk, setCloseAsk] = useState(false);
  const closeDay = () => void run(() => api.closeDay());

  return (
    <>
      <Hero snap={snap} run={run} startFocus={startFocus} timer={timer} />
      <DayLog snap={snap} run={run} saveNote={saveNote} timer={timer} />
      <footer className="day-footer">
        <button className="link-btn" onClick={() => setManualOpen(true)}>
          ＋ Помидорка без таймера
        </button>
        <span aria-hidden="true">·</span>
        {snap.day_closed ? (
          <span className="closed-note">
            ✅ День закрыт
            {snap.burned_bank_min > 0 && ` — сгорело ${plural(snap.burned_bank_min, MIN)} отдыха`}
          </span>
        ) : (
          <button className="link-btn" onClick={() => (snap.bank_min > 0 ? setCloseAsk(true) : closeDay())}>
            🌙 Закончить день
          </button>
        )}
      </footer>
      {manualOpen && (
        <ManualDialog timer={timer} setSnap={setSnap} onClose={() => setManualOpen(false)} />
      )}
      {closeAsk && (
        <CloseDayDialog bankMin={snap.bank_min} onClose={() => setCloseAsk(false)} onConfirm={closeDay} />
      )}
    </>
  );
}

// ---------------------------------------------------------------------------
// Кольцо и действия текущего состояния
// ---------------------------------------------------------------------------

type RingTone = "idle" | "focus" | "paused" | "break";

const RING_R = 76;
const RING_LEN = 2 * Math.PI * RING_R;

/// Кольцо с отсчётом: `part` — доля прошедшего времени (0 — пустое кольцо).
function Ring({ tone, part, secs }: { tone: RingTone; part: number; secs: number }) {
  return (
    <div className={`ring ${tone}`}>
      <svg viewBox="0 0 168 168" aria-hidden="true">
        <circle className="ring-track" cx="84" cy="84" r={RING_R} />
        {part > 0 && (
          <circle
            className="ring-fill"
            cx="84"
            cy="84"
            r={RING_R}
            strokeDasharray={RING_LEN}
            strokeDashoffset={RING_LEN * (1 - Math.min(1, part))}
          />
        )}
      </svg>
      <div className="ring-time">{fmtClock(secs)}</div>
    </div>
  );
}

/// Серия до длинного перерыва: заполненные точки — завершённые помидорки,
/// контурная — идущая.
function Dots({ streak, every, running }: { streak: number; every: number; running: boolean }) {
  const done = streak % every;
  // Все помидорки серии сделаны, длинный перерыв ещё не взят.
  const full = !running && streak > 0 && done === 0;
  const title = full
    ? "Серия закрыта — положен длинный перерыв"
    : `До длинного перерыва: ${plural(every - done, POMODORO)}`;
  return (
    <span className="dots-wrap" title={title}>
      <span className="dots">
        {Array.from({ length: every }, (_, i) => (
          <span
            key={i}
            className={full || i < done ? "dot-i on" : running && i === done ? "dot-i now" : "dot-i"}
          />
        ))}
      </span>
      {" до длинного перерыва"}
    </span>
  );
}

function Hero({
  snap,
  run,
  startFocus,
  timer,
}: {
  snap: Snapshot;
  run: Run;
  startFocus: (p: PendingStart) => void;
  timer: Settings["timer"] | null;
}) {
  const [label, setLabel] = useState("");
  const [category, setCategory] = useState<Category | null>(null);
  const [pauseReason, setPauseReason] = useState<PauseReason>("internal");
  const [askVoid, setAskVoid] = useState(false);
  // «Другая задача» раскрыта, когда есть что продолжать.
  const [otherOpen, setOtherOpen] = useState(false);

  const phase = snap.phase;
  const proposed = snap.proposed_break;
  const bank = snap.bank_min;
  const focusMin = timer?.focus_min ?? 25;
  const longEvery = Math.max(1, timer?.long_every ?? 4);

  // Другая помидорка — вопрос об отмене прежней больше не висит.
  const sessionId = phase.kind === "focus" ? phase.session_id : null;
  useEffect(() => setAskVoid(false), [sessionId]);

  // Последняя завершённая помидорка с названием — кандидат «продолжить»: задача
  // чеклиста (с её строкой) или свободная подпись; категория — как у неё.
  const named = snap.sessions.filter(
    (s) => s.source === "timer" && s.label && (s.status === "completed" || s.status === "partial"),
  );
  const last = named[named.length - 1];
  const continueStart: PendingStart | null = last
    ? { label: last.label, taskLine: last.task_line, category: last.category }
    : null;

  let secs: number;
  let part = 0;
  let tone: RingTone;
  let cap: string;
  let sub: ReactNode;

  if (phase.kind === "focus") {
    const total = phase.planned_min * 60;
    secs = total - phase.elapsed_secs;
    part = phase.elapsed_secs / total;
    tone = phase.paused ? "paused" : "focus";
    cap = phase.paused
      ? `⏸ Пауза · ${phase.label || "без названия"}`
      : phase.label || "Помидорка без названия";
    sub = <Dots streak={snap.streak} every={longEvery} running />;
  } else if (phase.kind === "break") {
    secs = phase.remaining_secs;
    part = 1 - secs / (phase.duration_min * 60);
    tone = "break";
    cap = `${BREAK_KIND_LABEL[phase.break_kind]} · ${fmtDur(phase.duration_min)}`;
    sub = "отойди от экрана";
  } else if (proposed) {
    secs = proposed.duration_min * 60;
    tone = "break";
    cap = `${BREAK_KIND_LABEL[proposed.kind]} · ${fmtDur(proposed.duration_min)}`;
    sub = "помидорка засчитана — пора отдохнуть";
  } else {
    secs = focusMin * 60;
    tone = "idle";
    cap = `Помидорка · ${fmtDur(focusMin)}`;
    sub = snap.day_closed ? (
      "✅ день закрыт"
    ) : (
      <Dots streak={snap.streak} every={longEvery} running={false} />
    );
  }

  const takeBreak = () => void run((gr, asRest) => api.startBreak(gr ?? null, asRest ?? false));
  const takeBankBreak = () => void run((gr, asRest) => api.startBankBreak(gr ?? null, asRest ?? false));
  const start = (p: PendingStart) => {
    setLabel("");
    setCategory(null);
    startFocus(p);
  };

  return (
    <section className="card timer-card">
      <Ring tone={tone} part={part} secs={secs} />
      <div className="timer-cap">{cap}</div>
      <div className="timer-sub">{sub}</div>

      {phase.kind === "idle" && (
        <>
          {proposed && (
            <>
              <button className="btn-hero primary ok" onClick={takeBreak}>
                ☕ Начать перерыв — {fmtDur(proposed.duration_min)}
              </button>
              {bank > 0 && (
                <button className="btn-hero" onClick={takeBankBreak}>
                  🛌 {BREAK_KIND_LABEL.bank} — {fmtDur(bank)}
                </button>
              )}
              <div className="or">или работать, не отдохнув</div>
            </>
          )}

          {continueStart && (
            <button
              className={proposed || otherOpen ? "btn-hero continue" : "btn-hero primary continue"}
              title={continueStart.label ?? undefined}
              onClick={() => start(continueStart)}
            >
              ▶ Продолжить «{continueStart.label}»
            </button>
          )}
          {continueStart && !otherOpen && (
            <button className="link-btn" onClick={() => setOtherOpen(true)}>
              ▸ Другая задача
            </button>
          )}
          {(!continueStart || otherOpen) && (
            <StartForm
              focusInput={continueStart !== null}
              primary={!proposed && (otherOpen || continueStart === null)}
              label={label}
              category={category}
              onLabel={setLabel}
              onCategory={setCategory}
              onStart={() => start({ label: label.trim() || null, taskLine: null, category })}
            />
          )}

          {!proposed && bank > 0 && (
            <button className="btn-hero" onClick={takeBankBreak}>
              🛌 {BREAK_KIND_LABEL.bank} — {fmtDur(bank)}
            </button>
          )}
        </>
      )}

      {phase.kind === "focus" &&
        (askVoid ? (
          <div className="ask">
            <span>Отменить помидорку? Время не засчитается.</span>
            <div className="row">
              <button
                className="danger"
                onClick={() => {
                  setAskVoid(false);
                  void run(() => api.voidSession(null));
                }}
              >
                Да, отменить
              </button>
              <button onClick={() => setAskVoid(false)}>Оставить</button>
            </div>
          </div>
        ) : (
          <>
            {phase.paused && (
              <div className="cat-row">
                <span className="muted small">почему пауза</span>
                <div className="chips">
                  {(Object.keys(PAUSE_REASON_LABEL) as PauseReason[]).map((k) => (
                    <button
                      key={k}
                      type="button"
                      className={pauseReason === k ? "chip active" : "chip"}
                      onClick={() => setPauseReason(k)}
                    >
                      {PAUSE_REASON_LABEL[k]}
                    </button>
                  ))}
                </div>
              </div>
            )}
            <div className="btn-pair">
              {phase.paused ? (
                <button className="primary" onClick={() => void run(() => api.resumeFocus(pauseReason))}>
                  ▶ Продолжить
                </button>
              ) : (
                <button className="primary" onClick={() => void run(() => api.pauseFocus())}>
                  ⏸ Пауза
                </button>
              )}
              <button
                title="Засчитать помидорку, даже если время ещё не вышло"
                onClick={() => void run(() => api.completeFocus())}
              >
                ✓ Завершить
              </button>
            </div>
            <button className="link-btn danger" onClick={() => setAskVoid(true)}>
              ✕ Отменить помидорку
            </button>
          </>
        ))}

      {phase.kind === "break" && (
        <button className="btn-hero primary ok" onClick={() => void run(() => api.endBreak())}>
          ✓ Закончить перерыв
        </button>
      )}
    </section>
  );
}

/// Свободный старт: чем занимаешься (необязательно), категория, «Начать».
/// Enter в поле тоже запускает.
function StartForm({
  label,
  category,
  primary,
  focusInput,
  onLabel,
  onCategory,
  onStart,
}: {
  label: string;
  category: Category | null;
  /// Единственное основное действие экрана.
  primary: boolean;
  /// Поле получает фокус: форму только что раскрыли.
  focusInput: boolean;
  onLabel: (v: string) => void;
  onCategory: (c: Category | null) => void;
  onStart: () => void;
}) {
  return (
    <form
      className="start-form"
      onSubmit={(e) => {
        e.preventDefault();
        onStart();
      }}
    >
      <input
        autoFocus={focusInput}
        placeholder="Чем занимаешься? (необязательно)"
        value={label}
        onChange={(e) => onLabel(e.currentTarget.value)}
      />
      <div className="cat-row">
        <span className="muted small">категория</span>
        <div className="chips">
          {(Object.keys(CATEGORY_LABEL) as Category[]).map((k) => (
            <button
              key={k}
              type="button"
              className={category === k ? "chip active" : "chip"}
              onClick={() => onCategory(category === k ? null : k)}
            >
              {CATEGORY_LABEL[k]}
            </button>
          ))}
        </div>
      </div>
      <button type="submit" className={primary ? "btn-hero primary" : "btn-hero"}>
        ▶ Начать помидорку
      </button>
    </form>
  );
}

// ---------------------------------------------------------------------------
// Дневник дня
// ---------------------------------------------------------------------------

const STATUS_CLASS: Record<UiSession["status"], string> = {
  running: "st-running",
  paused: "st-paused",
  completed: "st-done",
  partial: "st-partial",
  void: "st-void",
};

type LogItem =
  | { kind: "session"; at: string; s: UiSession }
  | { kind: "break"; at: string; b: UiBreakEvent }
  | { kind: "gap"; at: string; g: UiGap };

/// «За сегодня»: помидорки, перерывы и разрывы одной лентой, свежие сверху —
/// идущая помидорка с кнопкой заметки остаётся в кадре при любой длине дня.
/// Пустого дня карточки нет — кольцо и так говорит, что делать.
function DayLog({
  snap,
  run,
  saveNote,
  timer,
}: {
  snap: Snapshot;
  run: Run;
  saveNote: SaveNote;
  timer: Settings["timer"] | null;
}) {
  const items: LogItem[] = [
    ...snap.sessions.map((s) => ({ kind: "session" as const, at: s.started_at, s })),
    ...snap.breaks.map((b) => ({ kind: "break" as const, at: b.at, b })),
    ...snap.gaps.map((g) => ({ kind: "gap" as const, at: g.started_at, g })),
  ].sort((a, b) => b.at.localeCompare(a.at));
  if (items.length === 0) return null;

  const done = snap.sessions.filter((s) => s.status === "completed" || s.status === "partial");
  const focusMin = done.reduce((a, s) => a + (s.actual_min ?? 0), 0);
  const hasStats = done.length > 0 || snap.bank_min > 0;

  return (
    <section className="card daylog">
      <h3 className="daylog-h">
        <span>За сегодня</span>
        {hasStats && (
          <span className="muted small">
            {done.length > 0 && <>🍅 {plural(done.length, POMODORO)} · {fmtDur(focusMin)}</>}
            {snap.bank_min > 0 && (
              <span title="Отдых, отложенный пропущенными перерывами. Можно взять одним перерывом; в конце дня сгорает">
                {done.length > 0 ? " · " : "🏦 "}
                банк {fmtDur(snap.bank_min)}
              </span>
            )}
          </span>
        )}
      </h3>
      <div className="log">
        {items.map((it, i) => {
          if (it.kind === "session") return <SessionRow key={it.s.id} s={it.s} run={run} saveNote={saveNote} />;
          if (it.kind === "break") {
            return (
              <div key={`b${i}`} className="log-row rest">
                <span className="log-time">{fmtTime(it.b.at)}</span>
                <div className="log-title">
                  {breakIcon(it.b.kind)} {breakText(it.b, timer)}
                </div>
              </div>
            );
          }
          const min = Math.round(
            (new Date(it.g.ended_at).getTime() - new Date(it.g.started_at).getTime()) / 60_000,
          );
          return (
            <div key={`g${i}`} className="log-row rest">
              <span className="log-time">
                {fmtTime(it.g.started_at)}–{fmtTime(it.g.ended_at)}
              </span>
              <div className="log-title">
                ⏳ {it.g.reason} · {fmtDur(min)} без таймера
              </div>
            </div>
          );
        })}
      </div>
    </section>
  );
}

/// Строка перерыва: взятый — с длительностью, пропущенный — куда ушли его минуты.
function breakText(b: UiBreakEvent, timer: Settings["timer"] | null): string {
  const name = BREAK_KIND_LABEL[b.kind];
  switch (b.action) {
    case "taken":
      return `${name} — ${fmtDur(b.duration_min)}`;
    case "skip_to_short":
    case "skip_to_long": {
      const base = b.kind === "long" ? (timer?.long_break_min ?? 15) : (timer?.short_break_min ?? 5);
      return `${name} пропущен — ${fmtDur(base)} в банк`;
    }
    case "skip_plain":
      return `${name} пропущен`;
  }
}

function SessionRow({ s, run, saveNote }: { s: UiSession; run: Run; saveNote: SaveNote }) {
  const [noteOpen, setNoteOpen] = useState(false);
  const time = `${fmtTime(s.started_at)}${s.ended_at ? `–${fmtTime(s.ended_at)}` : "…"}`;
  const live = s.status === "running" || s.status === "paused";
  // Обычная завершённая помидорка — без бейджа: бейджи только для исключений.
  const badge =
    live || s.status === "partial" || s.status === "void" ? (
      <span className={`badge ${STATUS_CLASS[s.status]}`}>{STATUS_LABEL[s.status]}</span>
    ) : s.source === "manual" ? (
      <span className="badge">без таймера</span>
    ) : null;
  const pauses = s.pauses
    .filter((p) => p.reason)
    .map((p) => (p.reason ? PAUSE_REASON_LABEL[p.reason] : ""))
    .join(", ");
  return (
    <div className={`log-row session ${STATUS_CLASS[s.status]}`}>
      <span className="log-time">{time}</span>
      <div className="log-main">
        <div className="log-title">
          {s.label || <i className="muted">без названия</i>}
          {badge}
          {s.task_line && <span className="badge dim" title="помидорка по задаче из «☀️ Сегодня»">📋</span>}
        </div>
        <div className="log-meta">
          <span className="nowrap">
            {s.actual_min === null
              ? s.status === "paused"
                ? "на паузе"
                : "идёт"
              : s.status === "partial"
                ? `${fmtDur(s.actual_min)} из ${fmtDur(s.planned_min)}`
                : fmtDur(s.actual_min)}
          </span>
          {pauses && <span>паузы: {pauses}</span>}
          <button className={s.note ? "note-btn has" : "note-btn empty"} onClick={() => setNoteOpen(true)}>
            {s.note || "📝 что сделано"}
          </button>
          <select
            className="cat-pill"
            value={s.category ?? ""}
            onChange={(e) => {
              const v = e.currentTarget.value as Category | "";
              void run(() => api.setCategory(s.id, v === "" ? "work" : v));
            }}
          >
            <option value="" disabled>
              категория
            </option>
            {Object.entries(CATEGORY_LABEL).map(([k, v]) => (
              <option key={k} value={k}>
                {v}
              </option>
            ))}
          </select>
        </div>
      </div>
      {noteOpen && (
        <NoteDialog
          title={`${time} · ${s.label || "без названия"}`}
          initial={s.note}
          onClose={() => setNoteOpen(false)}
          onSave={(note) => {
            setNoteOpen(false);
            if (note !== s.note) void saveNote(s.id, note);
          }}
        />
      )}
    </div>
  );
}

/// Большое поле «что сделано» (FR-8): заметка пишется в раскрытом окне,
/// а не в однострочном инпуте. Cmd+Enter — сохранить, Esc — закрыть.
function NoteDialog({
  title,
  initial,
  onClose,
  onSave,
}: {
  title: string;
  initial: string;
  onClose: () => void;
  onSave: (note: string) => void;
}) {
  const [text, setText] = useState(initial);
  return (
    <div className="overlay" onClick={onClose}>
      <div className="dialog note-dialog" onClick={(e) => e.stopPropagation()}>
        <h3>Что сделано</h3>
        <p>{title}</p>
        <textarea
          autoFocus
          rows={6}
          placeholder="результат помидорки — своими словами"
          value={text}
          onChange={(e) => setText(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) onSave(text.trim());
            if (e.key === "Escape") onClose();
          }}
        />
        <div className="row">
          <button className="primary" onClick={() => onSave(text.trim())}>
            Сохранить
          </button>
          <button onClick={onClose}>Отмена</button>
          <span className="muted small">Cmd+Enter — сохранить, Esc — закрыть</span>
        </div>
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------
// Диалоги: помидорка без таймера, конец дня
// ---------------------------------------------------------------------------

/// «Помидорка без таймера» (FR-7): редкое дело — открывается по ссылке, а не
/// живёт на главном экране. Время старта по умолчанию — «минус длительность».
function ManualDialog({
  timer,
  setSnap,
  onClose,
}: {
  timer: Settings["timer"] | null;
  setSnap: (s: Snapshot) => void;
  onClose: () => void;
}) {
  const defaultMin = timer?.focus_min ?? 25;
  const [minutes, setMinutes] = useState(defaultMin);
  const [time, setTime] = useState(() => hhmmAgo(defaultMin));
  const [label, setLabel] = useState("");
  const [category, setCategory] = useState<Category | "">("");
  const [error, setError] = useState<string | null>(null);
  const valid = /^\d{1,2}:\d{2}$/.test(time);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!valid || minutes <= 0) return;
    api
      .addManualSession(time, minutes, label.trim() || null, null, category || null)
      .then((snap) => {
        setSnap(snap);
        onClose();
      })
      .catch((e: unknown) => setError(errorText(e)));
  };

  return (
    <div className="overlay" onClick={onClose}>
      <form className="dialog" onClick={(e) => e.stopPropagation()} onSubmit={submit}>
        <h3>Помидорка без таймера</h3>
        <p className="muted">Работал, а таймер не запускал, — запиши, чтобы день был честным.</p>
        <label className="field">
          <span>Начал в</span>
          <input placeholder="ЧЧ:ММ" autoFocus value={time} onChange={(e) => setTime(e.currentTarget.value)} />
        </label>
        <label className="field">
          <span>Сколько минут</span>
          <input type="number" min={1} max={240} value={minutes} onChange={(e) => setMinutes(Number(e.currentTarget.value) || 0)} />
        </label>
        <label className="field">
          <span>Чем занимался</span>
          <input value={label} onChange={(e) => setLabel(e.currentTarget.value)} />
        </label>
        <label className="field">
          <span>Категория</span>
          <select value={category} onChange={(e) => setCategory(e.currentTarget.value as Category | "")}>
            <option value="">— не указана —</option>
            {Object.entries(CATEGORY_LABEL).map(([k, v]) => (
              <option key={k} value={k}>
                {v}
              </option>
            ))}
          </select>
        </label>
        {error && <p className="error inline">{error}</p>}
        <div className="row">
          <button type="submit" className="primary" disabled={!valid || minutes <= 0}>
            Добавить
          </button>
          <button type="button" onClick={onClose}>
            Отмена
          </button>
        </div>
      </form>
    </div>
  );
}

function hhmmAgo(minutes: number): string {
  const d = new Date(Date.now() - minutes * 60_000);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

function CloseDayDialog({
  bankMin,
  onClose,
  onConfirm,
}: {
  bankMin: number;
  onClose: () => void;
  onConfirm: () => void;
}) {
  return (
    <div className="overlay" onClick={onClose}>
      <div className="dialog" onClick={(e) => e.stopPropagation()}>
        <h3>Закончить день?</h3>
        <p>
          В банке отдыха {plural(bankMin, MIN)}. Если закончить день сейчас, они сгорят — или сначала
          отдохнуть их одним перерывом.
        </p>
        <div className="row">
          <button
            className="primary"
            onClick={() => {
              onClose();
              onConfirm();
            }}
          >
            🌙 Закончить день
          </button>
          <button onClick={onClose}>Отмена</button>
        </div>
      </div>
    </div>
  );
}
