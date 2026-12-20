# NEXT.md

The [v0.5.7 release notes](docs/releases/v0.5.7.md) cover protected clipboard cleanup, backup history controls and Awake.

Test and commit each phase separately. Record completed work in the release notes and remove it from this roadmap.

## Remaining clipboard verification

See the [Phase 2 security review and regression matrix](docs/v0.5.7-verification.md#phase-2-security-review). Check cloud sync with a harmless positive control on two configured devices. Keep this separate from local clipboard history. Repeat affected checks when clipboard behavior changes.

## Remaining device checks

- Verify Secure Notes on hardware without TPM or Hello and restore a portable encrypted backup on a second Windows device.
- Plan later v0.5 releases and v0.6.0 after v0.5.7.
