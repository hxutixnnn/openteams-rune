# Microsoft Teams → OpenTeams Rune parity map

Captured 2026-12-10 with cua-driver against the real Microsoft Teams app (new Teams, `com.microsoft.teams2`) and OpenTeams Rune at commit `1df200c`, signed into the same account with the same chat open in both. Screenshots were used as evidence only and are not included here (real account data).

Historical snapshot. Composer, media, Shared, search, tabs, channels, and notifications shipped after this capture in `84a45a0`, so rows marked absent there may now exist. The maintained verification map is `.agents/skills/verify-openteams-rune/features/README.md`, proven headlessly against current code.

Reading the tables: **✓** means the surface exists in that app, **—** means it does not (the Notes column says what the other app does instead, when anything). Rows marked "not captured" were not exercised during the drive-by; they are common Teams surfaces the capture did not visit.

## Window and navigation

| Surface | MS Teams | OpenTeams Rune | Notes |
| :--- | :---: | :---: | :--- |
| Global top bar with server search (`⌘E`) and profile menu | ✓ | — | Rune search is sidebar-local only |
| Left app rail: Activity, Chat, Teams, Calendar, Calls, Apps | ✓ | — | Rune is a single-purpose chat reader |
| Collapsible, resizable sidebar with peek-on-hover | — | ✓ | Rune-only, from rune-kit `SplitView` |
| Pane keyboard shortcuts (`⇧⌘B`, `⌘⌥B`) | — | ✓ | Rune-only |
| Window drag regions and traffic-light inset | ✓ | ✓ | Both follow the macOS chrome convention |

## Chat list

| Surface | MS Teams | OpenTeams Rune | Notes |
| :--- | :---: | :---: | :--- |
| Filter pills: Unread / Chats / Unmuted, plus filter menu | ✓ | — | Rune has an Unread-only toggle instead |
| Quick views: Mentions, Drafts, Saved | ✓ | — | No equivalent |
| Favorite and custom sections | ✓ | ✓ | Rune reads `conversationFolders` (Favorites, user-created) |
| Team and channel hierarchy (channels nested under teams) | ✓ | — | Rune lists channels as flat chats |
| Muted chats (icon, excluded from unread) | ✓ | — | No mute state in Rune rows |
| Unread emphasis (bold row, dot) | ✓ | ✓ | Rune shows a status dot |
| Unread-only list filter | ✓ | ✓ | Teams pill vs Rune toggle |
| Photo avatars | ✓ | — | Rune renders initials avatars |
| Presence dots on people rows | ✓ | — | No presence data in Rune |
| New chat button | ✓ | — | Creation is out of scope for v1 |
| Long-list scrolling (50+ chats) | ✓ | ✓ | Both scroll; Rune loads the first page of 50 |

## Conversation header

| Surface | MS Teams | OpenTeams Rune | Notes |
| :--- | :---: | :---: | :--- |
| Editable chat title (pencil) | ✓ | — | Titles are read-only in Rune |
| Member count button opening a People popover | ✓ | — | Photos, presence dots, Add people/agents, Leave |
| Meet now and call buttons | ✓ | — | No calling |
| In-chat search | ✓ | ✓ | Rune: inspector Search tab over loaded messages |
| Overflow (`...`) menu | ✓ | — | No header menu in Rune |
| Header tabs: Chat, Shared, Notes, Recap, pinned tabs, add tab | ✓ | — | Rune inspector tabs are a different axis (below) |
| Member names subtitle under the title | — | ✓ | Rune-only pattern; truncates with `...` |

## Messages

