import { useEffect, useState } from "react";

import {
  api,
  errorText,
  formatAgo,
  greeting,
  KIND_LABELS,
  LEVEL_MEANINGS,
  type ConceptLevel,
  type DueConcept,
  type DueDay,
  type Session,
  type SubjectChecks,
  type SubjectProgress,
  type Today,
  type UnendedSession,
} from "./api.ts";
import type { Go } from "./App.tsx";
import { SubjectDue } from "./Shell.tsx";
import { Card, DueDot, Empty, Icon } from "./ui.tsx";

/** The overview: what is due, what is coming up, unfinished sessions, and every subject. */
export function Home({ today, go, reload }: { today: Today | null; go: Go; reload: () => Promise<void> }) {
  const [unended, setUnended] = useState<UnendedSession[]>([]);
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api
      .unendedSessions()
      .then(setUnended)
      .catch((e) => setError(errorText(e)));
  }, []);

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

  async function reschedule(change: () => Promise<void>) {
    setError(null);
    try {
      await change();
      await reload();
    } catch (e) {
      setError(errorText(e));
    }
  }

  const date = new Date().toLocaleDateString(undefined, { weekday: "long", month: "long", day: "numeric" });

  return (
    <div className="page">
      <header className="page-head">
        <div className="page-title">
          <p className="eyebrow">{date}</p>
          <h1>{greeting()}</h1>
        </div>
      </header>
      {error && <p className="error banner">{error}</p>}

      {today === null ? null : today.subjects.length === 0 ? (
        <Card className="welcome">
          <h2>Start with something you want to understand properly</h2>
          <p className="muted">
            Name a subject and the tutor maps it out with you, finds where you stand with a few questions, then teaches
            by asking. What you learn comes back for short checks just before you'd forget it.
          </p>
          <div>
            <button className="primary" onClick={() => go({ page: "new" })}>
              <Icon name="plus" />
              New subject
            </button>
          </div>
        </Card>
      ) : (
        <>
          {unended.length > 0 && (
            <Card title="Continue where you left off">
              <ul className="rows">
                {unended.map((item) => (
                  <li key={item.session.id}>
                    <ContinueRow item={item} go={go} />
                  </li>
                ))}
              </ul>
            </Card>
          )}

          <div className="overview-days">
            <Card title="Due today">
              {(today.checks.length > 0 || today.put_off.length > 0) && (
                <p className="card-lead">Least likely to be remembered first. Skip any: nothing is locked.</p>
              )}
              {today.checks.length > 0 && (
                <ul className="day-list">
                  {today.checks.map((checks) => (
                    <DueRow
                      key={checks.subject.id}
                      checks={checks}
                      disabled={starting}
                      onLater={() => reschedule(() => api.putOff(checks.concepts.map((c) => c.id)))}
                      onStart={() => start(() => api.startCheck(checks.subject.id))}
                    />
                  ))}
                </ul>
              )}
              {today.checks.length === 0 &&
                (today.put_off.length === 0 ? (
                  <Empty>Nothing is due. Concepts come back here when it's time to check they stuck.</Empty>
                ) : (
                  <p className="day-done">Nothing left for today.</p>
                ))}
              <div role="status">
                {today.put_off.length > 0 && (
                  <p className="put-off">
                    Put off until tomorrow: {putOffNames(today)}
                    <button
                      className="link"
                      onClick={() => reschedule(() => api.bringBack(today.put_off.map((c) => c.concept_id)))}
                    >
                      Undo
                    </button>
                  </p>
                )}
              </div>
            </Card>

            <Card title="Coming up">
              <p className="card-lead">When each concept's next check falls.</p>
              <ComingUp days={today.week.slice(1)} />
            </Card>
          </div>

          <Card
            title="All subjects"
            aside={
              <span className="legend">
                <DueDot />
                Due today
              </span>
            }
          >
            <SubjectTable subjects={today.subjects} go={go} />
          </Card>
        </>
      )}
    </div>
  );
}

function ContinueRow({ item, go }: { item: UnendedSession; go: Go }) {
  const { session, subject, focus } = item;
  return (
    <button className="row-button" onClick={() => go({ page: "session", sessionId: session.id })}>
      <span className={`kind-dot ${session.kind}`} aria-hidden="true" />
      <span className="row-text">
        <span className="row-title">
          {KIND_LABELS[session.kind]}
          {focus.length > 0 && `: ${focus.slice(0, 3).join(", ")}${focus.length > 3 ? "…" : ""}`}
        </span>
        <span className="row-sub">
          {subject} · started {formatAgo(session.started_at)}
        </span>
      </span>
      <span className="row-action">Continue</span>
    </button>
  );
}

