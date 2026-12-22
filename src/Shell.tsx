// The frame around every screen but a session: the sidebar with the subjects, then the page.

import type { ReactNode } from "react";

import { daysFromToday, formatDue, type SubjectProgress, type Today } from "./api.ts";
import type { Go, Route } from "./App.tsx";
import { DueDot, Icon, Logo } from "./ui.tsx";

export function Shell({
  route,
  today,
  go,
  children,
}: {
  route: Route;
  today: Today | null;
  go: Go;
  children: ReactNode;
}) {
  const due = today?.subjects.reduce((sum, s) => sum + s.due, 0) ?? 0;
  const current = (page: Route["page"]) => (route.page === page ? "page" : undefined);

  return (
    <div className="shell">
      <nav className="sidebar" aria-label="Subjects">
        <div className="brand">
          <Logo />
          Socratic SRL
        </div>
        <button className="new-subject" aria-current={current("new")} onClick={() => go({ page: "new" })}>
          <Icon name="plus" />
          New subject
        </button>
        <button className="nav-item" aria-current={current("home")} onClick={() => go({ page: "home" })}>
          <Icon name="grid" />
          <span className="nav-label">Overview</span>
          {due > 0 && <span className="nav-count">{due} due</span>}
        </button>

        {today && today.subjects.length > 0 && (
          <>
            <h2 className="nav-heading">Subjects</h2>
            <ul className="nav-subjects">
              {today.subjects.map((progress) => (
                <li key={progress.subject.id}>
                  <button
                    className="nav-subject"
                    aria-current={
                      route.page === "subject" && route.subjectId === progress.subject.id ? "page" : undefined
                    }
                    onClick={() => go({ page: "subject", subjectId: progress.subject.id })}
                  >
                    <span className="nav-subject-text">
                      <span className="nav-subject-name">{progress.subject.name}</span>
                      <SubjectDue progress={progress} />
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          </>
        )}

        <span className="spacer" />
        <button className="nav-item quiet" aria-current={current("guide")} onClick={() => go({ page: "guide" })}>
          <Icon name="help" />
          <span className="nav-label">How it works</span>
        </button>
        <button className="nav-item quiet" aria-current={current("settings")} onClick={() => go({ page: "settings" })}>
          <Icon name="settings" />
          <span className="nav-label">Settings</span>
        </button>
      </nav>
      <main className="main">{children}</main>
    </div>
  );
}

/** "Due today", "Next check in 3 days", or why there is none. */
export function SubjectDue({ progress }: { progress: SubjectProgress }) {
  if (progress.due > 0) {
    return (
      <span className="due-text today">
        <DueDot />
        Due today
      </span>
    );
  }
  if (progress.next_due_at !== null && daysFromToday(progress.next_due_at) > 0) {
    return <span className="due-text">Next check {formatDue(progress.next_due_at)}</span>;
  }
  return <span className="due-text">{progress.concepts.length === 0 ? "No map yet" : "Nothing scheduled yet"}</span>;
}
