import { useCallback, useEffect, useLayoutEffect, useReducer, useRef, useState, type KeyboardEvent } from "react";

import {
  api,
  errorText,
  isAppMessage,
  KIND_LABELS,
  type Message,
  type ProposalAnswer,
  type TutorEvent,
} from "./api.ts";
import type { Go } from "./App.tsx";
import { subscribe } from "./events.ts";
import { Markdown } from "./Markdown.tsx";
import { ProposalEditor } from "./ProposalEditor.tsx";
import { initialState, reduce } from "./sessionState.ts";
import { SidePanel } from "./SidePanel.tsx";

export function SessionPage({ sessionId, go }: { sessionId: number; go: Go }) {
  const [state, dispatch] = useReducer(reduce, initialState);
  const { view, status } = state;
  // Opening an unfinished session continues it, once per visit.
  const continued = useRef(false);

  const refresh = useCallback(() => {
    api
      .sessionView(sessionId)
      .then((view) => dispatch({ type: "refreshed", view }))
      .catch((e) => dispatch({ type: "failed", error: errorText(e) }));
  }, [sessionId]);

  // Listen first, then load the stored session, then apply what arrived meanwhile:
  // nothing is missed, and repeats are dropped by the reducer.
  useEffect(() => {
    let queued: TutorEvent[] | null = [];
    const handle = (event: TutorEvent) => {
      dispatch({ type: "event", event });
      // The focus grows when a map is saved; the note appears when the session ends.
      if (event.type === "ended" || (event.type === "change" && event.change.kind === "map_extended")) refresh();
    };
    const unsubscribe = subscribe(sessionId, (event) => (queued ? queued.push(event) : handle(event)));
    api
      .sessionView(sessionId)
      .then((view) => {
        dispatch({ type: "loaded", view });
        const missed = queued ?? [];
        queued = null;
        missed.forEach(handle);
        if (!view.session.ended && !view.running && !continued.current) {
          continued.current = true;
          api
            .resumeSession(sessionId)
            .then(() => dispatch({ type: "resumed" }))
            .catch((e) => dispatch({ type: "failed", error: errorText(e) }));
        }
      })
      .catch((e) => dispatch({ type: "failed", error: errorText(e) }));
    return unsubscribe;
  }, [sessionId, refresh]);

  async function act(action: () => Promise<unknown>, after?: () => void) {
    try {
      await action();
      after?.();
    } catch (e) {
      dispatch({ type: "failed", error: errorText(e) });
    }
  }

  const send = (text: string) =>
    act(async () => {
      dispatch({ type: "waiting" });
      dispatch({ type: "sent", message: await api.sendMessage(sessionId, text) });
    });
  const endSession = () =>
    act(async () => {
      dispatch({ type: "waiting" });
      dispatch({ type: "sent", message: await api.requestEnd(sessionId) });
    });
  const reconnect = () =>
    act(
      () => api.resumeSession(sessionId),
      () => dispatch({ type: "resumed" }),
    );
  const answer = async (answer: ProposalAnswer) => {
    // Errors go back to the editor, which shows them next to the map being edited.
    await api.answerProposal(sessionId, answer);
    dispatch({ type: "proposal_answered" });
  };

  if (!view) {
    return (
      <main className="page narrow">
        {state.error ? <p className="error">{state.error}</p> : <p className="muted">Loading…</p>}
      </main>
    );
  }

  const title =
    view.session.kind === "placement" ? KIND_LABELS.placement : `${KIND_LABELS[view.session.kind]}: ${state.focus.map((c) => c.name).join(", ")}`;
  const canType = status === "running" && !state.tutorTurn && !state.proposal;

  return (
    <div className="session">
      <header className="session-header">
        <button className="link" onClick={() => go({ page: "subject", subjectId: view.subject.id })}>
          ← {view.subject.name}
        </button>
        <h1>{title}</h1>
        <span className="spacer" />
        {status === "running" && (
          <button
            onClick={endSession}
            disabled={state.tutorTurn || !!state.proposal}
            title="The tutor brings your notes up to date and writes the session note. Leaving the screen instead keeps the session open to continue later."
          >
            End session
          </button>
        )}
      </header>

      <div className="session-body">
        <section className="chat">
          <Transcript messages={state.messages} streaming={state.streaming} thinking={state.tutorTurn} />
          {state.error && (
            <p className="error banner">
              {state.error}{" "}
              <button className="link" onClick={() => dispatch({ type: "dismiss_error" })}>
                Dismiss
              </button>
            </p>
          )}
          {status === "stopped" && (
            <div className="banner stopped">
              <p>
                The conversation with the tutor stopped.
                {state.stoppedReason && <span className="muted"> {state.stoppedReason}</span>}
              </p>
              <button className="primary" onClick={reconnect}>
                Reconnect
              </button>
            </div>
          )}
          {status === "ended" ? (
            <div className="summary">
              <h2>Session ended</h2>
              {state.note && <Markdown text={state.note} />}
              <button className="primary" onClick={() => go({ page: "subject", subjectId: view.subject.id })}>
                Back to {view.subject.name}
              </button>
            </div>
          ) : (
            status === "running" && <Composer disabled={!canType} onSend={send} />
          )}
          {state.proposal && (
            <ProposalEditor subjectId={view.subject.id} proposal={state.proposal} onAnswer={answer} />
          )}
        </section>
        <SidePanel
          focus={state.focus}
          areas={view.areas}
          panel={state.panel}
          placement={view.session.kind === "placement"}
        />
      </div>
    </div>
  );
}

