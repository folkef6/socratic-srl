// The tutor's own tools (design.md §9). Each one only forwards the call to the Rust
// backend and returns its answer: all state, validation and database writes live there
// (`core/src/tutor/tools.rs` handles the same names and inputs).

import { createSdkMcpServer, tool } from "@anthropic-ai/claude-agent-sdk";
import { z } from "zod";

export const TOOL_SERVER = "tutor";

export type ToolAnswer = { ok: boolean; text: string };
export type CallRust = (name: string, input: Record<string, unknown>) => Promise<ToolAnswer>;

const TOOL_NAMES = [
  "get_map",
  "get_concept",
  "set_level",
  "rate_review",
  "add_concept",
  "propose_structure",
  "end_session",
] as const;

export function tutorTools(callRust: CallRust) {
  const forward =
    (name: (typeof TOOL_NAMES)[number]) =>
    async (input: Record<string, unknown>) => {
      const answer = await callRust(name, input);
      return { content: [{ type: "text" as const, text: answer.text }], isError: !answer.ok };
    };

  const conceptId = z.number().int().describe("The concept's id, as shown in the map.");

  const proposedConcept = z.object({
    name: z.string().min(1),
    scope: z.string().describe("One or two sentences on what the concept covers."),
    prerequisites: z
      .array(z.string())
      .optional()
      .describe("Names of concepts it builds on: in this proposal, or already on the map."),
  });

  return createSdkMcpServer({
    name: TOOL_SERVER,
    version: "0.1.0",
    // Always in the prompt, never deferred behind tool search: the tutor must know
    // these tools exist from its first turn.
    alwaysLoad: true,
    tools: [
      tool(
        "get_map",
        "The subject's map: every area and concept with its id, level and when it is next " +
          "due, and the prerequisites between concepts.",
        {},
        forward("get_map"),
      ),
      tool(
        "get_concept",
        "What is stored about one concept besides its note: scope, level, level history " +
          "with reasons, prerequisites and the concepts built on it, the path of its note, " +
          "and the paths of past session notes about it.",
        { concept_id: conceptId },
        forward("get_concept"),
      ),
      tool(
        "set_level",
        "Change a concept's level (0-5) when the learner's answers show it. Give a " +
          "one-sentence reason saying what they showed, for example 'Raised to 3: explained " +
          "cleanup ordering without hints.' The learner sees every change and its reason.",
        {
          concept_id: conceptId,
          level: z.number().int().min(0).max(5),
          reason: z.string().min(1),
        },
        forward("set_level"),
      ),
      tool(
        "rate_review",
        "Rate how a focus concept held up, which schedules its next check. Once per concept " +
          "per session, and only for concepts at level 2 or above. Rate by the first, cold " +
          "question about it, not by how the session ended; for a concept new to the learner " +
          "in this session, by how well they held it at the end. again: couldn't reconstruct " +
          "it without being taught again. hard: got there with nudges or after a wrong start. " +
          "good: solid and unprompted. easy: solid, fast, and handled a twist or edge case.",
        {
          concept_id: conceptId,
          rating: z.enum(["again", "hard", "good", "easy"]),
          reason: z.string().min(1).describe("One sentence on what the learner showed."),
        },
        forward("rate_review"),
      ),
      tool(
        "add_concept",
        "Add a concept to an area when the session uncovers one the map lacks. Creates its " +
          "note. Prefer an existing concept when the idea fits inside it.",
        {
          area_id: z.number().int().describe("The area's id, as shown in the map."),
          name: z.string().min(1),
          scope: z.string().describe("One or two sentences on what the concept covers."),
          prerequisite_ids: z
            .array(z.number().int())
            .optional()
            .describe("Ids of concepts this one builds on."),
        },
        forward("add_concept"),
      ),
      tool(
        "propose_structure",
        "Placement sessions only. Propose areas and concepts for the subject, with the " +
          "prerequisites between concepts by name. Include what is new; areas and concepts " +
          "already on the map are matched by name. The learner sees the proposal in an " +
          "editor; this call returns when they accept it (perhaps edited, and then the map " +
          "you get back is what counts) or ask for changes.",
        {
          areas: z.array(z.object({ name: z.string().min(1), concepts: z.array(proposedConcept) })),
        },
        forward("propose_structure"),
      ),
      tool(
        "end_session",
        "End the session. Before calling it, update the notes of the concepts you worked on, " +
          "and rate the focus concepts that need it: the call is refused while a concept at " +
          "level 2 or above has never been rated. " +
          "`note` is the session note in markdown: what was covered, how it went, and what to " +
          "pick up next time. Afterwards, say a short goodbye; the session closes when your " +
          "turn ends.",
        { note: z.string().min(1) },
        forward("end_session"),
      ),
    ],
  });
}
