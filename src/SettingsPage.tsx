import { useEffect, useState, type FormEvent } from "react";

import { api, errorText, percent, type Effort, type Settings, type SettingsView } from "./api.ts";
import type { Go } from "./App.tsx";
import { Shell } from "./ui.tsx";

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
  /** A whole number from a number input, or the old value while the field is being edited. */
  const count = (value: string, old: number) => (value === "" || Number.isNaN(Number(value)) ? old : Math.floor(Number(value)));

  return (
    <Shell go={go} active="settings">
      <main className="page narrow">
        <header className="page-head">
          <h1>Settings</h1>
        </header>
        {error && <p className="error banner">{error}</p>}
        {view && settings && (
          <form className="stack" onSubmit={save}>
            <fieldset className="card settings-group">
              <legend>Tutor</legend>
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
                Sessions use your Claude subscription. Changes apply to sessions you start from now on, and to
                unfinished sessions the next time they continue.
              </p>
            </fieldset>

            <fieldset className="card settings-group">
              <legend>Schedule</legend>
              <label>
                <span className="label-row">
                  Desired retention <strong>{percent(settings.desired_retention)}</strong>
                </span>
                <input
                  type="range"
                  min={Math.round(view.retention_range[0] * 100)}
                  max={Math.round(view.retention_range[1] * 100)}
                  step={1}
                  value={Math.round(settings.desired_retention * 100)}
                  onChange={(e) => change({ desired_retention: Number(e.target.value) / 100 })}
                />
                <span className="muted small">
                  The chance of passing a check the schedule aims for. Higher means more frequent checks.
                </span>
              </label>
              <div className="field-pair">
                <label>
                  Checks a day
                  <input
                    type="number"
                    min={0}
                    max={view.max_per_day}
                    value={settings.checks_per_day}
                    onChange={(e) => change({ checks_per_day: count(e.target.value, settings.checks_per_day) })}
                  />
                </label>
                <label>
                  Deep dives a day
                  <input
                    type="number"
                    min={0}
                    max={view.max_per_day}
                    value={settings.deep_dives_per_day}
                    onChange={(e) => change({ deep_dives_per_day: count(e.target.value, settings.deep_dives_per_day) })}
                  />
                </label>
              </div>
              <p className="muted small">
                A check of one concept takes 5-15 minutes. Concepts due beyond the budget wait for a later day. Changes
                to the schedule apply to ratings given from now on.
              </p>
            </fieldset>

            <div className="row">
              <button className="primary">Save</button>
              {saved && <span className="muted small">Saved.</span>}
            </div>
          </form>
        )}
      </main>
    </Shell>
  );
}
