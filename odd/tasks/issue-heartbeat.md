# Project issue heartbeat

Locator: `odd/tasks/issue-heartbeat.md`. Branch: `feat/issue-heartbeat`.
Authorization: local-only exception (A); no publication, account access or live AI calls during development.

The Issues pane stops at 100 items and cannot advise which issues are independent. Extend it with paginated browsing and opt-in AI suggestions, using the configured Gentle Shell model. Review and launch are separate: never dispatch work on a timer. Keep existing manual browsing usable.

- [x] H1 — Build and test the core recommendation policy. Bound model input, exclude unavailable issues, account for active issue threads, and validate unique suggested numbers and reasons against the submitted candidates. Default capacity five. Reject invalid output; no synthetic fallback.
- [ ] H2 — Connect Issues → Recommended, pagination, persisted settings, a cancellable fixed heartbeat (default 120 seconds), read-only analysis on changed inputs and explicit new-agent launch. Respect current project, active capacity, stale results and errors. Check English/Spanish, responsive layouts and isolated fixtures.

Constraints: no new provider, no live GitHub mutations, no user profile changes for tests. Use existing UI and launch patterns. Keep unrelated concurrent work separate. Each unit can be reverted with its tests; revert H2 before H1.

Verification: no TDD switch found in project/session configuration; use focused failing acceptance tests first per regression-testing, then `cargo test -p gentle-core issue_heartbeat`, `cargo test -p gentle-shell-gpui` as applicable. Before committing: `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test`, `node scripts/check-locales.mjs`. Run Cargo sequentially. Native review off (default).

H1: `cargo test -p gentle-core issue_heartbeat --offline` 32 passed; initial scaffold failures were not behavioral evidence. Fixed Clippy redundant closure, applied rustfmt, then `cargo fmt --check`, workspace Clippy, `cargo test --locked` and locales passed on 3af37934 + H1. On Windows an in-use server prevented replacing main binaries; reused intermediates with a separate worktree target. Unit includes policy and its acceptance tests together.

Progress: next H2.
