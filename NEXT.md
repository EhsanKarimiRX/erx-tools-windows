# NEXT.md

ERX Tools alternates between Tick (UI/visual) and Tock (technical/security) releases.
Baseline for v0.5.4: v0.5.3 (released).
Each release has three phases; each phase is tested and committed separately, and the release is only built after all three phases are complete.
Completed items must be moved to the release notes and removed from this file.
The v0.5 line plan: from v0.5.4 to v0.5.9; after that v0.6.0.

## v0.5.4 — Tock (passwords and screen protection)

### Phase 1: Unify Export/Import and a single words panel
- **Export and import focus.** When the user presses Tab, keyboard focus stays inside the active dialog and does not move out (focus trap).
- **Export wording.** Consistent language for "current Secure Notes password" and "notebook words" across all dialogs.
- **Export progress.** A progress indicator during export validation and export-all when the wait is unclear, following the import pattern.
- **One words panel.** Share the words UI and `CopyCountdown` across `CreateScreen`, `SettingsScreen`, and the export `WordsPanel`. After the refactor, manually test all three flows and ensure the user behavior has not changed.
- Definition of done: all three places use one component and the tests are green.

### Phase 2: Passphrase transfer and Copy (Quantum Resistance Vault)
- **Direct transfer.** Whenever an in-app destination exists, transfer words between ERX Tools views without writing them to the system clipboard.
- **Copy for other apps.** Keep it.
- **Native Windows clipboard.** Set exclusion formats for clipboard history and cloud-sync.
- **Automatic clearing.** Clear the app's copy after about 30 seconds.
- Definition of done: test with Win+V and cloud clipboard that the words were not recorded in history.

### Phase 3: Screen capture protection (Quantum Resistance Vault)
- **Enable.** Turn on Windows capture protection before Vault shows the words or opens the passphrase selection UI.
- **Duration.** Keep it active while the words are visible and remove it after they are hidden or the user leaves Vault.
- **System Manager.** After switching back, the cards must be capturable again.
- **Documentation.** Document that the protection applies to the window and depends on the capture method.
- Definition of done: test with Snipping Tool and screen recording, both during display and after exiting.

## v0.5.5 — Tick (Home screen and Settings)

### Phase 1: Settings button instead of About
- Replace the About button with a Settings button.
- Move About into Settings; its display and frame must not change.
- Definition of done: all previous About paths still work.

### Phase 2: Display mode
- A mode selector in Settings: Light, Dark, System.
- Check every screen in all three modes (Home, System Manager, Vault, Secure Notes, dialogs).
- "System" mode must also switch live when the Windows theme changes.
- Later (optional): ??? (to be completed)

### Phase 3: Move tiles
- Reorder tool tiles by holding the left click on each tile.
- Preserve the order after closing and reopening the app.
- Definition of done: a simple click still opens the tool, and only holding starts a drag.

## v0.5.6 — Tock (backup foundation)

### Phase 1: Verify encrypted backup portability
- Export on one Windows system, restore with the correct password on another system, and verify the notes came back intact.
- If a problem is found, fix it before moving to the next phase.

### Phase 2: On-demand note content loading
- On unlock, load only the list and load each note's content when it is selected.
- Test with a large notebook (many notes) for unlock speed.

### Phase 3: Optional autosave
- Turn autosave off and save manually.
- Preserve each note's unsaved edits and undo/redo history when switching between notes.
- Warn about unsaved changes only when exiting the app.

## v0.5.7 — Tick (editor and folders)

### Phase 1: Base formatting
- Word toolbar: five font sizes, bold, italic, underline, and strikethrough.
- Export and Import must preserve formatting.
- Make the storage format upgrade safe with a backup before upgrading.

### Phase 2: Colors and text structure
- Text color for a word, selection, or the entire note.
- Colored highlighting.
- Small headings and bulleted lists.

### Phase 3: Folders
- Organize notes in folders.
- Create, rename, delete folders, and move notes.
- Export/Import must include folders.

## v0.5.8 — Tock (automatic backup)

### Phase 1: Automatic backup core
- A toggle in Settings.
- After each successful unlock and once the notebook view opens, save a verified encrypted snapshot.

### Phase 2: Retention count
- Configure the number of backups.
- Prune excess backups only after the new snapshot has been saved and verified.

### Phase 3: Destination and passphrase explanation
- Choose a destination, with support for other drives and correct behavior when the drive is unavailable.
- Show that each backup uses the passphrase active when it was created.

## v0.5.9 — Tock (Secure Notes security)

### Phase 1: Failed unlock report
- An independent toggle in Settings.
- Show the local date and time of each failed unlock in the unlocked notebook's settings.
- Display a fixed mask such as `******`; record only event metadata and keep the submitted words and their length out of the report.

### Phase 2: Passphrase change history
- A separate, opt-in toggle.
- Record when the passphrase changes and let the authenticated user deliberately reveal a previous passphrase for an older export.
- Keep the history encrypted under the current notebook protection, require the current passphrase before revealing an entry, and let the user clear it.
- Saved entries are for display in Settings only, and unlock/import/restore/encryption must never consult them.

### Phase 3: Windows Hello
- TPM-backed Windows Hello unlock for Secure Notes.
- The words fallback path must remain.
- Correct behavior on a system without Hello or TPM.

## v0.6.0
Plan after the v0.5.9 release.
