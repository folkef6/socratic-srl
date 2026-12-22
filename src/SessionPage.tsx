import {
  Fragment,
  useCallback,
  useEffect,
  useLayoutEffect,
  useReducer,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";

import {
  api,
  errorText,
  formatAgo,
  isAppMessage,
  KIND_LABELS,
  plural,
  type Message,
  type ProposalAnswer,
  type TutorEvent,
} from "./api.ts";
import type { Go } from "./App.tsx";
import { subscribe } from "./events.ts";
import { Markdown } from "./Markdown.tsx";
import { ProposalEditor } from "./ProposalEditor.tsx";
import { initialState, reduce, type SessionState } from "./sessionState.ts";
import { SessionSummary } from "./SessionSummary.tsx";
import { Icon, LevelBar } from "./ui.tsx";

export function SessionPage({ sessionId, go }: { sessionId: number; go: Go }) {
  const [state, dispatch] = useReducer(reduce, initialState);
  const { view, status } = state;
  // Opening an unfinished session continues it, once per visit.
  const continued = useRef(false);
  // An ended session shows its summary; the conversation is a click away.
  const [showTranscript, setShowTranscript] = useState(false);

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
            .then(() => {
              dispatch({ type: "resumed" });
              refresh();
            })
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
      () => {
        dispatch({ type: "resumed" });
        refresh();
      },
    );
  // The tutor's turn can be stopped while it writes, thinks or uses tools, but not while
  // it waits for the learner to answer a proposed map.
  const canStop = status === "running" && state.tutorTurn && !state.proposal && !state.stopping;
  const stop = useCallback(() => {
    dispatch({ type: "stopping" });
    api.interruptSession(sessionId).catch((e) => dispatch({ type: "failed", error: errorText(e) }));
  }, [sessionId]);
  useEffect(() => {
    if (!canStop) return;
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented) {
        event.preventDefault();
        stop();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [canStop, stop]);

  const answer = async (answer: ProposalAnswer) => {
    // Errors go back to the editor, which shows them next to the map being edited.
    await api.answerProposal(sessionId, answer);
    dispatch({ type: "proposal_answered" });
  };

  if (!view) {
    return (
      <main className="page narrow">
        {state.error ? <p className="error banner">{state.error}</p> : <p className="muted">Loading…</p>}
      </main>
    );
  }

  const canType = status === "running" && !state.tutorTurn && !state.proposal;
  const toSubject = () => go({ page: "subject", subjectId: view.subject.id });
  const summary = status === "ended" && !showTranscript;

  return (
    <div className="session">
      <header className="session-header">
        <button className="icon-button" onClick={toSubject} aria-label={`Back to ${view.subject.name}`}>
          <Icon name="back" />
        </button>
        <SessionTitle state={state} />
        <span className="spacer" />
        {status === "running" && view.model && (
          <span
            className="model-chip"
            title={`${view.model.id}, ${view.model.effort} effort. Change it in Settings: it applies when a session starts or is reconnected.`}
          >
            {view.model.label}
            <span className="muted"> · {view.model.effort}</span>
          </span>
        )}
        {status === "ended" && (
          <button className="ghost" onClick={() => setShowTranscript(!showTranscript)}>
            {showTranscript ? "Show summary" : "Show conversation"}
          </button>
        )}
        {status === "running" && (
          <button
            onClick={endSession}
            disabled={state.tutorTurn || !!state.proposal}
            title="The tutor brings your notes up to date, rates what it checked, and writes the session note. Leaving the screen instead keeps the session open to continue later."
          >
            End session
          </button>
        )}
      </header>

      <div className="session-body">
        <section className="chat">
          {summary ? (
            <div className="transcript">
              <SessionSummary
                activity={state.activity}
                note={state.note}
                onBack={toSubject}
                backLabel={`Back to ${view.subject.name}`}
              />
            </div>
          ) : (
            <Transcript
              messages={state.messages}
              streaming={state.streaming}
              thinking={state.tutorTurn}
              stoppedAfter={state.stoppedAfter}
              hint={status === "running" && view.session.kind !== "placement"}
            />
          )}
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
          {status === "running" && (
            <Composer
              disabled={!canType}
              onSend={send}
              onStop={state.tutorTurn && !state.proposal ? stop : null}
              stopping={state.stopping}
            />
          )}
          {state.proposal && (
            <ProposalEditor subjectId={view.subject.id} proposal={state.proposal} onAnswer={answer} />
          )}
        </section>
      </div>
    </div>
  );
}

/**
 * What the session is about, and for a check how far it has got: concepts rated out of
 * those it covers. The tutor interleaves them, so the count says how many, not which.
 */
function SessionTitle({ state }: { state: SessionState }) {
  const { view, focus, activity, status } = state;
  if (!view) return null;
  const { kind } = view.session;
  const rated = new Set(
    activity.flatMap((item) =>
      item.kind === "change" && item.change.kind === "rated" ? [item.change.rated.review.concept_id] : [],
    ),
  ).size;
  const n = focus.length;
  const title =
    kind === "placement"
      ? view.subject.name
      : kind === "deep_dive"
        ? focus.map((c) => c.name).join(", ")
        : status === "ended"
          ? rated === n
            ? `${plural(n, "concept")} checked`
            : `${rated} of ${plural(n, "concept")} checked`
          : `Concept ${Math.min(rated + 1, n)} of ${n}`;
  const single = kind === "deep_dive" && focus.length === 1 ? focus[0] : null;

  return (
    <>
      <div className="session-title">
        <p className="eyebrow">
          {KIND_LABELS[kind]}
          {kind !== "placement" && ` · ${view.subject.name}`}
        </p>
        <h1>{title}</h1>
      </div>
      {single && (
        <span className="session-pill">
          <LevelBar level={single.level} />
          Level {single.level} of 5 ·{" "}
          {single.memory ? `last checked ${formatAgo(single.memory.last_review_at)}` : "not checked yet"}
        </span>
      )}
      {kind === "check" && n > 0 && (
        <span className="session-progress" role="img" aria-label={`${rated} of ${n} concepts checked`}>
          {focus.map((c, i) => (
            <span
              key={c.id}
              className={i < rated ? "done" : i === rated && status === "running" ? "current" : undefined}
            />
          ))}
        </span>
      )}
    </>
  );
}

function Transcript({
  messages,
  streaming,
  thinking,
  stoppedAfter,
  hint,
}: {
  messages: Message[];
  streaming: string;
  thinking: boolean;
  stoppedAfter: number | null;
  hint: boolean;
}) {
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
      <div className="transcript-inner">
        {hint && <p className="app-message">Answer from memory first. Ask for a hint any time.</p>}
        {messages.map((message) => (
          <Fragment key={message.id}>
            {isAppMessage(message) ? (
              <p className="app-message">
                {message.content.includes("end the session") ? "You asked to end the session." : message.content}
              </p>
            ) : (
              <MessageView role={message.role} text={message.content} />
            )}
            {message.id === stoppedAfter && <p className="app-message">You stopped the tutor.</p>}
          </Fragment>
        ))}
        {streaming && <MessageView role="assistant" text={streaming} />}
        {/* For the whole turn: also after the text, while the tutor uses tools. */}
        {thinking && (
          <div className={`message assistant${streaming ? " continued" : ""}`}>
            <Avatar role="assistant" />
            <p className="thinking" role="status" aria-label="The tutor is working. Press Escape to stop it.">
              <span />
              <span />
              <span />
            </p>
          </div>
        )}
      </div>
      <div ref={end} />
    </div>
  );
}

