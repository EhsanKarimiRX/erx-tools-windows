# NEXT - release plan

ERX Tools alternates between Tick releases for UI and visual improvements and Tock releases for technical and security work. The project owner approved v0.5.2 as the baseline for v0.5.3. Move completed items into the release notes and remove them from this file.

## v0.5.4 — Tock (technical and security improvements)

### Secure Notes

- **Verify encrypted backup portability.** Export a backup on one Windows system, then use the correct password to restore it on another and verify that the notes came back intact.
- **Load note content on demand.** Load the note list on unlock and load each note's content when the user selects it.
- **Optional autosave.** Let users turn autosave off and save manually. In this mode, preserve each note's unsaved edits and undo/redo history when switching notes. Warn about unsaved changes only when exiting the app.
- **One words panel.** Share the words UI and `CopyCountdown` across `CreateScreen`, `SettingsScreen`, and the export `WordsPanel`. Verify all three flows after the refactor.
- **Windows Hello.** Add TPM-backed Windows Hello unlock for Secure Notes.
- **Automatic encrypted backups.** Add a Settings toggle, a destination picker that supports other drives, and a retention count. After each successful unlock, once the notebook view opens, save a verified encrypted snapshot. Prune excess backups only after the new snapshot has been saved and verified. Explain that each backup uses the passphrase active when it was created.
- **Failed unlock report.** Add an independent Settings toggle and show the local date and time of each failed unlock in the unlocked notebook's settings. Display a fixed mask such as `******` for the attempt. Record only event metadata and keep the submitted words and their length out of the report.
- **Passphrase change history.** Add a separate, opt-in Settings toggle. Record when the user changes the passphrase and let the authenticated user deliberately reveal a previous passphrase for manual use with an older export. Keep the history encrypted under the current notebook protection, require the current passphrase before revealing an entry, and let the user clear the history. Use saved entries exclusively for display in Settings. Unlock, import, restore, and encryption must never consult them.

### Quantum Resistance Vault

- **Passphrase transfer and Copy.** Transfer words directly between ERX Tools views whenever an in-app destination exists, without writing them to the system clipboard. Keep Copy for pasting into other apps. Use the native Windows clipboard path with history and cloud-sync exclusion formats and clear the app's copy after about 30 seconds.
- **Screen capture protection for passphrase selection and display.** Enable Windows capture protection before Vault shows the words or opens the passphrase selection UI. Keep it active while the words are visible and remove it after they are hidden or the user leaves Vault. Verify that System Manager cards can still be captured after switching back. Document that the Windows protection applies to the window and depends on the capture method.

## v0.5.5 — Tick (UI and visual improvements)

### Secure Notes

- **Word toolbar.** Offer five font sizes, text color for a word, selection or entire note, colored highlighting, bold, italic, underline and strikethrough.
- **Other formatting.** Add small headings and bulleted lists.
- **Folders.** Let users organize notes in folders.
- **Export and import focus.** Keep keyboard focus inside the active dialog when the user presses Tab.
- **Export wording and progress.** Use consistent language for the current Secure Notes password and notebook words. Show a progress indicator during export validation and export-all if the wait is unclear, following the import prompt.

### Home screen

- **Move tiles.** Let users reorder the tool tiles.
