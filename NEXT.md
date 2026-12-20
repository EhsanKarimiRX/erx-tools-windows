# NEXT.md

The [v0.5.6 release notes](docs/releases/v0.5.6.md) cover Windows Hello, Secure Notes performance, settings and encrypted automatic backups. Keep the clipboard security review and countdown UI work together in v0.5.7.

Test and commit each phase separately. Record completed work in the release notes and remove it from this roadmap.

## v0.5.7 — Clipboard security, Secure Notes settings and Awake review

### Remaining clipboard verification

See the [Phase 2 security review and regression matrix](docs/releases/v0.5.7.md#phase-2-security-review). Check cloud sync with a harmless positive control on two configured devices. Keep this separate from local clipboard history. Repeat affected checks when clipboard behavior changes.

## Remaining device checks

- Awake — verify physical idle, AC/battery transitions and suspend/resume on hardware. Compare with an already-open Windows Settings page and check both app exit choices.

- Verify Secure Notes on hardware without TPM or Hello and restore a portable encrypted backup on a second Windows device. Check the default 20-copy limit and unavailable backup destinations on Windows.
- Plan later v0.5 releases and v0.6.0 after v0.5.7.
