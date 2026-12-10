# Sign-in and settings

Sign-in lets a signed-out user reach the embedded Microsoft page, confirm the account that came back, and land in chats with the session saved in the app's own Keychain item. Settings shows the account, session expiry, and the notifications toggle, and owns Disconnect.

## Sub-features

- `signin-welcome` shows the welcome step with its explainer lines and sign-in button when signed out.
- `signin-waiting` shows the embedded Microsoft page with a waiting status and Cancel.
- `signin-timeout` offers a retry after 5 minutes without a completed sign-in.
- `signin-done` confirms the signed-in account name while chats load.
- `settings-account` shows the account name, session expiry, and live-mode line.
- `settings-notifications` toggles desktop notifications on or off.
- `disconnect` deletes the Keychain session, clears state, and returns to the welcome step.

## How to get to it (user POV)

- Launch signed out. The welcome step appears and offers `Sign in with Microsoft`.
- Complete sign-in in the embedded page. The screen confirms `Signed in as` the account name and continues when chats load.
- Open `Settings` from the sidebar action rows to see the account screen.
- Choose `Disconnect` in Settings to remove the session and return to the welcome step.

## Driving it with headless snapshots

Preconditions:

- `verify.sh doctor` exits 0.
- Renders use a scratch cache, so startup skips the Keychain load and no real session is read, written, or deleted.

- **Welcome step.** Render the signed-out scene. Run `.agents/skills/verify-openteams-rune/verify.sh scenes` and then `grep -F "Sign in" target/verify-artifacts/scenes/signed-out.tree.json`. The tree contains the welcome sign-in entry.
- **Waiting state.** Render the signin scene. Run `grep -F "Waiting for Microsoft sign-in" target/verify-artifacts/scenes/signin.tree.json`. The tree contains the waiting status text. The embedded web page itself is a native slot and shows no label in the tree.
- **Timeout state.** Render the signin-timeout scene. Run `grep -F "Sign-in timed out" target/verify-artifacts/scenes/signin-timeout.tree.json`. The tree contains the timeout status. Pressing Retry is a GUI action and is not verified here.
- **Confirmation state.** Render the signin-done scene. Run `grep -F "Signed in as Alex Example" target/verify-artifacts/scenes/signin-done.tree.json`. The tree contains the fixture confirmation. Treat this as layout evidence only.
- **Settings screen.** Render the settings scene. Run `grep -F "Settings" target/verify-artifacts/scenes/settings.tree.json`. The tree contains the settings screen. Account name and expiry values depend on the cache the scene started from, so assert the screen, not a person's name.
- **Notifications toggle and Disconnect.** No headless command chooses these buttons, and Disconnect must never run against a real Keychain item. Report both as not verified.

## Gotchas

- This file describes the shipped `772ad2f` behaviour, including the 5-minute timeout and the three-line welcome explainer.
- A redesigned flow is saved but not implemented, in `docs/onboarding-design.md` at commit `efaf73f`. It removes the timeout and the explainer lines, hides the sidebar Sign in row once signed in, and moves Keychain notes to Settings. When it ships, rewrite this file to match it and re-prove every bullet.
- The `signin-done` scene installs a fixture session with a fixture host. A poll cycle can spawn a fetch against that host. Never use that scene as proof that loading works.
- The sidebar still shows a Sign in row in shipped scenes, even on populated ones. That is current shipped behaviour, not a verification failure.
- Disconnect deletes the app's Keychain item and keeps the embedded page cookies, so a later sign-in is fast. No headless run may exercise it.
