import { formatDue, LEVEL_MEANINGS, ratingLabel, type Area, type Concept, type NoteEdit } from "./api.ts";
import { LevelBar } from "./LevelBar.tsx";
import type { PanelItem } from "./sessionState.ts";
import { RatingBadge } from "./ui.tsx";

/**
 * The focus concepts with their current levels, grouped by area, and what the tutor
 * changed (levels, ratings, notes), newest first.
 */
export function SidePanel({
  focus,
  areas,
  panel,
  placement,
}: {
  focus: Concept[];
  areas: Area[];
  panel: PanelItem[];
  placement: boolean;
}) {
  return (
    <aside className="side-panel">
      <h2>Focus</h2>
      {focus.length === 0 ? (
        <p className="muted small">
          {placement ? "The concepts appear here once the map is saved." : "No focus concepts."}
        </p>
      ) : (
        groupByArea(focus, areas).map(({ area, concepts }) => (
          <div key={area?.id ?? "other"} className="focus-area">
            <h3>{area?.name ?? "Other"}</h3>
            <ul className="focus">
              {concepts.map((concept) => (
                <li key={concept.id} title={LEVEL_MEANINGS[concept.level]}>
                  <span className="focus-name">{concept.name}</span>
                  <LevelBar level={concept.level} target={area?.target_level} />
                </li>
              ))}
            </ul>
          </div>
        ))
      )}

      <h2>In this session</h2>
      {panel.length === 0 ? (
        <p className="muted small">Level changes, ratings and note edits show up here as they happen.</p>
      ) : (
        <ul className="feed">
          {[...panel].reverse().map((item) => (
            <li key={item.key}>{item.kind === "edit" ? <Edit edit={item.edit} /> : <ChangeItem item={item} />}</li>
          ))}
        </ul>
      )}
    </aside>
  );
}

function ChangeItem({ item }: { item: Extract<PanelItem, { kind: "change" }> }) {
  const { change } = item;
  switch (change.kind) {
    case "level_changed": {
      const { from_level, to_level, reason } = change.change;
      return (
        <div className={`feed-item level ${to_level > from_level ? "up" : "down"}`}>
          <span className="feed-line">
            <strong>{change.concept}</strong>
            <span className="level-change">
              {from_level} → {to_level}
            </span>
          </span>
          <p className="small">{reason}</p>
        </div>
      );
    }
    case "rated": {
      const { review, concept, due_at } = change.rated;
      return (
        <div className="feed-item">
          <span className="feed-line">
            <strong>{concept}</strong>
            <RatingBadge rating={review.rating} />
          </span>
          <p className="small">
            {review.reason}
            {review.rating !== review.proposed_rating && <> You changed it from {ratingLabel(review.proposed_rating)}.</>}
            {due_at !== null && <> Next check {formatDue(due_at)}.</>}
          </p>
        </div>
      );
    }
    case "concept_added":
      return (
        <div className="feed-item">
          Added the concept <strong>{change.concept.name}</strong>
        </div>
      );
    case "map_extended":
      return (
        <div className="feed-item">
          Saved the map: {plural(change.new_areas, "new area")}, {plural(change.new_concepts, "new concept")}
        </div>
      );
    case "session_ended":
      return <div className="feed-item">Session ended</div>;
  }
}

/** A note edit, with the text it replaced and the text it put in. */
function Edit({ edit }: { edit: NoteEdit }) {
  return (
    <details className="feed-item edit">
      <summary>
        Edited <code>{edit.note_path.split("/").slice(1).join("/")}</code>
      </summary>
      <pre className="diff">
        {edit.old_text && <span className="removed">{prefixLines(edit.old_text, "- ")}</span>}
        <span className="added">{prefixLines(edit.new_text, "+ ")}</span>
      </pre>
    </details>
  );
}

function prefixLines(text: string, prefix: string): string {
  return text
    .replace(/\n$/, "")
    .split("\n")
    .map((line) => prefix + line)
    .join("\n") + "\n";
}

/**
 * The concepts under their areas, in the areas' order. A concept whose area isn't known
 * yet (one added a moment ago) goes under "Other" until the session is reloaded.
 */
function groupByArea(concepts: Concept[], areas: Area[]): { area: Area | null; concepts: Concept[] }[] {
  const groups = areas
    .map((area) => ({ area: area as Area | null, concepts: concepts.filter((c) => c.area_id === area.id) }))
    .filter((group) => group.concepts.length > 0);
  const known = new Set(areas.map((a) => a.id));
  const other = concepts.filter((c) => !known.has(c.area_id));
  return other.length > 0 ? [...groups, { area: null, concepts: other }] : groups;
}

function plural(n: number, noun: string): string {
  return `${n} ${noun}${n === 1 ? "" : "s"}`;
}
