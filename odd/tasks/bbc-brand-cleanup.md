# BBC Shell visible brand cleanup

Objective: remove the visible "Gentle" branding from the BBC Shell fork while keeping the `gentle-pi` engine contract intact.
Branch: `feat/bbc-shell-identity` (base `61feac5`). Delivery: ask-on-risk. Test runner: `cargo test -p gentle-shell-gpui` / `cargo test -p gentle-core` (run sequentially; the machine has 8 GB RAM).

## Specs

- **S1** User request, verbatim: "como hago para remover todo todo lo que dice Gentle no quiero problem de marca ...". Chosen scope (option A, verbatim): "Marca visible: cambio los textos de la interfaz a "BBC Shell" o a nombres neutros, reemplazo el banner de la rosa y pongo en About "Basado en gentle-shell (MIT)". El motor `gentle-pi` queda igual."
- **S2** Replacement rules (assumptions derived from S1 and the upstream TRADEMARKS.md, which allows "truthful, nominative references" and requires forks to "use distinct primary names and branding"):
  - Prose naming the app ("Gentle Shell" app, "Gentle Shell GPUI", "Gentle Desktop" window/channel, "Gentle Tower", "Gentleman", "Gentle AI" as a product name in prose) becomes "BBC Shell" or a neutral name ("the agent engine"/"el motor del agente", "the desktop channel"/"el canal de escritorio", "Tower").
  - Literal things a user types or the code depends on stay unchanged: commands and packages (`gentle-shell`, `gentle-pi`, `gentle-ai`, `npm i -g gentle-pi`), slash commands (`/gentle:*`), env vars (`GENTLE_*`), file names and paths, crate names, identifiers, locale keys, protocol strings.
  - Locale files: change values only, never keys; English and Spanish stay in parity; Spanish in neutral professional register.
  - The MIT copyright notice is never removed. About shows "Based on gentle-shell (MIT)" / "Basado en gentle-shell (MIT)".
- **S3** Theme names "Gentleman-Cute", "Gentleman-Sexy", "Gentle" get neutral display names; the old names keep resolving (alias) so existing `settings.json` `theme` values still load. If the engine also receives the theme name, the engine-facing name stays as it was.
- **S4** Startup banner (`crates/app/src/shared/banner.rs`): replace the braille rose and the pixel "Gentle Shell" wordmark with the BuilderBot symbol and a "BBC Shell" wordmark, keeping the existing render and animation mechanics.
- **S5** README and `docs/`: product prose rebranded to BBC Shell with one attribution line ("BBC Shell is based on gentle-shell (MIT) and is not affiliated with or endorsed by the gentle-shell project"); install/engine commands unchanged.
- **S6** Tab error "This Gentle Shell does not provide Gentle Desktop. Update gentle-pi, then reload the tab." fixed in the user's environment: `~/.pi/agent/settings.json` declared `npm:gentle-pi@4.1.0`, which shadowed the 5.2.1 launcher's own extensions.

## Tasks

- [x] T0 — prior identity work (name, bundle id, data dir, updater, icon) — inline — `61feac5`
- [x] T1 — S6 remove `npm:gentle-pi@4.1.0` (backup `settings.json.bak-20261209-gentle-pi-410`) — inline — no repo commit; verified `get_commands` lists `gentle:desktop`
- [ ] T2 — S1, S2 locale values `crates/core/locales/{en,es}.json` — delegated (parallel units)
- [ ] T3 — S1, S2, S3 visible literals in Rust sources and `crates/server/web` — delegated (parallel units)
- [ ] T4 — S4 banner — delegated (parallel units)
- [ ] T5 — S5 README and docs — delegated (parallel units)
- [ ] T6 — seam check: full tests, fix locale-text pins, rebuild and reinstall BBC Shell — inline

Route evidence: T2–T5 are independent units with disjoint edit surfaces, each several hundred changed lines, launched together (Writer trigger: parallelism). T3 Risk: item 3 (theme names persisted in user settings).

## Log

- L1 (2026-12-09) User: "como hago para remover todo todo lo que dice Gentle no quiero problem de marca ..." then chose "A".
- L2 Measured ~5,700 "gentle" mentions in 469 files; 234 English locale values, ~230 Rust literal lines, README 57, docs ~600. Most are engine identifiers that must stay.
- L3 T1 done: launcher comment says `npm:gentle-pi` "must never survive setup"; after removal `get_commands` lists `gentle:desktop`. Open tabs need a reload.
