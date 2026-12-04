// TimeShift — оболочка панели: вкладки «☀️ Сегодня», «Таймер», «Парковка»,
// «Настройки»; диалоги разрыва и скипа перерыва; общий запуск фокуса.
// Все операции идут через api.ts; состояние таймера приходит событием tick из Rust.
import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, errorText, fmtClock, fmtDur, isCmdError, plural, taskKey } from "./api";
import type { BreakAction, PendingStart, Settings, Snapshot, TodayView } from "./api";
import { ParkingTab } from "./ParkingTab";
import { SettingsTab } from "./SettingsTab";
import { TimerTab } from "./TimerTab";
import { TodayTab } from "./TodayTab";
import "./App.css";

type Tab = "today" | "timer" | "parking" | "settings";

const TABS: [Tab, string][] = [
  ["today", "☀️ Сегодня"],
  ["timer", "🍅 Таймер"],
  ["parking", "💭 Парковка"],
  ["settings", "⚙️"],
];

type NoticeKind = "ok" | "fail";

export default function App() {
  const [tab, setTab] = useState<Tab>("today");
  const [snap, setSnap] = useState<Snapshot | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [error, setError] = useState<string | null>(null);
  // Итог действия с чеклистом (результат записан / не записан) — гаснет сам.
  // Неудача — красным: строка изменилась в Obsidian или хранилище недоступно.
  const [notice, setNotice] = useState<{ text: string; kind: NoticeKind } | null>(null);
  const ok = useCallback((text: string) => setNotice({ text, kind: "ok" }), []);
  const fail = useCallback((text: string) => setNotice({ text, kind: "fail" }), []);

  // Чеклист «☀️ Сегодня»: снимок заметки и ошибка его чтения.
  const [today, setToday] = useState<TodayView | null>(null);
  const [todayError, setTodayError] = useState<string | null>(null);
  // Черновик задачи из парковки.
  const [draftTask, setDraftTask] = useState<{ text: string; thoughtId: string } | null>(null);
  // Помидорка по задаче завершилась — раскрыть поле заметки под ней.
  const [notePrompt, setNotePrompt] = useState<{ key: string; sessionId: string } | null>(null);
  const seenPrompts = useRef<Set<string> | null>(null);

  // Вопрос о разрыве (FR-4): ждёт ответа «где был?» перед стартом этапа.
  const [gap, setGap] = useState<{
    minutes: number;
    run: (reason: string, asRest: boolean) => void;
  } | null>(null);

  // Подтверждение «старт фокуса без отдыха», когда перерыв ещё не взят.
  const [confirmSkip, setConfirmSkip] = useState<PendingStart | null>(null);
  // Куда уходят минуты пропущенного перерыва: в банк (по умолчанию) или в никуда.
  const [skipBank, setSkipBank] = useState(true);

  // Операция — функция от причины разрыва: при GapNeeded она вызовется повторно.
  const run = useCallback(async (fn: (gapReason?: string, asRest?: boolean) => Promise<Snapshot>) => {
    try {
      setSnap(await fn(undefined, false));
      setError(null);
    } catch (e) {
      if (isCmdError(e)) {
        if (e.kind === "gap_needed") {
          setGap({
            minutes: e.minutes,
            run: (reason, asRest) => {
              setGap(null);
              void run(() => fn(reason, asRest));
            },
          });
        } else {
          setError(e.text);
        }
      } else {
        setError(String(e));
      }
    }
  }, []);

  // Чеклист: свежее чтение; не изменился — состояние не трогаем.
  const refreshToday = useCallback(async () => {
    try {
      const view = await api.todayLoad();
      setToday((prev) => (prev && prev.hash === view.hash && prev.status === view.status ? prev : view));
      setTodayError(null);
    } catch (e) {
      setTodayError(errorText(e));
    }
  }, []);

  // Правка чеклиста: успех — список из ответа; неудача — причина и свежий список
  // (обычно строка изменилась в Obsidian между чтением и действием).
  const mutateToday = useCallback(
    async (fn: () => Promise<TodayView>): Promise<boolean> => {
      try {
        setToday(await fn());
        setTodayError(null);
        return true;
      } catch (e) {
        fail(errorText(e));
        void refreshToday();
        return false;
      }
    },
    [refreshToday, fail],
  );

  // Заметка помидорки: если помидорка шла по задаче — результат пишется под задачу.
  const saveNote = useCallback(
    async (sessionId: string, text: string): Promise<boolean> => {
      try {
        const outcome = await api.setNote(sessionId, text);
        setSnap(outcome.snap);
        if (outcome.notice) ok(outcome.notice);
        else if (text) ok("📝 результат записан под задачу в «☀️ Сегодня»");
        void refreshToday();
        return true;
      } catch (e) {
        fail(errorText(e));
        return false;
      }
    },
    [refreshToday, ok, fail],
  );

  // Новозавершённая помидорка без заметки — предложить её написать. Один раз на
  // сессию; те, что уже висели при старте, не спрашиваем. Панель скрыта или в
  // ней печатают — только чип на строке, фокус из-под рук не забираем.
  const trackNotePrompts = useCallback((s: Snapshot) => {
    const pending = s.sessions.filter(
      (x) => (x.status === "completed" || x.status === "partial") && x.task_line && !x.note,
    );
    if (seenPrompts.current === null) {
      seenPrompts.current = new Set(pending.map((x) => x.id));
      return;
    }
    const active = document.activeElement;
    const typing =
      document.hasFocus() && active instanceof HTMLElement && ["INPUT", "TEXTAREA"].includes(active.tagName);
    for (const x of pending) {
      if (seenPrompts.current.has(x.id)) continue;
      seenPrompts.current.add(x.id);
      if (document.visibilityState === "visible" && !typing) {
        setNotePrompt({ key: taskKey(x.task_line ?? ""), sessionId: x.id });
        setTab("today");
      }
    }
  }, []);

  const todayActive = tab === "today";
  useEffect(() => {
    void api
      .getSnapshot()
      .then((s) => {
        setSnap(s);
        trackNotePrompts(s);
      })
      .catch(() => undefined);
    void api.getSettings().then(setSettings).catch(() => setSettings(null));
    const unlisteners = [
      listen<Snapshot>("tick", (e) => {
        setSnap(e.payload);
        trackNotePrompts(e.payload);
      }),
      // Хоткеи и трей открывают панель на нужной вкладке.
      listen<string>("show-tab", (e) => {
        if (TABS.some(([key]) => key === e.payload)) setTab(e.payload as Tab);
      }),
    ];
    return () => void unlisteners.forEach((p) => void p.then((un) => un()));
  }, [trackNotePrompts]);

  // Чеклист обновляется: при открытии панели и вкладки, на фокусе окна и каждые
  // 10 секунд, пока панель видима. Открытое поле ввода это не сбивает: строка
  // задачи не меняется, элемент списка не пересоздаётся.
  useEffect(() => {
    void refreshToday();
    const onFocus = () => void refreshToday();
    const onVisible = () => {
      if (document.visibilityState === "visible") void refreshToday();
    };
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onVisible);
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") void refreshToday();
    }, 10_000);
    return () => {
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", onVisible);
      window.clearInterval(timer);
    };
  }, [refreshToday, todayActive]);

  useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(() => setNotice(null), 8000);
    return () => window.clearTimeout(timer);
  }, [notice]);

  const doStart = (p: PendingStart) =>
    void run((gr, asRest) => api.startFocus(p.label, gr ?? null, asRest ?? false, p.category, p.taskLine));

  // Старт фокуса: если перерыв после помидорки ещё не взят — сначала подтверждение.
  const startFocus = (p: PendingStart) => {
    if (snap?.proposed_break) {
      setSkipBank(true);
      setConfirmSkip(p);
    } else doStart(p);
  };

  // Скип выполняется один раз, вне `run`: иначе повтор после диалога разрыва
  // снова скипал бы уже потреблённый перерыв. В банк минуты идут тому перерыву,
  // который и был предложен (FR-5).
  const skipAndStartFocus = async (p: PendingStart) => {
    const kind: BreakAction = !skipBank
      ? "skip_plain"
      : snap?.proposed_break?.kind === "long"
        ? "skip_to_long"
        : "skip_to_short";
    try {
      await api.skipBreak(kind);
    } catch (e) {
      setError(errorText(e));
      return;
    }
    doStart(p);
  };

  if (!snap) {
    return <main className="loading">Загрузка…</main>;
  }
  const bank = snap.bank_min;
  const proposed = snap.proposed_break;

  // Отсчёт на вкладке «Таймер», пока открыт другой экран: идущая помидорка
  // (например, запущенная по задаче чеклиста) видна отовсюду.
  const clock =
    snap.phase.kind === "focus"
      ? {
          text: fmtClock(snap.phase.planned_min * 60 - snap.phase.elapsed_secs),
          tone: snap.phase.paused ? "paused" : "focus",
        }
      : snap.phase.kind === "break"
        ? { text: fmtClock(snap.phase.remaining_secs), tone: "break" }
        : null;

  return (
    <main className="app">
      <header className="topbar">
        <nav>
          {TABS.map(([key, label]) => {
            // Пока что-то идёт и открыт другой экран, вкладка таймера — иконка
            // с отсчётом: так шапка помещается и с точкой у «Парковки».
            const live = tab !== "timer" && clock;
            return (
              <button
                key={key}
                className={tab === key ? "tab active" : "tab"}
                title={key === "timer" && live ? label : undefined}
                onClick={() => setTab(key)}
              >
                {key === "timer" && live ? (
                  <>
                    🍅<span className={`tab-clock ${live.tone}`}>{live.text}</span>
                  </>
                ) : (
                  label
                )}
                {key === "parking" && snap.thoughts.some((t) => !t.resolved) && <span className="dot" />}
              </button>
            );
          })}
        </nav>
        <button
          className={settings?.always_on_top ? "pin active" : "pin"}
          title="Поверх остальных окон"
          onClick={() => void api.setAlwaysOnTop(!settings?.always_on_top).then(setSettings)}
        >
          📌
        </button>
      </header>

      {error && (
        <div className="banner danger" onClick={() => setError(null)}>
          {error} — нажмите, чтобы скрыть
        </div>
      )}
      {todayError && (
        <div className="banner danger" onClick={() => setTodayError(null)}>
          {todayError}
        </div>
      )}
      {notice && (
        <div className={`banner ${notice.kind === "fail" ? "danger" : "info"}`} onClick={() => setNotice(null)}>
          {notice.text}
        </div>
      )}

      {gap && (
        <GapDialog minutes={gap.minutes} bankMin={bank} onAnswer={(reason, asRest) => gap.run(reason, asRest)} />
      )}

      {confirmSkip && proposed && (
        <div className="overlay" onClick={() => setConfirmSkip(null)}>
          <div className="dialog" onClick={(e) => e.stopPropagation()}>
            <h3>Работать без перерыва?</h3>
            <p>После помидорки положен перерыв — {fmtDur(proposed.duration_min)}.</p>
            <div className="opts">
              <label className="opt">
                <input type="radio" checked={skipBank} onChange={() => setSkipBank(true)} />
                <span>
                  Отложить его в банк — в нём станет {fmtDur(bank + proposed.duration_min)}. Их можно будет взять
                  позже одним перерывом; в конце дня банк сгорает.
                </span>
              </label>
              <label className="opt">
                <input type="radio" checked={!skipBank} onChange={() => setSkipBank(false)} />
                <span>Просто пропустить, ничего не откладывать.</span>
              </label>
            </div>
            <div className="row">
              <button
                className="primary"
                onClick={() => {
                  const pending = confirmSkip;
                  setConfirmSkip(null);
                  void skipAndStartFocus(pending);
                }}
              >
                ▶ Начать без перерыва
              </button>
              <button
                onClick={() => {
                  setConfirmSkip(null);
                  void run((gr, asRest) => api.startBreak(gr ?? null, asRest ?? false));
                }}
              >
                ☕ Лучше отдохнуть
              </button>
            </div>
          </div>
        </div>
      )}

      {tab === "today" && (
        <TodayTab
          today={today}
          snap={snap}
          refresh={() => void refreshToday()}
          mutate={mutateToday}
          startFocus={startFocus}
          onOpenTimer={() => setTab("timer")}
          saveSessionNote={saveNote}
          draft={draftTask}
          onDraftSaved={() => {
            // Задача из мысли записана — мысль разобрана.
            if (draftTask) {
              void api
                .resolveThought(draftTask.thoughtId, "task_draft")
                .then(setSnap)
                .catch(() => undefined);
            }
            setDraftTask(null);
          }}
          onDraftClosed={() => setDraftTask(null)}
          notePrompt={notePrompt}
          onNotePromptDone={() => setNotePrompt(null)}
        />
      )}
      {tab === "timer" && (
        <TimerTab
          snap={snap}
          run={run}
          setSnap={setSnap}
          startFocus={startFocus}
          saveNote={saveNote}
          timer={settings?.timer ?? null}
        />
      )}
      {tab === "parking" && (
        <ParkingTab
          snap={snap}
          run={run}
          onMakeTask={(thoughtId, text) => {
            setDraftTask({ text, thoughtId });
            setTab("today");
          }}
        />
      )}
      {tab === "settings" && <SettingsTab settings={settings} onSaved={setSettings} />}
    </main>
  );
}

