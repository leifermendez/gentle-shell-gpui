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

- **S5** User, verbatim: "quiero este diseño analizar viabilidad" with the mockups `~/Downloads/Tarjeta flotante · solo issue (sin PR)-html.zip`, `~/Downloads/Tarjetas flotantes · contraídas-html.zip`, `~/Downloads/Tarjeta flotante · PR + issue-html.zip`; then chose "A" (add the cards to this plan, phase 1 together with the panel). Phase 1 scope: floating cards over the conversation, beside the existing todo island, following the mockups' layout:
  - Issue-only card: stages Issue → Branch → Fix → PR → Merge, the issue title, the notice "no PR yet; once it is opened with `Closes #N` this card follows the PR", buttons "Create PR now" (asks the agent) and "View issue".
  - PR card: stages Issue → Commits → CI → Review → Merge, the issue link, the branch chip, the CI checks list (name, state, duration), buttons "Open PR", "View CI", "Issue".
  - Collapsed variant: one chip row per card (PR number, CI summary; issue number and state).
  - Tab header chips with the tab's issue and PR numbers.
  - Data: `gh pr view <branch> --json ...` for the tab's branch, refreshed when a turn ends and periodically only while checks are pending.
  - Out of phase 1 (not viable from GitHub data): review-loop rounds/findings and per-criterion "running" state; sidebar counts and issue-body criteria are phase 2.

