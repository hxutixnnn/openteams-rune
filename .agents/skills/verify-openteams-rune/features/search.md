# Search

Search lets a user find chats from the sidebar box, find messages in the open chat or across the server from the inspector, and open a result to land in its conversation.

## Sub-features

- `search-chats` filters the sidebar list by chat title and preview text.
- `search-thischat` finds loaded messages in the selected chat from the inspector Search tab.
- `search-everywhere` queries the server and lists matching messages from many chats.
- `search-open-result` selects the result's chat when a server hit is chosen.

## How to get to it (user POV)

- Type in the sidebar `Search chats` box.
- Open the inspector with `Command-Option-B`, choose the `Search` tab, type a query, and pick `This chat` or `Everywhere`.
- Choose a search result row to open its chat.

## Driving it with headless snapshots

Preconditions:

- `verify.sh doctor` exits 0.
- The scratch cache holds the helper seed. Both seeded chats and both seeded messages contain the words `Quarterly plan` and `Draft budget`.

- **Sidebar search entry exists.** Render the populated scene and read its tree. Run `.agents/skills/verify-openteams-rune/verify.sh reading`. The tree contains `Search chats`.
- **Inspector Search tab exists.** Render the populated scene and read its tree. Run `grep -F "Search" target/verify-artifacts/reading/populated.tree.json`. The tree contains the `Search` inspector tab label next to `People` and `Shared`.
- **This-chat query.** No headless command types into the inspector search box or waits for results. Report `search-thischat` result correctness as not verified. The seeded words exist in loaded messages, so a GUI pass has a known query to try.
- **Everywhere server query.** No headless command runs it, and fixture scenes have no session, so no server search can fire. Report `search-everywhere` as not verified.
- **Open a result.** No headless command chooses a result row. Report `search-open-result` as not verified. Known behaviour from code reading, not from a proof run, is that a server hit selects the chat without scrolling to the exact message.

## Gotchas

- Server search needs at least 3 characters and waits about 700 ms after typing stops. A GUI pass that checks too early will see the spinner or the previous query state.
- This-chat search covers only messages already loaded for the selected chat, at most the first 50.
- Sidebar chat search matches title and preview only. It does not search message bodies.
- A search box in the tree proves the entry point rendered. It never proves that a query returned the right rows.
