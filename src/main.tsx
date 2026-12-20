import React from "react";
import ReactDOM from "react-dom/client";

import { App } from "./App.tsx";
import { startEventRouting } from "./events.ts";
import "@fontsource-variable/inter";
import "@fontsource-variable/space-grotesk";
import "./App.css";

void startEventRouting();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
