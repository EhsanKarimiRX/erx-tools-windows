# NEXT.md

ERX Tools v0.5.5 is ready for publication. The next planned releases are v0.5.6 for Windows Hello, v0.5.7 for Secure Notes improvements, and v0.5.8 for backups and security.
Test and commit each phase separately. Build a release after its three phases are complete. Record completed work in the release notes and remove it from this roadmap.

## v0.5.6 — Windows Hello for Secure Notes

### Phase 1: Protection design (documented in [Secure Notes format](docs/NOTES_FORMAT.md#15-planned-windows-hello-unlock))
Present these choices in order during setup. Explain that both use XChaCha20-Poly1305 with a 256-bit key for note content.

1. **Windows Hello (Windows PIN)** — Choose this for everyday access on this device. Anyone who can verify with your PIN on this device can open the notebook. Keep your notebook passphrase for recovery.
2. **Passphrase only** — Choose this to keep notes independent of Windows sign-in. Enter your separate notebook passphrase each time. A long, random phrase makes guessing harder.

### Phase 2: Enrollment and unlock
- Implement the choices above and let users switch in Settings. Require fresh Windows verification with PIN support for every Hello unlock. Keep passphrase unlock available.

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
