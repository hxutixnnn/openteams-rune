# OpenTeams Rune verification map

This directory is the maintained source for verifying the user-facing behavior of OpenTeams Rune. Read the index before driving the app, then use the matching feature file as the recipe.

The map comes from a three-way inventory of Microsoft Teams, OpenCode (Rune), and OpenTeams Rune itself. The durable record of that inventory is the subagent report behind this skill and the historical snapshot in `docs/teams-parity.md`. This map keeps only what a headless verification run can prove or must explicitly report as unverified.

## Baseline preconditions

- Build the release binary once with `cargo build --release --jobs 4` from the repo root.
- Every run sets `OPENTEAMS_RUNE_CACHE_DIR` to a fresh scratch directory made by `verify.sh`. That variable skips the Keychain session load, so no run reads the real sign-in or the real cache.
- Seed the scratch cache with invented chats only. The helper seed creates `Verify Team Chat` and `Quarterly plan`, messages `Quarterly plan is ready` and `Draft budget looks good`, plus people Alex Example and Sam Sample. Seed data is verification scaffolding and is deleted on cleanup.
- Run `verify.sh doctor` and require exit code 0 before any feature proof.
- Never drive a headed instance from this skill. Headless only, never GUI.
- Never point `OPENTEAMS_RUNE_CACHE_DIR` at the real cache under `~/Library/Application Support/OpenTeamsRune/ReadCache`.

## Driving conventions

- Start every recipe from the baseline state unless its preconditions say otherwise.
- Prefer scene names and element tree labels over coordinates. Headless scenes are the stable handles in this app.
- Treat every command as literal. Keep quoted names, scene names, and flags unchanged.
- Always pass `--settle --scale 1` with `--snap`.
- Restore seeded state after a mutation by re-running the helper. It creates a fresh scratch cache each run.
- Do not remove proof artifacts during cleanup. Evidence lives in `target/verify-artifacts/` and survives cleanup.

## Proof and skip reporting

- Capture the rendered PNG and its element tree together. Neither alone is proof.
- UI proof includes the scene name, the seeded titles it must contain, and a non-blank PNG check.
- Report a gesture, typing path, or network path that headless driving cannot reach as not verified, with the attempted command and the unmet precondition. Do not report it as verified through a different path.
- A successful `--snap` exit code alone is never proof. Check the file exists, is not blank, and its tree contains the expected labels.

## Feature entry contract

Each feature file starts with an H1 title and one paragraph describing the user-visible behavior. It then uses exactly four H2 sections in this order.

1. `Sub-features` lists short IDs with one line for each behavior.
2. `How to get to it (user POV)` lists every user entry point.
3. `Driving it with headless snapshots` starts with `Preconditions:` and uses labeled bullets that pair each user action with an exact command and observable result.
4. `Gotchas` lists traps that can waste or invalidate a verification run.

Keep implementation details out of the map. Name only user paths, stable handles, required state, commands, and observable proof.

## Features

- [Reading a conversation](reading-conversation.md) covers the populated timeline, sender grouping, own bubbles, and jump-to-latest affordance.
- [Chat list and tabs](chat-list-and-tabs.md) covers sidebar sections, section folding, profile photos, quick views, unread state, and the collapsed layout. Pin, row-menu, keyboard-navigation, reorder, and tear-out gestures are reported as not verified headlessly.
- [Search](search.md) covers the sidebar chat search box, inspector search tabs, and the Everything server search entry. Query typing and hit navigation are reported as not verified headlessly.
- [Inspector People and Shared](inspector-people-shared.md) covers the People list and the Shared All, Files, Links, and Media tabs.
- [Sign-in and settings](sign-in-and-settings.md) covers the welcome step, embedded sign-in screen states, and the settings account screen, as shipped today.

## Not seeded yet

Composer sending, reactions, reply, edit, and delete are mapped only as gotchas in the reading file. They need a real account write and a GUI typing pass. Notifications display and dock badge rendering also need a GUI pass. Page-by-page history beyond the first 50 chats and 50 messages is unreachable in the current UI and is recorded as a known limit, not a verified feature.
