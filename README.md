<div align="center">

# OpenTeams Rune

**A fast, native macOS Microsoft Teams chat reader — rebuilt in [Rune](https://github.com/anomalyco/rune) and rune-kit.**

Live chat reading with mark-read, a collapsible SplitView sidebar, and rich message rendering. No Electron, no web wrapper around your chats.

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.99.1%20pinned-orange.svg)](#quick-start)
[![Platform: macOS](https://img.shields.io/badge/platform-macOS-lightgrey.svg)](#quick-start)
[![rune](https://img.shields.io/badge/rune-a78d36c-blueviolet.svg)](https://github.com/anomalyco/rune)

[Features](#features) · [Quick start](#quick-start) · [Screenshots](#screenshots) · [Shortcuts](#keyboard-shortcuts) · [Roadmap](#roadmap) · [Contributing](#contributing) · [License](#license)

</div>

![OpenTeams Rune — populated conversation with sidebar and inspector](preview-live.png)

> **Unofficial client.** This project uses the private Microsoft Teams web APIs and is not affiliated with Microsoft. Those APIs can change without notice. Screenshots in this repo use fixture chats (Alex Example, Sam Sample), not real account data.

## Features

- **Live Teams read** — chats and messages poll every 15 seconds; opening a chat marks it read (retries on the next poll if the server rejects it)
- **Send and react** — composer with send (`Enter`), quoted replies, 👍 reactions, and edit/delete on your own messages
- **Fetched images** — inline pictures download with the Skype media token, cache on disk, and expand on click
- **opencode-rune shell** — inset panel frame, vertical chat tabs with folder sections, initials avatars, preview subtitles, and unread status dots
- **Tabs done right** — pin favourites with a double-click, close and reopen tabs, drag to reorder, tear a chat out into its own window; layout persists between launches
- **Chat list** — folders, teams and channels, Recent, muted rows, and Quick views for Mentions and Saved
- **SplitView frame** — sidebar collapse (`⇧⌘B`), drag resize, and peek-on-hover from rune-kit's `SplitView`; pane widths and open states persist between launches
- **Inspector pane** — People, Search (this chat, or **Everywhere** via server search), and Shared files, links, and media; resizable, toggled with `⌘⌥B`
- **Rich messages** — Teams HTML rendered through kit Markdown: bold, italic, inline code, syntax-highlighted code blocks, clickable links, quotes, lists, and reactions; grouped senders, own-message bubbles, date dividers, and jump-to-latest
- **Guided sign-in** — first launch opens a welcome step, then the Microsoft sign-in page in an embedded WKWebView; when it finishes, the app confirms your account, saves the session in its own macOS Keychain item (`OpenTeamsRune`), loads your chats, and continues on its own. A stuck sign-in times out after 5 minutes with a Retry button; **Disconnect** in Settings removes the session and returns to the welcome step
- **Offline cache** — versioned JSON cache under Application Support (chats, messages, and images) with atomic writes, so chats are there on the next launch
- **Notifications (opt-in)** — toggle in Settings for new-message alerts, plus a dock badge counting unread chats (muted chats excluded)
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
| `⇧⌘B` | Toggle sidebar |
| `⌘⌥B` (also `⌘⇧R`) | Toggle inspector pane |
| `Esc` | End sidebar peek |
| Hover screen-left edge | Peek the collapsed sidebar |
| Double-click a chat tab | Pin / unpin it (favourites stay on top) |
| Middle-click a chat tab | Close the tab (reopen it from the Closed section) |
| Drag a tab sideways | Tear the chat out into its own window |
| `Enter` in the composer | Send the message |

## How it works

One pinned Rune revision (`a78d36c…`) drives every dependency, following the patterns of [`anomalyco/opencode-rune`](https://github.com/anomalyco/opencode-rune): domain types are parsed at the client boundary, worker-thread IO drains in `poll`, and views never touch wire shapes.

| Module | Role |
| :--- | :--- |
| `domain.rs` | `Chat`, `Folder`, `Message`, `Session`, `Person`, `Reaction`, `Link` |
| `client.rs` | Teams boundary behind the `TeamsRead` trait: chats, messages, folders, media, search, shared items, teams/channels, writes, plus token renewal |
| `cache.rs` | Versioned JSON envelopes, atomic writes, 0600 files; also pane `prefs.json` and the image disk cache |
| `html.rs` | Teams HTML to display blocks (links and previews extracted for the inspector) |
| `keychain.rs` | Keychain session storage (macOS) |
| `notify.rs` | macOS new-message notifications and dock badge |
| `signin.rs` | Embedded `WKWebView` sign-in slot (macOS), empty off-macOS |
| `main.rs` | State, SplitView shell, tab strip, timeline, poll-driven fetching |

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

Scenes: `signed-out` (the welcome step), `populated`, `collapsed`, `no-panel`, `settings`, `signin`, `signin-timeout`, `signin-done`.

## Roadmap

Planned, not yet shipped:

- [ ] File attachments and previews in the composer (sending is text-only today)
- [ ] Presence dots (no measured presence endpoint yet)
- [ ] Notes, Recap, and pinned-message header tabs
- [ ] Photo avatars for people and group chats
- [ ] Older-message and chat pagination beyond the first page

## Known limits

- First page only: 50 chats and 50 messages per chat load
- Custom emoji reactions show their text name instead of a glyph
- Presence is not shown; there is no measured presence endpoint yet
- Notifications are opt-in (Settings) and clicking one does not navigate to the chat
- The composer is plain text: no attachments, formatting toolbar, or @mention autocomplete; editing flattens line breaks
- Mentions and Saved quick views only cover chats whose messages have loaded since those filters shipped
- Server search opens the chat at its latest messages; jumping to the exact hit is not wired yet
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

Released under the [MIT License](LICENSE). Rune is pinned to rev `a78d36c799025b4a9dc657ac706c174cd42b26b7` (toolchain 1.99.1 in `rust-toolchain.toml`).
