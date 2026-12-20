import { useState } from "react";

import { errorText, formatDue, RATINGS, type Rated, type Rating } from "./api.ts";
import { Markdown } from "./Markdown.tsx";
import type { PanelItem } from "./sessionState.ts";

/**
 * What a session did, shown when it ends (design.md §8.2): the ratings, which the
 * learner can change, the level changes, and the session note.
 */
export function SessionSummary({
  panel,
  note,
  onChangeRating,
  onBack,
  backLabel,
}: {
  panel: PanelItem[];
  note: string | null;
  onChangeRating: (reviewId: number, rating: Rating) => Promise<void>;
  onBack: () => void;
  backLabel: string;
}) {
  const changes = panel.flatMap((item) => (item.kind === "change" ? [item.change] : []));
  const ratings = changes.flatMap((c) => (c.kind === "rated" ? [c.rated] : []));
  const levels = changes.flatMap((c) => (c.kind === "level_changed" ? [c] : []));
  const notesEdited = new Set(panel.flatMap((item) => (item.kind === "edit" ? [item.edit.note_path] : []))).size;

  return (
    <div className="summary">
      <div className="summary-inner">
        <header className="summary-head">
          <h2>Session complete</h2>
          <span className="muted small">
            {[
              ratings.length > 0 && plural(ratings.length, "rating"),
              levels.length > 0 && plural(levels.length, "level change"),
              notesEdited > 0 && plural(notesEdited, "note") + " updated",
            ]
              .filter(Boolean)
              .join(" · ")}
          </span>
        </header>

        {ratings.length > 0 && (
          <section>
            <h3>Ratings</h3>
            <p className="muted small">
              The tutor's rating of each concept sets its next check. Change one if it doesn't match how it went.
            </p>
            <ul className="summary-list">
              {ratings.map((rated) => (
                <li key={rated.review.id}>
                  <RatingRow rated={rated} onChange={onChangeRating} />
                </li>
              ))}
            </ul>
          </section>
        )}

        {levels.length > 0 && (
          <section>
            <h3>Levels</h3>
            <ul className="summary-list">
              {levels.map(({ change, concept }) => (
                <li key={change.id} className="summary-level">
                  <span className="summary-concept">{concept}</span>
                  <span className={`level-change ${change.to_level > change.from_level ? "up" : "down"}`}>
                    {change.from_level} → {change.to_level}
                  </span>
                  <span className="muted small">{change.reason}</span>
                </li>
              ))}
            </ul>
          </section>
        )}

        {note && (
          <section>
            <h3>Session note</h3>
            <div className="summary-note">
              <Markdown text={note} />
            </div>
          </section>
        )}

        <div className="summary-actions">
          <button className="primary" onClick={onBack}>
            {backLabel}
          </button>
        </div>
      </div>
    </div>
  );
}

function RatingRow({ rated, onChange }: { rated: Rated; onChange: (reviewId: number, rating: Rating) => Promise<void> }) {
  const { review, concept, due_at } = rated;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function choose(rating: Rating) {
    if (rating === review.rating) return;
    setBusy(true);
    setError(null);
    try {
      await onChange(review.id, rating);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="rating-row">
      <div className="rating-row-head">
        <span className="summary-concept">{concept}</span>
        <div className="segmented" role="radiogroup" aria-label={`Rating for ${concept}`}>
          {RATINGS.map(({ value, label, meaning }) => (
            <button
              key={value}
              role="radio"
              aria-checked={review.rating === value}
              className={`rating-${value}${review.rating === value ? " selected" : ""}`}
              title={value === review.proposed_rating ? `${meaning} (the tutor's rating)` : meaning}
              disabled={busy}
              onClick={() => choose(value)}
            >
              {label}
              {value === review.proposed_rating && review.rating !== value && <span className="proposed-dot" />}
            </button>
          ))}
        </div>
      </div>
      <p className="muted small">
        {review.reason}
        {due_at !== null && <> Next check {formatDue(due_at)}.</>}
      </p>
      {error && <p className="error small">{error}</p>}
    </div>
  );
}

function plural(n: number, noun: string): string {
  return `${n} ${noun}${n === 1 ? "" : "s"}`;
}
