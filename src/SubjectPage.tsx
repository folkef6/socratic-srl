import { useEffect, useState } from "react";

import {
  api,
  errorText,
  formatDate,
  LEVEL_MEANINGS,
  type Concept,
  type SessionKind,
  type SubjectMap,
} from "./api.ts";
import type { Go } from "./App.tsx";
import { LevelBar } from "./LevelBar.tsx";
import { Markdown } from "./Markdown.tsx";

export function SubjectPage({ subjectId, go }: { subjectId: number; go: Go }) {
  const [map, setMap] = useState<SubjectMap | null>(null);
  const [open, setOpen] = useState<number | null>(null);
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api
      .subjectMap(subjectId)
      .then(setMap)
      .catch((e) => setError(errorText(e)));
  }, [subjectId]);

  async function start(kind: SessionKind, focus: number[]) {
    setStarting(true);
    setError(null);
    try {
      const session = await api.startSession(subjectId, kind, focus);
      go({ page: "session", sessionId: session.id });
    } catch (e) {
      setError(errorText(e));
      setStarting(false);
    }
  }

  if (!map) {
    return (
      <main className="page narrow">
        <button className="link" onClick={() => go({ page: "home" })}>
          ← Home
        </button>
        {error ? <p className="error">{error}</p> : <p className="muted">Loading…</p>}
      </main>
    );
  }

  const names = new Map(map.areas.flatMap((a) => a.concepts).map((c) => [c.id, c.name]));
  const prerequisitesOf = (concept: Concept) =>
    map.prerequisites.filter((p) => p.child_id === concept.id).map((p) => names.get(p.parent_id) ?? "?");

  return (
    <main className="page narrow">
      <button className="link" onClick={() => go({ page: "home" })}>
        ← Home
      </button>
      <header className="page-header">
        <h1>{map.subject.name}</h1>
        {map.subject.goal && <p className="muted">{map.subject.goal}</p>}
      </header>
      {error && <p className="error">{error}</p>}

      {map.areas.length === 0 ? (
        <section className="empty">
          <p>No map yet. A placement session maps out the subject with you and finds your starting level.</p>
          <button className="primary" disabled={starting} onClick={() => start("placement", [])}>
            Start placement
          </button>
        </section>
      ) : (
        <>
          {map.areas.map((area) => (
            <section key={area.id} className="area">
              <h2>{area.name}</h2>
              <ul className="concepts">
                {area.concepts.map((concept) => (
                  <li key={concept.id}>
                    <div className="concept-row">
                      <button className="concept-name" onClick={() => setOpen(open === concept.id ? null : concept.id)}>
                        {concept.name}
                      </button>
                      <LevelBar level={concept.level} target={area.target_level} />
                      <span className="muted small level-label">{LEVEL_MEANINGS[concept.level]}</span>
                      <button disabled={starting} onClick={() => start("deep_dive", [concept.id])}>
                        Deep dive
                      </button>
                    </div>
                    {open === concept.id && <ConceptDetails concept={concept} prerequisites={prerequisitesOf(concept)} />}
                  </li>
                ))}
              </ul>
            </section>
          ))}
          <p>
            <button disabled={starting} onClick={() => start("placement", [])}>
              Extend the map with a placement session
            </button>
          </p>
        </>
      )}
    </main>
  );
}

function ConceptDetails({ concept, prerequisites }: { concept: Concept; prerequisites: string[] }) {
  const [note, setNote] = useState<string | null>(null);
  useEffect(() => {
    api
      .readNote(concept.note_path)
      .then(setNote)
      .catch((e) => setNote(`*${errorText(e)}*`));
  }, [concept.note_path]);

  return (
    <div className="concept-details">
      {concept.scope && <p>{concept.scope}</p>}
      <p className="muted small">
        {prerequisites.length > 0 && <>Builds on {prerequisites.join(", ")}. </>}
        {concept.due_at ? <>Next check {formatDate(concept.due_at)}.</> : <>Not scheduled for checks yet.</>}
      </p>
      {note === null ? <p className="muted">Loading the note…</p> : <Markdown text={note} />}
    </div>
  );
}
