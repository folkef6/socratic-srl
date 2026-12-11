import { useEffect, useState, type FormEvent } from "react";

import { api, errorText, type Effort, type Settings, type SettingsView } from "./api.ts";
import type { Go } from "./App.tsx";

const EFFORTS: { value: Effort; label: string }[] = [
  { value: "low", label: "Low - fastest replies" },
  { value: "medium", label: "Medium - quick, and enough for most questions (default)" },
  { value: "high", label: "High - more thought before each reply" },
  { value: "xhigh", label: "Extra high" },
  { value: "max", label: "Max - slowest" },
];

export function SettingsPage({ go }: { go: Go }) {
  const [view, setView] = useState<SettingsView | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api
      .settings()
      .then((view) => {
        setView(view);
        setSettings(view.settings);
      })
      .catch((e) => setError(errorText(e)));
  }, []);

  async function save(event: FormEvent) {
    event.preventDefault();
    if (!settings) return;
    setError(null);
    try {
      setSettings(await api.saveSettings(settings));
      setSaved(true);
    } catch (e) {
      setError(errorText(e));
    }
  }

  const change = (patch: Partial<Settings>) => {
    setSettings((s) => (s ? { ...s, ...patch } : s));
    setSaved(false);
  };

  return (
    <main className="page narrow">
      <button className="link" onClick={() => go({ page: "home" })}>
        ← Home
      </button>
      <header className="page-header">
        <h1>Settings</h1>
      </header>
      {error && <p className="error">{error}</p>}
      {view && settings && (
        <form className="stack" onSubmit={save}>
          <label>
            Model
            <select value={settings.model} onChange={(e) => change({ model: e.target.value })}>
              {/* A model set outside this list stays selectable. */}
              {!view.models.some((m) => m.id === settings.model) && (
                <option value={settings.model}>{settings.model}</option>
              )}
              {view.models.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.label}
                </option>
              ))}
            </select>
          </label>
          <label>
            Effort
            <select value={settings.effort} onChange={(e) => change({ effort: e.target.value as Effort })}>
              {EFFORTS.map((e) => (
                <option key={e.value} value={e.value}>
                  {e.label}
                </option>
              ))}
            </select>
          </label>
          <p className="muted small">
            Sessions use your Claude subscription. Changes apply to sessions you start from now on, and to unfinished
            sessions the next time the app is opened.
          </p>
          <div className="row">
            <button className="primary">Save</button>
            {saved && <span className="muted small">Saved.</span>}
          </div>
        </form>
      )}
    </main>
  );
}
