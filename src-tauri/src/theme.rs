use std::sync::Mutex;
use tauri::{Emitter, Manager, State, Window};

#[derive(Clone, Copy, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NotesTheme {
    #[default]
    App,
    Light,
    Dark,
}

// The Notes webview has a disposable profile. Persist only the theme name
// outside the notebook so the lock screen can use it before authentication.
#[tauri::command(async)]
pub fn notes_appearance(
    window: Window,
    mode: Option<NotesTheme>,
) -> Result<NotesTheme, &'static str> {
    if window.label() != crate::tools::notes::commands::NOTES_WINDOW_LABEL {
        return Err("Invalid window");
    }
    let dir = window
        .app_handle()
        .path()
        .app_local_data_dir()
        .map_err(|_| "Theme unavailable")?;
    let path = dir.join("notes-theme.json");
    if let Some(value) = mode {
        std::fs::create_dir_all(&dir).map_err(|_| "Theme unavailable")?;
        let bytes = serde_json::to_vec(&value).map_err(|_| "Theme unavailable")?;
        crate::tools::notes::export::write_export_file(&path, &bytes)
            .map_err(|_| "Could not save theme")?;
        return Ok(value);
    }
    Ok(crate::tools::notes::export::read_file_limited(&path, 64)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default())
}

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
