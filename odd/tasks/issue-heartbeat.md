# Project issue heartbeat

Locator: `odd/tasks/issue-heartbeat.md`. Branch: `feat/issue-heartbeat`.
Authorization: local-only exception (A); no publication, account access or live AI calls during development.

The Issues pane stops at 100 items and cannot advise which issues are independent. Extend it with paginated browsing and opt-in AI suggestions, using the configured Gentle Shell model. Review and launch are separate: never dispatch work on a timer. Keep existing manual browsing usable.

- [x] H1 — Build and test the core recommendation policy. Bound model input, exclude unavailable issues, account for active issue threads, and validate unique suggested numbers and reasons against the submitted candidates. Default capacity five. Reject invalid output; no synthetic fallback.
- [x] H2 — Connect Issues → Recommended, pagination, persisted settings, a cancellable fixed heartbeat (default 120 seconds), read-only analysis on changed inputs and explicit new-agent launch. Respect current project, active capacity, stale results and errors. Check English/Spanish, responsive layouts and isolated fixtures.
- [x] H3 — User requested local integration of [issue #27](https://github.com/leifermendez/gentle-shell-gpui/issues/27) and [PR #28](https://github.com/leifermendez/gentle-shell-gpui/pull/28) with H2. Include main 6ae7e51a and the chevron patch from 366880e4 without replacing local Factory changes. Run the fold test, workspace checks, build and open the combined debug app with the normal profile. No remote mutation.

Constraints: no new provider, no live GitHub mutations, no user profile changes for tests. Use existing UI and launch patterns. Keep unrelated concurrent work separate. Each unit can be reverted with its tests; revert H2 before H1.

Verification: no TDD switch found in project/session configuration; use focused failing acceptance tests first per regression-testing, then `cargo test -p gentle-core issue_heartbeat`, `cargo test -p gentle-shell-gpui` as applicable. Before committing: `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test`, `node scripts/check-locales.mjs`. Run Cargo sequentially. Native review off (default).

H1: `cargo test -p gentle-core issue_heartbeat --offline` 32 passed; initial scaffold failures were not behavioral evidence. Fixed Clippy redundant closure, applied rustfmt, then `cargo fmt --check`, workspace Clippy, `cargo test --locked` and locales passed on 3af37934 + H1. On Windows an in-use server prevented replacing main binaries; reused intermediates with a separate worktree target. Unit includes policy and its acceptance tests together.

H2 acceptance update: the user reproduced a recognized repository with `expected value at line 1 column 1` in the existing list. Verify both manual browsing and heartbeat for non-JSON CLI output with offline fixtures. Do not attribute the cause to a particular prefix without evidence.

H2: H1 commit 0825e90e. AI suggestions opt-in per pane, settings persisted, open issue reads independent of browsing. The initial UTF-16 cap test failed when even one candidate would not fit. Fixed by skipping analysis in that case. `cargo fmt --check`, workspace Clippy with warnings denied, `cargo test --locked -q`, locales (4127 keys), and combined app/server build passed. Independent code check covered wrapping, timer, cap and launch. API recovery verified with simulated responses; live model, user account and visual zoom/split matrix not exercised.

H3: H2 commit 30e81ae6, combined card 97342413, merged locally as 28f7ebf1. Verified identical trees, focused fold test passed, no push. The combined worktree debug app was launched without arguments after a normal exit; Windows reported one responding window at the new path.

Progress: delivered. To try it, open Issues from the command palette and select AI suggestions.
