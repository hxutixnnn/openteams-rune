# Search

Search lets a user find chats from the sidebar box, find messages in the open chat from the inspector, and jump to chats, people, and commands from the palette (`Command-K`).

## Sub-features

- `search-chats` filters the sidebar list by chat title and preview text.
- `search-thischat` finds loaded messages in the selected chat from the inspector Search tab.
- `search-palette` lists matching chats, people, and commands in an overlay palette.

## How to get to it (user POV)

- Type in the sidebar `Search chats` box.
- Open the inspector with `Command-Option-B`, choose the `Search` tab, and type a query.
- Press `Command-K` for the palette and choose a chat, person, or command.

## Driving it with headless snapshots

Preconditions:

- `verify.sh doctor` exits 0.
- The scratch cache holds the helper seed. Both seeded chats and both seeded messages contain the words `Quarterly plan` and `Draft budget`.

- **Sidebar search entry exists.** Render the populated scene and read its tree. Run `.agents/skills/verify-openteams-rune/verify.sh reading`. The tree contains `Search chats`.
- **Inspector Search tab exists.** Render the populated scene and read its tree. Run `grep -F "Search" target/verify-artifacts/reading/populated.tree.json`. The tree contains the `Search` inspector tab label next to `People` and `Shared`.
- **This-chat query.** No headless command types into the inspector search box or waits for results. Report `search-thischat` result correctness as not verified. The seeded words exist in loaded messages, so a GUI pass has a known query to try.
- **Palette.** Render the `palette` scene and read its tree. Run `.agents/skills/verify-openteams-rune/verify.sh scenes`. The tree contains a seeded chat title, `Toggle sidebar`, and `Mark all as read`. Typing and choosing a row need a GUI pass.

## Gotchas

- This-chat search covers only messages already loaded for the selected chat, at most the first 50.
- Sidebar chat search matches title and preview only. It does not search message bodies.
- A search box in the tree proves the entry point rendered. It never proves that a query returned the right rows.
