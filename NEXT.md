# NEXT.md

ERX Tools v0.5.4 is released. The next planned releases are v0.5.5 for UI and visual changes, v0.5.6 for Windows Hello, v0.5.7 for Secure Notes improvements, and v0.5.8 for backups and security.
Test and commit each phase separately. Build a release after its three phases are complete. Record completed work in the release notes and remove it from this roadmap.

## v0.5.5 — UI and visual changes

### Phase 1: Home and Settings
- Replace the About button with a Settings button and move About into Settings. Preserve the About dialog's appearance and existing actions.
- Let users reorder Home tiles by holding the left mouse button and dragging. Preserve the order after restarting the app, and verify that a regular click still opens the tool.

### Phase 2: Appearance and clipboard warnings
- Add Light, Dark, and System modes to Settings. In System mode, apply Windows theme changes live.
- Check Home, System Manager, Vault, Secure Notes, and dialogs in all three modes.
- Give the 30-second clipboard warning a visible warning color in both Secure Notes and Vault. Secure Notes currently lacks the color used in Vault. Check readability in Light, Dark, and System modes using the existing countdown behavior.

### Phase 3: Secure Notes editor
- Review the existing editor controls and fill the remaining gaps for five font sizes, bold, italic, underline, and strikethrough.
- Support text color for a word, a selection, or the entire note, along with colored highlighting, small headings, and bulleted lists.
- Verify that encrypted export and import preserve formatting. If the notebook format needs to change for a new formatting control, protect the upgrade with a backup.

## v0.5.6 — Windows Hello for Secure Notes

### Phase 1: Protection design
- Plan TPM-backed protection for the notebook key and preserve passphrase access to existing encrypted notebooks.

### Phase 2: Enrollment and unlock
- Let users enable or disable Windows Hello and unlock their encrypted notebook with it. Keep passphrase unlock available.

### Phase 3: Fallback and recovery tests
- Verify unlock after restarting Windows, cancelling a prompt, changing the passphrase, and losing access to Hello. Test passphrase access on systems without Hello or TPM.

## v0.5.7 — Secure Notes loading, saving, and organization

### Phase 1: On-demand note content loading
- On unlock, load the note list first and load each note's content when selected.
- Test unlock speed with a large notebook.

### Phase 2: Optional autosave
- Let users turn off autosave and save manually.
- Preserve each note's unsaved edits and undo/redo history when switching between notes.
- Warn about unsaved changes when exiting the app.

### Phase 3: Folder organization
- Support creating, renaming, and deleting folders and moving notes between them.
- Preserve folder organization in encrypted export and import.

## v0.5.8 — Backups and security

### Phase 1: Encrypted backup portability and automation
- Export an encrypted backup on one Windows system, restore it with the correct passphrase on another, and verify that the notes and folder organization survive. Fix any compatibility issue found.
- Add a Settings toggle to save a verified encrypted snapshot after each successful unlock once the notebook view opens.
- Support a configurable retention count. Prune old backups only after the new snapshot has been saved and verified.
- Support a configurable destination, including other drives. Handle unavailable destinations and explain that each backup uses the passphrase active when it was created.

### Phase 2: Secure Notes security history
- Add an independent Settings toggle for failed unlock reports. Show the local date and time in the unlocked notebook's settings. Store only event metadata and use a fixed mask such as `******` in the report.
- Add a separate opt-in setting for passphrase change history. Encrypt saved entries under the current notebook protection, require the current passphrase before allowing the user to reveal a previous one, and let the user clear the history.
- Keep previous passphrases available for deliberate viewing in Settings only. Unlock, import, restore, and encryption must never consult the history.

### Phase 3: Vault clipboard verification
- Verify Vault's existing Windows cloud clipboard exclusion. Test Windows clipboard history and the 30-second clearing behavior again as part of the check.

## Later releases

Plan the remaining v0.5 releases and v0.6.0 after v0.5.8.
