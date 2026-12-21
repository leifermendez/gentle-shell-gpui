# Work card issue lookup

Objective: the conversation card shows each GitHub number once, only when that issue or pull request exists in the repository being worked on, with its title and a control that opens it.
Test runner: `cargo test -p gentle-core` / `cargo test -p gentle-shell-gpui` (sequential). TDD mode: unknown (no project switch); ordinary functional checks, with regression tests written for the lookup rules.

## Problem

The open builderbot conversation recorded `issue #890`. That issue exists in `builberbot/builderbot-cloud` and its title is `feat(whatsapp-templates): soportar plantillas carrusel de Meta (scroll horizontal de tarjetas)`. The card still drew `Issue #890` with no title and no open control.

Cause: this machine's GitHub CLI is 2.44.1. `gh issue view --json` and `gh issue list --json` reject `closedByPullRequestsReferences`, and `gh pr view --json` rejects `closingIssuesReferences`. The card asks for those fields, the read fails, and the issue card still renders the bare mention. `gh issue view` also answers for a pull request number, so the same number can be kept as both an issue and a pull request.

## Scope

- Ask `gh` only for JSON fields this CLI accepts, and still read the newer fields when a newer `gh` returns them.
- Keep one subject per GitHub number.
- Keep a subject only after `gh` finds it in the folder's repository.
- Show the title and an Open on GitHub control for the issue.

## Tasks

- [x] T1 — Core: JSON fields `gh` 2.44 accepts; one subject per number; URL belongs to the folder repository — `cargo test -p gentle-core --lib git::`: 107 passed
- [x] T2 — App: confirm the subject with `gh`, drop one that is missing or from another repository, show title and open control — issue card view tests passed, including the GitHub control
- [x] T3 — `cargo fmt`, clippy, core and app tests, locale check — fmt clean, clippy `-D warnings` clean, `cargo test` passed (core 924, app 1335), locales in step

## Checks

- `cargo fmt`
- `cargo clippy --workspace --all-targets --locked -- -D warnings`
- `cargo test`
- `node scripts/check-locales.mjs`
