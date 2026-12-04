// Вкладка «Парковка»: мысль по хоткею из любого приложения, разбор — позже.
import { useEffect, useRef, useState } from "react";
import { api, RESOLUTION_LABEL } from "./api";
import type { Run, Snapshot } from "./api";

export function ParkingTab({
  snap,
  run,
  onMakeTask,
}: {
  snap: Snapshot;
  run: Run;
  /// Превратить мысль в задачу чеклиста (форма добавления с текстом мысли);
  /// пока не сохранена — мысль остаётся неразобранной.
  onMakeTask?: (thoughtId: string, text: string) => void;
}) {
  const [text, setText] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);
  useEffect(() => inputRef.current?.focus(), []);

  const unresolved = snap.thoughts.filter((t) => !t.resolved);
  const resolved = [...snap.thoughts.filter((t) => t.resolved)].reverse();

  return (
    <section className="card">
      <h3>Парковка мыслей (хоткей — в настройках)</h3>
      <div className="row">
        <input
          ref={inputRef}
          className="grow"
          placeholder="мысль, которая лезет в голову посреди помидорки"
          value={text}
          onChange={(e) => setText(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && text.trim()) {
              void run(() => api.parkThought(text));
              setText("");
            }
          }}
        />
        <button
          className="primary"
          disabled={!text.trim()}
          onClick={() => {
            void run(() => api.parkThought(text));
            setText("");
          }}
        >
          + припарковать
        </button>
      </div>

      <h4>Ждут разбора ({unresolved.length})</h4>
      {unresolved.length === 0 && <p className="muted">Чисто. Ничего не висит.</p>}
      <div className="thoughts">
        {unresolved.map((t) => (
          <div key={t.id} className="thought">
            <span className="t-text">{t.text}</span>
            <span className="t-actions">
              <button onClick={() => void run(() => api.resolveThought(t.id, "note"))}>{RESOLUTION_LABEL.note}</button>
              <button onClick={() => (onMakeTask ? onMakeTask(t.id, t.text) : void run(() => api.resolveThought(t.id, "task_draft")))}>
                {RESOLUTION_LABEL.task_draft}
              </button>
              <button onClick={() => void run(() => api.resolveThought(t.id, "dismissed"))}>убрать</button>
            </span>
          </div>
        ))}
      </div>

      {resolved.length > 0 && (
        <details>
          <summary>Разобрано ({resolved.length})</summary>
          <div className="thoughts">
            {resolved.map((t) => (
              <div key={t.id} className="thought resolved">
                <span className="t-text">
                  {t.text} <i className="muted">— {t.resolution && RESOLUTION_LABEL[t.resolution]}</i>
                </span>
              </div>
            ))}
          </div>
        </details>
      )}
    </section>
  );
}
