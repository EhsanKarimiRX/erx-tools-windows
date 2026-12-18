# NEXT.md

The [v0.5.6 release notes](docs/releases/v0.5.6.md) cover Windows Hello, Secure Notes performance, settings and encrypted automatic backups. Keep the clipboard security review and countdown UI work together in v0.5.7.

Test and commit each phase separately. Record completed work in the release notes and remove it from this roadmap.

## v0.5.7 — Clipboard security, Secure Notes settings and Awake review

### Phase 1: Test existing behavior before changing the UI

Run the following matrix on Windows using disposable words and synthetic notes. Record the build, Windows version, enabled clipboard features and observed results for each path. Never record secrets in logs, test reports, screenshots or persistent fixtures.

| Surface | Paths to exercise |
| --- | --- |
| Quantum Resistance Vault | Generate, replace or regenerate words, Copy words, confirm, encrypt, enter or paste a decryption passphrase, cancel and leave Vault |
| Secure Notes | Create and confirm a notebook passphrase, unlock, copy note text and selections, switch tabs, lock manually and by timeout |
| Secure Notes protection | Change passphrase, enter the current words, confirm new words, switch to or from Windows Hello, cancel |
| Export and restore | Single-note and full-notebook encrypted exports, generated words, notebook or backup passphrase options, imports and restore prompts |
| Automatic backups | Create, confirm, replace and remove backup words, pause backups and cancel setup |

- Check Copy buttons, selection, Ctrl+C/X/V, keyboard alternatives, context menus and drag/drop. Verify Unicode, whitespace and invalid input, masking, spellcheck, autocomplete, error handling and clearing on cancel, lock and exit. Windows owns the Hello PIN prompt.
- Inspect the Win32 history and cloud exclusion formats and their values. Test Win+V with history enabled. Verify sync separately on a second configured device using a harmless positive control. Record unavailable scenarios as pending.
- Check immediate paste, expiry around 30 seconds, repeated copies, ownership after another app copies, and switching between Vault and Notes. Include replacement of words, completed operations, navigation, normal exit, sleep/resume, clipboard contention, timer startup failure and forced termination. Distinguish third-party clipboard managers from Windows history.
- Run the real clipboard test only with disposable data. Compare the Rust cleanup result with each visible countdown. Document bypasses, failure cases and limits before making changes.

### Phase 2: Address security findings and repeat the matrix

- Cover unprotected copy and cut paths without breaking passphrase entry or paste. Verify clipboard ownership before clearing and preserve newer copies from other apps or windows.
- Check cleanup when leaving a sensitive flow, replacing words or completing an operation. Handle unavailable cleanup workers, retries and failures. Keep the 30-second baseline unless a separate change is approved.
- Repeat affected security checks before moving to visual changes. Document residual exposure to local readers and abnormal termination.

### Phase 3: Unify clipboard feedback

- Use Vault's complete blinking 30-second warning as the reference for passphrase copy feedback across the matrix. Audit ordinary note-copy feedback separately. Keep wording, placement, colors and countdown behavior consistent in all affected windows.
- Tie status to actual Rust copy, expiry, replacement and cleanup results. Show retry or failure when appropriate. Avoid claiming a copy was cleared solely because a UI timer ended.
- Test small and maximized windows, light and dark themes, keyboard access and reduced motion. Repeat security regressions after UI changes.

### Phase 4: Match Backup history controls to Automatic backups

- In Secure Notes settings, disable the Backup history selector, count and Apply action until Automatic backups is enabled. Keep setup and re-enabling accessible.
- When paused, preserve the saved retention choice and show it as disabled. Restore editing immediately after successful activation. Check first setup, pause, resume and restart with both mouse and keyboard.

### Phase 5: Review Awake in System Manager

- Assess whether to improve or remove Awake. Compare the displayed state with actual Windows sleep and display behavior on battery and AC power.
- Check activation, timer expiry, manual stop, sleep/resume and app exit. Verify that power requests are released and normal power behavior resumes. Record reproducible issues and recommend a decision before changing the feature.

## Remaining device checks

- Verify Secure Notes on hardware without TPM or Hello and restore a portable encrypted backup on a second Windows device. Check the default 20-copy limit and unavailable backup destinations on Windows.
- Plan later v0.5 releases and v0.6.0 after v0.5.7.
