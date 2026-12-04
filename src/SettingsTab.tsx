// Вкладка «Настройки»: таймер, автозапуск, хоткеи, «поверх остальных», Obsidian.
// Черновик правится локально, «Сохранить» пишет конфиг и перерегистрирует хоткеи.
import { useEffect, useState } from "react";
import { api } from "./api";
import type { Settings } from "./api";

const HOTKEY_HINT = "формат Tauri: Cmd+Option+Space, CmdOrCtrl+Shift+P, Alt+F2";

export function SettingsTab({
  settings,
  onSaved,
}: {
  settings: Settings | null;
  onSaved: (s: Settings) => void;
}) {
  const [draft, setDraft] = useState<Settings | null>(settings);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => setDraft(settings), [settings]);

  if (!draft) return <p className="muted">Загрузка…</p>;
  const t = draft.timer;
  const num = (k: keyof Settings["timer"], label: string) => (
    <label className="setting">
      <span>{label}</span>
      <input
        type="number"
        min={1}
        value={t[k]}
        onChange={(e) => {
          const v = Number(e.currentTarget.value) || 1;
          setDraft({ ...draft, timer: { ...t, [k]: v } });
          setSaved(false);
        }}
      />
    </label>
  );
  const toggle = (key: "autostart" | "vault_enabled", label: string) => (
    <label className="check">
      <input
        type="checkbox"
        checked={draft[key]}
        onChange={(e) => {
          setDraft({ ...draft, [key]: e.currentTarget.checked });
          setSaved(false);
        }}
      />
      {label}
    </label>
  );
  const text = (key: "hotkey_today" | "hotkey_park" | "vault_api_url" | "vault_api_key" | "vault_today_path", label: string, props: { placeholder?: string; type?: string } = {}) => (
    <label className="setting">
      <span>{label}</span>
      <input
        type={props.type ?? "text"}
        placeholder={props.placeholder}
        value={draft[key] ?? ""}
        onChange={(e) => {
          setDraft({ ...draft, [key]: e.currentTarget.value });
          setSaved(false);
        }}
      />
    </label>
  );

  return (
    <>
      <section className="card">
        <h3>Таймер</h3>
        <p className="muted">Классика 25/5/15, длинный после 4 помидорок.</p>
        <div className="grid">
          {num("focus_min", "помидорка, мин")}
          {num("short_break_min", "короткий перерыв, мин")}
          {num("long_break_min", "длинный перерыв, мин")}
          {num("long_every", "длинный после N помидорок")}
          {num("gap_threshold_min", "спрашивать после простоя, мин")}
        </div>
        {toggle("autostart", "запускать вместе с macOS")}
      </section>

      <section className="card">
        <h3>Хоткеи</h3>
        <p className="muted small">{HOTKEY_HINT}</p>
        {text("hotkey_today", "чеклист «☀️ Сегодня»", { placeholder: "CmdOrCtrl+Alt+Space" })}
        {text("hotkey_park", "парковка мысли", { placeholder: "CmdOrCtrl+Alt+P" })}
        {draft.hotkey_error && <p className="error inline">{draft.hotkey_error}</p>}
      </section>

      <section className="card">
        <h3>Obsidian</h3>
        <p className="muted">
          Чеклист — это заметка «☀️ Сегодня» в хранилище; приложение читает и правит её через Local REST API.
          Без ключей чеклист недоступен, таймер и парковка работают.
        </p>
        {toggle("vault_enabled", "модуль Obsidian включён")}
        {text("vault_api_url", "Local REST API (URL)", { placeholder: "https://127.0.0.1:27124" })}
        {text("vault_api_key", "ключ плагина", { type: "password" })}
        {text("vault_today_path", "заметка чеклиста", { placeholder: "☀️ Сегодня.md" })}
        {!draft.vault_active && <p className="muted small">нужны и URL, и ключ — иначе модуль считается неактивным</p>}
      </section>

      <section className="card">
        <div className="row">
          <button
            className="primary"
            onClick={() =>
              void api
                .saveSettings(draft)
                .then((s) => {
                  onSaved(s);
                  setSaved(true);
                  setError(null);
                })
                .catch((e) => setError(String(e)))
            }
          >
            Сохранить
          </button>
          {saved && <span className="muted">сохранено</span>}
        </div>
        {error && <p className="error inline">{error}</p>}
        <p className="muted small">Секреты — в ~/.timeshift/config.toml.</p>
      </section>
    </>
  );
}
