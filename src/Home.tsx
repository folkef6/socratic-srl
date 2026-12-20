import { useEffect, useState, type FormEvent } from "react";

import {
  api,
  errorText,
  formatDate,
  KIND_LABELS,
  percent,
  type Session,
  type SubjectChecks,
  type Suggestion,
  type Today,
  type UnendedSession,
} from "./api.ts";
import type { Go } from "./App.tsx";
import { LevelBar } from "./LevelBar.tsx";
import { Empty, ProgressBar, Recall, Section, Shell } from "./ui.tsx";

/** Today: what is due, what to learn next, unfinished sessions, and the subjects. */
export function Home({ go }: { go: Go }) {
  const [today, setToday] = useState<Today | null>(null);
  const [unended, setUnended] = useState<UnendedSession[]>([]);
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    Promise.all([api.today(), api.unendedSessions()])
      .then(([today, unended]) => {
        setToday(today);
        setUnended(unended);
      })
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

  const dateLine = new Date().toLocaleDateString(undefined, { weekday: "long", month: "long", day: "numeric" });

  return (
    <Shell go={go} active="home">
      <main className="page">
        <header className="page-head">
          <p className="eyebrow">{dateLine}</p>
          <h1>Today</h1>
        </header>
        {error && <p className="error banner">{error}</p>}

        {today === null ? (
          !error && <p className="muted">Loading…</p>
        ) : (
          <>
            {today.subjects.length > 0 && <Stats today={today} />}

            {unended.length > 0 && (
              <Section title="Continue">
                <ul className="card-list">
                  {unended.map((item) => (
                    <li key={item.session.id}>
                      <ContinueCard item={item} go={go} />
                    </li>
                  ))}
                </ul>
              </Section>
            )}

            {today.subjects.length > 0 && (
              <>
                <Section
                  title="Checks"
                  aside={today.over_budget > 0 && `${today.over_budget} more due, waiting for room in the budget`}
                >
                  {today.checks.length === 0 ? (
                    <Empty>
                      {today.checks_used >= today.checks_per_day && today.checks_per_day > 0
                        ? "That's today's checks done."
                        : "Nothing is due. Concepts come back here when it's time to check they stuck."}
                    </Empty>
                  ) : (
                    <ul className="card-list">
                      {today.checks.map((checks) => (
                        <li key={checks.subject.id}>
                          <CheckCard
                            checks={checks}
                            disabled={starting}
                            onStart={() => start(() => api.startCheck(checks.subject.id))}
                          />
                        </li>
                      ))}
                    </ul>
                  )}
                </Section>

                <Section
                  title="Learn next"
                  aside={
                    today.deep_dives_per_day > 0 &&
                    today.deep_dives_started >= today.deep_dives_per_day &&
                    "Today's deep dive is done. Another is fine if you have the energy."
                  }
                >
                  {today.suggestions.length === 0 ? (
                    <Empty>Every concept is at its target level. Extend a map to keep going.</Empty>
                  ) : (
                    <ul className="card-list">
                      {today.suggestions.map((suggestion) => (
                        <li key={suggestion.concept.id}>
                          <SuggestionCard
                            suggestion={suggestion}
                            disabled={starting}
                            onStart={() =>
                              start(() => api.startSession(suggestion.subject.id, "deep_dive", [suggestion.concept.id]))
                            }
                          />
                        </li>
                      ))}
                    </ul>
                  )}
                </Section>
              </>
            )}

            <Section title="Subjects">
              <div className="subject-grid">
                {today.subjects.map(({ subject, concepts, at_target, progress, due }) => (
                  <button
                    key={subject.id}
                    className="card interactive subject-card"
                    onClick={() => go({ page: "subject", subjectId: subject.id })}
                  >
                    <span className="subject-card-head">
                      <span className="card-title">{subject.name}</span>
                      {due > 0 && <span className="badge accent">{due} due</span>}
                    </span>
                    {subject.goal && <span className="muted small clamp-2">{subject.goal}</span>}
                    <span className="subject-card-foot">
                      <ProgressBar value={progress} label="Progress towards the target levels" />
                      <span className="muted small">
                        {concepts === 0 ? "No map yet" : `${at_target} of ${concepts} at target · ${percent(progress)}`}
                      </span>
                    </span>
                  </button>
                ))}
                <NewSubject go={go} first={today.subjects.length === 0} />
              </div>
            </Section>
          </>
        )}
      </main>
    </Shell>
  );
}

