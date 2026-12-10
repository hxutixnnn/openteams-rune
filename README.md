# OpenTeams in Rune

A live Microsoft Teams chat **reader** rebuilt in Rune and rune-kit, following the patterns of `anomalyco/opencode-rune`: one pinned Rune revision for every dependency, domain types parsed at the client boundary, worker-thread IO drained in `poll`, and inset sidebar panels.

This is an unofficial client for the private Teams web APIs. It is not affiliated with Microsoft. Those APIs can change without notice.

![Populated conversation with sidebar and inspector](preview-live.png)

The screenshots in this repo use fixture chats (Alex Example, Sam Sample), not real account data.

## Run

Requires macOS to run (the embedded sign-in page is WKWebView) and the Rust toolchain pinned in `rust-toolchain.toml`.

```sh
cargo run
```

Press **Sign in**, complete the Microsoft sign-in in the embedded Teams web page (macOS only), and chats load automatically. The session is stored in this app's own macOS Keychain item (`OpenTeamsRune` service). **Disconnect** in Settings removes it.

## Version 1 scope

- Main window: SplitView frame with a collapsible, resizable sidebar with peek-on-hover (folders, Recent, chat search, Unread only), conversation timeline, and a resizable inspector pane (People, Search over downloaded messages, Shared links from loaded messages)
- Rich message reading: paragraphs, quotes, code, lists, links, reactions, image rows, grouped senders, own-message bubbles, date dividers, jump-to-latest
- Live read polling every 15 seconds, JSON envelope cache under Application Support, mark-read on view with retry on the next poll
- Token renewal from the stored refresh token when the server rejects a token
- No sending, editing, deleting, reaction writes, new chats, file previews, feedback, updater, or notifications

## Known limits

- First page only: 50 chats and 50 messages per chat load. Older-message paging and chat pagination are not wired yet.
- Images render as labelled rows, not fetched pictures. Media uses a separate token in the original app.
- Timestamps show HH:MM from the server time. Date dividers use Today/Yesterday/Mon D.
- Live field behaviour (exact JSON shapes, token audiences) is unverified until a real sign-in pass. Endpoints, headers, and parsers mirror the original Swift client's measured models.
- A chat tab's unread count and time detail appear in its hover tooltip; the tabs strip has no badge slot.
- Chat tabs select, but pinning, closing, drag-reorder, and tear-out into separate windows are not wired yet.

## Layout

Single crate, modules by capability:

- `domain.rs` types: `Chat`, `Folder`, `Message`, `Session`, `Person`, `Reaction`, `Link`
- `client.rs` Teams read boundary behind the `TeamsRead` trait, plus renewal
- `cache.rs` versioned JSON envelopes, atomic writes, 0600 files
- `html.rs` Teams HTML to display blocks
- `keychain.rs` Keychain session storage (macOS)
- `signin.rs` embedded `WKWebView` sign-in slot (macOS), empty off-macOS
- `main.rs` state, views, poll-driven fetching

## Developer override

`OPENTEAMS_RUNE_CACHE_DIR` points the cache at a chosen directory instead of the per-account partition. It exists for pointing a build at a prepared cache while checking layouts; with it set, startup skips the Keychain session load, so layout snapshots never touch the real sign-in or the network.

Rune is pinned to rev `a78d36c799025b4a9dc657ac706c174cd42b26b7` (toolchain 1.99.1 in `rust-toolchain.toml`).
