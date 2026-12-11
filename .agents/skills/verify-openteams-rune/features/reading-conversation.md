# Reading a conversation

Reading a conversation lets a user open the selected chat and see grouped messages, sender names, times, reactions, and the people in the chat, with their own messages shown as bubbles on the right.

## Sub-features

- `reading-open` renders the selected seeded chat as the active conversation.
- `reading-group` groups consecutive messages from one sender under one header and indents continuations.
- `reading-own` shows the signed-in user's own messages as right-aligned bubbles.
- `reading-react` shows reaction chips with an emoji glyph and a count.
- `reading-people` lists chat members in the inspector People tab.
- `reading-jump` offers a jump-to-latest pill when the timeline is scrolled away from the tail.
- `reading-images` shows message images as bento tiles, one image at its own shape and several in a justified block with a hairline border.
- `image-preview` opens a clicked tile in a full-window preview with a scrim and zoom bar, zoom and pan gestures, and arrow-key stepping through the chat's loaded images.
- `reading-call` renders a Teams call record as a clean call line (started or ended, with duration and participant names), never as raw participant IDs, meeting IDs, or the internal call URL.
- `reading-rhythm` spaces the timeline the OpenCode way: wide room around own bubbles and day dividers, tighter room inside a joined run of own bubbles.
- `own-bubble-menu` offers Like, Reply, Copy message, Edit, and Delete for own messages from a small corner button shown on hover, with the message time under the bubble.
- `composer-card` shows the message composer as a card with a multi-line editor and a square send button at its end, dimmed while there is nothing to send.
- `reading-emoji` renders Teams emoji in messages and reactions as macOS Unicode emoji, and the composer's emoji button opens a picker panel that inserts emoji at the caret.

## How to get to it (user POV)

- Launch the app signed in and choose a chat in the sidebar.
- The first loaded chat opens automatically on a fresh start.

## Driving it with headless snapshots

Preconditions:

- `verify.sh doctor` exits 0.
- The scratch cache holds the helper seed. `Verify Team Chat` is the first chat, so it is selected. Sam Sample sent `Quarterly plan is ready` with a like reaction. Alex Example, the fixture user, sent `Draft budget looks good`.

- **Open and render the conversation.** Render the populated scene. Run `.agents/skills/verify-openteams-rune/verify.sh reading`. Exit code 0, and `target/verify-artifacts/reading/populated.png` shows the `Verify Team Chat` title in the toolbar.
- **Other sender header and grouping.** Read the tree labels. Run `grep -F "Sam Sample" target/verify-artifacts/reading/populated.tree.json`. The tree contains Sam Sample and the body `Quarterly plan is ready`.
- **Own bubble.** Read the tree labels. Run `grep -F "Draft budget looks good" target/verify-artifacts/reading/populated.tree.json`. The tree contains the fixture user's message body. In the PNG it sits in a right-aligned bubble, separate from Sam Sample's left-aligned rows.
- **Date divider.** Read the PNG. The timeline shows a `Today` divider above the seeded messages, because their arrival stamps fall on the render day in the seed.
- **People list.** Read the tree labels. Run `grep -F "Sam Sample" target/verify-artifacts/reading/populated.tree.json` and `grep -F "Alex Example" target/verify-artifacts/reading/populated.tree.json`. Both names appear as members as well as senders.
- **Jump to latest.** No headless command scrolls the timeline. Report `reading-jump` as not verified in this run. The seeded conversation is short, so the pill would not show even in a GUI pass.
- **Images and preview render.** Render the `images` and `image-preview` scenes, which use a synthetic fixture chat with three decoded pictures. `verify.sh scenes` covers both. The `images` tree contains `Screenshots attached`; the `image-preview` tree contains `Image`, `Zoom in`, `Zoom out`, and `Zoom to fit`. Clicking a tile, zooming, panning, stepping with the arrow keys, and closing with Escape or the backdrop are gestures no headless command drives, so report them as not verified until a GUI pass.
- **Call messages render clean.** Render the `call` scene, which uses synthetic call-started and call-ended records. `verify.sh scenes` covers it. The `call` tree contains `Call started`, `Call ended`, and `2h 29m`, and contains none of the fixture orgid, iCalUid, internal call URL, or call ID.
- **Composer card renders.** Render the `composer` scene, which adds a fixture session so the composer shows, with the emoji picker panel open. `verify.sh scenes` covers it and captures that scene at virtual time 2s. The `composer` tree contains `Type a message`, `Send`, and `Insert emoji`, and the PNG shows the card at the foot of the conversation with the picker grid open and the send button dimmed. Typing, multi-line growth, Enter to send, picker insertion, and the own-bubble corner menu are gestures no headless command drives, so report them as not verified until a GUI pass.
- **Emoji render as macOS Unicode.** Render the `emoji` scene, which uses synthetic Teams emoji HTML and mixed reaction keys. `verify.sh scenes` covers it. The `emoji` tree contains the inline emoji characters and reaction chips such as `😆 2` and `🤣 1`, and does not contain the raw key labels `1f5ff_moyai 1` or `grinningfacewithsmilingeyes 3`.

## Gotchas

- The fixture persona sets the own user to Alex Example with id `fixture-oid`. A seeded message only renders as an own bubble when its sender id matches that value.
- The composer renders only in the `composer` fixture scene, because the other scenes carry no session. That scene's fixture session starts a doomed fetch at a fixture host, so a refresh-failed status can show in its capture. It is layout-only evidence, like `signin-done`.
- Sending, reacting, replying, editing, and deleting are write paths. They need a real account and a GUI typing pass, so this skill never verifies them.
- Message actions on hover, including Copy, are gesture-only. They are not verified by a snapshot.
- Tables flatten to text, mentions render plain, and custom org emoji without a Unicode equivalent show their text key as a reaction and fall back to an image block in a message. A snapshot can prove the text is present. It cannot prove rich rendering that the app does not do.
- Only the first 50 messages of a chat load. Older history has no load-more path in the current UI.
- Image tiles have no right-click menu in this app. Copy, Save, and Reveal actions exist in OpenCode Rune's viewer but are not copied here.
