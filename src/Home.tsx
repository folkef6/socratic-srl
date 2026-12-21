import { useEffect, useState } from "react";

import {
  api,
  daysFromToday,
  errorText,
  formatAgo,
  greeting,
  KIND_LABELS,
  plural,
  SCHEDULED_FROM,
  type DueDay,
  type Session,
  type SubjectChecks,
  type SubjectProgress,
  type Today,
  type UnendedSession,
} from "./api.ts";
import type { Go } from "./App.tsx";
import { SubjectDue } from "./Shell.tsx";
import { Card, Empty, Icon } from "./ui.tsx";

/** The overview: what is due, the week ahead, unfinished sessions, and every subject. */
export function Home({ today, go }: { today: Today | null; go: Go }) {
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
  const startCheck = (subjectId: number) => start(() => api.startCheck(subjectId));

  const date = new Date().toLocaleDateString(undefined, { weekday: "long", month: "long", day: "numeric" });
  const next = today?.checks[0];

  return (
    <div className="page">
      <header className="page-head">
        <div className="page-title">
          <p className="eyebrow">
            {date}
            {today && today.streak > 1 && ` · ${today.streak}-day streak`}
          </p>
          <h1>{greeting()}</h1>
        </div>
        {next && (
          <button className="primary" disabled={starting} onClick={() => startCheck(next.subject.id)}>
            Check {next.subject.name}
          </button>
        )}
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

          <Card title="Due today">
            <p className="card-lead">Least likely to be remembered first. Skip any: nothing is locked.</p>
            {today.checks.length === 0 ? (
              <Empty>Nothing is due. Concepts come back here when it's time to check they stuck.</Empty>
            ) : (
              <ul className="rows">
                {today.checks.map((checks) => (
                  <li key={checks.subject.id}>
                    <DueRow checks={checks} disabled={starting} onStart={() => startCheck(checks.subject.id)} />
                  </li>
                ))}
              </ul>
            )}
          </Card>

          <Card title="This week" aside="From each concept's next check">
            <Week days={today.week} go={go} />
          </Card>

          <Card title="All subjects">
            <SubjectTable subjects={today.subjects} disabled={starting} onCheck={startCheck} go={go} />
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

function DueRow({ checks, disabled, onStart }: { checks: SubjectChecks; disabled: boolean; onStart: () => void }) {
  const { subject, concepts } = checks;
  // The weakest concept leads, so its time away stands for the subject's.
  const lastReview = concepts[0].memory?.last_review_at;
  const away = lastReview === undefined ? null : -daysFromToday(lastReview);
  return (
    <div className="due-row">
      <span className="away" title={lastReview === undefined ? undefined : `Last checked ${formatAgo(lastReview)}`}>
        {away === null ? "-" : `${away} d`}
      </span>
      <span className="row-text">
        <span className="row-title">{subject.name}</span>
        <span className="row-sub">{concepts.map((c) => c.name).join(" · ")}</span>
      </span>
      <span className="row-count">{plural(concepts.length, "concept")}</span>
      <button disabled={disabled} onClick={onStart}>
        Check
      </button>
    </div>
  );
}

/** Seven day columns, each with what falls due that day, grouped by subject. */
function Week({ days, go }: { days: DueDay[]; go: Go }) {
  return (
    <ol className="week">
      {days.map((day, index) => {
        const bySubject = new Map<number, { name: string; concepts: string[] }>();
        for (const c of day.concepts) {
          const entry = bySubject.get(c.subject_id) ?? { name: c.subject, concepts: [] };
          entry.concepts.push(c.concept);
          bySubject.set(c.subject_id, entry);
        }
        const label = new Date(day.starts_at).toLocaleDateString(undefined, { weekday: "short", day: "numeric" });
        return (
          <li key={day.starts_at} className={index === 0 ? "day today" : "day"}>
            <span className="day-name">{index === 0 ? `Today` : label}</span>
            {[...bySubject].map(([id, { name, concepts }]) => (
              <button
                key={id}
                className="day-item"
                title={concepts.join(", ")}
                onClick={() => go({ page: "subject", subjectId: id })}
              >
                <span className="day-item-name">{name}</span>
                <span className="day-item-count">{concepts.length === 1 ? concepts[0] : `${concepts.length} concepts`}</span>
              </button>
            ))}
            <span className="day-total">{day.concepts.length === 0 ? "Free" : plural(day.concepts.length, "check")}</span>
          </li>
        );
      })}
    </ol>
  );
}

/** What a subject's Check button would do, or why it can't. */
function checkTitle(progress: SubjectProgress): string {
  if (!progress.levels.some((level) => level >= SCHEDULED_FROM)) {
    return `Nothing to check yet: checks start once a concept reaches level ${SCHEDULED_FROM}`;
  }
  return progress.due > 0
    ? "Check the concepts due today"
    : "Nothing is due: check the 3 concepts you're least likely to remember now";
}

function SubjectTable({
  subjects,
  disabled,
  onCheck,
  go,
}: {
  subjects: SubjectProgress[];
  disabled: boolean;
  onCheck: (subjectId: number) => void;
  go: Go;
}) {
  return (
    <div className="table-scroll">
      <table className="subject-table">
        <thead>
          <tr>
            <th scope="col">Subject</th>
            <th scope="col">Concept levels</th>
            <th scope="col" className="num">
              Average
            </th>
            <th scope="col">Next check</th>
            <th scope="col">
              <span className="visually-hidden">Start a check</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {subjects.map((progress) => {
            const { subject, levels } = progress;
            const average = levels.length ? levels.reduce((a, b) => a + b, 0) / levels.length : null;
            return (
              <tr key={subject.id}>
                <th scope="row">
                  <button className="link-row" onClick={() => go({ page: "subject", subjectId: subject.id })}>
                    {subject.name}
                  </button>
                </th>
                <td>
                  <span className="level-cells" aria-label={`Levels ${levels.join(", ")}`}>
                    {levels.map((level, i) => (
                      // Each level is a shade of the accent, light to full.
                      <span key={i} className={`level-cell l${level}`}>
                        {level}
                      </span>
                    ))}
                    {levels.length === 0 && <span className="muted">No map yet</span>}
                  </span>
                </td>
                <td className="num average">{average === null ? "-" : average.toFixed(1)}</td>
                <td>
                  <SubjectDue progress={progress} />
                </td>
                <td className="action">
                  {levels.length > 0 && (
                    <button
                      disabled={disabled || !levels.some((level) => level >= SCHEDULED_FROM)}
                      title={checkTitle(progress)}
                      onClick={() => onCheck(subject.id)}
                    >
                      Check
                    </button>
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
