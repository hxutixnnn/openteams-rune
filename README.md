<div align="center">

# OpenTeams Rune

**A fast, native macOS Microsoft Teams chat reader — rebuilt in [Rune](https://github.com/anomalyco/rune) and rune-kit.**

Live chat reading with mark-read, a collapsible SplitView sidebar, and rich message rendering. No Electron, no web wrapper around your chats.

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.99.1%20pinned-orange.svg)](#quick-start)
[![Platform: macOS](https://img.shields.io/badge/platform-macOS-lightgrey.svg)](#quick-start)
[![rune](https://img.shields.io/badge/rune-5d318ed-blueviolet.svg)](https://github.com/anomalyco/rune)

[Features](#features) · [Quick start](#quick-start) · [Screenshots](#screenshots) · [Shortcuts](#keyboard-shortcuts) · [Roadmap](#roadmap) · [Contributing](#contributing) · [License](#license)

</div>

![OpenTeams Rune — populated conversation with sidebar and inspector](preview-live.png)

> **Unofficial client.** This project uses the private Microsoft Teams web APIs and is not affiliated with Microsoft. Those APIs can change without notice. Screenshots in this repo use fixture chats (Alex Example, Sam Sample), not real account data.

## Features

- **Live Teams read** — chats and messages poll every 15 seconds; opening a chat marks it read (retries on the next poll if the server rejects it)
- **Send and react** — composer with send (`Enter`), quoted replies, 👍 reactions, and edit/delete on your own messages
- **Fetched images** — inline pictures download with the Skype media token, cache on disk, and expand on click
- **opencode-rune shell** — inset panel frame, vertical chat tabs with folder sections, initials avatars, preview subtitles, and unread status dots
- **Command palette** — `⌘K` searches chats, people, and commands in one overlay; sidebar **Search chats…** opens it too
- **Row actions** — right-click a chat for Pin, Mark as read/unread, Hide until reply, and Archive; layout, order, and folded sections persist between launches
- **Chat list** — Pinned, folders, teams and channels, Recent, and Archived sections; Quick views for Unread, Mentions, and Saved; **View options** groups by sections or status, sorts by manual order, last updated, or attention first, and marks all as read
- **SplitView frame** — sidebar collapse (`⇧⌘B`), drag resize, and peek-on-hover from rune-kit's `SplitView`; pane widths and open states persist between launches
- **Inspector pane** — People, Search (this chat), and Shared files, links, and media; resizable, toggled with `⌘⌥B`
- **Rich messages** — Teams HTML rendered through kit Markdown: bold, italic, inline code, syntax-highlighted code blocks, clickable links, quotes, lists, and reactions; grouped senders, own-message bubbles, date dividers, and jump-to-latest
- **Guided sign-in** — first launch opens a welcome step, then the Microsoft sign-in page in an embedded WKWebView; when it finishes, the app confirms your account, saves the session in its own macOS Keychain item (`OpenTeamsRune`), loads your chats, and continues on its own. A stuck sign-in times out after 5 minutes with a Retry button; **Disconnect** in Settings removes the session and returns to the welcome step
- **Offline cache** — versioned JSON cache under Application Support (chats, messages, and images) with atomic writes, so chats are there on the next launch
- **Notifications (opt-in)** — toggle in Settings for new-message alerts (muted chats excluded)
- **Dark and light themes** following the opencode theme tokens

## Quick start

### Requirements

- **macOS** — the embedded Teams sign-in page is WKWebView; there is no other sign-in path yet
- **Rust via [rustup](https://rustup.rs)** — the toolchain is pinned in `rust-toolchain.toml` (channel 1.99.1) and installs automatically on first build

### Run

```sh
git clone https://github.com/hxutixnnn/openteams-rune.git
cd openteams-rune
cargo run
```

1. Press **Sign in with Microsoft** on the welcome step.
2. Complete the Microsoft sign-in in the embedded page. The app confirms your account and continues by itself; a sign-in stuck for 5 minutes offers **Retry sign-in**.
3. Your chats load automatically and stay current every 15 seconds.

To build without running:

```sh
cargo build --jobs 4
```

## Screenshots

| Conversation | Collapsed sidebar |
| :---: | :---: |
| ![Conversation](preview-live.png) | ![Collapsed sidebar](preview-collapsed.png) |
| **Panel closed** | **Signed out** |
| ![Panel closed](preview-no-panel.png) | ![Signed out](preview-signed-out.png) |
| **Settings** | **Sign-in** |
| ![Settings](preview-settings.png) | ![Sign-in](preview-signin2.png) |

## Keyboard shortcuts

| Shortcut | Action |
| :--- | :--- |
| `⌘K` (also `⇧⌘P`, `⌘⇧F`) | Open the command palette (chats, people, commands) |
| `⇧⌘B` | Toggle sidebar |
| `⌘⌥B` (also `⌘⇧R`) | Toggle inspector pane |
| `⌘,` | Toggle Settings |
| `⌥↑` / `⌥↓` | Previous / next visible chat |
| `⇧⌥↑` / `⇧⌥↓` | Previous / next unseen (unread or mentioning you) chat |
| `⌃Tab` / `⌃⇧Tab` (also `⌘⌥←` / `⌘⌥→`) | Next / previous chat, wrapping around |
| `⌘1` … `⌘9` | Jump to the nth visible chat |
| `⌘⌥W` | Hide the selected chat until its next reply |
| `⌘⇧T` | Reopen the last hidden or archived chat |
| `Esc` | Close the palette, then end sidebar peek |
| Hover screen-left edge | Peek the collapsed sidebar |
| Right-click a chat row | Pin, mark read/unread, hide until reply, archive |
| Drag a chat row | Reorder it (manual sort) |
| `Enter` in the composer | Send the message |

## How it works

The workspace is shaped like upstream `opencode-rune` (`apps/desktop` plus `crates/*`), and one pinned Rune revision (`5d318ed…`) drives every dependency: domain types are parsed at the client boundary, worker-thread IO drains in `poll`, and views never touch wire shapes. Shell features adapted from `opencode-rune` are listed in [docs/upstream-opencode-rune-notices.md](docs/upstream-opencode-rune-notices.md).

| Module | Role |
| :--- | :--- |
| `crates/teams-core/src/domain.rs` | `Chat`, `Folder`, `Message`, `Session`, `Person`, `Reaction`, `Link` |
| `crates/teams-core/src/client.rs` | Teams boundary behind the `TeamsRead` trait: chats, messages, folders, media, shared items, teams/channels, writes, plus token renewal |
| `crates/teams-core/src/cache.rs` | Versioned JSON envelopes, atomic writes, 0600 files; also pane `prefs.json` and the image disk cache |
| `crates/teams-core/src/html.rs` | Teams HTML to display blocks (links and previews extracted for the inspector) |
| `crates/teams-core/src/keychain.rs` | Keychain session storage (macOS) |
| `crates/teams-core/src/notify.rs` | macOS new-message notifications |
| `crates/teams-core/src/signin.rs` | Embedded `WKWebView` sign-in slot (macOS), empty off-macOS |
| `apps/desktop/src/main.rs` | State, SplitView shell, chat list, palette, timeline, poll-driven fetching |

- **Cache location:** `~/Library/Application Support/OpenTeamsRune/ReadCache`
- **Token renewal:** when the server rejects a token, the stored refresh token exchanges for fresh CSA and messaging tokens and the session is persisted again

## Configuration

| Environment variable | Effect |
| :--- | :--- |
| `OPENTEAMS_RUNE_CACHE_DIR` | Points the cache at a chosen directory instead of the per-account partition. With it set, startup skips the Keychain session load — layout snapshots never touch the real sign-in or the network. |

## Development

```sh
cargo check --jobs 4   # fast gate
cargo build --jobs 4   # full build
```

**Headless layout snapshots** — render any scene to a PNG without signing in:

```sh
OPENTEAMS_RUNE_CACHE_DIR=/tmp/ot-cache ./target/debug/openteams-rune --scene populated --snap out.png
```

Scenes: `signed-out` (the welcome step), `populated`, `collapsed`, `no-panel`, `palette`, `view-options`, `settings`, `signin`, `signin-timeout`, `signin-done`, plus `images`, `image-preview`, `call`, `emoji`, `avatars`, and `composer`.

## Roadmap

Planned, not yet shipped:

- [ ] File attachments and previews in the composer (sending is text-only today)
- [ ] Presence dots (no measured presence endpoint yet)
- [ ] Notes, Recap, and pinned-message header tabs
- [ ] Older-message and chat pagination beyond the first page

## Known limits

- First page only: 50 chats and 50 messages per chat load
- Custom emoji reactions show their text name instead of a glyph
- Presence is not shown; there is no measured presence endpoint yet
- Notifications are opt-in (Settings) and clicking one does not navigate to the chat
- The composer is plain text: no attachments, formatting toolbar, or @mention autocomplete; editing flattens line breaks
- Mentions and Saved quick views only cover chats whose messages have loaded since those filters shipped
- Mark as unread, Hide until reply, and Archive are local to this app; they do not change the chat on the server or on other devices
- Endpoints, headers, and parsers mirror the original Swift client's measured models; the private APIs can change without notice

## Contributing

Contributions are welcome. Keep diffs small and focused:

1. Fork the repo and branch from `main`
2. Make the change — `cargo check --jobs 4` must pass
3. Verify any layout change with a headless snapshot (see [Development](#development))
4. Open a pull request describing what changed and how you verified it

## Acknowledgements

- [anomalyco/rune](https://github.com/anomalyco/rune) and rune-kit — the UI framework and `SplitView` shell this app is built on
- `anomalyco/opencode-rune` — shell layout and interaction patterns followed here
- [hxutixnnn/openteams](https://github.com/hxutixnnn/openteams) — the original Swift client's measured Teams models this reader mirrors

## License

Released under the [MIT License](LICENSE). Rune is pinned to rev `5d318ed90a2560c12bc55752165f9a55ab59a0a8` (toolchain 1.99.1 in `rust-toolchain.toml`), matching upstream `opencode-rune` at `dev@6b3a5fa`.
