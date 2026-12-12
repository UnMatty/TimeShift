// Обёртки над Tauri-командами и типы, зеркалящие serde-структуры Rust (snake_case).
import { invoke } from "@tauri-apps/api/core";

export type PauseReason = "internal" | "external" | "away";
export type Category = "work" | "personal" | "meeting";
export type BreakKind = "short" | "long" | "bank";
export type BreakAction = "taken" | "skip_to_short" | "skip_to_long" | "skip_plain";
export type ThoughtResolution = "note" | "task_draft" | "dismissed";
export type SessionStatus = "running" | "paused" | "completed" | "partial" | "void";
export type SessionSource = "timer" | "manual";

export interface UiPause {
  started_at: string;
  ended_at: string | null;
  reason: PauseReason | null;
}

export interface UiSession {
  id: string;
  started_at: string;
  ended_at: string | null;
  planned_min: number;
  actual_min: number | null;
  status: SessionStatus;
  category: Category | null;
  note: string;
  label: string | null;
  source: SessionSource;
  /// Точная строка задачи в «☀️ Сегодня», если помидорка шла по задаче чеклиста.
  task_line: string | null;
  pauses: UiPause[];
}

export interface UiGap {
  started_at: string;
  ended_at: string;
  reason: string;
}

export interface UiThought {
  id: string;
  created_at: string;
  text: string;
  resolved: boolean;
  resolution: ThoughtResolution | null;
}

export interface UiBreakEvent {
  at: string;
  kind: BreakKind;
  action: BreakAction;
  banked_min: number;
  duration_min: number;
}

export type PhaseView =
  | { kind: "idle" }
  | {
      kind: "focus";
      session_id: string;
      label: string | null;
      planned_min: number;
      elapsed_secs: number;
      paused: boolean;
      pauses: UiPause[];
    }
  | { kind: "break"; break_kind: BreakKind; remaining_secs: number; duration_min: number };

export interface ProposedBreak {
  kind: BreakKind;
  duration_min: number;
}

export interface Snapshot {
  phase: PhaseView;
  bank_min: number;
  streak: number;
  day: string;
  day_closed: boolean;
  burned_bank_min: number;
  sessions: UiSession[];
  gaps: UiGap[];
  thoughts: UiThought[];
  breaks: UiBreakEvent[];
  proposed_break: ProposedBreak | null;
}

// --- Чеклист «☀️ Сегодня» (v0.4) ------------------------------------------

export type TodayStatus = "online" | "cached" | "not_configured";

export interface JiraLink {
  key: string;
  url: string | null;
}

export interface UiResult {
  /// Точная строка заметки — ключ для правки.
  line: string;
  text: string;
}

export interface UiTask {
  /// Точная строка заметки — ключ для правок.
  line: string;
  done: boolean;
  marker: string | null;
  /// Полный текст без чекбокса и маркера.
  text: string;
  /// Короткий заголовок для списка.
  short: string;
  links: string[];
  jira: JiraLink[];
  due: string | null;
  overdue: boolean;
  results: UiResult[];
  context: string[];
}

export interface UiSection {
  /// Заголовок без `## ` — ключ для добавления задачи.
  header: string;
  display: string;
  tasks: UiTask[];
}

export interface UiTarget {
  header: string;
  display: string;
}

export interface TodayView {
  status: TodayStatus;
  day: string;
  done: number;
  total: number;
  /// Хеш текста заметки: не изменился — список можно не перерисовывать.
  hash: string;
  sections: UiSection[];
  targets: UiTarget[];
}

export interface SearchHit {
  path: string;
  title: string;
  name_match: boolean;
}

/// Заметка помидорки: снимок таймера и почему результат не попал под задачу.
export interface NoteOutcome {
  snap: Snapshot;
  notice: string | null;
}

/// Ключ задачи, не меняющийся при постановке галочки: строка без состояния чекбокса.
export function taskKey(line: string): string {
  return line.replace(/^(\s*- \[)[ xX]\]/, "$1 ]");
}

