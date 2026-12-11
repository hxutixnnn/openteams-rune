---
name: formal-composer-context
description: Formally verify OpenTeams Rune's composer context ownership (draft, edit, and reply state versus the selected chat and in-flight writes) with a TLA+ model. Use whenever a change touches chat selection, the composer, message Edit or Reply actions, submit, or write completion handling in apps/desktop/src/main.rs and apps/desktop/src/app_shell/composer.rs.
---

# Formal verification: composer context ownership

## The promise and the harm

A message, edit, or quoted reply must only ever act on the chat where its context was created, and finishing one write must never delete text typed after that write started. The harm when this breaks is severe for a chat client. Private text drafted for one conversation can be sent to another person, an edit can silently do nothing while the user believes it saved, and a fresh draft can vanish when an earlier send completes.

At the sync commit below the current code breaks the first three promises and keeps the fourth. Those are recorded findings, not model errors to be weakened away. Do not fix product code as part of running this skill unless the user asks.

## Tool and why

TLA+ with the TLC model checker, pinned at tla2tools v1.8.0. The bug class here is event ordering across chat selection, typing, submit, and write completion. A model checker over a small finite model answers ordering questions exhaustively at the lowest cost. No verifier runs directly on this Rust UI state flow in the repo today, so the model is a faithful abstraction of the named functions below, and every model action points at code a reviewer can open.

The runner fetches the pinned jar on first use into `target/formal-tools/` (gitignored) and verifies its SHA-256, `28db9aefb82351b746c3d87cfab58a9c82ae704ebcc9ee7544b79e68462d6f1b`. Java must be on PATH.

Read every result with `$pstack-statechart`.

## Run it

From the repo root, one command.

```sh
.agents/skills/formal-composer-context/run.sh all
```

What the modes mean.

- `run.sh faithful` checks the model of current code property by property. Exit 1 while any recorded finding below is open. That exit code is expected at the sync commit. It is a finding, not a tool failure.
- `run.sh fixed` checks `ComposerContextFixed`, the same model with two intended-fix changes. It must pass every property. Exit 0.
- `run.sh broken` checks `ComposerContextBroken`, the faithful model with the single-flight guard removed at submit. It must catch the break. Exit 0 means the break was caught.
- `run.sh all` runs all three. Exit 0 means faithful findings reproduced exactly as recorded, the fixed variant passes, and the broken variant is caught. Exit 2 means a verdict changed or a tool error occurred. Treat exit 2 as "stop and reconcile before trusting anything".

Logs and counterexample traces land in `target/verify-artifacts/formal/`.

## Properties

| ID | Invariant in the model | Plain promise |
| :--- | :--- | :--- |
| P1 | `NoBadSend` | A send only targets the chat its draft and reply context were created in. |
| P2 | `NoSilentEdit` | Submitting an edit either edits that message in its own chat or reports an error. It never silently returns. |
| P3 | `NoBadClear` | A completed send or edit only clears the draft that existed when it started. Text typed during the flight survives. |
| P4 | `SingleFlight` | At most one write is in flight at a time. A second submit while a write runs spawns nothing. |

## Findings at the sync commit

Sync commit: `a7bcc39`. Last confirmed against code: 2026-12-11, at that commit, with `run.sh all` exiting 0 under the semantics above.

- **P1 FAIL.** Counterexample in code words: type a draft in chat A, click chat B in the sidebar, press Enter. The model spawns a send to B carrying A's draft, and A's reply quote if one was set. In code: `on_select` at `apps/desktop/src/main.rs:2547` delegates to `select_chat` at `apps/desktop/src/main.rs:2197`, which changes `selected` without touching `composer_edit`, `editing_id`, or `replying_to`, and `submit_composer` at `apps/desktop/src/main.rs:4419` sends to the currently selected chat.
- **P2 FAIL.** Counterexample: choose Edit on your own message in chat A, click chat B, press Save. The edit lookup runs against B's messages, finds nothing, and returns with no status and no error. In code: `submit_composer` at `apps/desktop/src/main.rs:4419` looks the editing id up in the selected chat and silently returns at line 4438 when absent.
- **P3 FAIL.** Counterexample: type in chat A, press Enter, type more in chat A while the send is in flight, then the send completes. Completion clears the whole composer, deleting the newer text. In code: the `WriteMsg::Done` drain at `apps/desktop/src/main.rs:4763` unconditionally resets `composer_edit`, `editing_id`, and `replying_to` for Send and Edit completions, with no check for what was typed since.
- **P4 PASS.** TLC explored 19,237 states with no second spawn. The guard is `spawn_write` returning early while `write_inflight` at `apps/desktop/src/main.rs:4407`, backed by the same check in `submit_composer` at line 4420. The broken variant removes that guard in the model and TLC catches a double spawn in 5 steps. That is the able-to-fail proof for this property.

