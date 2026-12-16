import React from "react";
import ReactDOM from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { applyAppearance, type Mode } from "../styles/appearance";
import NotesWindowApp from "./NotesWindowApp";
import "../styles/global.css";
import "./notes-window.css";

// Subscribe first so a change during startup cannot be missed.
async function syncAppearance() {
  let changed = false;
  await listen<Mode>("appearance", ({ payload }) => {
    changed = true;
    applyAppearance(payload);
  });
  const mode = await invoke<Mode>("get_appearance");
  if (!changed) applyAppearance(mode);
}

void syncAppearance().catch(() => {
  // Fall back to the system theme when the bridge is unavailable.
});

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <NotesWindowApp />
  </React.StrictMode>,
);
