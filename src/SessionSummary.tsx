import { formatDue, LEVEL_MEANINGS, plural } from "./api.ts";
import { Markdown } from "./Markdown.tsx";
import type { ActivityItem } from "./sessionState.ts";
import { Icon, RatingBadge } from "./ui.tsx";

/**
 * What a session did, shown when it ends (design.md §8.2): the ratings with each
 * concept's next check, the level changes, and the session note.
 */
export function SessionSummary({
  activity,
  note,
  onBack,
  backLabel,
}: {
  activity: ActivityItem[];
  note: string | null;
  onBack: () => void;
  backLabel: string;
}) {
  const changes = activity.flatMap((item) => (item.kind === "change" ? [item.change] : []));
  const ratings = changes.flatMap((c) => (c.kind === "rated" ? [c.rated] : []));
  const levels = changes.flatMap((c) => (c.kind === "level_changed" ? [c] : []));
  const notesEdited = new Set(activity.flatMap((item) => (item.kind === "edit" ? [item.edit.note_path] : []))).size;

  return (
    <div className="summary">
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
        <section className="card">
          <h3>Checks</h3>
          <ul className="summary-list">
            {ratings.map(({ review, concept, due_at }) => (
              <li key={review.id}>
                <span className="summary-row">
                  <span className="summary-concept">{concept}</span>
                  <RatingBadge rating={review.rating} />
                  {due_at !== null && <span className="summary-next">Next check {formatDue(due_at)}</span>}
                </span>
                <p className="muted small">{review.reason}</p>
              </li>
            ))}
          </ul>
        </section>
      )}

      {levels.length > 0 && (
        <section className="card">
          <h3>Levels</h3>
          <ul className="summary-list">
            {levels.map(({ change, concept }) => (
              <li key={change.id}>
                <span className="summary-row">
                  <span className="summary-concept">{concept}</span>
                  <span className={`level-change ${change.to_level > change.from_level ? "up" : "down"}`}>
                    <span className="level-from">{LEVEL_MEANINGS[change.from_level]}</span>
                    <Icon name="arrow" />
                    <span className="visually-hidden">to</span>
                    {LEVEL_MEANINGS[change.to_level]}
                  </span>
                </span>
                <p className="muted small">{change.reason}</p>
              </li>
            ))}
          </ul>
        </section>
      )}

      {note && (
        <section className="card">
          <h3>Session note</h3>
          <Markdown text={note} />
        </section>
      )}

      <div>
        <button className="primary" onClick={onBack}>
          {backLabel}
        </button>
      </div>
    </div>
  );
}