function DueRow({
  checks,
  disabled,
  onLater,
  onStart,
}: {
  checks: SubjectChecks;
  disabled: boolean;
  onLater: () => void;
  onStart: () => void;
}) {
  const { subject, concepts } = checks;
  // The weakest concept leads, so its time away stands for the subject's.
  const lastReview = concepts[0].memory?.last_review_at;
  return (
    <li className="due-row">
      <div className="due-row-text">
        <p className="row-title">{subject.name}</p>
        <p>{firstFew(concepts.map((c) => c.name))}</p>
        {lastReview !== undefined && <p className="due-row-last">Last checked {formatAgo(lastReview)}</p>}
      </div>
      <div className="due-row-actions">
        <button
          className="ghost"
          aria-label={`Later: put ${subject.name} off until tomorrow`}
          title="Put off until tomorrow"
          onClick={onLater}
        >
          Later
        </button>
        <button aria-label={`Check ${subject.name}`} disabled={disabled} onClick={onStart}>
          Check
        </button>
      </div>
    </li>
  );
}

/** What is put off: whole subjects by name, and single concepts where the rest of the subject is still due. */
function putOffNames(today: Today): string {
  const stillDue = new Set(today.checks.map((checks) => checks.subject.id));
  return groupBySubject(today.put_off)
    .map(({ id, name, concepts }) => (stillDue.has(id) ? firstFew(concepts) : name))
    .join(", ");
}

/** "A, B", or "A, B, C and 13 more" where the whole list would fill the card. */
function firstFew(names: string[]): string {
  const more = names.length - 3;
  return more > 1 ? `${names.slice(0, 3).join(", ")} and ${more} more` : names.join(", ");
}

function groupBySubject(due: DueConcept[]): { id: number; name: string; concepts: string[] }[] {
  const subjects = new Map<number, { id: number; name: string; concepts: string[] }>();
  for (const c of due) {
    const subject = subjects.get(c.subject_id) ?? { id: c.subject_id, name: c.subject, concepts: [] };
    subject.concepts.push(c.concept);
    subjects.set(c.subject_id, subject);
  }
  return [...subjects.values()];
}

/** The days from tomorrow on, each with what falls due, grouped by subject. */
function ComingUp({ days }: { days: DueDay[] }) {
  return (
    <ul className="day-list">
      {days.map((day, index) => (
        <li key={day.starts_at} className="coming-day">
          <span className="coming-date">{index === 0 ? "Tomorrow" : weekdayAndDate(day.starts_at)}</span>
          <div className="coming-subjects">
            {day.concepts.length === 0 && <p className="muted">Nothing due</p>}
            {groupBySubject(day.concepts).map(({ id, name, concepts }) => (
              <p key={id}>
                <span className="coming-subject">{name}</span> <span>{firstFew(concepts)}</span>
              </p>
            ))}
          </div>
        </li>
      ))}
    </ul>
  );
}

/** "Thu 24". */
function weekdayAndDate(ms: number): string {
  const date = new Date(ms);
  return `${date.toLocaleDateString(undefined, { weekday: "short" })} ${date.getDate()}`;
}

/** The table's level columns. Levels 0 and 1 share the first: neither is checked yet. */
const LEVEL_COLUMNS = [1, 2, 3, 4, 5];
const columnOf = (concept: ConceptLevel) => Math.max(concept.level, 1);
/** How many concepts a cell shows before "+N more". */
const CELL_SIZE = 3;

function SubjectTable({ subjects, go }: { subjects: SubjectProgress[]; go: Go }) {
  return (
    <div className="table-scroll">
      <table className="subject-table">
        <thead>
          <tr>
            <th scope="col">Subject</th>
            {LEVEL_COLUMNS.map((level) => (
              <th key={level} scope="col">
                <span className={`level-shade l${level}`} aria-hidden="true" />
                {level === 1 ? "Not learned yet" : LEVEL_MEANINGS[level]}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {subjects.map((progress) => (
            <tr key={progress.subject.id}>
              <th scope="row">
                <button className="link-row" onClick={() => go({ page: "subject", subjectId: progress.subject.id })}>
                  {progress.subject.name}
                </button>
                <SubjectDue progress={progress} />
              </th>
              {LEVEL_COLUMNS.map((level) => (
                <td key={level}>
                  <LevelCell concepts={progress.concepts.filter((c) => columnOf(c) === level)} />
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** A subject's concepts at one level, the ones due today first. */
function LevelCell({ concepts }: { concepts: ConceptLevel[] }) {
  const [open, setOpen] = useState(false);
  if (concepts.length === 0) return null;
  const dueFirst = [...concepts.filter((c) => c.due), ...concepts.filter((c) => !c.due)];
  const more = concepts.length - CELL_SIZE;
  return (
    <>
      <ul className="level-names">
        {(open ? dueFirst : dueFirst.slice(0, CELL_SIZE)).map((concept) => (
          <li key={concept.id}>
            {concept.due && <DueDot label="Due today" />}
            <span>{concept.name}</span>
          </li>
        ))}
      </ul>
      {more > 0 && (
        <button className="link level-more" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? "Show fewer" : `+${more} more`}
        </button>
      )}
    </>
  );
}