function Stats({ today }: { today: Today }) {
  const due = today.subjects.reduce((sum, s) => sum + s.due, 0);
  return (
    <div className="stats">
      <div className="stat">
        <span className="stat-label">Checks</span>
        <span className="stat-value">
          {today.checks_used}
          <span className="stat-of"> / {today.checks_per_day}</span>
        </span>
        <ProgressBar value={today.checks_per_day ? today.checks_used / today.checks_per_day : 1} />
      </div>
      <div className="stat">
        <span className="stat-label">Deep dives</span>
        <span className="stat-value">
          {today.deep_dives_started}
          <span className="stat-of"> / {today.deep_dives_per_day}</span>
        </span>
        <ProgressBar value={today.deep_dives_per_day ? today.deep_dives_started / today.deep_dives_per_day : 1} />
      </div>
      <div className="stat">
        <span className="stat-label">Due now</span>
        <span className="stat-value">{due}</span>
        <span className="muted small">across {today.subjects.length === 1 ? "1 subject" : `${today.subjects.length} subjects`}</span>
      </div>
    </div>
  );
}

function ContinueCard({ item, go }: { item: UnendedSession; go: Go }) {
  const { session, subject, focus } = item;
  return (
    <button className="card interactive row-card" onClick={() => go({ page: "session", sessionId: session.id })}>
      <span className={`kind-icon ${session.kind}`} aria-hidden="true" />
      <span className="row-card-body">
        <span className="card-title">
          {KIND_LABELS[session.kind]}
          {focus.length > 0 && `: ${focus.slice(0, 3).join(", ")}${focus.length > 3 ? "…" : ""}`}
        </span>
        <span className="muted small">
          {subject} · started {formatDate(session.started_at)}
        </span>
      </span>
      <span className="row-card-action">Continue →</span>
    </button>
  );
}

function CheckCard({ checks, disabled, onStart }: { checks: SubjectChecks; disabled: boolean; onStart: () => void }) {
  const n = checks.concepts.length;
  return (
    <div className="card row-card">
      <span className="kind-icon check" aria-hidden="true" />
      <span className="row-card-body">
        <span className="card-title">{checks.subject.name}</span>
        <span className="chips">
          {checks.concepts.map((concept) => (
            <span key={concept.id} className="chip">
              {concept.name}
              <Recall concept={concept} />
            </span>
          ))}
        </span>
      </span>
      <button className="primary" disabled={disabled} onClick={onStart}>
        Check {n === 1 ? "1 concept" : `${n} concepts`}
      </button>
    </div>
  );
}

function SuggestionCard({
  suggestion,
  disabled,
  onStart,
}: {
  suggestion: Suggestion;
  disabled: boolean;
  onStart: () => void;
}) {
  const { subject, concept, why } = suggestion;
  return (
    <div className="card row-card">
      <span className="kind-icon deep_dive" aria-hidden="true" />
      <span className="row-card-body">
        <span className="card-title">
          {concept.name}{" "}
          {why === "failed_check" && (
            <span className="badge rating-again" title="Its latest check failed">
              Missed a check
            </span>
          )}
        </span>
        <span className="muted small row">
          {subject.name}
          <LevelBar level={concept.level} />
        </span>
      </span>
      <button disabled={disabled} onClick={onStart}>
        Deep dive
      </button>
    </div>
  );
}

/** Creates a subject and starts the placement session that maps it out. */
function NewSubject({ go, first }: { go: Go; first: boolean }) {
  const [open, setOpen] = useState(first);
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

  if (!open) {
    return (
      <button className="card new-subject" onClick={() => setOpen(true)}>
        <span className="plus" aria-hidden="true">
          +
        </span>
        New subject
      </button>
    );
  }

  return (
    <form className="card stack new-subject-form" onSubmit={submit}>
      <span className="card-title">{first ? "Start with something you want to understand properly" : "New subject"}</span>
      <label>
        Subject
        <input
          value={name}
          onChange={(e) => setName(e.target.value)}
          placeholder="Frontend development"
          required
          autoFocus={!first}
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
      <p className="muted small">
        A placement session follows: the tutor proposes a map of areas and concepts, you edit it, and a few questions
        find your starting level.
      </p>
      {error && <p className="error">{error}</p>}
      <div className="row">
        <button className="primary" disabled={busy || !name.trim()}>
          {busy ? "Starting…" : "Create and start placement"}
        </button>
        {!first && (
          <button type="button" className="ghost" onClick={() => setOpen(false)}>
            Cancel
          </button>
        )}
      </div>
    </form>
  );
}
