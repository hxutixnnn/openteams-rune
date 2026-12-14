---
name: verify-openteams-rune
description: Verify OpenTeams Rune headlessly the way a user would see it. Use whenever a change touches the upstream opencode-rune shell in apps/desktop, the teams-core bridge in apps/desktop/src/teams.rs, the Teams fixture, sidebar, timeline, inspector, palette, or settings, and you need scripted proof without launching the GUI or touching a real Teams account.
---

# Verify OpenTeams Rune

Every proof in this skill is headless. The app is the upstream `anomalyco/opencode-rune` shell (dev@6b3a5fa) with `crates/teams-core` wired in and AI surfaces hidden in Teams mode. It renders offscreen with `--snap`, dumps its element tree with `--tree`, and never needs a window, a display, or a sign-in. A headed GUI launch is out of scope for this skill. Gesture-only behaviour is reported as not verified, never upgraded to verified through a different path.

Teams mode is on with `--teams` (or `OPENTEAMS_TEAMS=1`, or a binary named `openteams-rune`). Without it, the same binary is the upstream app and shows upstream scenes unchanged. Upstream AI code stays in the repo intact; Teams mode only hides it.

## Launch

Build once from the repo root.

```sh
cargo build --jobs 4 -p opencode-desktop
```

The binary is `target/debug/opencode-desktop`. There is no server to keep alive for fixture or cache runs. A headless run is one short-lived process that writes a PNG and exits.

Ready means the binary answers the scene list and prints the Teams scenes.

```sh
./target/debug/opencode-desktop --list-scenes
```

Expected Teams scenes: `session` (main chat), `home` (Teams list), `teams-palette` (chat search palette). The Teams Inspector opens by default on the session scene at its minimum width (tabs selectable with `--teams-inspector-tab=people|search|shared`; `--no-teams-inspector` renders the chat without it).

The bundled demo data is `apps/desktop/assets/fixture.json` (invented Teams chats; the untouched upstream fixture is kept beside it as `fixture.upstream.json`). Pass it with `--fixture`. A verification run never reads the macOS Keychain (headless startup skips the session load) and never writes the real cache at `~/Library/Application Support/OpenTeamsRune/ReadCache` when `OPENTEAMS_RUNE_CACHE_DIR` points at a scratch dir.

Teardown is built in. The helper removes its scratch cache directory on exit. Nothing is left running.

## Doctor

Run this first whenever anything looks off, and before every proof.

```sh
.agents/skills/verify-openteams-rune/verify.sh doctor
```

Doctor checks that the debug binary exists, that `--list-scenes` prints `session`, `home`, and `teams-palette`, and that the Teams fixture main scene renders a non-blank PNG whose element tree contains the seeded chat title, a seeded message, and the Message composer placeholder, with no upstream model names. Exit code 0 means this instance is worth driving.

## Drive

```sh
.agents/skills/verify-openteams-rune/verify.sh reading
```

That command is the recipe for the reading feature. It seeds a scratch `teams-core` cache with two invented chats (`Verify Team Chat` first, `Quarterly plan` second), renders `--scene session --teams` with no `--fixture`, and asserts the converted shell: chat title, both seeded message bodies, and Inspector People names. This proves the cache-to-shell bridge without any network or sign-in.

```sh
.agents/skills/verify-openteams-rune/verify.sh scenes
```

This renders the four shipped Teams scenes (`main`, `sidebar`, `inspector`, `palette`) from the bundled fixture, asserts each PNG is non-blank and the four md5 hashes are distinct, and asserts the visible labels in each element tree.

Always pass `--settle`, `--scale 1`, and `--size 1440x900`. Without `--settle` the first frame can be mid-animation.

Scene selection rules.

- `session` proves the main chat layout: top tab strip, breadcrumb header, timeline, and the Message composer with no model or agent picker.
- `home` proves the Teams list: Teams column with no Automations row, `Search chats`, and `New chat`.
- `session` proves the Teams Inspector (People, Search, Shared) beside the chat.
- `teams-palette` proves chat/people search: `Search chats, people, and commands`, `New chat`, `Recent chats`, and no terminal or review commands.
- No scene proves typing-to-send against a live account, inspector tab clicks, palette selection, emoji reactions, edit/delete, or sign-in. Polling, mark-read, and send are wired on background threads for a signed-in session; headless evidence covers the cache and fixture paths only. Report gestures and live behaviour as not verified.

## Evidence

Proof for one feature is a PNG plus its element tree, captured together, in `target/verify-artifacts/<feature>/`.

- The PNG shows what a user would see. The tree proves the visible labels exist as elements, not just pixels.
- Seed data is invented verification scaffolding, created by the helper in a scratch cache and deleted on cleanup. It is never the real account cache and never contains real account data.
- A proof must exercise the user path through the shipped scene and seed. Internal setters and test-only shortcuts do not count.
- Record the feature ID and the scene name with every artifact.

## Cleanup

```sh
.agents/skills/verify-openteams-rune/verify.sh cleanup
```

Cleanup removes scratch cache directories created by the helper. It never removes `target/verify-artifacts/`, because proof artifacts must survive teardown. It never kills a process by name, because headless runs exit on their own and there is no server to stop.

## Helpers

One script ships with this skill. Its invocation is shown in the Launch, Doctor, and Drive sections above.

- `verify.sh doctor` checks binary, scene list, fixture render, and tree labels.
- `verify.sh reading` proves the cache-to-shell reading path end to end and writes evidence under `target/verify-artifacts/reading/`.
- `verify.sh scenes` renders all four Teams scenes from the bundled fixture under `target/verify-artifacts/scenes/` and checks the hashes are distinct.
- `verify.sh cleanup` removes helper scratch directories and keeps evidence.

Maintain this skill and its feature map with `$pstack-maintain-verification-skill` when the app changes. The feature files under `features/` in this directory predate the upstream-shell rebuild; treat them as stale until that pass runs.
