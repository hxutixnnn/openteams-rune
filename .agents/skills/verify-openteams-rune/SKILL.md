---
name: verify-openteams-rune
description: Verify OpenTeams Rune (the macOS Rune/next-gen Teams chat reader in this repo) headlessly the way a user would see it. Use whenever a change touches apps/desktop/src/main.rs screens, sidebar, timeline, inspector, search, sign-in, or settings, and you need scripted proof without launching the GUI or touching a real Teams account.
---

# Verify OpenTeams Rune

Every proof in this skill is headless. The app renders offscreen with `--snap`, dumps its element tree with `--tree`, and never needs a window, a display, or a sign-in. A headed GUI launch is out of scope for this skill. Gesture-only behaviour is reported as not verified, never upgraded to verified through a different path.

## Launch

Build once from the repo root.

```sh
cargo build --release --jobs 4
```

The binary is `target/release/openteams-rune`. There is no server to keep alive. A headless run is one short-lived process that writes a PNG and exits.

Ready means the binary answers the scene list and prints all eight shipped scenes.

```sh
./target/release/openteams-rune --list-scenes
```

Expected scenes, in order. `signed-out`, `populated`, `collapsed`, `no-panel`, `settings`, `signin`, `signin-timeout`, `signin-done`.

Every run sets `OPENTEAMS_RUNE_CACHE_DIR` to a fresh scratch directory. With that variable set, startup skips the macOS Keychain session load entirely, so a verification run never reads the real sign-in, never touches the network for fixture scenes, and never writes the real cache at `~/Library/Application Support/OpenTeamsRune/ReadCache`. The `populated`, `collapsed`, and `no-panel` scenes use the fixture persona in `apps/desktop/src/main.rs` (`fixture_persona`), with account name Alex Example and own id `fixture-oid`.

Teardown is built in. The helper removes its scratch cache directory on exit. Nothing is left running.

## Doctor

Run this first whenever anything looks off, and before every proof.

```sh
.agents/skills/verify-openteams-rune/verify.sh doctor
```

Doctor is read-only with respect to evidence. It checks that the release binary exists, that `--list-scenes` prints the eight expected scenes, and that a seeded `populated` snapshot renders a non-blank PNG whose element tree contains the seeded chat title, both seeded message bodies, and the inspector People names. Exit code 0 means this instance is worth driving. Any other exit code means fix the build or the seed first and do not report feature results.

## Drive

The harness is the binary itself, driven by scene name. There is no browser, no PTY, and no coordinate clicking in this skill.

Seed a scratch cache with invented chats and messages, then render one scene.

```sh
.agents/skills/verify-openteams-rune/verify.sh reading
```

That command is the recipe for the reading feature. It seeds two chats (`Verify Team Chat` selected first, `Quarterly plan` second), renders `--scene populated`, and asserts the result. The same seeding pattern proves the other scenes. See `features/README.md` for the index and one file per feature.

```sh
OPENTEAMS_RUNE_CACHE_DIR=/tmp/ot-verify-cache ./target/release/openteams-rune --scene collapsed --snap out.png --settle --scale 1 --tree out.tree.json
```

Always pass `--settle` and `--scale 1`. Without `--settle` the first frame can be mid-animation. `--scale 1` keeps proof PNGs at point size instead of double size.

Scene selection rules.

- `populated` proves the main conversation layout with the fixture persona and the seeded cache.
- `collapsed` proves the same layout with the sidebar closed.
- `no-panel` proves the same layout with the inspector closed.
- `signed-out` proves the welcome step. `settings`, `signin`, and `signin-timeout` prove their static screens.
- `signin-done` is layout-only evidence. Its fixture session can spawn a doomed fetch at a fixture host. Do not use it as proof of a successful load.
- No scene proves typing, sending, double-click pin, drag reorder, tear-out, hover actions, or notification display. Those need a headed GUI pass, which is out of scope here. Report them as not verified.

## Evidence

Proof for one feature is a PNG plus its element tree, captured together, in `target/verify-artifacts/<feature>/`.

- The PNG shows what a user would see. The tree proves the visible labels exist as elements, not just pixels.
- Seed data is invented verification scaffolding, created by the helper in a scratch cache and deleted on cleanup. It is never the real account cache and never contains real account data.
- A proof must exercise the user path through the shipped scene and seed. Internal setters and test-only shortcuts do not count.
- Mutation proof, where a feature file claims one, includes a second read of the stored value. Most features in this map are read-only under headless driving, and their files say so.
- Record the feature ID and the scene name with every artifact. The helper writes both into the artifact directory names and its stdout.
- Report an unreachable path with the attempted command and the unmet precondition. A skipped gesture is not verified.

## Cleanup

```sh
.agents/skills/verify-openteams-rune/verify.sh cleanup
```

Cleanup removes scratch cache directories created by the helper. It never removes `target/verify-artifacts/`, because proof artifacts must survive teardown. It never kills a process by name, because headless runs exit on their own and there is no server to stop. If a run stranded a scratch directory under the system temp directory, remove that exact directory only.

## Helpers

One script ships with this skill. Its invocation is shown in the Launch, Doctor, and Drive sections above.

- `verify.sh doctor` checks binary, scene list, seeded render, and tree labels.
- `verify.sh reading` proves the reading feature end to end and writes evidence under `target/verify-artifacts/reading/`.
- `verify.sh scenes` renders all eight scenes against the seeded cache under `target/verify-artifacts/scenes/`.
- `verify.sh cleanup` removes helper scratch directories and keeps evidence.

Maintain this skill and its feature map with `$pstack-maintain-verification-skill` when the app changes.
