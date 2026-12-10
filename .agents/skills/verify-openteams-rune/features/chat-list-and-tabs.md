# Chat list and tabs

The chat list lets a user scan chats by section, filter by search text, unread state, mentions, and saved messages, and switch between open chats that behave as tabs in a vertical strip.

## Sub-features

- `list-sections` groups chats under Pinned, folder, Recent, per-team, and Closed headings.
- `list-row` shows an initials avatar, title, one-line preview, unread emphasis, and a muted marker in tooltip text.
- `list-searchbox` filters chats by title and preview text.
- `list-unread` toggles an unread-only filter.
- `list-quickviews` toggles Mentions and Saved quick views with counts.
- `list-collapse` collapses and reopens the sidebar, with peek on hover at the screen edge.
- `list-pin` pins a chat with a double-click and unpins it the same way.
- `list-close-reopen` closes a chat tab and reopens it from the Closed section.
- `list-reorder-tearout` drags to reorder chats and drags sideways to tear a chat into its own window.

## How to get to it (user POV)

- Look at the sidebar after sign-in. Chats appear under section headings.
- Type in `Search chats` to filter the list.
- Choose `Unread only`, `Mentions (n)`, or `Saved (n)` under Quick views.
- Press `Shift-Command-B` to collapse the sidebar, or move the pointer to the left screen edge to peek.
- Double-click a chat row to pin or unpin it. Middle-click to close it. Drag a row to reorder it or tear it out.

## Driving it with headless snapshots

Preconditions:

- `verify.sh doctor` exits 0.
- The scratch cache holds the helper seed. `Verify Team Chat` is unread with count 2 and preview `Quarterly plan is ready`. `Quarterly plan` is read, with preview `Draft budget attached`.

- **Sections and seeded rows.** Render the populated scene and read its tree. Run `.agents/skills/verify-openteams-rune/verify.sh scenes`. The `populated.tree.json` artifact contains `Verify Team Chat`, `Quarterly plan`, `Mentions`, and `Saved`.
- **Collapsed sidebar layout.** Render the collapsed scene. Run `grep -F "Show sidebar" target/verify-artifacts/scenes/collapsed.tree.json`. The tree contains the collapsed-state label, proving the closed layout rendered. This proves layout, not the keyboard toggle or peek gesture.
- **Unread row.** Read the PNG. In `populated.png`, `Verify Team Chat` shows bold title text and an unread dot. The tree alone does not prove emphasis, so the PNG is the evidence for this bullet.
- **Search filter.** No headless command types into `Search chats`. Report the filtering result as not verified. The proof covers only that the search box exists in the tree.
- **Unread-only and quick-view toggles.** No headless command chooses these rows. Report the filtered results as not verified. The proof covers only that `Unread only`, `Mentions`, and `Saved` labels exist.
- **Pin, close, reorder, and tear-out.** No headless command performs these gestures, and no shipped scene encodes a pinned or closed seed state as a user action. Report all four as not verified.

## Gotchas

- Quick view counts cover only chats whose messages have loaded. A count of zero does not prove that no chat in the account mentions the user.
- Seeded prefs start with empty pinned, closed, and order lists. A pinned or closed section heading only appears when those lists are non-empty.
- Muted chats show no unread dot and carry the word `Muted` in the row tooltip text. The tooltip text is in the tree, but the absence of a dot is only visible in the PNG.
- Team and channel sections are flat chat rows in this app. There is no nested team tree to verify.
- Sidebar width and open state persist in prefs. A scratch cache always starts from the seeded prefs, so runs do not leak layout state into each other.
