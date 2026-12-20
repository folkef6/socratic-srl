import { useEffect, useState } from "react";

import {
  api,
  errorText,
  formatDue,
  LEVEL_MEANINGS,
  percent,
  type Concept,
  type Session,
  type SubjectMap,
  type Today,
} from "./api.ts";
import type { Go } from "./App.tsx";
import { LevelBar } from "./LevelBar.tsx";
import { Markdown } from "./Markdown.tsx";
import { Empty, ProgressBar, Recall, Shell } from "./ui.tsx";

export function SubjectPage({ subjectId, go }: { subjectId: number; go: Go }) {
  const [map, setMap] = useState<SubjectMap | null>(null);
  const [today, setToday] = useState<Today | null>(null);
  const [open, setOpen] = useState<number | null>(null);
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    Promise.all([api.subjectMap(subjectId), api.today()])
      .then(([map, today]) => {
        setMap(map);
        setToday(today);
      })
      .catch((e) => setError(errorText(e)));
  }, [subjectId]);

  async function start(begin: () => Promise<Session>) {
    setStarting(true);
    setError(null);
    try {
      const session = await begin();
      go({ page: "session", sessionId: session.id });
    } catch (e) {
      setError(errorText(e));
      setStarting(false);
    }
  }
  const startPlacement = () => start(() => api.startSession(subjectId, "placement", []));

  const crumbs = (
    <nav className="crumbs">
      <button className="link" onClick={() => go({ page: "home" })}>
        Today
      </button>
      <span aria-hidden="true">/</span>
    </nav>
  );

  if (!map) {
    return (
      <Shell go={go}>
        <main className="page">
          {crumbs}
          {error ? <p className="error banner">{error}</p> : <p className="muted">Loading…</p>}
        </main>
      </Shell>
    );
  }

  const concepts = map.areas.flatMap((a) => a.concepts);
  const names = new Map(concepts.map((c) => [c.id, c.name]));
  const prerequisitesOf = (concept: Concept) =>
    map.prerequisites.filter((p) => p.child_id === concept.id).map((p) => names.get(p.parent_id) ?? "?");
  const progress = today?.subjects.find((s) => s.subject.id === subjectId);
  const checkable = today?.checks.find((c) => c.subject.id === subjectId)?.concepts.length ?? 0;

  return (
    <Shell go={go}>
      <main className="page">
        {crumbs}
        <header className="page-head split">
          <div>
            <h1>{map.subject.name}</h1>
            {map.subject.goal && <p className="muted">{map.subject.goal}</p>}
          </div>
          {progress && progress.concepts > 0 && (
            <div className="head-progress">
              <span className="muted small">
                {progress.at_target} of {progress.concepts} at target
              </span>
              <ProgressBar value={progress.progress} />
              <span className="head-progress-value">{percent(progress.progress)}</span>
            </div>
          )}
        </header>
        {error && <p className="error banner">{error}</p>}

        {map.areas.length === 0 ? (
          <Empty>
            <p>No map yet. A placement session maps out the subject with you and finds your starting level.</p>
            <button className="primary" disabled={starting} onClick={startPlacement}>
              Start placement
            </button>
          </Empty>
        ) : (
          <>
            <div className="toolbar">
              {checkable > 0 ? (
                <button className="primary" disabled={starting} onClick={() => start(() => api.startCheck(subjectId))}>
                  Check {checkable === 1 ? "1 due concept" : `${checkable} due concepts`}
                </button>
              ) : (
                <span className="muted small">
                  {progress && progress.due > 0
                    ? `${progress.due} due, but today's check budget is used up.`
                    : "Nothing here is due for a check today."}
                </span>
              )}
              <span className="spacer" />
              <button className="ghost" disabled={starting} onClick={startPlacement}>
                Extend the map
              </button>
            </div>

            {map.areas.map((area) => (
              <section key={area.id} className="area card">
                <header className="area-head">
                  <h2>{area.name}</h2>
                  <span className="muted small">
                    {area.concepts.filter((c) => c.level >= area.target_level).length} of {area.concepts.length} at
                    target level {area.target_level}
                  </span>
                </header>
                {area.concepts.length === 0 ? (
                  <p className="muted small area-empty">No concepts yet.</p>
                ) : (
                  <ul className="concepts">
                    {area.concepts.map((concept) => (
                      <li key={concept.id} className={open === concept.id ? "open" : undefined}>
                        <div className="concept-row">
                          <button
                            className="concept-name"
                            aria-expanded={open === concept.id}
                            onClick={() => setOpen(open === concept.id ? null : concept.id)}
                          >
                            <span className="chevron" aria-hidden="true" />
                            {concept.name}
                          </button>
                          <span className="concept-level">
                            <LevelBar level={concept.level} target={area.target_level} />
                            <span className="muted small">{LEVEL_MEANINGS[concept.level]}</span>
                          </span>
                          <Recall concept={concept} />
                          <button
                            className="ghost sm"
                            disabled={starting}
                            onClick={() => start(() => api.startSession(subjectId, "deep_dive", [concept.id]))}
                          >
                            Deep dive
                          </button>
                        </div>
                        {open === concept.id && (
                          <ConceptDetails concept={concept} prerequisites={prerequisitesOf(concept)} />
                        )}
                      </li>
                    ))}
                  </ul>
                )}
              </section>
            ))}
          </>
        )}
      </main>
    </Shell>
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
      {concept.scope && <p className="scope">{concept.scope}</p>}
      <p className="muted small">
        {prerequisites.length > 0 && <>Builds on {prerequisites.join(", ")}. </>}
        {concept.due_at !== null ? (
          <>Next check {formatDue(concept.due_at)}.</>
        ) : (
          <>Scheduled for checks once it reaches level 2 and is rated.</>
        )}
      </p>
      {note === null ? <p className="muted">Loading the note…</p> : <Markdown text={note} />}
    </div>
  );
}
