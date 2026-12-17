import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { applyAppearance, type Mode } from "../styles/appearance";

export type NotesTheme = "app" | "light" | "dark";
let preference: NotesTheme = "app";
let appMode: Mode = "system";
let revision = 0;

function refresh() {
  applyAppearance(preference === "app" ? appMode : preference);
}

export const initialTheme = invoke<NotesTheme>("notes_appearance")
  .then((mode) => {
    preference = mode;
    refresh();
    return mode;
  })
  .catch(() => preference);

export async function syncAppearance() {
  await listen<Mode>("appearance", ({ payload }) => {
    revision++;
    appMode = payload;
    refresh();
  });
  const mode = await invoke<Mode>("get_appearance");
  if (!revision) appMode = mode;
  refresh();
}

export async function updateTheme(mode: NotesTheme) {
  await initialTheme;
  preference = await invoke<NotesTheme>("notes_appearance", { mode });
  refresh();
}

export function currentTheme() {
  return preference;
}