The fixed variant encodes the intended fix shape, for demonstration only. It clears composer context when the selected chat changes, and completion only clears a draft that is unchanged since the write started. It passes all four properties over its full state space, which shows the properties are satisfiable and the faithful failures come from the code shape, not from a vacuous model. Shipping that fix is product work for a separate, explicit request.

## Coverage record

Model: `model/ComposerContext.tla`. Variants: `ComposerContextFixed.tla`, `ComposerContextBroken.tla`. Each action below is one indivisible step in the model and one indivisible step in the code at the sync commit.

| Model action | Code it stands for | Location at sync commit |
| :--- | :--- | :--- |
| `Select(c)` | Chat tab selection handler. Changes selected chat, clears status, bubble menu, emoji panel, scroll flag, and image viewing state only. | `apps/desktop/src/main.rs:2547` `on_select` delegating to `select_chat` at `apps/desktop/src/main.rs:2197` |
| `Type` | Keystrokes mutating the single global composer text. Modelled as draft origin plus a version counter capped at 2. | `apps/desktop/src/app_shell/composer.rs:56` composer field |
| `StartEdit` | Edit in an own message's corner menu. Sets editing id, loads its text into the composer, clears reply. | `apps/desktop/src/main.rs:1402` in `own_bubble_menu` |
| `StartReply` | Reply on any message, from its hover actions or its corner menu. Sets the reply quote, clears editing. | `apps/desktop/src/main.rs:1402` in `own_bubble_menu`, `apps/desktop/src/main.rs:1377` in `msg_actions` |
| `Submit` | Enter key or Send/Save button. Single-flight guard, empty and length checks, edit lookup in the selected chat, send to the selected chat. | `apps/desktop/src/main.rs:4419` `submit_composer`, guard at `apps/desktop/src/main.rs:4406` `spawn_write` |
| `WriteDone` | Worker success drained in `poll`. Clears write-in-flight, and for Send or Edit clears composer, editing, and reply. | `apps/desktop/src/main.rs:4763` |
| `WriteFailed` | Worker failure drained in `poll`. Clears write-in-flight only, keeps composer context, sets status. | `apps/desktop/src/main.rs:4775` |

State fields covered: `selected`, `composer_edit`, `editing_id`, `replying_to`, `write_inflight` in `State` at `apps/desktop/src/main.rs:179`.

## Bounds and what is left out

Verified means verified inside this bound, for this model. A pass is not a pass for the whole app.

- Two chats, named A and B. Message content, message ids, and server identity are abstracted to the chat that owns the context.
- Draft version counter capped at 2. Typing is one abstract bump per action. Text length, the 28,000 character cap, and trimming are not modelled.
- Network outcomes are abstracted to a nondeterministic Done or Failed drain. Token renewal, retries, and server errors are out of scope.
- React and Delete buttons capture their chat and message at click time in closures, so they do not share the composer leak. They are covered only through the shared single-flight guard in P4.
- Session, sign-in, fetch polling, rendering, and notifications are out of scope. The headless verification skill at `verify-openteams-rune` covers rendered behaviour.
- Editing assumes the edited message belongs to the chat where Edit was chosen, which the UI guarantees. Cross-chat message id collisions are out of scope.

## Real bug or modeling error?

A FAIL is a real bug when every step in the counterexample names a user action the UI actually allows, in an order the code permits. Check the step against the coverage table before reporting. Examples of modelling errors to reject and fix in the model instead: a step that requires typing with no composer visible, an edit started in a chat whose messages never loaded, or a completion drain for a write kind the code does not complete that way.

A PASS is trustworthy only while the model still matches the mapped code. If a mapped function changed since the sync commit, check `git log a7bcc39..HEAD -- apps/desktop/src/` and read the diff around the coverage locations first. If the change alters any mapped action, the verification no longer describes the code until the model is updated. Say so plainly instead of quoting the old verdict.

## Updating this verification

When a change to mapped code is intended, update the matching model action in the same change, rerun `run.sh all`, and only then move the sync commit in this file forward to the new HEAD. Confirming the model describes the code at the new commit is the gate for moving it.

Never weaken a property or a model assumption to make a check pass. If intended new behaviour genuinely changes a promise above, update the property statement and the findings together, in the open, so the change of promise is visible in the diff.

After code changes that did not recheck this skill, use `$pstack-maintain-formal-verification-skill` to bring it back in line.
