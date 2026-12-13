# Cursor Agent tabs over ACP

Objective: a new kind of agent tab that runs Cursor Agent through the Agent Client Protocol (`cursor-agent acp`, JSON-RPC 2.0 over stdio), the way Zed does, without changing Pi tabs. Canonical issue: leifermendez/gentle-shell-gpui#23.
Branch: `feat/23-cursor-agent-acp` from `57b4780` (worktree `../gentle-shell-gpui-acp`). Delivery: ask-on-risk. Test runner: `cargo test -p gentle-core` / `cargo test -p pi-rpc` / `cargo test -p gentle-shell-gpui` (sequential).

## Specs

User requests, verbatim:

> cd /Users/leifermendez/Project/gentle-shell-gpui ... existe forma de en las seccion de Custom PRovider ... poder usar el Cursor Agent de la misma forma como usamos cursor angent dentro de ZED ?

> ok como seguimis visualmente aparece iniciar sesion o algo ?

> .... no veo que aparece (screenshot of the Providers screen)

> /delivery-coordinator  implementa en mi app BBC Shell . app

- **S1** New Cursor Agent tab: from the new-tab entry points the user opens a "Cursor Agent" tab rooted at the workspace folder. The app spawns `cursor-agent acp`, sends `initialize` and `session/new { cwd, mcpServers: [] }`, and shows the composer.
- **S2** Streaming conversation: `session/prompt` sends the prompt; `agent_message_chunk` / `agent_thought_chunk` stream into the transcript; the turn ends on `stopReason`; Stop sends `session/cancel`.
- **S3** Tool calls as cards: `tool_call` / `tool_call_update` show title, kind, status and content (text, diffs).
- **S4** Permissions: `session/request_permission` shows the agent's options; the answer is `{"outcome": {"outcome": "selected", "optionId": …}}`, or `cancelled` when dismissed.
- **S5** Model and mode pickers from the `configOptions` (`mode`, `model`) `session/new` returns, switched with `session/set_config_option { sessionId, configId, value }` (`session/set_model` was removed from ACP).
- **S6** Sign-in ("ok como seguimis visualmente aparece iniciar sesion o algo ?"): signed in, no sign-in screen; not signed in, the tab shows a "Sign in to Cursor" card whose button runs `cursor-agent login` in the integrated terminal, then retries.
- **S7** Providers screen (".... no veo que aparece"): a new "External agents" section at the end lists Cursor with `signed in` or a Sign in button. Cursor's credentials are its own and never go to `auth.json`.
- **S8** Pi-only features (fork, review, todo board, plan usage, Bit) do not show in an ACP tab.
- **S9** No regression: Pi tabs keep working; the existing suites pass.
- **S10** Without `cursor-agent` installed, the tab says how to install it.

Evidence (2026-12-12): `cursor-agent acp` (Zed registry build 2026.12.10) answers `initialize` with `authMethods: [{id: "cursor_login"}]`, `loadSession: true`, `sessionCapabilities.list`; `session/new` returns `sessionId`, `modes` (`agent`, `plan`, `ask`), `models` and `configOptions` (`mode`, `model`). It needed no `authenticate` call while the CLI was signed in.

Decisions:
- Transport is hand-written over `serde_json` and threads, like `PiProcess`; no `agent-client-protocol` crate (its SDK pulls an async runtime). No new dependency.
- The client advertises no `fs` or `terminal` capability: Cursor Agent uses its own tools, and the app only shows their reports.
- Assumption: ACP's `AUTH_REQUIRED` error is code `-32000`.

## Tasks

