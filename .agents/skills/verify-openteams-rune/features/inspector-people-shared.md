# Inspector People and Shared

The inspector lets a user see who is in the open chat, then find everything shared in it, split into all items, files, links, and media, with a keyword filter.

## Sub-features

- `people-list` shows deduplicated member names for the selected chat.
- `shared-tabs` switches between All, Files, Links, and Media.
- `shared-items` lists server files and links with a sharer name, a date, and a kind label.
- `shared-media` derives a media strip from images in loaded messages.
- `shared-filter` narrows the item list by keyword.
- `shared-open` opens a chosen file or link item URL in the default browser. A chosen media row opens that image in the in-app full-window preview instead.
- `tab-close` closes a panel tab from its close button or a middle click. Closing the active tab selects its left neighbour, else its right. Closing the last tab closes the inspector; reopening it shows People, Search, and Shared rows to open one again.
- `tab-reorder` drags a tab along the strip to a new position. The order is remembered across restarts.
- `tab-add` opens the closed facets from the `+` at the strip's end. If none are closed, it lists all three and picking one selects it.
- `tab-menu` right-clicks a tab to close it, close the other tabs, or close the tabs to its right.

## How to get to it (user POV)

- Open a chat, then look at the inspector on the right. The `People` tab is selected first.
- Choose the `Shared` tab, then choose `All`, `Files`, `Links`, or `Media`.
- Type in the shared keyword filter to narrow the list.
- Choose an item to open it. Choose `Command-Option-B` to hide or show the whole inspector.
- Drag a panel tab to reorder it. Use its close button or middle-click to close it. Right-click it for the close menu. Use `+` at the strip's end to reopen a closed tab.

## Driving it with headless snapshots

Preconditions:

- `verify.sh doctor` exits 0.
- The scratch cache holds the helper seed. `Verify Team Chat` has members Alex Example and Sam Sample. Its seeded messages contain no links and no images.

- **People tab renders members.** Render the populated scene and read its tree. Run `.agents/skills/verify-openteams-rune/verify.sh reading`. The tree contains `People`, `Alex Example`, and `Sam Sample`.
- **Shared tab entry exists.** Render the populated scene and read its tree. Run `grep -F "Shared" target/verify-artifacts/reading/populated.tree.json`. The tree contains the `Shared` inspector tab label.
- **Shared items from the server.** Fixture scenes have no session, so the server shared-items request never fires and no All, Files, or Links rows can render. Report `shared-items` as not verified. The seeded messages also contain no links, so the loaded-message fallback list is empty by construction.
- **Media strip.** The seed contains no image messages, so the Media derivation has nothing to show in the `populated` scene. The synthetic `images` scene proves timeline tiles and the preview render, but no headless command opens the Shared tab or chooses a media row. Report `shared-media` row behaviour as not verified until a GUI pass.
- **Keyword filter and open item.** No headless command types the filter or chooses a row. Report both as not verified.
- **Tab close, reorder, add menu, and right-click menu.** The populated scene's tree contains the `People`, `Search`, and `Shared` tabs and the `Add tab` button, but no headless command clicks, middle-clicks, drags, or opens a menu. Report `tab-close`, `tab-reorder`, `tab-add`, and `tab-menu` as not verified until a GUI pass drives them.

## Gotchas

- People rows show a profile photo when one loads, falling back to initials. There are no presence dots in this app. A snapshot can prove names rendered and, in the avatars scene, a seeded photo rendered. Live photo fetching needs a signed-in session and is not exercised headlessly.
- Bots appear with the literal name `Bot` when the server gives no better name.
- Shared files and links open in the default browser. There is no in-app file preview to verify. Media rows are the exception: they open the image preview.
- Hiding the inspector with the `no-panel` scene proves the closed layout only. It does not prove the `Command-Option-B` toggle.
- At the default 320pt pane width the tab titles fade and truncate, as OpenCode's do at its own 320pt minimum pane width. The full labels stay in the accessibility tree. Widening the pane shows them in full.
