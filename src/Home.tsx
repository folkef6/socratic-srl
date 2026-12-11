import { useEffect, useState, type FormEvent } from "react";

import { api, errorText, formatDate, KIND_LABELS, type Subject, type UnendedSession } from "./api.ts";
import type { Go } from "./App.tsx";

export function Home({ go }: { go: Go }) {
  const [subjects, setSubjects] = useState<Subject[] | null>(null);
  const [unended, setUnended] = useState<UnendedSession[]>([]);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    Promise.all([api.listSubjects(), api.unendedSessions()])
      .then(([subjects, unended]) => {
        setSubjects(subjects);
        setUnended(unended);
      })
      .catch((e) => setError(errorText(e)));
  }, []);

  return (
    <main className="page narrow">
      <header className="page-header row">
        <h1>Socratic SRL</h1>
        <span className="spacer" />
        <button className="link" onClick={() => go({ page: "settings" })}>
          Settings
        </button>
      </header>
      {error && <p className="error">{error}</p>}

      {unended.length > 0 && (
        <section>
          <h2>Continue</h2>
          <ul className="cards">
            {unended.map(({ session, subject, focus }) => (
              <li key={session.id}>
                <button className="card" onClick={() => go({ page: "session", sessionId: session.id })}>
                  <span className="card-title">
                    {KIND_LABELS[session.kind]}
                    {focus.length > 0 && `: ${focus.slice(0, 3).join(", ")}${focus.length > 3 ? "…" : ""}`}
                  </span>
                  <span className="muted">
                    {subject} · started {formatDate(session.started_at)}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}

      <section>
        <h2>Subjects</h2>
        {subjects === null ? (
          <p className="muted">Loading…</p>
        ) : subjects.length === 0 ? (
          <p className="muted">No subjects yet. Start with something you want to understand properly.</p>
        ) : (
          <ul className="cards">
            {subjects.map((subject) => (
              <li key={subject.id}>
                <button className="card" onClick={() => go({ page: "subject", subjectId: subject.id })}>
                  <span className="card-title">{subject.name}</span>
                  {subject.goal && <span className="muted">{subject.goal}</span>}
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>

      <NewSubject go={go} />
    </main>
  );
}

/** Creates a subject and starts the placement session that maps it out. */
function NewSubject({ go }: { go: Go }) {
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
    <section>
      <h2>New subject</h2>
      <form className="stack" onSubmit={submit}>
        <label>
          Subject
          <input value={name} onChange={(e) => setName(e.target.value)} placeholder="Frontend development" required />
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
        <p className="muted small">
          A placement session follows: the tutor proposes a map of areas and concepts, you edit it, and a few
          questions find your starting level.
        </p>
        {error && <p className="error">{error}</p>}
        <div>
          <button className="primary" disabled={busy || !name.trim()}>
            {busy ? "Starting…" : "Create and start placement"}
          </button>
        </div>
      </form>
    </section>
  );
}
