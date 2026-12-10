# Onboarding / login revamp — saved design, not yet implemented

Status: grilled and settled 2026-12-10, design preview approved as reference, implementation deferred ("save for later").
Current shipped build: `772ad2f` guided two-step flow. This design replaces parts of it.
Preview artwork: `docs/onboarding-design.html` (static, open in a browser).

## Flow

- **Signed out at launch -> Welcome, automatically.** Title and **Sign in with Microsoft** button only. No tagline, no numbered lines, no unofficial-client note here.
- **Sign-in step:** embedded Microsoft page at full height, waiting status text, **Cancel** only. No timeout, no reload or retry buttons while waiting, no explanatory notes on this step.
- **Confirmation:** "Signed in as <name>" appears, then chats open by themselves when the first load lands. No minimum wait. If that load fails, stay on confirmation with the error and **Retry loading chats**.
- **Keychain save fails:** keep working for this run, warning stays in status and Settings. Next launch just needs sign-in again.
- **Signed in:** sidebar **Sign in** row is hidden. Account actions live in Settings.
- **Disconnect:** deletes the Keychain session and returns to Welcome. The embedded page keeps its Microsoft cookies, so signing in again is fast.
- **Settings gains the honest notes:** session lives in this app's Keychain item, unofficial client on private Teams web APIs.

## Explicitly out

Timeout machinery and page-reload retry, preferences step, system-browser or device-code sign-in, welcome marketing copy, launch proof in the implementation pass.

## What changes vs the shipped build

Welcome loses its three lines and notes, the waiting step loses its timeout and retry machinery, the sidebar Sign in row hides once signed in, and Settings picks up the Keychain and unofficial notes.

## Minimal implementation plan (when resumed)

Edit only the login screens and state in `main.rs`, delete the now-unused timeout/reload code in `signin.rs`, update snapshot scenes, prove with release build plus headless snapshots (welcome, waiting, confirmation, settings, populated regression), reinstall the bundle. No headed launch unless asked.

## Open questions carried over

Who drives the live GUI pass, and whether it also covers the still-unproven big-bang gestures (pin/close/drag/tear-out, composer typing, notification display, image expand). Both were skipped in grilling, undecided.
