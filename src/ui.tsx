// Small pieces every screen is built from, so they look and behave the same everywhere.

import type { ReactNode } from "react";

import { formatDue, percent, ratingLabel, RATINGS, type Concept, type Rating } from "./api.ts";
import type { Go } from "./App.tsx";

/** The app's frame on every screen but a session: the top bar, then the page. */
export function Shell({ go, active, children }: { go: Go; active?: "home" | "settings"; children: ReactNode }) {
  return (
    <div className="shell">
      <header className="topbar">
        <button className="brand" onClick={() => go({ page: "home" })}>
          <Logo />
          Socratic SRL
        </button>
        <nav className="topnav">
          <button className={active === "home" ? "active" : undefined} onClick={() => go({ page: "home" })}>
            Today
          </button>
          <button className={active === "settings" ? "active" : undefined} onClick={() => go({ page: "settings" })}>
            Settings
          </button>
        </nav>
      </header>
      {children}
    </div>
  );
}

export function Logo() {
  return (
    <svg className="logo" viewBox="0 0 24 24" aria-hidden="true">
      <rect x="2" y="3" width="15" height="12" rx="4" fill="currentColor" opacity="0.35" />
      <rect x="7" y="9" width="15" height="12" rx="4" fill="currentColor" />
    </svg>
  );
}

/** A section with a title, an optional note beside it, and its content. */
export function Section({ title, aside, children }: { title: string; aside?: ReactNode; children: ReactNode }) {
  return (
    <section className="section">
      <div className="section-head">
        <h2>{title}</h2>
        {aside && <span className="section-aside">{aside}</span>}
      </div>
      {children}
    </section>
  );
}

export function Empty({ children }: { children: ReactNode }) {
  return <div className="empty">{children}</div>;
}

export function ProgressBar({ value, label }: { value: number; label?: string }) {
  return (
    <div className="progress" role="progressbar" aria-valuenow={Math.round(value * 100)} aria-label={label}>
      <span style={{ width: percent(Math.min(1, Math.max(0, value))) }} />
    </div>
  );
}

export function RatingBadge({ rating }: { rating: Rating }) {
  const meaning = RATINGS.find((r) => r.value === rating)?.meaning;
  return (
    <span className={`badge rating-${rating}`} title={meaning}>
      {ratingLabel(rating)}
    </span>
  );
}

/** How likely the learner is to recall a concept now, colored by how safe that is. */
export function Recall({ concept }: { concept: Concept }) {
  if (concept.recall === null || concept.due_at === null) {
    return <span className="recall none" title="Not scheduled for checks yet">Not scheduled</span>;
  }
  const tone = concept.recall >= 0.85 ? "high" : concept.recall >= 0.7 ? "mid" : "low";
  const due = formatDue(concept.due_at);
  return (
    <span className={`recall ${tone}`} title={`Chance you'd pass a check now. Next check ${due}.`}>
      <span className="dot" />
      {percent(concept.recall)}
      <span className="recall-due">· {due === "today" ? "due" : due}</span>
    </span>
  );
}