function GapDialog({
  minutes,
  bankMin,
  onAnswer,
}: {
  minutes: number;
  bankMin: number;
  onAnswer: (reason: string, asRest: boolean) => void;
}) {
  const [reason, setReason] = useState("обед");
  const [other, setOther] = useState("");
  const restMin = Math.min(minutes, bankMin);
  const answer = (asRest: boolean) => onAnswer(other.trim() || reason, asRest);
  return (
    <div className="overlay">
      <div className="dialog">
        <h3>Таймер стоял {plural(minutes, ["минуту", "минуты", "минут"])}</h3>
        <p>Что это было? Ответ нужен, чтобы честно учесть время без таймера.</p>
        <div className="chips">
          {["обед", "встреча", "потерял ритм"].map((r) => (
            <button key={r} className={reason === r ? "chip active" : "chip"} onClick={() => setReason(r)}>
              {r}
            </button>
          ))}
        </div>
        <input placeholder="другое — своими словами" value={other} onChange={(e) => setOther(e.currentTarget.value)} />
        <div className="row">
          <button className="primary" onClick={() => answer(false)}>
            Учесть и продолжить
          </button>
          {restMin > 0 && <button onClick={() => answer(true)}>☕ Это был отдых — минус {fmtDur(restMin)} из банка</button>}
        </div>
        {restMin > 0 && restMin < minutes && (
          <p className="muted small">Из банка спишется {fmtDur(restMin)}, остальное запишется как время без таймера.</p>
        )}
      </div>
    </div>
  );
}