export interface Settings {
  timer: {
    focus_min: number;
    short_break_min: number;
    long_break_min: number;
    long_every: number;
    gap_threshold_min: number;
  };
  autostart: boolean;
  always_on_top: boolean;
  hotkey_today: string;
  hotkey_park: string;
  /// Какой хоткей не зарегистрировался (занят другим приложением или не распознан).
  hotkey_error: string | null;
  vault_enabled: boolean;
  vault_api_url: string | null;
  vault_api_key: string | null;
  vault_today_path: string;
  vault_active: boolean;
}

/// Ошибка команды: структурированный вопрос о разрыве или текст.
export type CmdError = { kind: "gap_needed"; minutes: number } | { kind: "message"; text: string };

/// Запуск операции: при NeedGap оболочка спросит причину разрыва и повторит вызов.
export type Run = (fn: (gapReason?: string, asRest?: boolean) => Promise<Snapshot>) => Promise<void>;

/// Что запускает «Начать помидорку»: свободная подпись и/или задача чеклиста
/// (`taskLine` — точная строка в «☀️ Сегодня»; тогда `label` — короткий заголовок).
export type PendingStart = { label: string | null; taskLine: string | null; category: Category | null };

export function isCmdError(e: unknown): e is CmdError {
  return typeof e === "object" && e !== null && "kind" in e;
}

/// Текст ошибки для показа владельцу.
export function errorText(e: unknown): string {
  if (isCmdError(e)) return e.kind === "message" ? e.text : "нужна причина разрыва";
  return String(e);
}

export const api = {
  getSnapshot: () => invoke<Snapshot>("get_snapshot"),
  startFocus: (
    label: string | null,
    gap_reason: string | null,
    gap_as_rest: boolean,
    category: Category | null,
    task_line: string | null,
  ) =>
    invoke<Snapshot>("start_focus", {
      label,
      gapReason: gap_reason,
      gapAsRest: gap_as_rest,
      category,
      taskLine: task_line,
    }),
  pauseFocus: () => invoke<Snapshot>("pause_focus"),
  resumeFocus: (reason: PauseReason) => invoke<Snapshot>("resume_focus", { reason }),
  completeFocus: () => invoke<Snapshot>("complete_focus"),
  voidSession: (reason: string | null) => invoke<Snapshot>("void_session", { reason }),
  startBreak: (gap_reason: string | null, gap_as_rest: boolean) =>
    invoke<Snapshot>("start_break", { gapReason: gap_reason, gapAsRest: gap_as_rest }),
  startBankBreak: (gap_reason: string | null, gap_as_rest: boolean) =>
    invoke<Snapshot>("start_bank_break", { gapReason: gap_reason, gapAsRest: gap_as_rest }),
  skipBreak: (action: BreakAction) => invoke<Snapshot>("skip_break", { action }),
  endBreak: () => invoke<Snapshot>("end_break"),
  parkThought: (text: string) => invoke<Snapshot>("park_thought", { text }),
  resolveThought: (thoughtId: string, resolution: ThoughtResolution) =>
    invoke<Snapshot>("resolve_thought", { thoughtId, resolution }),
  /// Заметка помидорки; если она шла по задаче чеклиста — результат пишется под задачу.
  setNote: (sessionId: string, note: string) => invoke<NoteOutcome>("set_note", { sessionId, note }),
  setCategory: (sessionId: string, category: Category) => invoke<Snapshot>("set_category", { sessionId, category }),
  addManualSession: (
    startedAt: string,
    minutes: number,
    label: string | null,
    note: string | null,
    category: Category | null,
  ) => invoke<Snapshot>("add_manual_session", { startedAt, minutes, label, note, category }),
  closeDay: () => invoke<Snapshot>("close_day"),
  todayLoad: () => invoke<TodayView>("today_load"),
  /// `done` — целевое состояние галочки.
  todayToggle: (taskLine: string, done: boolean) => invoke<TodayView>("today_toggle", { taskLine, done }),
  todayAddResult: (taskLine: string, text: string) => invoke<TodayView>("today_add_result", { taskLine, text }),
  /// Пустой текст удаляет подстроку результата.
  todayEditResult: (oldLine: string, text: string) => invoke<TodayView>("today_edit_result", { oldLine, text }),
  /// Строку задачи по конвенции собирает приложение.
  todayAddTask: (section: string, marker: string | null, text: string, link: string | null, due: string | null) =>
    invoke<TodayView>("today_add_task", { section, marker, text, link, due }),
  /// Правка текста задачи: маркер и текст при прежней галочке.
  todayEditTask: (taskLine: string, marker: string | null, text: string) =>
    invoke<TodayView>("today_edit_task", { taskLine, marker, text }),
  /// Удаляет задачу вместе с её подстроками (результаты, контекст).
  todayRemoveTask: (taskLine: string) => invoke<TodayView>("today_remove_task", { taskLine }),
  vaultSearch: (query: string) => invoke<SearchHit[]>("vault_search", { query }),
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (s: Settings) =>
    invoke<Settings>("save_settings", {
      focusMin: s.timer.focus_min,
      shortBreakMin: s.timer.short_break_min,
      longBreakMin: s.timer.long_break_min,
      longEvery: s.timer.long_every,
      gapThresholdMin: s.timer.gap_threshold_min,
      autostart: s.autostart,
      alwaysOnTop: s.always_on_top,
      hotkeyToday: s.hotkey_today,
      hotkeyPark: s.hotkey_park,
      vaultEnabled: s.vault_enabled,
      vaultApiUrl: s.vault_api_url,
      vaultApiKey: s.vault_api_key,
      vaultTodayPath: s.vault_today_path,
    }),
  setAlwaysOnTop: (on: boolean) => invoke<Settings>("set_always_on_top", { on }),
};

