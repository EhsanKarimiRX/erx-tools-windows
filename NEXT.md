# NEXT.md

The [v0.5.7 release notes](docs/releases/v0.5.7.md) cover protected clipboard cleanup, backup history controls and Awake.

Test and commit each phase separately. Record completed work in the release notes and remove it from this roadmap.

## v0.5.8

1. **Smooth in-app notifications and alerts.** Showing a notification currently shifts the menu abruptly, which can disorient users. Evaluate two approaches: reveal inline notifications over about 0.5 seconds while animating the space they occupy, or show them as overlays at the top of the app so the menu stays in place.
2. **Improve startup speed.** Measure and reduce the time between clicking the app icon and seeing the main window ready to use.
3. **Fix the passphrase change dialog layout.** Move **Cancel** and **Start over** from the middle of the dialog to the bottom.

## Remaining clipboard verification

See the [Phase 2 security review and regression matrix](docs/v0.5.7-verification.md#phase-2-security-review). Check cloud sync with a harmless positive control on two configured devices. Keep this separate from local clipboard history. Repeat affected checks when clipboard behavior changes.

## Remaining device checks

- Verify Secure Notes on hardware without TPM or Hello and restore a portable encrypted backup on a second Windows device.
- Plan later v0.5 releases and v0.6.0.
