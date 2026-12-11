import { useState } from "react";

import { Home } from "./Home.tsx";
import { SessionPage } from "./SessionPage.tsx";
import { SettingsPage } from "./SettingsPage.tsx";
import { SubjectPage } from "./SubjectPage.tsx";

export type Route =
  | { page: "home" }
  | { page: "subject"; subjectId: number }
  | { page: "session"; sessionId: number }
  | { page: "settings" };

export type Go = (route: Route) => void;

export function App() {
  const [route, setRoute] = useState<Route>({ page: "home" });
  switch (route.page) {
    case "home":
      return <Home go={setRoute} />;
    case "subject":
      return <SubjectPage key={route.subjectId} subjectId={route.subjectId} go={setRoute} />;
    case "session":
      return <SessionPage key={route.sessionId} sessionId={route.sessionId} go={setRoute} />;
    case "settings":
      return <SettingsPage go={setRoute} />;
  }
}