function Transcript({ messages, streaming, thinking }: { messages: Message[]; streaming: string; thinking: boolean }) {
  const end = useRef<HTMLDivElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const stickToBottom = useRef(true);

  // Follow new text, unless the learner has scrolled up to read.
  useLayoutEffect(() => {
    if (stickToBottom.current) end.current?.scrollIntoView({ block: "end" });
  }, [messages, streaming, thinking]);

  return (
    <div
      className="transcript"
      ref={scroller}
      onScroll={() => {
        const el = scroller.current;
        if (el) stickToBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
      }}
    >
      {messages.map((message) =>
        isAppMessage(message) ? (
          <p key={message.id} className="app-message">
            {message.content.includes("end the session") ? "You asked to end the session." : message.content}
          </p>
        ) : (
          <div key={message.id} className={`message ${message.role}`}>
            <Markdown text={message.content} />
          </div>
        ),
      )}
      {streaming ? (
        <div className="message assistant writing">
          <Markdown text={streaming} />
        </div>
      ) : (
        thinking && <p className="thinking">Thinking…</p>
      )}
      <div ref={end} />
    </div>
  );
}

const QUICK = [
  { label: "Harder", text: "harder" },
  { label: "Easier", text: "easier" },
  { label: "Just tell me", text: "just tell me" },
];

/** The learner's input. Enter sends; in code mode Enter is a new line and Ctrl+Enter sends. */
function Composer({ disabled, onSend }: { disabled: boolean; onSend: (text: string) => void }) {
  const [text, setText] = useState("");
  const [code, setCode] = useState(false);

  function submit() {
    const trimmed = text.trim();
    if (!trimmed || disabled) return;
    onSend(code ? "```\n" + text.replace(/\s+$/, "") + "\n```" : trimmed);
    setText("");
  }

  function onKeyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (event.key !== "Enter") return;
    const send = code ? event.ctrlKey || event.metaKey : !event.shiftKey;
    if (send) {
      event.preventDefault();
      submit();
    }
  }

  return (
    <div className="composer">
      <div className="quick">
        {QUICK.map((q) => (
          <button key={q.text} className="small" disabled={disabled} onClick={() => onSend(q.text)}>
            {q.label}
          </button>
        ))}
        <span className="spacer" />
        <label className="small toggle">
          <input type="checkbox" checked={code} onChange={(e) => setCode(e.target.checked)} /> Code
        </label>
      </div>
      <div className="composer-row">
        <textarea
          className={code ? "code" : undefined}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={onKeyDown}
          placeholder={code ? "Write code. Ctrl+Enter sends." : "Your answer. Enter sends, Shift+Enter for a new line."}
          rows={code ? 6 : 3}
          autoFocus
        />
        <button className="primary" disabled={disabled || !text.trim()} onClick={submit}>
          Send
        </button>
      </div>
    </div>
  );
}
