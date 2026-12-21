<div align="center">

<img src="assets/icon-1024.png" width="128" height="128" alt="OpenTeams Rune app icon">

# OpenTeams Rune

**A fast, native macOS Microsoft Teams chat client, built on the opencode-rune shell.**

The whole desktop shell is upstream [`anomalyco/opencode-rune`](https://github.com/anomalyco/opencode-rune) (`dev@6b3a5fa`, MIT) imported verbatim. The AI parts stay in the repo intact but are hidden and unreachable in the Teams UI. Inside the shell, `crates/teams-core` supplies the Teams data: sign-in session, Keychain storage, offline cache, polling, mark-read, and sending.

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platform: macOS](https://img.shields.io/badge/platform-macOS-lightgrey.svg)](#run)
[![Based on opencode-rune dev@6b3a5fa](https://img.shields.io/badge/opencode--rune-6b3a5fa-blueviolet.svg)](https://github.com/anomalyco/opencode-rune)

[Features](#features) · [Screenshots](#screenshots) · [Run](#run) · [Verify](#verify) · [Roadmap](#roadmap) · [License](#license)

</div>

> **Unofficial client.** This project uses the private Microsoft Teams web APIs and is not affiliated with Microsoft. Those APIs can change without notice. Screenshots in this repo use fixture chats (Alex Example, Sam Sample), not real account data.

## Features

- **Upstream shell, Teams inside** — top tab strip, sidebar, breadcrumb header, timeline, composer, right pane, and command palette are upstream opencode-rune's, with Teams data in their slots: Teams/folders become projects, chats become sessions/tabs, and the prompt box is the chat composer
- **Live Teams data** — a signed-in session loads from the app's own macOS Keychain item (`OpenTeamsRune`); chats, folders, and messages refresh from the offline cache at startup, then poll every 30 seconds on a background thread. Opening a chat marks it read on the next poll
- **Rich messages in the timeline** — consecutive messages from one sender group under a single name and local-time header; Teams HTML renders as markdown (bold, italic, links, lists, code blocks, quotes, inline images); `@mentions` are bold, replies show a quoted preview, attachments render as file links with sizes, and reactions show as emoji counts under each message
- **Send** — the composer's send goes through `teams-core` (`send_message`) when a live session is present, then refreshes the chat from the server. In fixture or cache-only runs, sends stay local to the demo data
- **Teams Inspector** — the right pane is People, Search, and Shared for the open chat, fed by chat members and shared-item fetches
- **Chat search palette** — `⌘K` searches chats, people, and safe commands (`New chat`, `Previous chat`, `Next chat`); terminal, review, and browser commands are not offered
- **No AI in the UI** — model picker, agent/subagent status, automations, diff/review panes, terminal, browser, and cost/tokens are hidden in Teams mode. The upstream code for them is kept intact in the repo (by decision, for later reuse) and stays unreachable; running without Teams mode shows the upstream app unchanged
- **Settings** — only General, Appearance, Notifications, Shortcuts, and About are offered in Teams mode; Models, Providers, Roles, Servers, MCP/extensions, Projects, and Worktrees are hidden

## Screenshots

Fixture data only, rendered headlessly from the shipped shell (`--scene session`, `--scene home`, `--scene session --teams-inspector`, `--scene teams-palette`).

| Main chat | Teams list |
| --- | --- |
| ![Main chat](docs/assets/openteams-main.png) | ![Teams list](docs/assets/openteams-sidebar.png) |
| **Inspector (People)** | **Chat search palette** |
| ![Inspector](docs/assets/openteams-inspector.png) | ![Palette](docs/assets/openteams-palette.png) |

## Run

```sh
git clone https://github.com/hxutixnnn/openteams-rune.git
cd openteams-rune
cargo build --jobs 4 -p opencode-desktop
```

Teams mode is on when the binary is named `openteams-rune`, with `--teams`, or with `OPENTEAMS_TEAMS=1`. `--no-teams` forces the upstream app.

```sh
# Demo with invented chats (no sign-in, no network):
./target/debug/opencode-desktop --teams --fixture apps/desktop/assets/fixture.json

# Live: a valid session must already be in the Keychain item OpenTeamsRune.
# Startup reads the offline cache first, then polls the server.
./target/debug/opencode-desktop --teams
```

For `/Applications/OpenTeams Rune.app`, build the thin release (the default `release` profile is fat-LTO and much slower), copy the binary in under its bundle name, and re-sign with the bundle's existing identity:

```sh
cargo build --profile release-thin --jobs 4 -p opencode-desktop
cp target/release-thin/opencode-desktop "/Applications/OpenTeams Rune.app/Contents/MacOS/openteams-rune"
python3 scripts/openteams_url_schemes.py "/Applications/OpenTeams Rune.app"
codesign --force --sign "Apple Development: sudoking1998@gmail.com (662FYG6YK6)" "/Applications/OpenTeams Rune.app"
codesign --verify --strict "/Applications/OpenTeams Rune.app"
```

Never launch the installed app against a real account just to check the build; use the fixture command above.

## Verify

Headless only (no GUI, no real account). See `.agents/skills/verify-openteams-rune/SKILL.md`.

```sh
cargo build --jobs 4 -p opencode-desktop
cargo test --jobs 4
.agents/skills/verify-openteams-rune/verify.sh doctor
.agents/skills/verify-openteams-rune/verify.sh reading
.agents/skills/verify-openteams-rune/verify.sh scenes
```

`reading` seeds a scratch `teams-core` cache and proves the cache-to-shell conversion. `scenes` renders the four Teams scenes and checks the PNG hashes are distinct. Gestures (typing, clicking Inspector tabs, palette selection) and live send/poll against a real account need a headed GUI pass and are reported as not verified until then.

## Roadmap

- Bind reaction, edit, and delete to the timeline's message actions (`teams-core` already has `set_reaction`, `edit_message`, and `delete_message`)
- Settings sign-in/disconnect page inside the upstream Settings shell (the Keychain session load is wired; the embedded sign-in page is not yet)
- Profile photos in the timeline, and a headed pass over inline image pixel loading (the fetchers exist in `teams-core`; headless snaps show the image tile, not fetched pixels)
- Keep syncing the shell from upstream `anomalyco/opencode-rune`; AI code stays intact but hidden

## License

MIT. The desktop shell, UI crates, and feature crates are imported from [`anomalyco/opencode-rune`](https://github.com/anomalyco/opencode-rune) at `dev@6b3a5fa` under the MIT license; see `LICENSE` and `THIRD_PARTY_NOTICES.md`. The previous hand-written shell is preserved on the `backup/handwritten-shell` branch.
