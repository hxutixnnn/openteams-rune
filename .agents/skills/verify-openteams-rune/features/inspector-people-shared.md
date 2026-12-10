# Inspector People and Shared

The inspector lets a user see who is in the open chat, then find everything shared in it, split into all items, files, links, and media, with a keyword filter.

## Sub-features

- `people-list` shows deduplicated member names for the selected chat.
- `shared-tabs` switches between All, Files, Links, and Media.
- `shared-items` lists server files and links with a sharer name, a date, and a kind label.
- `shared-media` derives a media strip from images in loaded messages.
- `shared-filter` narrows the item list by keyword.
- `shared-open` opens the chosen item URL in the default browser.

## How to get to it (user POV)

- Open a chat, then look at the inspector on the right. The `People` tab is selected first.
- Choose the `Shared` tab, then choose `All`, `Files`, `Links`, or `Media`.
- Type in the shared keyword filter to narrow the list.
- Choose an item to open it. Choose `Command-Option-B` to hide or show the whole inspector.

## Driving it with headless snapshots

Preconditions:

- `verify.sh doctor` exits 0.
- The scratch cache holds the helper seed. `Verify Team Chat` has members Alex Example and Sam Sample. Its seeded messages contain no links and no images.

- **People tab renders members.** Render the populated scene and read its tree. Run `.agents/skills/verify-openteams-rune/verify.sh reading`. The tree contains `People`, `Alex Example`, and `Sam Sample`.
- **Shared tab entry exists.** Render the populated scene and read its tree. Run `grep -F "Shared" target/verify-artifacts/reading/populated.tree.json`. The tree contains the `Shared` inspector tab label.
- **Shared items from the server.** Fixture scenes have no session, so the server shared-items request never fires and no All, Files, or Links rows can render. Report `shared-items` as not verified. The seeded messages also contain no links, so the loaded-message fallback list is empty by construction.
- **Media strip.** The seed contains no image messages, so the Media derivation has nothing to show. Report `shared-media` as not verified until the seed grows an image message with a cached image file.
- **Keyword filter and open item.** No headless command types the filter or chooses a row. Report both as not verified.

## Gotchas

- People shows names only. There are no photo avatars and no presence dots in this app, by design or by missing API. A snapshot can prove names rendered. It cannot prove richer people data that does not exist.
- Bots appear with the literal name `Bot` when the server gives no better name.
- Shared files open in the default browser. There is no in-app file preview to verify.
- Hiding the inspector with the `no-panel` scene proves the closed layout only. It does not prove the `Command-Option-B` toggle.