| Surface | MS Teams | OpenTeams Rune | Notes |
| :--- | :---: | :---: | :--- |
| Grouped sender headers (continuation rows indented) | ✓ | ✓ | |
| Own vs other distinction | ✓ | ✓ | Rune: right-aligned bubbles for own |
| Quote / reply blocks | ✓ | ✓ | Rendered with the left quote bar |
| Highlighted @mentions | ✓ | — | Rune renders mention text plain |
| Rich text: bold, italic, lists, quotes, links, code | ✓ | ✓ | Teams HTML → kit Markdown in Rune |
| Tables | ✓ | — | Rune flattens table text |
| Reactions with emoji picture and count | ✓ | ✓ | Teams pack images fetched from the Teams CDN in Rune |
| Custom emoji reactions as pictures | ✓ | — | Rune shows the raw reaction name as text for non-pack keys |
| Hover actions (react, reply, more) | ✓ | — | Not captured this pass; Rune hover offers Copy only |
| Inline fetched images | ✓ | — | Rune shows labelled rows with the URL, truncated |
| File attachments | ✓ | — | No file preview in Rune |
| Date dividers and jump-to-latest | ✓ | ✓ | Rune: pill button when scrolled away |
| Copy message text | ✓ | ✓ | Rune: hover Copy button |

## Composer

| Surface | MS Teams | OpenTeams Rune | Notes |
| :--- | :---: | :---: | :--- |
| Message box and send | ✓ | — | Rune is read-only in v1 |
| Formatting toolbar | ✓ | — | |
| Emoji, GIF, and sticker pickers | ✓ | — | |
| File and image attachments | ✓ | — | |
| @mention autocomplete | ✓ | — | |

## Shared and chat details

| Surface | MS Teams | OpenTeams Rune | Notes |
| :--- | :---: | :---: | :--- |
| Shared links list | ✓ | ✓ | Rune: links extracted from loaded messages only |
| Shared files and media grid | ✓ | — | Recent media strip, file table with date and sharer |
| Keyword filter inside Shared | ✓ | — | Rune filters links only via the separate Search tab |
| Upload button | ✓ | — | |
| Notes and Recap tabs | ✓ | — | Loop notes and AI recap in Teams |
| Pinned messages | ✓ | — | "Previously pinned" tab in Teams |

## Presence and notifications

| Surface | MS Teams | OpenTeams Rune | Notes |
| :--- | :---: | :---: | :--- |
| Presence dots (available, busy, away) | ✓ | — | |
| Set-your-status | ✓ | — | |
| Activity badges (rail indicators) | ✓ | — | |
| Desktop notifications and dock badge | ✓ | — | Planned for Rune, not shipped |

## Account and settings

| Surface | MS Teams | OpenTeams Rune | Notes |
| :--- | :---: | :---: | :--- |
| Microsoft sign-in | ✓ | ✓ | Rune: embedded WKWebView scrape |
| Account shown, sign out / disconnect | ✓ | ✓ | Rune: Disconnect in Settings removes the Keychain item |
| Preference settings (notifications, appearance, privacy) | ✓ | — | Rune Settings shows account and session expiry only |
| Session stored in the macOS Keychain | — | ✓ | Rune-only pattern |

## Live behaviour

| Surface | MS Teams | OpenTeams Rune | Notes |
| :--- | :---: | :---: | :--- |
| Realtime message arrival | ✓ | — | Rune polls every 15 seconds |
| Mark-read on view | ✓ | ✓ | With retry on the next poll in Rune |
| Instant paint from local cache | ✓ | ✓ | Rune: JSON envelope cache |
| Silent token renewal | ✓ | ✓ | Rune: refresh-token exchange on HTTP 401/403 |

## Biggest gaps, in the order a user feels them

1. **Composer and all writes** — no sending, reactions, replies, edits, or new chats. This is the v1 boundary, gated on a write-API spike.
2. **Live refresh** — 15-second polling instead of realtime; the failure mode (silent stale cache) was fixed in `1df200c`, but new messages still arrive in ≤15 s batches.
3. **Media** — images as URL rows and no files at all, where Teams shows inline images, a Shared media grid, and a file table.
4. **People richness** — photos and presence in Teams vs initials and names in Rune; bots are labelled `Bot` because the API gives no better name to render.
5. **Navigation depth** — Teams rail, channels hierarchy, Quick views, global search, and header tabs have no Rune equivalents; Rune's collapse/resize/peek panes are the reverse gap.
