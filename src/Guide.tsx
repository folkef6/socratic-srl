import { LEVEL_MEANINGS, RATINGS } from "./api.ts";
import { Card, LevelWithMeaning } from "./ui.tsx";

/** How levels, checks and suggestions are worked out, in plain words. */
export function Guide() {
  return (
    <div className="page narrow">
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
        <ForgettingCurve />
        <p className="card-foot">
          A concept falls due when your chance of passing a check drops to the retention set in Settings, 80% unless you
          change it.
        </p>
      </Card>

      <div className="guide-grid">
        <Card title="Levels, not scores">
          <ul className="level-list">
            {LEVEL_MEANINGS.map((_, level) => (
              <li key={level}>
                <LevelWithMeaning level={level} />
              </li>
            ))}
          </ul>
          <p className="card-foot">
            The tutor moves a level when you show it, and gives a reason. Checks start at “{LEVEL_MEANINGS[2]}”.
          </p>
        </Card>
        <Card title="Timing">
          <ul className="plain-list">
            {RATINGS.map((r) => (
              <li key={r.value}>
                <strong>{r.label}</strong>
                <span>{r.meaning}</span>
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
          Skip a check and it stays on today's list. Choose <strong>Later</strong> to put it off until tomorrow. Nothing
          is locked behind a check.
        </p>
      </Card>
    </div>
  );
}

/** Memory from fresh down to the line a check comes at, as heights in the drawing. */
const FADE = [
  44, 54.3, 62.7, 69.8, 75.8, 81.1, 85.7, 89.8, 93.5, 96.8, 99.9, 102.6, 105.2, 107.5, 109.7, 111.7, 113.6, 115.3, 117,
  118.5, 120,
];
/** When the concept is learned, then each check. */
const CHECKS = [70, 128, 228, 398, 698];
const GAPS = [
  { label: "days", x: 99 },
  { label: "weeks", x: 313 },
  { label: "months", x: 548 },
];

/** Every check comes at the same recall and brings it back up: only the gaps grow. */
function ForgettingCurve() {
  const path = CHECKS.slice(1).flatMap((check, i) => {
    const start = CHECKS[i];
    return FADE.map((y, step) => `${start + ((check - start) * step) / (FADE.length - 1)} ${y}`);
  });
  return (
    <svg
      className="curve"
      viewBox="0 0 716 226"
      role="img"
      aria-label="Memory fades after learning. Each check comes when it reaches the same line, and the gaps between checks grow from days to weeks to months."
    >
      <text x="0" y="49" className="curve-quiet">
        Fresh
      </text>
      <line x1="70" y1="196" x2="716" y2="196" className="curve-axis" />
      <line x1="70" y1="120" x2="716" y2="120" className="curve-due" />
      <path d={`M${path.join(" L")}`} className="curve-line" />
      {CHECKS.slice(1).map((x) => (
        <g key={x}>
          <circle cx={x} cy="120" r="5.5" className="curve-check" />
          <line x1={x} y1="192" x2={x} y2="200" className="curve-tick" />
        </g>
      ))}
      {GAPS.map(({ label, x }) => (
        <text key={label} x={x} y="216" textAnchor="middle">
          {label}
        </text>
      ))}
      <text x="716" y="140" textAnchor="end">
        Time for a check
      </text>
    </svg>
  );
}
