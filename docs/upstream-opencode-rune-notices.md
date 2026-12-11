Shell features in this app are adapted from anomalyco/opencode-rune at `dev@6b3a5fa` (MIT License; see `LICENSE` in that repository and in this repository):

- Sidebar view options (group by, sort by, show toggles, status filters, reset filters, mark all as read), adapted from `apps/desktop/src/shell/view/sidebar/menu.rs` and `apps/desktop/src/shell/view/sidebar/grouping.rs`, with the data layer swapped to Teams chats, folders, and teams.
- Sidebar status buckets and section model, adapted from `apps/desktop/src/shell/navigation/model.rs` (`SectionHeading::Status`, `StatusBucket`).
- Row actions (pin, mark read toggle, hide until reply), adapted from `apps/desktop/src/shell/navigation/row_actions.rs`, reduced to actions the Teams client can really perform.
- Keyboard bindings (palette, session search, tab next/previous, session previous/next, unseen previous/next, tab 1-9, reopen closed, archive session), adapted from `crates/opencode-ui/src/keymap/mod.rs`.
- Recently closed / reopen behaviour, adapted from `apps/desktop/src/shell/tabs/actions.rs` (`reopen_tab`, `reopen_closed`).

No upstream server, kernel, plugin, model, agent, terminal, or browser code is included. The Teams client, sign-in, Keychain storage, cache, polling, mark-read, send, react, and edit behaviour is this project's own.
