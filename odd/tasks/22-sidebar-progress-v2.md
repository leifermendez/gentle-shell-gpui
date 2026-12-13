# Sidebar per-thread progress v2 in BBC Shell (leifermendez/gentle-shell-gpui#22)

Objective: the BBC Shell sidebar answers "what needs me now?" first and "how much is left?" second, one progress bar per thread. Branch `feat/22-sidebar-progress-v2` from `origin/main@57b47804`. Delivery: `ask-on-risk` (forecast ~1,300-1,600 lines: chained PRs when publishing). Runner: `cargo test -p gentle-core <name>` / `cargo test -p gentle-shell-gpui <name>` (one at a time, 8 GB RAM); full: `cargo fmt`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, `node scripts/check-locales.mjs`.

## Specs

Design source: "Barra lateral · progreso v2 (mejorada)" (`SidebarProgresoV2.dc.html`), quoted verbatim; rendered in #22.

- **S1 Needs-you inbox** — "Arriba de todo, sin importar el workspace: lo bloqueado y lo que espera tu respuesta, con la razón y un botón directo." Every session that waits for the person or is blocked appears in one inbox above all workspaces, with its reason and a direct action button; the inbox hides when nothing waits.
- **S2 The icon is the state** — "El robot se repite en todas las filas y no dice nada. Ahora el icono muestra si avanza, espera, falló o terminó." Legend: "En curso", "Te espera", "Bloqueada", "Terminada", "Sin plan".
- **S3 Three-line card** — "Título y tiempo; después qué sigue o por qué está trabado; abajo la barra con hechos / total. Se lee sin abrir el thread." A thread without a todo list shows "Sin lista de pasos" and no bar.
- **S4 Next step** — "La segunda línea dice qué viene («Siguiente: abrir PR a main») o la razón del bloqueo. El thread activo suma las 7 etapas en puntos."
- **S5 Finished folded** — "Los threads listos se juntan en «2 terminados». La lista muestra solo lo que todavía pide atención."
- **S6 Filters and summary** — "Pestañas Todos / En curso / Te esperan / Listos, y en cada workspace un punto por estado con su número."
- **S7 How long it has waited** — "Cada thread muestra el tiempo desde su último cambio. Si espera o está bloqueado, el tiempo va en ámbar o rojo y cuenta desde que se trabó; en curso, en gris, desde el último avance."
- **S8 Sorted by wait** — "En la bandeja va primero lo que más tiempo lleva trabado. Pasados 30 min, el número se pone en negrita para que no se pierda."
- **S9 Decisions (L2)** — UI copy in English (mapping: Needs you, In progress, Waiting on you, Blocked, Done, No plan, "Next: …", "No step list", "N done"; tabs All / In progress / Waiting / Done). Threads nested under each workspace as in the design (each tab row of a workspace becomes a thread card). Stage dots come from the 8 `ODD_PHASES` (`crates/core/src/gentle_state.rs`), not 7.
- **S10 Data mapping (assumptions, from the code map L3)** — Waiting on you: the pane has an open dialog (`needs_you`), reason = the dialog title. Blocked: the todo list has a blocked task (`Progress.blocked > 0`) or the tab failed; reason = that task's note, else its title. Done: a todo list with every task done and nothing running. In progress: running, or an unfinished list. No plan: no todo list and not running. Next step = `todo_view::current` title. Stuck since = the moment `needs_you` or blocked turned on (new, kept on the pane in memory); otherwise the tab's last activity (`TabStamps.active`). Unbuilt or detached tabs have no live pane: No plan, no time.
- **Out of scope (verified)** — scheduled/daily threads: no such concept. No change to `workspaces.json` (filter and folds are not persisted), to the title-bar chip, or to `palette::Activity`.

## Tasks

