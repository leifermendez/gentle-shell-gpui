# GitHub Issues panel

Objective: a native Issues panel for workspaces whose repository is on GitHub, listing its issues and highlighting the ones already being worked on.
Branch: `feat/github-issues` (to branch from `feat/bbc-shell-identity` after the brand cleanup lands). Delivery: ask-on-risk. Test runner: `cargo test -p gentle-shell-gpui` / `cargo test -p gentle-core` (sequential; 8 GB RAM).

## Specs

User request, verbatim:

> exacto quiero
> - detectar si teien repo
> - detectar si tiene issue
> - si tiene issue listarla con buen ui ux
> - si ya se esta trabajnad en un issue que salga resalta

- **S1** "detectar si teien repo": detect whether the workspace folder is a git repository whose main remote (`origin`, else the first) is on GitHub, resolving `owner/repo`. Without one, the panel says so instead of erroring.
- **S2** "detectar si tiene issue": detect whether that repository has issues (issues disabled, or zero open issues, each get a clear empty state).
- **S3** "si tiene issue listarla con buen ui ux": list the issues in a pane that follows the app's existing pane, design-system, and Git-pane patterns. Issues are read through the GitHub CLI (`gh issue list --json ...`) in the workspace folder, so private repositories work with the user's `gh` login. Assumptions: open issues by default with filters (open / closed / assigned to me) and text search; each row shows number, title, labels, assignee avatar or initials, and age; loading and error states (for example `gh` missing or not logged in) say what to do; clicking an issue opens an agent tab with the issue as context, reusing the existing "open an agent tab that explains it" commit flow.
- **S4** "si ya se esta trabajnad en un issue que salga resalta": highlight issues already being worked on. Assumption, pending user confirmation: an issue counts as in progress when any of these holds: a local branch name contains its number (for example `feat/123-...`, `issue-123`); an open pull request references it (`closedByPullRequestsReferences`); or an agent tab in this workspace was opened from it. The highlight says which signal applies.

## Tasks

- [ ] T1 — map Git pane, pane registration, palette/sidebar entry, explain-commit agent-tab flow, gh usage, locales — delegated explorer (Mapping trigger)
- [x] T2 — S1, S2, S4 core: `gentle_core::git::issues` (gh args, `hasIssuesEnabled`, issue JSON parser, gh error classes, branch-name issue numbers, progress signals, agent prompt); repo detection reuses `git::avatar::github_repo` — inline — RED 8 failed / GREEN 8 passed, clippy clean
- [ ] T3 — S3 Issues pane UI, entry points, locales (en/es), docs — route decided after T1
- [ ] T4 — S4 in-progress detection and highlight — route decided after T1
- [ ] T5 — full tests, rebuild and reinstall BBC Shell — inline

## Log

- L1 (2026-12-09) User asked whether a workspace's GitHub repo issues could be listed; then: the verbatim request quoted above.
- L3 (2026-12-09) User: "arranca". Work moved to an isolated worktree `../gentle-shell-gpui-issues` on `feat/github-issues` from `61feac5`, so it does not wait for the brand cleanup; merge after both land. `gh issue list --json` fields verified on `builberbot/builderbot-manager`; `comments` excluded (full bodies).
- L2 Implementation waits for `odd/tasks/bbc-brand-cleanup.md` T2–T6, whose writers own `crates/app/src/**` and the locale files. T1 runs read-only now.
