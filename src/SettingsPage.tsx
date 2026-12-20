import { useEffect, useState, type FormEvent } from "react";

import { api, errorText, percent, type Effort, type Settings, type SettingsView } from "./api.ts";

const EFFORTS: { value: Effort; label: string }[] = [
  { value: "low", label: "Low - fastest replies" },
  { value: "medium", label: "Medium - quick, and enough for most questions (default)" },
  { value: "high", label: "High - more thought before each reply" },
  { value: "xhigh", label: "Extra high" },
  { value: "max", label: "Max - slowest" },
];

export function SettingsPage() {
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
    <div className="page narrow">
      <header className="page-head">
        <div className="page-title">
          <h1>Settings</h1>
        </div>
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
              <p className="muted small">
                Everything due is offered each day, with no cap: skip what you don't have time for. Changes to the
                retention apply to ratings given from now on.
              </p>
            </fieldset>

            <div className="row">
              <button className="primary">Save</button>
              {saved && <span className="muted small">Saved.</span>}
            </div>
          </form>
        )}
    </div>
  );
}
