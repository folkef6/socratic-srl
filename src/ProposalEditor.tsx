import { useEffect, useState } from "react";

import { api, errorText, type ProposalAnswer, type ProposedArea, type ProposedConcept, type Structure } from "./api.ts";

/**
 * The structure the tutor proposed, to edit and then save, or to send back with
 * feedback. Prerequisites refer to concepts by name, so renaming a concept renames it
 * everywhere it is a prerequisite, and removing one removes it there too.
 */
export function ProposalEditor({
  subjectId,
  proposal,
  onAnswer,
}: {
  subjectId: number;
  proposal: Structure;
  onAnswer: (answer: ProposalAnswer) => Promise<void>;
}) {
  const [areas, setAreas] = useState<ProposedArea[]>(proposal.areas);
  const [existing, setExisting] = useState<string[]>([]);
  const [feedback, setFeedback] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // Concepts already on the map can be prerequisites too.
  useEffect(() => {
    api
      .subjectMap(subjectId)
      .then((map) => setExisting(map.areas.flatMap((a) => a.concepts.map((c) => c.name))))
      .catch(() => setExisting([]));
  }, [subjectId]);

  const proposedNames = areas.flatMap((a) => a.concepts.map((c) => c.name)).filter((n) => n.trim());
  const allNames = [...new Set([...proposedNames, ...existing])];

  /** Applies `edit` to every concept's prerequisites. */
  const mapPrerequisites = (list: ProposedArea[], edit: (names: string[]) => string[]) =>
    list.map((a) => ({ ...a, concepts: a.concepts.map((c) => ({ ...c, prerequisites: edit(c.prerequisites) })) }));

  const updateArea = (index: number, change: Partial<ProposedArea>) =>
    setAreas((list) => list.map((a, i) => (i === index ? { ...a, ...change } : a)));

  const updateConcept = (areaIndex: number, conceptIndex: number, change: Partial<ProposedConcept>) =>
    setAreas((list) => {
      const old = list[areaIndex].concepts[conceptIndex];
      let next = list.map((a, i) =>
        i === areaIndex ? { ...a, concepts: a.concepts.map((c, j) => (j === conceptIndex ? { ...c, ...change } : c)) } : a,
      );
      if (change.name !== undefined && change.name !== old.name) {
        const renamed = change.name;
        next = mapPrerequisites(next, (names) => names.map((n) => (n === old.name ? renamed : n)));
      }
      return next;
    });

  const removeConcept = (areaIndex: number, conceptIndex: number) =>
    setAreas((list) => {
      const name = list[areaIndex].concepts[conceptIndex].name;
      const next = list.map((a, i) =>
        i === areaIndex ? { ...a, concepts: a.concepts.filter((_, j) => j !== conceptIndex) } : a,
      );
      return mapPrerequisites(next, (names) => names.filter((n) => n !== name));
    });

  const removeArea = (areaIndex: number) =>
    setAreas((list) => {
      const names = new Set(list[areaIndex].concepts.map((c) => c.name));
      return mapPrerequisites(
        list.filter((_, i) => i !== areaIndex),
        (prereqs) => prereqs.filter((n) => !names.has(n)),
      );
    });

  async function answer(answer: ProposalAnswer) {
    setBusy(true);
    setError(null);
    try {
      await onAnswer(answer);
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
    }
  }

  return (
    <div className="proposal-overlay">
      <div className="proposal">
        <header>
          <h2>Proposed map</h2>
          <p className="muted small">
            Change anything: names, scopes, what builds on what. Save it when it looks right, or tell the tutor
            what to change.
          </p>
        </header>

        <div className="proposal-areas">
          {areas.map((area, areaIndex) => (
            <section key={areaIndex} className="proposal-area">
              <div className="row">
                <input
                  className="area-name"
                  value={area.name}
                  onChange={(e) => updateArea(areaIndex, { name: e.target.value })}
                  placeholder="Area name"
                />
                <button className="link danger" onClick={() => removeArea(areaIndex)}>
                  Remove area
                </button>
              </div>
              {area.concepts.map((concept, conceptIndex) => (
                <div key={conceptIndex} className="proposal-concept">
                  <div className="row">
                    <input
                      value={concept.name}
                      onChange={(e) => updateConcept(areaIndex, conceptIndex, { name: e.target.value })}
                      placeholder="Concept"
                    />
                    <button className="link danger" onClick={() => removeConcept(areaIndex, conceptIndex)}>
                      Remove
                    </button>
                  </div>
                  <input
                    className="scope"
                    value={concept.scope}
                    onChange={(e) => updateConcept(areaIndex, conceptIndex, { scope: e.target.value })}
                    placeholder="What it covers"
                  />
                  <div className="prerequisites">
                    <span className="muted small">Builds on</span>
                    {concept.prerequisites.map((name) => (
                      <span key={name} className="chip">
                        {name}
                        <button
                          aria-label={`Remove ${name}`}
                          onClick={() =>
                            updateConcept(areaIndex, conceptIndex, {
                              prerequisites: concept.prerequisites.filter((n) => n !== name),
                            })
                          }
                        >
                          ×
                        </button>
                      </span>
                    ))}
                    <select
                      value=""
                      onChange={(e) =>
                        e.target.value &&
                        updateConcept(areaIndex, conceptIndex, {
                          prerequisites: [...concept.prerequisites, e.target.value],
                        })
                      }
                    >
                      <option value="">Add…</option>
                      {allNames
                        .filter((n) => n !== concept.name && !concept.prerequisites.includes(n))
                        .map((n) => (
                          <option key={n} value={n}>
                            {n}
                          </option>
                        ))}
                    </select>
                  </div>
                </div>
              ))}
              <button
                className="link"
                onClick={() =>
                  updateArea(areaIndex, { concepts: [...area.concepts, { name: "", scope: "", prerequisites: [] }] })
                }
              >
                + Add concept
              </button>
            </section>
          ))}
          <button className="link" onClick={() => setAreas((list) => [...list, { name: "", concepts: [] }])}>
            + Add area
          </button>
        </div>

        <footer>
          {error && <p className="error">{error}</p>}
          <textarea
            value={feedback}
            onChange={(e) => setFeedback(e.target.value)}
            placeholder="Or tell the tutor what to change, e.g. “I already know HTML well; add more on testing.”"
            rows={2}
          />
          <div className="row">
            <button disabled={busy || !feedback.trim()} onClick={() => answer({ kind: "revise", feedback })}>
              Ask for changes
            </button>
            <span className="spacer" />
            <button className="primary" disabled={busy} onClick={() => answer({ kind: "accept", structure: { areas } })}>
              Save this map
            </button>
          </div>
        </footer>
      </div>
    </div>
  );
}
