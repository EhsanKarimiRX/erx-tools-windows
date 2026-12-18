# NEXT.md

ERX Tools v0.5.5 is ready for publication. The next planned releases are v0.5.6 for Windows Hello, v0.5.7 for Secure Notes improvements, and v0.5.8 for backups and security.
Test and commit each phase separately. Build a release after its planned phases are complete. Record completed work in the release notes and remove it from this roadmap.

## v0.5.6 — Windows Hello for Secure Notes

### Phase 1: Protection design (documented in [Secure Notes format](docs/NOTES_FORMAT.md#15-windows-hello-unlock))
Present these choices in order during setup. Explain that both use XChaCha20-Poly1305 with a 256-bit key for note content.

1. **Windows Hello (Windows PIN)** — Use your PIN on this device. Anyone with this device and your PIN can open your notes. No notebook passphrase is required. If you lose access to Hello, recovery depends on a portable encrypted copy and its passphrase.
2. **Passphrase only** — Choose this to keep notes independent of Windows sign-in. Enter your separate notebook passphrase each time. A long, random phrase makes guessing harder.

### Phase 2: Enrollment and unlock
- Implement the choices above and safe switching in Settings. Require fresh Windows verification with PIN support for every Hello unlock. Preserve existing passphrase notebooks until the user explicitly switches protection.
- For Hello notebooks, show only **Generate New Passphrase** for encrypted `.erxnote` export until a backup passphrase exists. Keep both existing export choices for passphrase-only notebooks.

### Phase 3: Fallback and recovery tests
- Verify restart, cancellation, interrupted mode changes, loss of Hello and recovery from a portable export. Test passphrase changes and access on systems without Hello or TPM. Verify Hello rejects notebook-passphrase export requests and that new export words open the file on another device.

## v0.5.7 — Secure Notes loading and saving

### Phase 1: Faster notebook loading
- Keep whole-notebook authentication and encryption unchanged. Continue sending full note bodies to the editor only when selected.
- Verify immediate list loading, virtual scrolling, bounded previews and automatic backups with large notebooks. Compare UI rendering separately from reading and decrypting the local file.

### Phase 2: Optional autosave
- Let users turn off autosave and save manually.
- Preserve each note's unsaved edits and undo/redo history when switching between notes.
- Warn about unsaved changes when exiting the app.

## v0.5.8 — Backups and security

### Phase 1: Encrypted backup portability and automation
- Export an encrypted backup on one Windows system, restore it with the correct passphrase on another, and verify that all note titles and contents survive. Fix any compatibility issue found.
- Verify automatic backups in the Windows app after unlock, including an unavailable drive, keep-all mode and the default 20-copy limit. Check both Hello export choices, pausing, removing or rotating the backup passphrase and restoring older files.
- Check that Secure Notes follows the app theme by default and remembers independent light and dark overrides after restart.

### Phase 2: Secure Notes security history
- Add an independent Settings toggle for failed unlock reports. Show the local date and time in the unlocked notebook's settings. Store only event metadata and use a fixed mask such as `******` in the report.
- Add a separate opt-in setting for passphrase change history. Encrypt saved entries under the current notebook protection, require the current passphrase before allowing the user to reveal a previous one, and let the user clear the history.
- Keep previous passphrases available for deliberate viewing in Settings only. Unlock, import, restore, and encryption must never consult the history.

### Phase 3: Vault clipboard verification
- Verify Vault's existing Windows cloud clipboard exclusion. Test Windows clipboard history and the 30-second clearing behavior again as part of the check.

## Later releases

Plan the remaining v0.5 releases and v0.6.0 after v0.5.8.
