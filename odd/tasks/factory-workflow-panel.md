# Software Factory workflow in the Run panel

Locator: `odd/tasks/factory-workflow-panel.md`. Branch: `feat/factory-workflow-panel`.
Authorization: local-only exception (A). No GitHub operations, live Factory runs, or edits to user settings.

Issue conversations can show only recent activity before a validated report arrives. Early reports can also omit the lane and hide upcoming phases. Show the route above activity so the user can distinguish recorded work from future steps even while idle.

- [x] F1 — Render the Factory route for issue conversations and partial reports in the existing responsive Run panel. Reuse the core route and existing timeline. Show confirmed progress, distinguish the current/next and blocked states, and mute pending steps. Until the lane is known show common steps plus any evidenced conditional stages. Do not synthesize a run or infer progress from tools. Preserve lane-specific routes, receipts, normal chats, tasks, activity and links. Cover core and UI behavior, localized copy and the relevant guide.

Verification: TDD not enabled (no project/session switch set); regression-first with `cargo test` using synthetic fixtures. Check narrow/wide, split and 80/100/150% layouts. Run `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --locked`, `node scripts/check-locales.mjs`, `git diff --check`. RDD off by default.

Progress: F1 complete. The display projection adds pending phases without changing the report, its focus or receipt polling. The 12 shared phases are the initial route, not a final count. No new strings.

Evidence (Windows): both `factory_issue_panel` headless GPUI cases passed, covering no report, early blocking, PR/no subject and different pane widths at 80/100/150%. The full workspace run included split/zoom tests: 2,719 passed, 8 ignored, 0 failed. Formatting, strict Clippy, locale checks, diff checks and the debug build passed. No live Factory job, GitHub request or screenshot of a real conversation. Local rollback: revert the single panel change with its tests and guide. Next: open the updated debug app for local use.