// ---------------------------------------------------------------------------
// Форматирование
// ---------------------------------------------------------------------------

export function fmtClock(secs: number): string {
  const s = Math.max(0, Math.floor(secs));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

export function fmtTime(iso: string): string {
  const d = new Date(iso);
  return d.toLocaleTimeString("ru-RU", { hour: "2-digit", minute: "2-digit" });
}

/// Длительность по-человечески: `25 мин`, `1 ч`, `1 ч 15 мин`.
export function fmtDur(min: number): string {
  const h = Math.floor(min / 60);
  const m = min % 60;
  if (h === 0) return `${m} мин`;
  if (m === 0) return `${h} ч`;
  return `${h} ч ${m} мин`;
}

/// Число с существительным в верном падеже: `5 минут`, `2 минуты`, `21 минута`.
export function plural(n: number, forms: [string, string, string]): string {
  const n10 = n % 10;
  const n100 = n % 100;
  const idx =
    n10 === 1 && n100 !== 11 ? 0 : n10 >= 2 && n10 <= 4 && (n100 < 12 || n100 > 14) ? 1 : 2;
  return `${n} ${forms[idx]}`;
}

export const STATUS_LABEL: Record<SessionStatus, string> = {
  running: "идёт",
  paused: "пауза",
  completed: "завершена",
  partial: "досрочно",
  void: "отменена",
};

export const CATEGORY_LABEL: Record<Category, string> = {
  work: "работа",
  personal: "личное",
  meeting: "встреча",
};

export const BREAK_KIND_LABEL: Record<BreakKind, string> = {
  short: "Перерыв",
  long: "Длинный перерыв",
  bank: "Перерыв на весь банк",
};

export function breakIcon(kind: BreakKind): string {
  return kind === "long" ? "☕" : kind === "bank" ? "🛌" : "💬";
}

export const PAUSE_REASON_LABEL: Record<PauseReason, string> = {
  internal: "сам отвлёкся",
  external: "отвлекли",
  away: "отошёл",
};

export const RESOLUTION_LABEL: Record<ThoughtResolution, string> = {
  note: "в заметку",
  task_draft: "черновик задачи",
  dismissed: "убрана",
};
