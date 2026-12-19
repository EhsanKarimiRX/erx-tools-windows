# NEXT.md

The [v0.5.6 release notes](docs/releases/v0.5.6.md) cover Windows Hello, Secure Notes performance, settings and encrypted automatic backups. Keep the clipboard security review and countdown UI work together in v0.5.7.

Test and commit each phase separately. Record completed work in the release notes and remove it from this roadmap.

## v0.5.7 — Clipboard security, Secure Notes settings and Awake review

### Remaining clipboard verification

See the [Phase 2 security review and regression matrix](docs/releases/v0.5.7.md#phase-2-security-review). Check cloud sync with a harmless positive control on two configured devices. Keep this separate from local clipboard history. Repeat the matrix after the visual changes.

### Phase 3: Unify clipboard feedback

- Use Vault's complete blinking 30-second warning as the reference for passphrase copy feedback across the matrix. Audit ordinary note-copy feedback separately. Keep wording, placement, colors and countdown behavior consistent in all affected windows.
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
