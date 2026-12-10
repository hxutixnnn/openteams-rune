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
- **opencode-rune shell** — inset panel frame, vertical chat tabs with folder sections, initials avatars, preview subtitles, and unread status dots
- **SplitView frame** — sidebar collapse (`⇧⌘B`), drag resize, and peek-on-hover from rune-kit's `SplitView`; pane widths and open states persist between launches
- **Inspector pane** — People, Search over downloaded messages, and Shared links from loaded messages; resizable, toggled with `⌘⌥B`
- **Rich messages** — Teams HTML rendered through kit Markdown: bold, italic, inline code, syntax-highlighted code blocks, clickable links, quotes, lists, and reactions; grouped senders, own-message bubbles, date dividers, and jump-to-latest
- **Secure session** — sign-in runs in an embedded WKWebView and the session lands in this app's own macOS Keychain item (`OpenTeamsRune`); **Disconnect** in Settings removes it
- **Offline cache** — versioned JSON cache under Application Support with atomic writes, so chats are there on the next launch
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

1. Press **Sign in** in the sidebar.
2. Complete the Microsoft sign-in in the embedded Teams page.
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

## How it works

One pinned Rune revision (`a78d36c…`) drives every dependency, following the patterns of [`anomalyco/opencode-rune`](https://github.com/anomalyco/opencode-rune): domain types are parsed at the client boundary, worker-thread IO drains in `poll`, and views never touch wire shapes.

| Module | Role |
| :--- | :--- |
| `domain.rs` | `Chat`, `Folder`, `Message`, `Session`, `Person`, `Reaction`, `Link` |
| `client.rs` | Teams read boundary behind the `TeamsRead` trait, plus token renewal |
| `cache.rs` | Versioned JSON envelopes, atomic writes, 0600 files; also pane `prefs.json` |
| `html.rs` | Teams HTML to display blocks (links and previews extracted for the inspector) |
| `keychain.rs` | Keychain session storage (macOS) |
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

Scenes: `signed-out`, `populated`, `collapsed`, `no-panel`, `settings`, `signin`.

## Roadmap

Planned, not yet shipped:

- [ ] Message sending — gated on a spike proving the Teams write endpoints, then a composer
- [ ] Tab pinning, close/reopen, drag-reorder, and tear-out into independent windows
- [ ] Real image fetching (images currently render as labelled rows)
- [ ] System notifications and dock badge for new messages
- [ ] Older-message and chat pagination beyond the first page

## Known limits

- First page only: 50 chats and 50 messages per chat load
- Images render as labelled rows, not fetched pictures — media uses a separate token
- A chat tab's unread count and time detail appear in its hover tooltip; the tabs strip has no badge slot
- Chat tabs select, but do not pin, close, reorder, or tear out yet
- Endpoints, headers, and parsers mirror the original Swift client's measured models; live field shapes are unverified until a real sign-in pass on the target machine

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
