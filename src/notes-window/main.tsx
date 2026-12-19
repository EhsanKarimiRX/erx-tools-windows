import { installProtectedPaste } from "../shared/protectedPaste";
import React from "react";
import ReactDOM from "react-dom/client";
import { syncAppearance } from "./appearance";
import NotesWindowApp from "./NotesWindowApp";
import "../styles/global.css";
import "./notes-window.css";

void syncAppearance().catch(() => {
  // Fall back to the system theme when the bridge is unavailable.
});

installProtectedPaste();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <NotesWindowApp />
  </React.StrictMode>,
);
