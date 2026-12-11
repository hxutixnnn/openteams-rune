# Chat list and tabs

The chat list lets a user scan chats by section, filter by search text, unread state, mentions, and saved messages, and switch between chats that behave as tabs in a vertical strip.

## Sub-features

- `list-sections` groups chats under Pinned, server folder, per-team, and Recent headings, in server order, with the pinned area first.
- `list-section-fold` folds and unfolds a section from its heading. Folded state persists across relaunch.
- `list-row` shows a profile photo avatar (a merged group photo for chats with three or more people, initials when no photo loads), title, one-line preview, unread emphasis, and a muted marker in tooltip text. Rows have no close button.
- `list-searchbox` filters chats by title and preview text.
- `list-unread` toggles an unread-only filter.
- `list-quickviews` toggles Mentions and Saved quick views with counts. Filters combine: unread, mentions, and saved can all be on at once and a chat must pass every active filter.
- `list-collapse` collapses and reopens the sidebar, with peek on hover at the screen edge.
- `list-pin` pins a chat from the row menu (Pin chat) and unpins it the same way. The Pinned section lists pinned chats first.
- `list-row-menu` right-clicks a chat row for Pin or Unpin chat, Mark as read, Mark as unread, Hide until reply, and Archive or Unarchive.
- `list-keynav` moves between visible chats with Option-Up and Option-Down, wraps with `Ctrl-Tab` and `Ctrl-Shift-Tab`, jumps with `Command-1` to `Command-9`, steps through unseen chats with `Shift-Option-Up` and `Shift-Option-Down`, and opens the palette with `Command-K`.
- `list-reorder` drags to reorder chats within a section (manual sort).

## How to get to it (user POV)

- Look at the sidebar after sign-in. Chats appear under section headings.
- Type in `Search chats` to filter the list.
- Choose `Unread only`, `Mentions (n)`, or `Saved (n)` under Quick views.
- Click a section heading to fold or unfold it.
- Press `Shift-Command-B` to collapse the sidebar, or move the pointer to the left screen edge to peek.
- Press `Option-Up` or `Option-Down` to move between chats.
- Right-click a row for its menu (pin, mark read/unread, hide until reply, archive). Drag a row to reorder it.

## Driving it with headless snapshots

Preconditions:

- `verify.sh doctor` exits 0.
- The scratch cache holds the helper seed. `Verify Team Chat` is unread with count 2 and preview `Quarterly plan is ready`. `Quarterly plan` is read, with preview `Draft budget attached`.

- **Sections and seeded rows.** Render the populated scene and read its tree. Run `.agents/skills/verify-openteams-rune/verify.sh scenes`. The `populated.tree.json` artifact contains `Verify Team Chat`, `Quarterly plan`, `Mentions`, and `Saved`.
- **Profile photos.** Render the avatars scene. Run `.agents/skills/verify-openteams-rune/verify.sh scenes`. The `avatars.tree.json` artifact contains `Profile photo`, and `avatars.png` shows the seeded photo squares on the one-to-one row, the merged group row, and the sender header. Live photo fetching needs a signed-in session and is not exercised headlessly. The proof covers seeded rendering only.
- **Collapsed sidebar layout.** Render the collapsed scene. Run `grep -F "Show sidebar" target/verify-artifacts/scenes/collapsed.tree.json`. The tree contains the collapsed-state label, proving the closed layout rendered. This proves layout, not the keyboard toggle or peek gesture.
- **Unread row.** Read the PNG. In `populated.png`, `Verify Team Chat` shows bold title text and an unread dot. The tree alone does not prove emphasis, so the PNG is the evidence for this bullet.
- **Search filter.** No headless command types into `Search chats`. Report the filtering result as not verified. The proof covers only that the search box exists in the tree.
- **Unread-only and quick-view toggles.** No headless command chooses these rows. Report the filtered results as not verified. The proof covers only that `Unread only`, `Mentions`, and `Saved` labels exist.
- **Section fold, pin, row menu, keyboard navigation, and reorder.** No headless command performs these gestures. Report all five as not verified.

## Gotchas

- Quick view counts cover only chats whose messages have loaded. A count of zero does not prove that no chat in the account mentions the user.
- Seeded prefs start with empty pinned, collapsed, and order lists. A pinned section heading only appears when the pinned list is non-empty.
- Muted chats show no unread dot and carry the word `Muted` in the row tooltip text. The tooltip text is in the tree, but the absence of a dot is only visible in the PNG.
- Team and channel sections are flat chat rows in this app. There is no nested team tree to verify.
- Sidebar width and open state persist in prefs. A scratch cache always starts from the seeded prefs, so runs do not leak layout state into each other.
- Chats cannot be closed. There is no close button or Closed section by design. Hide until reply and Archive are the local equivalents, with an Archived section for archived chats.
