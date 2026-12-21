// Small pieces every screen is built from, so they look and behave the same everywhere.

import type { ReactNode } from "react";

import { daysFromToday, formatDue, LEVEL_MEANINGS, percent, ratingLabel, RATINGS, SCHEDULED_FROM, type Concept, type Rating } from "./api.ts";

/** A question mark in a circle: the tutor asks before it tells. */
export function Logo() {
  return (
    <svg className="logo" viewBox="0 0 26 26" aria-hidden="true">
      <circle cx="13" cy="13" r="11" fill="none" stroke="currentColor" strokeWidth="2" />
      <path d="M9 11a4 4 0 1 1 5 3.9V16" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" />
      <circle cx="14" cy="19.5" r="1.2" fill="currentColor" />
    </svg>
  );
}

const ICONS = {
  plus: <path d="M8 3v10M3 8h10" />,
  grid: (
    <>
      <rect x="2" y="2" width="5" height="5" rx="1" />
      <rect x="9" y="2" width="5" height="5" rx="1" />
      <rect x="2" y="9" width="5" height="5" rx="1" />
      <rect x="9" y="9" width="5" height="5" rx="1" />
    </>
  ),
  help: (
    <>
      <circle cx="8" cy="8" r="6" />
      <path d="M6.2 6.4a1.9 1.9 0 1 1 2.4 1.8c-.4.1-.6.5-.6.9v.4" />
      <path d="M8 11.4v.1" />
    </>
  ),
  settings: (
    <>
      <path d="M2.5 4.5h11M2.5 11.5h11" />
      <circle cx="5.5" cy="4.5" r="1.6" className="filled" />
      <circle cx="10.5" cy="11.5" r="1.6" className="filled" />
    </>
  ),
  back: <path d="M10 3.5 5.5 8l4.5 4.5" />,
  chevron: <path d="M6 3.5 10.5 8 6 12.5" />,
} as const;

/** A 16px stroke icon in the current text color. */
export function Icon({ name }: { name: keyof typeof ICONS }) {
  return (
    <svg className="icon" viewBox="0 0 16 16" aria-hidden="true">
      {ICONS[name]}
    </svg>
  );
}

/** Progress from 0 to 1 as a ring. */
export function Ring({ value, label }: { value: number; label?: string }) {
  const circumference = 2 * Math.PI * 8.5;
  const filled = Math.min(1, Math.max(0, value)) * circumference;
  return (
    <svg
      className="ring"
      viewBox="0 0 22 22"
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
    >
      <circle cx="11" cy="11" r="8.5" className="ring-track" />
      {filled > 0 && (
        <circle
          cx="11"
          cy="11"
          r="8.5"
          className="ring-value"
          strokeDasharray={`${filled} ${circumference}`}
          transform="rotate(-90 11 11)"
        />
      )}
    </svg>
  );
}

/** A white card with an optional heading row. */
export function Card({
  title,
  aside,
  className,
  children,
}: {
  title?: ReactNode;
  aside?: ReactNode;
  className?: string;
  children: ReactNode;
}) {
  return (
    <section className={["card", className].filter(Boolean).join(" ")}>
      {(title || aside) && (
        <div className="card-head">
          {title && <h2>{title}</h2>}
          {aside && <span className="card-aside">{aside}</span>}
        </div>
      )}
      {children}
    </section>
  );
}

export function Empty({ children }: { children: ReactNode }) {
  return <div className="empty">{children}</div>;
}

/** A concept's level as five segments, filled up to the level, with the area's target ringed. */
export function LevelBar({ level, target }: { level: number; target?: number }) {
  return (
    <span className="level-bar" role="img" aria-label={`Level ${level} of 5: ${LEVEL_MEANINGS[level]}`}>
      {[1, 2, 3, 4, 5].map((step) => (
        <span
          key={step}
          className={["segment", step <= level && "filled", step === target && "target"].filter(Boolean).join(" ")}
        />
      ))}
    </span>
  );
}

/** When a concept is next checked: "Today" stands out; unscheduled ones say why. */
export function NextCheck({ concept }: { concept: Concept }) {
  if (concept.due_at === null) {
    return <span className="next-check none">{concept.level < SCHEDULED_FROM ? "Not learned yet" : "Not checked yet"}</span>;
  }
  if (daysFromToday(concept.due_at) <= 0) return <span className="next-check today">Today</span>;
  return <span className="next-check">{formatDue(concept.due_at)}</span>;
}

/** The chance of passing a check now, in words, for a concept's details. */
export function recallText(concept: Concept): string | null {
  return concept.recall === null ? null : `${percent(concept.recall)} chance you'd pass a check now`;
}

export function RatingBadge({ rating }: { rating: Rating }) {
  const meaning = RATINGS.find((r) => r.value === rating)?.meaning;
  return (
    <span className={`badge rating-${rating}`} title={meaning}>
      {ratingLabel(rating)}
    </span>
  );
}
