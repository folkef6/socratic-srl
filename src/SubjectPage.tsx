import { useCallback, useEffect, useState } from "react";

import {
  api,
  errorText,
  formatAgo,
  KIND_LABELS,
  plural,
  SCHEDULED_FROM,
  shortDate,
  type Concept,
  type Session,
  type SessionRecord,
  type SubjectMap,
  type Today,
} from "./api.ts";
import type { Go } from "./App.tsx";
import { Markdown } from "./Markdown.tsx";
import { Card, Empty, Icon, isDueToday, LevelWithMeaning, NextCheck } from "./ui.tsx";

export function SubjectPage({
  subjectId,
  today,
  go,
  reload,
}: {
  subjectId: number;
  today: Today | null;
  go: Go;
  reload: () => Promise<void>;
}) {
  const [map, setMap] = useState<SubjectMap | null>(null);
  const [history, setHistory] = useState<SessionRecord[]>([]);
  const [open, setOpen] = useState<ReadonlySet<number>>(new Set());
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadMap = useCallback(() => api.subjectMap(subjectId).then(setMap), [subjectId]);
  useEffect(() => {
    Promise.all([loadMap(), api.sessionHistory(subjectId).then(setHistory)]).catch((e) => setError(errorText(e)));
  }, [subjectId, loadMap]);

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
  async function putOff(concept: Concept) {
    setError(null);
    try {
      await api.putOff([concept.id]);
      await Promise.all([loadMap(), reload()]);
    } catch (e) {
      setError(errorText(e));
    }
  }
  const toggle = (id: number) =>
    setOpen((open) => {
      const next = new Set(open);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  const startPlacement = () => start(() => api.startSession(subjectId, "placement", []));
  const startDeepDive = (concept: Concept) => start(() => api.startSession(subjectId, "deep_dive", [concept.id]));

  if (!map) {
    return <div className="page">{error && <p className="error banner">{error}</p>}</div>;
  }

  const concepts = map.areas.flatMap((a) => a.concepts);
  const names = new Map(concepts.map((c) => [c.id, c.name]));
  const prerequisitesOf = (concept: Concept) =>
    map.prerequisites.filter((p) => p.child_id === concept.id).map((p) => names.get(p.parent_id) ?? "?");
  const due = today?.checks.find((c) => c.subject.id === subjectId)?.concepts.length ?? 0;
  const learned = concepts.some((c) => c.level >= SCHEDULED_FROM);
  const suggestion = today?.suggestions.find((s) => s.subject.id === subjectId);
  const lastSession = history[0]?.session.started_at;

  return (
    <div className="page">
      <header className="page-head">
        <div className="page-title">
          <p className="eyebrow">
            Started {shortDate(map.subject.created_at)} · {plural(history.length, "session")}
            {lastSession !== undefined && ` · last session ${formatAgo(lastSession)}`}
          </p>
          <h1>{map.subject.name}</h1>
          {map.subject.goal && <p className="page-lead">{map.subject.goal}</p>}
        </div>
        {map.areas.length > 0 && (
          <div className="actions">
            {due > 0 ? (
              <button className="primary" disabled={starting} onClick={() => start(() => api.startCheck(subjectId))}>
                Check {plural(due, "due concept")}
              </button>
            ) : (
              <button
                disabled={starting || !learned}
                title={
                  learned
                    ? "Nothing is due: checks the 3 concepts you're least likely to remember now"
                    : `Nothing to check yet: checks start once a concept reaches level ${SCHEDULED_FROM}`
                }
                onClick={() => start(() => api.startCheck(subjectId))}
              >
                Quick check
              </button>
            )}
            {suggestion && (
              <button
                className={due > 0 ? undefined : "primary"}
                disabled={starting}
                title={
                  suggestion.why === "failed_check"
                    ? "Its latest check didn't go well"
                    : "The next concept below its target, with what it builds on in place"
                }
                onClick={() => startDeepDive(suggestion.concept)}
              >
                Learn next: {suggestion.concept.name}
              </button>
            )}
            <button className="ghost" disabled={starting} onClick={startPlacement}>
              Extend the map
            </button>
          </div>
        )}
      </header>
      {error && <p className="error banner">{error}</p>}

      {map.areas.length === 0 ? (
        <Card>
          <Empty>
            <p>No map yet. A placement session maps out the subject with you and finds your starting level.</p>
            <button className="primary" disabled={starting} onClick={startPlacement}>
              Start placement
            </button>
          </Empty>
        </Card>
      ) : (
        <Card title="Map" aside="The outlined step is your target">
          <div className="map-head" aria-hidden="true">
            <span>Concept</span>
            <span>Level</span>
            <span>Next check</span>
          </div>
          {map.areas.map((area) => (
            <section key={area.id} className="map-area" aria-label={area.name}>
              <h3 className="map-area-head">
                {area.name}
                <span className="map-area-target">
                  {area.concepts.filter((c) => c.level >= area.target_level).length} of {area.concepts.length} at the
                  target
                </span>
              </h3>
              {area.concepts.length === 0 ? (
                <p className="muted small map-empty">No concepts yet.</p>
              ) : (
                <ul className="map-concepts">
                  {area.concepts.map((concept) => {
                    const expanded = open.has(concept.id);
                    return (
                      <li key={concept.id} className={expanded ? "open" : undefined}>
                        <button
                          className="map-row"
                          aria-expanded={expanded}
                          onClick={() => toggle(concept.id)}
                        >
                          <span className="map-name">
                            <Icon name="chevron" />
                            {concept.name}
                          </span>
                          <LevelWithMeaning level={concept.level} target={area.target_level} />
                          <NextCheck concept={concept} />
                        </button>
                        {expanded && (
                          <ConceptDetails
                            concept={concept}
                            prerequisites={prerequisitesOf(concept)}
                            disabled={starting}
                            onDeepDive={() => startDeepDive(concept)}
                            onCheck={() => start(() => api.startSession(subjectId, "check", [concept.id]))}
                            onLater={() => putOff(concept)}
                          />
                        )}
                      </li>
                    );
                  })}
                </ul>
              )}
            </section>
          ))}
        </Card>
      )}

      {history.length > 0 && (
        <Card title="Sessions">
          <ul className="history">
            {history.map((record) => (
              <li key={record.session.id}>
                <button className="history-item" onClick={() => go({ page: "session", sessionId: record.session.id })}>
                  <span className="history-date">{shortDate(record.session.started_at)}</span>
                  <span className="history-kind">{KIND_LABELS[record.session.kind]}</span>
                  <span className="history-outcome">{outcome(record)}</span>
                </button>
              </li>
            ))}
          </ul>
        </Card>
      )}
    </div>
  );
}

/** What came of a session, in a few words. */
function outcome({ session, focus, rated, recalled }: SessionRecord): string {
  if (!session.ended) return "In progress";
  switch (session.kind) {
    case "check":
      return rated > 0 ? `${recalled} of ${rated} recalled` : plural(focus.length, "concept");
    case "deep_dive":
      return focus.join(", ");
    case "placement":
      return focus.length > 0 ? `Placed ${plural(focus.length, "concept")}` : "Mapped the subject";
  }
}

function ConceptDetails({
  concept,
  prerequisites,
  disabled,
  onDeepDive,
  onCheck,
  onLater,
}: {
  concept: Concept;
  prerequisites: string[];
  disabled: boolean;
  onDeepDive: () => void;
  onCheck: () => void;
  onLater: () => void;
}) {
  const [note, setNote] = useState<string | null>(null);
  useEffect(() => {
    api
      .readNote(concept.note_path)
      .then(setNote)
      .catch((e) => setNote(`*${errorText(e)}*`));
  }, [concept.note_path]);

  const facts = [
    prerequisites.length > 0 && `Builds on ${prerequisites.join(", ")}.`,
    concept.memory
      ? `Last checked ${shortDate(concept.memory.last_review_at)}.`
      : concept.level < SCHEDULED_FROM
        ? "Checks start once you can follow along."
        : "Checks start once the tutor has rated it.",
  ].filter(Boolean);
  return (
    <div className="concept-details">
      <div>
        {concept.scope && <p>{concept.scope}</p>}
        <p className="concept-facts">{facts.join(" ")}</p>
      </div>
      {note === null ? <p className="muted small">Loading the note…</p> : <Markdown text={note} />}
      <div className="row">
        <button disabled={disabled} onClick={onDeepDive}>
          Deep dive
        </button>
        {concept.level >= SCHEDULED_FROM && (
          <button disabled={disabled} title="A few questions on this concept alone, then a rating" onClick={onCheck}>
            Check it
          </button>
        )}
        {isDueToday(concept) && (
          <button className="ghost" title="Put off until tomorrow" onClick={onLater}>
            Later
          </button>
        )}
      </div>
    </div>
  );
}