| ID | Specs | Route | Status | Evidence |
|---|---|---|---|---|
| T1 | S2 S3 S5 S6 S7 S8 S10 | delegated (context backstop) | done (45bd7f52) | `crates/core/src/sidebar_progress.rs`: RED (missing module) → GREEN 10/10; clippy and fmt clean |
| T2 | S3 S4 S7 S10 | inline (writer launches interrupted) | done (c5c3111e, with T3) | `Session::dialog_title`/`phase`, `TodoBrief.tasks`, `PaneThread` on `Pane`, `TabEntry.thread`/`last_active`; core `stuck_since` RED → GREEN |
| T3 | S2 S3 S4 S6 S7 S9 | inline | done (c5c3111e, with T2) | `sidebars/thread.rs` card pieces, `tab_row` as a card for agent tabs, workspace state dots, 11 locale keys; core `ODD_PHASES`/`stage` RED → GREEN |
| T4 | S1 S5 S6 S8 S9 | inline | done (a6b505f6) | `needs_you` and `filter_threads` RED (unresolved) → GREEN; inbox, All/In progress/Waiting/Done tabs with counts, "N done" fold per workspace, compact rail state icon, 8 locale keys; `workspace::` 264/264 |

Route evidence: one dependent chain (T2-T4 build on T1); the parent session passed the long-session backstop, so each unit goes to one bounded writer in turn.

## Log

- L1 (2026-12-12, user): "issue /delivery-coordinator" with the design export; "/delivery-coordinator"; "A" (full design, English UI, threads nested under each workspace, 8 ODD stage dots); "A" (push + PR).
- L2 (2026-12-12, user): "recuerda este cambio es para BBC shell .app"; then "A": move the issue to gentle-shell-gpui, close leifermendez/gentle-shell#8 unmerged, implement in BBC Shell from a new worktree. Done: issue transferred to #22 and rewritten for the gpui surfaces; PR #8 closed with a pointer.
- L3: code map — sidebar in `crates/app/src/features/workspace/sidebars/` (`mod.rs` TabEntry/SpaceEntry, `accordion.rs`, `parts.rs`, `compact.rs`); data: `Pane { running, needs_you, todo }` (`workspace/mod.rs`), dialogs (`UiMethod` title), `todo_view::{Progress, current}`, ODD phase (`gentle_state.rs`), `TabStamps` (`core/src/workspaces.rs`). Gaps: stuck-since, session-level blocked/done, next step and phase not in `TodoBrief`/`Chrome`.
- L4: claim — check `claimed-by-you`; verify `unrecorded-claim` (CL8): no `status:in-progress` label, the workflow never creates labels → claim gap.
- L5: T1 — the delegated writer stalled before running its checks; the parent ran them (10/10 tests, `cargo fmt -p gentle-core` no stray files, `cargo clippy -p gentle-core --all-targets -- -D warnings` clean) and committed. Precedence recorded in code and tests: an open dialog (Waiting) beats a block, which beats a finished list (Done), then running/unfinished (InProgress), else NoPlan. Threads without a plan appear only under All.
- L6: T2 and T3 share one commit: T2's new `TabEntry` fields are only read by T3's card, and clippy runs with `-D warnings`. Unbuilt tabs carry no thread facts and no time (S10). An agent tab that needs the person without a titled dialog still reads as Waiting, with no reason line. The card's bar replaces the tab's todo ring. App-side card tests were written together with the code (no separate RED: each test build costs ~10 min on 8 GB); core RED was observed for `stuck_since` and `stage`.
- L7: T4 — the thread tabs reuse the core `fold`: a tab that is no thread counts as No plan, so it lists only under All. Filter and unfolded workspaces live in memory (`ThreadView`), never in `workspaces.json`. Inbox rows open their tab through `open_sidebar_tab` (switching workspace when needed); Reply for Waiting, Open for Blocked; the clock turns bold past `OVERDUE_MS`. Checks: `sidebars::thread` + `session::tests` 9/9, `workspace::` 264/264, clippy `-D warnings` clean, `check-locales` in step. Risk: none (UI-only; no persisted format, no shared contract changed; the tab row keeps its selectors and behavior, covered by the workspace suite).
- L8 (2026-12-13, user): "hace ocmmit + pr". Delivery: one PR on request (single-pr; ~1,780 lines, reviewed commit by commit). Rebased onto origin/main@26ce53f3 (#24, #25), no conflicts; hashes above are post-rebase. Gates: `check-locales` in step, rustfmt clean on changed files (base drift in `badge.rs`/`logo.rs` untouched), `cargo clippy --workspace --all-targets --locked -- -D warnings` clean, `cargo test --workspace --locked` green except 2 app tests flaky under parallel load (pass alone; `cargo test -p gentle-shell-gpui --locked` rerun 1510/1510). Claim closed: `status:in-progress` added to #22 (label now exists). PR: leifermendez/gentle-shell-gpui#26.
