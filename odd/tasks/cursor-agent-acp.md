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

- [ ] T1 — map `session/`, `PiProcess` call sites, tab lifecycle, capabilities gating, test fakes — delegated explorer (Mapping trigger) — running
- [x] T2 — S1–S5, S7, S10 protocol model `gentle_core::acp` (framing, request builders, `initialize` / `session/new` / `session/update` / `request_permission` parsers, auth-required detection; `acp::agents`: Cursor's commands, install places, sign-in status) — inline — RED (missing module) / GREEN 19 tests in `crates/core/tests/acp.rs`; core 949 passed
- [x] T3 — S1, S4 transport `pi_rpc::acp` (spawn, reader threads, id correlation, refusal of unserved agent requests, shutdown) — inline — RED (missing types) / GREEN 4 tests, 8 repeated runs; live probe `tests/acp_live.rs` (ignored by default) passed against `cursor-agent` 2026.12.10: 57 models, mode set to `plan`; pi-rpc 344 passed; clippy clean. `pi-rpc` now depends on `gentle-core` (`docs/architecture.md` rule 1). Risk: item 5 (a new internal crate dependency) and item 4 (reader threads, request correlation)
- [ ] T4 — S1–S3, S8 ACP tab in the app (route decided after T1)
- [ ] T5 — S4 permission dialog
- [ ] T6 — S5 model and mode pickers
- [ ] T7 — S6 sign-in card
- [ ] T8 — S7 Providers "External agents" section
- [ ] T9 — locales (en/es), `docs/features.md`, `docs/integrations.md`
- [ ] T10 — S9 full suites, clippy, rebuild and reinstall BBC Shell

## Log

- L1 (2026-12-12) User asked whether the Custom provider section could run Cursor Agent like Zed (verbatim in Specs). Answer: no; Custom provider declares an OpenAI-compatible model endpoint, Cursor Agent is an ACP agent server. Options presented: integrated terminal, a Pi bridge, a native ACP client; recommended ACP (L2).
- L2 (2026-12-12) Recommended native ACP over the bridge: the bridge hides Cursor's tool calls, diffs and permissions, and lives outside this repository. Isolated as a separate tab kind so Pi tabs are untouched.
- L3 (2026-12-12) User: "crear un plan para implementar", then the sign-in and Providers questions (S6, S7), then "/delivery-coordinator implementa en mi app BBC Shell . app". Issue #23 created (no duplicate among the fork's 8 issues), claimed (`free` → `claimed-by-you`); no GitHub Project board is linked (gap). Worktree verified by `check-worktree-guard`. Lane: high-risk (process boundary, new backend kind).
- L4 (2026-12-12) `session/set_config_option { sessionId, configId, value }` (no `type`) works with Cursor Agent 2026.12.10. `cursor-agent status --format json` gives `isAuthenticated`. Discovery: PATH, then `~/.local/bin/cursor-agent`, then Zed's newest `external_agents/registry/cursor/v_*/dist-package/cursor-agent`. Quality gate: `bbc extract-diff-scope` covers only TS/JS (0 records for Rust); TypeSafe/EarlyReturn/BigO checked by hand on the Rust diff.
