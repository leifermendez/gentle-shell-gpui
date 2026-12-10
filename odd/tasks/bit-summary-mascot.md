# Bit, the summary mascot, in BBC Shell

Objective: bring Bit (built for Herdr in `bbc-gentle-shell` branch `feat/bit-summary-mascot`, issue leifermendez/gentle-shell#1) to BBC Shell. Branch: `feat/bit-summary-mascot` (from `origin/main` 8cb5058). Delivery: ask-on-risk. Runners: `cargo fmt`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test`, `node scripts/check-locales.mjs`, `node --test crates/app/src/features/bit/`.

## Specs

- **S1** Bit appears in BBC Shell's agent tab, the app the user runs ("yo tengo n app en mi pac corriendo que se llama BBC Sheel"; choice "A": "Bit en BBC Shell. Uso el mismo motor y hago la parte visual en `gentle-shell-gpui`. La versión de Herdr queda como está."). The Herdr version is not changed.
- **S2** Same behavior as the three mockups (`bbc-gentle-shell-wt-bit/design/bit/01-summary.dc.html`, `02-states.dc.html`, `03-provider.dc.html`): a floating draggable 76 px avatar with a state dot; a bubble with three lines (How it's going / Task / Next steps) and a footer with model, latency and cost; five states green, working, waiting, failed, idle (priority waiting > failed > working > idle > green); waiting opens the bubble on its own; a gear opens "Configure Bit" (Auto = cheapest, connected providers with cost and latency, refresh mode, daily cap, Save).
- **S3** System prompt in the spirit of: "eres un mascota o asistento o algo .. tu obejtov es decir como como se llama el issue o pr o feature en la que se esta trabajnado... como va el proces.... un resumen... ten en cuent que tu amo esta muy distraido y necesitab saber rapido el resumen" (reuse `BIT_SYSTEM_PROMPT` from the Herdr engine verbatim).
- **S4** Reuse the connected providers ("Si sale de lo que ya tenemos.. reutilizar esto"); Auto picks the cheapest ("mas barato"); daily cap "2usd (confiugrable)"; PR/CI state from the internal systems (`bbc daily`).
- **S5** Engine = one self-contained bundled extension `crates/app/src/features/bit/gentle-bit.ts` (ported from `bbc-gentle-shell-wt-bit/lib/bit-summary*.ts`, same throttle 30 s, idle 15 min, 300 max tokens, cap gate, coalescing, same settings/usage files `<gentle-pi config home>/bit-summary.json` and `bit-summary-usage.json`, schema `gentle-pi.bit-summary/v1`, defaults auto / 2 / todos, cap 0 < x <= 100).
- **S6** Contract extension -> app: `ctx.ui.setWidget("gentle-bit.state", [<one JSON line>])` whose object is exactly the Herdr `DesktopFeedBit` shape: `{ state, summary{progress,task,next}|null, updatedAt, model{id,name}|null, latencyMs, costUsd, error, capReached, spentTodayUsd, settings{model,dailyCapUsd,refresh}, providers[{id,provider,providerName,model,name,costPer1M,latencyMs,auto}] }`. Published on every change (debounced), never more than once per 250 ms.
- **S7** Contract app -> extension: hidden slash command `/gentle-bit:event <json>` with `{"op":"refresh"}` or `{"op":"settings","model":"auto"|"<provider>/<id>","dailyCapUsd":n,"refresh":"todos"|"todos_and_commands"|"manual"}`. Invalid payloads are ignored with a notify-free no-op. The command never reaches the model and is hidden from the slash menu.
- **S8** UI copy in en.json and es.json (neutral Spanish, tú), design tokens from `shared/ui.rs`, avatar position remembered per tab while the app runs.
- **S9** Docs: `docs/integrations.md` (bit-summary files shared with Gentle Shell) and a short feature note in `docs/`.

## Tasks

| ID | Specs | Route | Status | Commit |
| --- | --- | --- | --- | --- |
| T1 | S3 S4 S5 S6 S7 | delegated (parallel unit A, disjoint surface: `features/bit/gentle-bit.ts` + its node test) | done (39/39) | `feat(bit): add the summary engine as a bundled extension` |
| T2 | S1 S2 S6 S7 S8 | delegated (parallel unit B: gentle-core `bit.rs`, app `features/bit/*.rs`, assets, locales, wiring) | done, visual check pending (user) | `feat(bit): draw the summary mascot over the agent tab` |
| T3 | S9 + seam check | inline (parent) | done | `docs(bit): record the extension contract and its files` |

Route evidence: T1 and T2 are independent units of behavior with disjoint edit surfaces and several hundred lines each, launched together (Writer trigger a).

## Log

- **L1** (2026-12-10) User: "quiero aplicar estoo pero hazme todas las preguntas natee" (3 mockups). Answers: "1: SOlo Herdr 2 Todos los  3 3:A aprate: usar un system promtp algo como ... 5: Si sale de lo que ya tenemos.. reutilizar esto ... 7: mas barato 8: tope mucho mas 2usd (confiugrable) ... 10: esto busca porque ya tenemo sistema internos que hacen 4esto ... 13: crear issue". Herdr version built in `bbc-gentle-shell-wt-bit`.
- **L2** (2026-12-10) User: "ok pero eso lo quiero probar en BBC shell" / "yo tengo n app en mi pac corriendo que se llama BBC Sheel" / "A". BBC Shell = `~/Applications/BBC Shell.app` from this repo; it loads only gentle-ui, gentle-browser, gentle-screen, gentle-canvas, so Bit needs its own bundled extension plus a GPUI view.
- **L4** (13:44) Parent verification while both writers had not reported: extension tests 39/39 (`node --experimental-strip-types --test crates/app/src/features/bit/gentle-bit.test.ts`; the folder form needs Node 24), clippy clean, `cargo test -p gentle-core bit` 13/13, app `bit` 3/3, release build OK. `cargo fmt --check` and `check-locales` fail only in files untouched here (app_update, banner.rs, explorer, settings/app.rs), already failing on origin/main. Pending: user's visual test, docs (T3), commits.
- **L5** (13:46) User: "pero yo en la que tengo abierto quiero tenero todo lso cambios.. cusotm provider 50x... issues, y el bit se puede ?" then "A" (prepare everything; the user quits the app when their agents finish, then the parent swaps `~/Applications/BBC Shell.app` keeping a backup). Branch rebased onto origin/main f502b41 (custom provider #6, issues #2/#9, CI fix #8) with no conflicts. Seam check: `cargo test --workspace --locked` 2649 passed / 0 failed, clippy clean, check-locales OK, extension 39/39; `cargo fmt --check` fails only in app_update/mod.rs, app_update/network.rs, shared/banner.rs (origin/main, untouched; CI does not run fmt). "50x" not found in any branch or doc.
- **L6** (13:58) Installed: `~/Applications/BBC Shell.app` swapped for the bundle (backup in /tmp); new agent tabs load `gentle-bit.ts` (tabs started earlier by the long-running server keep the old extension list). User (14:05): "ok fucniuona ... :) hacer commit de todo + pr y otra cosa un issue la idea en confiracion de lbit poder adjutar o cambiar el promto d comportmaineto". Issues #11 (Bit) and #12 (editable behavior prompt); PR #13 closes #11.
- **L3** Risk noted: once the Herdr Bit merges into Gentle Shell's `gentle-desktop-feed`, a BBC Shell tab would run two engines (shared cap file keeps spend bounded). Revisit at merge time.
