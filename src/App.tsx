import { useCallback, useEffect, useState } from "react";

import { api, errorText, type Today } from "./api.ts";
import { Guide } from "./Guide.tsx";
import { Home } from "./Home.tsx";
import { NewSubjectPage } from "./NewSubjectPage.tsx";
import { SessionPage } from "./SessionPage.tsx";
import { SettingsPage } from "./SettingsPage.tsx";
import { SubjectPage } from "./SubjectPage.tsx";
import { Shell } from "./Shell.tsx";

export type Route =
  | { page: "home" }
  | { page: "subject"; subjectId: number }
  | { page: "session"; sessionId: number }
  | { page: "new" }
  | { page: "guide" }
  | { page: "settings" };

export type Go = (route: Route) => void;

export function App() {
  const [route, setRoute] = useState<Route>({ page: "home" });
  // The overview feeds the sidebar and most pages. It is loaded again on every move,
  // since a session may have changed levels and due dates in the meantime.
  const [today, setToday] = useState<Today | null>(null);
  const [error, setError] = useState<string | null>(null);

  const reload = useCallback(
    () =>
      api
        .today()
        .then((today) => {
          setToday(today);
          setError(null);
        })
        .catch((e) => setError(errorText(e))),
    [],
  );

  useEffect(() => {
    if (route.page !== "session") void reload();
  }, [route, reload]);

  if (route.page === "session") {
    return <SessionPage key={route.sessionId} sessionId={route.sessionId} go={setRoute} />;
  }

  return (
    <Shell route={route} today={today} go={setRoute}>
      {error && <p className="error banner">{error}</p>}
      {page(route, today, setRoute, reload)}
    </Shell>
  );
}

function page(
  route: Exclude<Route, { page: "session" }>,
  today: Today | null,
  go: Go,
  reload: () => Promise<void>,
) {
  switch (route.page) {
    case "home":
      return <Home today={today} go={go} reload={reload} />;
    case "subject":
      return (
        <SubjectPage key={route.subjectId} subjectId={route.subjectId} today={today} go={go} reload={reload} />
      );
    case "new":
      return <NewSubjectPage go={go} />;
    case "guide":
      return <Guide />;
    case "settings":
      return <SettingsPage />;
  }
}