- [x] T1 — map — the delegated explorer never returned; mapped inline with bounded lookups instead (`shared/pane.rs` `PaneKind`/`PaneFactories`, `workspace/panes.rs`, the Issues pane as the template, `open_setup_terminal`). Route: a separate pane kind with its own view, so no `session/` code changes (S9)
- [x] T2 — S1–S5, S7, S10 protocol model `gentle_core::acp` (framing, request builders, `initialize` / `session/new` / `session/update` / `request_permission` parsers, auth-required detection; `acp::agents`: Cursor's commands, install places, sign-in status) — inline — RED (missing module) / GREEN 19 tests in `crates/core/tests/acp.rs`; core 949 passed
- [x] T3 — S1, S4 transport `pi_rpc::acp` (spawn, reader threads, id correlation, refusal of unserved agent requests, shutdown) — inline — RED (missing types) / GREEN 4 tests, 8 repeated runs; live probe `tests/acp_live.rs` (ignored by default) passed against `cursor-agent` 2026.12.10: 57 models, mode set to `plan`; pi-rpc 344 passed; clippy clean. `pi-rpc` now depends on `gentle-core` (`docs/architecture.md` rule 1). Risk: item 5 (a new internal crate dependency) and item 4 (reader threads, request correlation)
- [x] T4 — S1–S3, S8 ACP tab: `gentle_core::acp::conversation` (transcript fold), `features/acp/` (`AcpView`, `start.rs`, `render.rs`), `PaneKind::ExternalAgent` + factory, **+** menu and ⌘K entry — inline — RED (missing module) / GREEN 8 tests `crates/core/tests/acp_conversation.rs`; view test `a_turn_streams_asks_permission_and_ends` against a stand-in agent
- [x] T5 — S4 permission card (agent's options, Dismiss = cancelled) — inline — covered by the view test (answer `selected`/`allow` reaches the agent) and core `a_permission_waits_for_one_answer_and_a_cancel_drops_it`
- [x] T6 — S5 mode/model dropdowns from `configOptions`, `session/set_config_option` — inline — view test asserts `configId: mode` sent; core `options_follow_the_agent_and_a_choice_shows_at_once`
- [x] T7 — S6, S10 sign-in card (`RunInTerminal` → `open_setup_terminal`, `login_command` quoting) and not-installed card — inline — view test `signing_in_types_the_agents_login_in_a_terminal`; pi-rpc `locate_in`/`serve`/`signed_in` tests (RED missing fns / GREEN 7); core `login_command` test
- [x] T8 — S7 Providers "External agents" section (`features/providers/external.rs`, local backend only, nothing written to `auth.json`) — inline — unit test `an_agent_shows_signed_in_or_a_sign_in_button_for_its_own_program`
- [x] T9 — locales en/es (`acp.*`, `providers.external.*`, pane kind, menu, palette), `docs/features.md`, `docs/integrations.md` (map row + ACP section), `docs/architecture.md` module map — inline — structural readback
- [x] T10 — S9 full suites (core 958, pi-rpc 343 + 1 ignored, app 1495 / 3 ignored), clippy 0 warnings; `dist` build + `packaging/macos/bundle.sh aarch64-apple-darwin 0.1.36` (server binary reused from the installed 0.1.36: unchanged by this feature), installed to `~/Applications/BBC Shell.app` (old bundle kept as a backup under `/tmp`), `codesign --verify --deep` passed. GUI not opened: another running BBC Shell (a dev build from another worktree) takes the launch (single instance, `platform/instance.rs`)

## Log

- L1 (2026-12-12) User asked whether the Custom provider section could run Cursor Agent like Zed (verbatim in Specs). Answer: no; Custom provider declares an OpenAI-compatible model endpoint, Cursor Agent is an ACP agent server. Options presented: integrated terminal, a Pi bridge, a native ACP client; recommended ACP (L2).
- L2 (2026-12-12) Recommended native ACP over the bridge: the bridge hides Cursor's tool calls, diffs and permissions, and lives outside this repository. Isolated as a separate tab kind so Pi tabs are untouched.
- L3 (2026-12-12) User: "crear un plan para implementar", then the sign-in and Providers questions (S6, S7), then "/delivery-coordinator implementa en mi app BBC Shell . app". Issue #23 created (no duplicate among the fork's 8 issues), claimed (`free` → `claimed-by-you`); no GitHub Project board is linked (gap). Worktree verified by `check-worktree-guard`. Lane: high-risk (process boundary, new backend kind).
- L4 (2026-12-12) `session/set_config_option { sessionId, configId, value }` (no `type`) works with Cursor Agent 2026.12.10. `cursor-agent status --format json` gives `isAuthenticated`. Discovery: PATH, then `~/.local/bin/cursor-agent`, then Zed's newest `external_agents/registry/cursor/v_*/dist-package/cursor-agent`. Quality gate: `bbc extract-diff-scope` covers only TS/JS (0 records for Rust); TypeSafe/EarlyReturn/BigO checked by hand on the Rust diff.
- L5 (2026-12-12) User: "conitnue". T1's explorer had not returned; mapped inline. T4–T9 implemented inline (no Writer trigger: one dependent chain). Suites: core 958 passed (926 lib + 20 + 8 + 4), pi-rpc 343 passed + 1 ignored live probe, app 1495 passed / 3 ignored; clippy clean. `cargo fmt --all` touched six unrelated files with pre-existing drift; restored to HEAD. Risk: item 6 partly (rendering has no visual test; behavior covered by view tests) and item 4 (UI-thread event pump from reader threads, covered by the stand-in agent test).
- L6 (2026-12-12) T10: bundle installed; GUI smoke check pending until the other running instance is closed. Next: push + PR (user decision), review-loop, risk-scout residual_risk, workflow-auditor.
- L7 (2026-12-12) User: "A" (push + PR + review loop, risk, audit). PR #24 opened (validate-pr-artifact: gaps, 0 violations); PR link commented on #23. Review loop round 1 on afde8b1e: 3/5, three confirmed findings, all valid: F1 a second permission request overwrote the first, whose id was never answered (now a queue; Stop cancels all); F2 `restart` kept `_config`, so an old session's reply could reach the new one (now dropped); F3 a start failure read stderr without waiting for its reader thread (now waits until the channel closes, up to 500 ms). F1 RED observed (compile: queue API missing); F3's test passes before and after (the race did not reproduce locally; the transport's own test documents it); F2 has no test (dropped task, checked by reading). Suites: core 20 + 9, app 1531 passed; clippy clean. Risk: item 4 (async ordering of permission answers and stderr reader).
- L8 (2026-12-12) Review loop round 2 on 00ee2bb1: 3/5, round-1 threads resolved, six findings. Fixed: F1 Restart was disabled while starting, so a hung start could not be retried (now enabled; no start timeout added, since a first run can be slow and Restart is the way out); F3 stderr lines arriving after the exit did not repaint the exit card; F4 `used * 100` could overflow on agent-supplied usage (now u128, capped at 100); F5 diff counts compared line sets and missed repeated lines (now counted as a multiset; still recomputed per frame); F6 a refused option change stayed shown (now restored). Disputed: F2 "Exited does not end the running turn": the stdout reader clears `pending` before sending `Exited` (`pi-rpc/src/acp.rs`), so the turn gets `Closed`, `fail()` and `Phase::Idle`. RED observed for F4, F5, F6 (behavioral); F1 and F3 change rendering only. Suites: app 1534 passed; clippy clean.
- L9 (2026-12-12) Review loop round 3 on ec0e9613: 3/5, five round-2 threads resolved, budget used (3 rounds; not raised). Six open findings, all valid; fixed and pushed without a fourth round (question-gate routed the decision to review-loop; PR authorization covers in-scope fixes): F1 the stderr wait checked its deadline only when idle, so a flooding agent never returned (now checked every pass, last 6 lines kept); F2 an expired session mid-use was replaced by the exit card (the incoming loop is now dropped with the process); F3 a second option change dropped the first one's reply handling (one pending reply per option); F4 the Providers sign-in test now expects the Windows form on Windows; F5 terminal entries (an id only) are no longer shown as text. Left: per-frame diff counting (O(diff) hashing per render; markdown rendering of the same entries costs more). RED observed for F2 and F3; F1 test GREEN only (the old loop never returns). Suites: app 1537 passed; clippy clean.
- L10 (2026-12-12) Residual risk recorded (risk-scout: yellow, no blocker; public reports: stale sign-in returned as answer text, Edit tool hang on large files, credential wipe via `authenticate` avoided by design). Workflow audit: gaps only (G1 review without a score on the final head). CI: Windows failed to compile the Unix-only test helpers under `-D warnings` (Linux and macOS green); the tab's test module and pi-rpc's Unix-only helpers are now gated on `unix`.
