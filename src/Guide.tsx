import { LEVEL_MEANINGS, RATINGS } from "./api.ts";
import type { Go } from "./App.tsx";
import { Card, Icon } from "./ui.tsx";

/** How levels, checks and suggestions are worked out, in plain words. */
export function Guide({ go }: { go: Go }) {
  return (
    <div className="page narrow">
      <button className="link back-link" onClick={() => go({ page: "home" })}>
        <Icon name="back" />
        Back to the overview
      </button>
      <header className="page-head">
        <div className="page-title">
          <p className="eyebrow">How it works</p>
          <h1>How the schedule works</h1>
          <p className="page-lead">
            The app suggests when to come back to a concept. It never stops you learning something new or skipping a
            check.
          </p>
        </div>
      </header>

      <Card title="The forgetting curve">
        <p className="card-lead">
          Memory fades after you learn something. Each time you recall it, it fades more slowly, so the gap before the
          next check grows.
        </p>
        <svg
          className="curve"
          viewBox="0 0 340 120"
          role="img"
          aria-label="Memory fades between checks, and more slowly after each one"
        >
          <line x1="0" y1="110" x2="340" y2="110" className="curve-axis" />
          <path
            d="M4 10 C 20 60, 36 80, 50 86 L50 10 C 80 40, 110 58, 130 62 L130 10 C 180 28, 230 40, 262 44 L262 10 C 290 18, 320 24, 336 26"
            className="curve-line"
          />
          <circle cx="50" cy="86" r="4" className="curve-dot" />
          <circle cx="130" cy="62" r="4" className="curve-dot" />
          <circle cx="262" cy="44" r="4" className="curve-dot" />
        </svg>
        <p className="card-foot">Orange dots: checks. A concept falls due when your chance of passing a check drops to the retention set in Settings, 80% unless you change it.</p>
      </Card>

      <div className="guide-grid">
        <Card title="Levels, not scores">
          <ul className="plain-list">
            {LEVEL_MEANINGS.map((meaning, level) => (
              <li key={level}>
                <strong>{level}</strong> {meaning}
              </li>
            ))}
          </ul>
          <p className="card-foot">
            The tutor moves a level when you show it, and gives a reason. Checks start at level 2.
          </p>
        </Card>
        <Card title="Timing">
          <ul className="plain-list">
            {RATINGS.map((r) => (
              <li key={r.value}>
                <strong>{r.label}</strong> {r.meaning.toLowerCase()}
              </li>
            ))}
          </ul>
          <p className="card-foot">
            After each check the tutor rates how it went. Solid recall pushes the next check further out; a struggle
            brings it back sooner.
          </p>
        </Card>
      </div>

      <Card title="Nudges only">
        <p className="card-lead">
          Skip or put off any check: nothing is locked behind one, and the schedule adjusts. A check that goes badly
          suggests a deep dive on that concept, and each subject suggests what to learn next.
        </p>
      </Card>
    </div>
  );
}
