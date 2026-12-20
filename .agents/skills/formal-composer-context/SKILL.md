---
name: formal-composer-context
description: Check Teams composer draft, formatting, reply and edit ownership across chat selection, submission and completion. Use when changing those paths in apps/desktop/src/teams or the inbox submit handler.
---

# Teams composer context ownership

Sync commit: `8d93b1d`. Checked on 2026-12-20. Sending private text to the wrong conversation, silently dropping an edit, or clearing newer text when an older write completes are all unacceptable.

## Run

From the repository root, run `.agents/skills/formal-composer-context/run.sh all` with Java, curl, shasum and timeout on PATH. This runs TLC on a finite model, not the Rust binary. Run `scripts/teams_formatting_e2e.py`, `scripts/teams_drafts_e2e.py`, `scripts/teams_edit_delete_e2e.py` and `scripts/teams_reply_e2e.py` against an isolated debug build for UI coverage.

The runner downloads `tla2tools.jar` v1.8.0 into `target/formal-tools/` and checks SHA-256 `b6cd3c359d6b9f5ee8af6699fb8e0e87606cbbff644954fbe79fd8f4b68da6f7`. This is the digest of [release asset 888255022](https://api.github.com/repos/tlaplus/tlaplus/releases/assets/888255022), published December 16, 2026. The earlier artifact at the same URL had a different digest. On mismatch, stop and reconcile with upstream. Never disable the checksum.

Logs and counterexamples go to `target/verify-artifacts/formal/`. Read every result with `$pstack-statechart` using the matching `.tla` and `.cfg` in `model/`. The `broken` model imports `ComposerContext.tla`, so keep both files in the same directory.

- `faithful` checks the current composer. Exit 0 means all four rules hold. Exit 1 is a finding.
- `fixed` checks the historical clear-on-switch reference design, not the current implementation. It must pass.
- `broken` removes the single-flight check from the current model. It must catch a double submission. Exit 0 means it caught it.
- `all` requires all three expected outcomes. Exit 2 means the results changed or the tool failed. Stop and reconcile.

## Results and scope

The current model reached 216 distinct states. All four invariants passed.

| Invariant | Promise |
| --- | --- |
| `NoBadSend` | A submitted draft and any reply belong to the selected chat. |
| `NoSilentEdit` | An edit submits to its own chat or is refused with an error. |
| `NoBadClear` | Successful or failed completion leaves the current and saved drafts unchanged. |
| `SingleFlight` | A second composer submission cannot start while the first composer write is outstanding. |

The broken variant violated `SingleFlight` in four steps. Type a draft, start editing a message, submit the edit, then submit the restored draft before the edit finishes. The current implementation guards this second submission. The old `a7bcc39` model instead failed the first three rules and passed the fourth. Its global editor, selection and write-drain code were replaced by the upstream shell, per-chat drafts and the outbox. Do not report those historical counterexamples as observations of this implementation.

## Coverage map

Paths below are relative to `apps/desktop/src/teams` unless noted.

| Action | Code |
| --- | --- |
| `Select` | `sidebar.rs::sync_draft`, `formatting.rs::restore`. Changing chat drops transient edit and reply state and restores the destination's rich draft. |
| `Change` | Rune `TextEdit`, `formatting/toolbar.rs::apply` and `confirm`, then `sidebar.rs::sync_draft`. A format change and typing both advance the document version. In edit mode they leave the saved draft alone. |
| `StartEdit` | `message.rs::run_message_action` and `composer.rs::edit_last_own_message` call `formatting.rs::start_edit`. The source is the whole message rather than the preview. |
| `StartReply`, `Cancel` | `message.rs::run_message_action`, `composer.rs::reply_latest_incoming`, `cancel_active_state` and `reply_banner`. Leaving an edit restores the saved draft. |
| `Submit` | `../session/inbox/send.rs::submit_mode`, `composer.rs::submit_composer`, `edit_fixture` and `queue_send`. Admission persists a write snapshot and records its ID. A send clears its own saved draft. An edit restores the previous draft. A refused submission has no document effect. |
| `Complete` | `lanes.rs::deliver_outbox` and `finish_outbox`, then `sync.rs::poll_chat`. Completion releases only the matching write ID, without clearing text. |

## Bounds and maintenance

Two chats, one signed-in account, one active composer, draft versions capped at two, and one foreground composer write. The model abstracts text, styling, code language and selection as one owned document. An input and its next draft synchronization are one step. The model does not inspect message bytes, cursor offsets, UI notifications, click targeting, unauthenticated sessions, uploads, new-chat forms, background replay, server acceptance, or retries. It assumes correct message IDs within a chat. Admission failures and refused submissions preserve the document. Both terminal outcomes have the same composer effect.

Before relying on a result, compare changes since the sync commit with these actions, including moved handlers. Replay any failing trace against the implementation. If an action no longer matches, update the model in a separate verification commit, check the broken variant still fails, and run `all` before advancing the sync commit. Never weaken a property to get a pass. Use `$pstack-maintain-formal-verification-skill` for earlier unreviewed changes.