function MessageView({ role, text }: { role: Message["role"]; text: string }) {
  return (
    <div className={`message ${role}`}>
      <Avatar role={role} />
      <div className="bubble">
        <Markdown text={text} />
      </div>
    </div>
  );
}

function Avatar({ role }: { role: Message["role"] }) {
  return (
    <span className="avatar" aria-hidden="true">
      {role === "assistant" ? "T" : "You"}
    </span>
  );
}

/**
 * The learner's input. Enter sends; in code mode Enter is a new line and Ctrl+Enter sends.
 * During the tutor's turn the learner can write ahead, and Send becomes Stop.
 */
function Composer({
  disabled,
  onSend,
  onStop,
  stopping,
}: {
  disabled: boolean;
  onSend: (text: string) => void;
  onStop: (() => void) | null;
  stopping: boolean;
}) {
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
      <div className="composer-box">
        <textarea
          className={code ? "code" : undefined}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={onKeyDown}
          placeholder={code ? "Write code. Ctrl+Enter sends." : "Your answer. Enter sends, Shift+Enter for a new line."}
          rows={code ? 6 : 2}
          autoFocus
        />
        <div className="composer-bar">
          <span className="spacer" />
          <label className="toggle">
            <input type="checkbox" checked={code} onChange={(e) => setCode(e.target.checked)} />
            <span>Code</span>
          </label>
          {onStop ? (
            <button className="send" onClick={onStop} disabled={stopping} title="Stop the tutor (Esc)">
              {stopping ? "Stopping…" : "Stop"}
              {!stopping && <kbd>Esc</kbd>}
            </button>
          ) : (
            <button className="primary send" disabled={disabled || !text.trim()} onClick={submit}>
              Send
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