- **S6** User, verbatim: "mi componente flotante de issue, pr y reporte ... falla / debemos tener un sistema que en la conversaicon en el hilo... o donde se lo mejor .. guarde un array los issues o pr que se estn trabajndo y el compente flotabte debe tener la opcion de cerrarlo como removerlo.." and "la falla esque en muchas conversacion donde ya estoy trabajnd en un issue deberia salir y no sale ... como podemos manejra esto ? detectamos palabras ? usamos un llm ? para ver si estamos trabjando". Decisions (all "A"; "hacerlo de la mjor manera" for the first):
  - S6.1 Storage: the array of issues and pull requests of a conversation, and the ones removed, persist on disk per conversation (keyed by its session file), so they survive restarts and compaction.
  - S6.2 UI: a row of selectable chips, one per issue or pull request, each with `×` to remove it; a click selects it and the card below shows that one; the card header has `×` too.
  - S6.3 Detection: deterministic signals of the conversation itself, no LLM: the user's messages (as today); the agent's `gh issue <verb> N` / `gh pr <verb> N` commands; the `/issues/N` and `/pull/N` links of this repository in `gh issue create` / `gh pr create` output and in the agent's text; a branch created or switched to in this conversation (`git checkout -b`, `git switch [-c]`) that names an issue. Links and `--repo` of another repository do not count; `gh issue list` / `gh pr list` output does not count.
  - S6.4 (assumption, agent's call) A removed issue or pull request stays removed; it comes back only when a later user message names it again.
  - Evidence (2026-12-10): of 15 local pi sessions whose agent ran `gh issue|pr` commands, 10 never had the user name the issue, so they never showed a card.

## Tasks

- [ ] T1 — map Git pane, pane registration, palette/sidebar entry, explain-commit agent-tab flow, gh usage, locales — delegated explorer (Mapping trigger)
- [x] T2 — S1, S2, S4 core: `gentle_core::git::issues` (gh args, `hasIssuesEnabled`, issue JSON parser, gh error classes, branch-name issue numbers, progress signals, agent prompt); repo detection reuses `git::avatar::github_repo` — inline — RED 8 failed / GREEN 8 passed, clippy clean
- [x] T3 — S3 Issues pane UI, entry points, locales (en/es), docs — delegated writer — clippy clean, 1315/1316 app tests (the 1 failure is pre-existing on `main`, fixed by PR #3)
- [x] T4 — S4 in-progress detection and highlight — same writer as T3 — issues tests pass
- [x] T6 — S5 core: `gentle_core::git::pull_request` (gh pr view args, missing-PR detection, PR/review/check parser for CheckRun and StatusContext, check counts, card stages, tab issue) — inline — RED 8 failed / GREEN 79 git tests passed, clippy clean
- [x] T7 — S5 floating issue/PR cards, collapsed chips, tab header chips, refresh policy — inline — core RED 6 missing fns / GREEN 862 core tests; 3 view tests (written after the code, no RED); 1318/1319 app tests (the 1 failure is pre-existing on `main`, fixed by PR #3), clippy clean
- [x] T8 — S5 the card follows the conversation's issue or pull request — inline — core RED (missing `Mention`/`tab_subject`) / GREEN 864; view test RED without the `reset_conversation` reset, GREEN with it; 1321/1322 app tests (pre-existing failure fixed by PR #3), clippy clean
- [x] T9 — S5 a new conversation has no card until it names an issue or PR — inline — view test RED with the branch fallback, GREEN without it; core 864, app 1322/1323 (pre-existing failure fixed by PR #3), clippy clean
- [x] T10 — S6.1, S6.3, S6.4 core: `gentle_core::git::work_subjects` (signals from the transcript, repo filter, the persisted record and its merge) — inline — 15 unit tests written with the code (no RED at this level); a throwaway run over the 15 local sessions with `gh` commands found subjects in all 15 (before: 5); core 879 passed, clippy clean
- [x] T11 — S6.1, S6.2 app: the card keeps the array, chips with `×`, the selected one's card, the record read and written under `<data>/bbc-shell/work-cards/` — inline — view test RED (agent's `gh issue view 303` drew no card) / GREEN; 3 new view tests; app 1325 passed, 1 failed (`platform::desktop_entry::tests::edited_launcher_refuses_install_and_remove_without_touching_icon`, outside this change), clippy clean. Risk: item 4 (the record's async single-writer save loop)
- [ ] T5 — full tests, rebuild and reinstall BBC Shell — inline

## Log

- L1 (2026-12-09) User asked whether a workspace's GitHub repo issues could be listed; then: the verbatim request quoted above.
- L3 (2026-12-09) User: "arranca". Work moved to an isolated worktree `../gentle-shell-gpui-issues` on `feat/github-issues` from `61feac5`, so it does not wait for the brand cleanup; merge after both land. `gh issue list --json` fields verified on `builberbot/builderbot-manager`; `comments` excluded (full bodies).
- L2 Implementation waits for `odd/tasks/bbc-brand-cleanup.md` T2–T6, whose writers own `crates/app/src/**` and the locale files. T1 runs read-only now.

- L4 (2026-12-09) Rebased onto `main` (the identity commit belongs to PR #1) and opened PR #2 (base `main`). No CI checks run on this fork. The Issues pane UI (T3) and the cards (T7) are still open.
- L5 (2026-12-09) User: "neceisto que haga issue y pr". The fork had issues disabled; enabled them to open the tracking issue. T3/T4 committed onto PR #2; the floating cards (rest of T7) stay tracked by the issue.
- L7 (2026-12-09) User: "no veo lo neuvo", then "mira" with the mockups `Tarjeta flotante · solo issue (sin PR)-html.zip` and `Tarjeta flotante · PR + issue-html.zip`. Card realigned to them: docked below the todo island at its edge (400 px), header row `Issue/PR #n · title · badge` that folds the card (replaces the chip row), stage bars with details, issue/branch links, framed CI list, amber no-PR note, equal-width buttons. The tab's issue now also comes from the conversation (`issues::mentioned_issue`, RED 3 errors / GREEN 85 git tests), so restored tabs like "Estado del issue 200" get their card. Issue criteria and the review loop stay phase 2. 4 view tests; 1319/1320 app tests (pre-existing failure fixed by PR #3).
- L6 (2026-12-09) User: "ok puedes darme la nueva version compila que muestra las tarjeta flotante". The mockup zips are no longer in `~/Downloads`, so the card follows S5's written description. The tab chips are the collapsed card; a click unfolds the card below them (absolute in the conversation, left side, so it does not cover the todo island docked right). Data: `gh issue view`, `gh pr view`, `git rev-list --count <base>..HEAD`; read per branch+issue, at turn end, and every 30 s while checks are pending.
- L8 (2026-12-09) User: "tengo un problme la ida es que cunado hagi click en otras conversaciones debria revisar y mirar issue o pr de la conversacion .... porque ahora mantiene el mismo". Cause: `reset_conversation` kept the card state (the issue the tab was opened from, the mention, the read key), and the branch's issue beat the conversation. Now the subject is `issues::Mention` (issue or PR): the latest one the user's messages name (a message's PR wins over its issue), else the opened-from issue, else the branch's; `reset_conversation` clears the card. An issue's PR is its latest closing PR, else the branch's when on the issue's branch; a PR's issue is the first it closes. "Create PR now" off the issue's branch asks for a new branch first.
- L9 (2026-12-10) User: "tengo ahora un problema cunado inicio un nueva conversacion ... deberia SALIR sin issue .. pero ahora mantiene la ventana flotante". Cause: a new tab starts empty, but `tab_subject` fell back to the issue the branch names. The branch no longer picks the subject; it only finds an issue's pull request and commits when the tab is on that issue's branch.
- L10 (2026-12-10) User: S6 (quoted in Specs). The card held one subject (`work.mention`, the latest the user named) and had no remove action; only `Item::User` text was searched, so conversations where the agent ran `gh` or created the branch never showed a card. Decisions recorded as S6.1–S6.4.
- L11 (2026-12-10) Built: the record (subjects in first-seen order, removed with the user-message count at removal, selected) lives in `WorkCard.record`, is read once the conversation has a session file and written by one background writer. A link or `--repo` waits for `git config remote.origin.url` before it counts; plain mentions and commands count at once. Chips show the 5 newest plus the shown one, the rest as "+N more". `pull_request::tab_subject` removed (the record replaces it).
