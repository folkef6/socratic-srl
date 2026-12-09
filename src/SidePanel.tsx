import { LEVEL_MEANINGS, type Concept, type NoteEdit } from "./api.ts";
import { LevelBar } from "./LevelBar.tsx";
import type { PanelItem } from "./sessionState.ts";

/** The focus concepts with their current levels, and what the tutor changed, newest first. */
export function SidePanel({ focus, panel, placement }: { focus: Concept[]; panel: PanelItem[]; placement: boolean }) {
  return (
    <aside className="side-panel">
      <h2>Focus</h2>
      {focus.length === 0 ? (
        <p className="muted small">
          {placement ? "The concepts appear here once the map is saved." : "No focus concepts."}
        </p>
      ) : (
        <ul className="focus">
          {focus.map((concept) => (
            <li key={concept.id} title={LEVEL_MEANINGS[concept.level]}>
              <span className="focus-name">{concept.name}</span>
              <LevelBar level={concept.level} />
            </li>
          ))}
        </ul>
      )}

      <h2>In this session</h2>
      {panel.length === 0 ? (
        <p className="muted small">Level changes and note edits show up here as they happen.</p>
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
          <strong>{change.concept}</strong>: level {from_level} → {to_level}
          <p className="small">{reason}</p>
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

function plural(n: number, noun: string): string {
  return `${n} ${noun}${n === 1 ? "" : "s"}`;
}
