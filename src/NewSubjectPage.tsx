import { useState, type FormEvent } from "react";

import { api, errorText } from "./api.ts";
import type { Go } from "./App.tsx";
import { Card } from "./ui.tsx";

/** Creates a subject and starts the placement session that maps it out. */
export function NewSubjectPage({ go }: { go: Go }) {
  const [name, setName] = useState("");
  const [goal, setGoal] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const subject = await api.createSubject(name, goal);
      const session = await api.startSession(subject.id, "placement", []);
      go({ page: "session", sessionId: session.id });
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
    }
  }

  return (
    <div className="page narrow">
      <header className="page-head">
        <div className="page-title">
          <h1>New subject</h1>
          <p className="page-lead">
            A placement session follows: the tutor proposes a map of areas and concepts, you edit it, and a few
            questions find where you stand. It teaches nothing yet.
          </p>
        </div>
      </header>
      <Card>
        <form className="stack" onSubmit={submit}>
          <label>
            Subject
            <input
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="Frontend development"
              required
              autoFocus
            />
          </label>
          <label>
            <span>
              Your goal <span className="muted">(optional)</span>
            </span>
            <input
              value={goal}
              onChange={(e) => setGoal(e.target.value)}
              placeholder="Build and debug production React apps with confidence"
            />
          </label>
          {error && <p className="error">{error}</p>}
          <div>
            <button className="primary" disabled={busy || !name.trim()}>
              {busy ? "Starting…" : "Create and start placement"}
            </button>
          </div>
        </form>
      </Card>
    </div>
  );
}
