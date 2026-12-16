use std::sync::Mutex;
use tauri::{Emitter, State, Window};

#[derive(Clone, Copy, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    System,
    Light,
    Dark,
}

// The isolated Notes webview cannot read the main window's local storage.
#[derive(Default)]
pub struct Appearance(Mutex<Mode>);

#[tauri::command]
pub fn set_appearance(
    window: Window,
    state: State<'_, Appearance>,
    mode: Mode,
) -> Result<(), &'static str> {
    if window.label() != "main" {
        return Err("Only the main window can change appearance.");
    }
    *state.0.lock().map_err(|_| "Theme unavailable")? = mode;
    window
        .emit_to(
            crate::tools::notes::commands::NOTES_WINDOW_LABEL,
            "appearance",
            mode,
        )
        .map_err(|_| "Theme notification failed")
}

#[tauri::command]
pub fn get_appearance(state: State<'_, Appearance>) -> Result<Mode, &'static str> {
    state
        .0
        .lock()
        .map(|mode| *mode)
        .map_err(|_| "Theme unavailable")
}
