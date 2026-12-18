# What each file is for

Run `python scripts/file-map.py` from the repository root. Open `target/file-map.md` and search for a path or feature. Each line links to the file and gives its purpose. Use `--untracked` to include new, non-ignored work before staging. The index is local, not bundled with the app. It needs only Git and Python 3.10+.

Keep the explanation with the code: start Rust files with `//!` and other source files with a short comment about why they exist. For files that cannot carry comments, upstream files and other exceptions, use the table below. The first matching rule wins; `*` matches within one directory. The generator reports missing purposes and exits unsuccessfully if any are missing. See [architecture](architecture.md) for dependencies between features.

## What to keep

Four static passes covered the working tree: file inventory and byte-for-byte duplicates, purpose comments, module and resource references, then potential allocations (copies, whole-file reads, queues, caches, timers and limits). A targeted review checked the findings below. This was not a runtime trace or a line-by-line review of every platform.

| Finding | Decision |
| --- | --- |
| 618 Rust files at review time | All had a path to a source, test, build or vendored entry point. Keep them. This includes conditional modules; a declaration does not prove runtime use. |
| `docs/.DS_Store` | Finder metadata, not an app input. Removal candidate for repository hygiene, not a RAM saving. |
| `crates/app/assets/bit/bit-{bolt,eye,gear,progress,refresh,task,tip,tip-down}.svg` | Registered in [assets.rs](../crates/app/src/shared/assets.rs), but no direct SVG path found in [Bit's view](../crates/app/src/features/bit/view.rs). Button IDs are not image paths. Check dynamic loading and every mascot state before retiring any of these. |
| `icon.svg` and `icon-512.png` in `crates/server/web/` and `packaging/icons/` | Identical pairs with different consumers. Keep both while the phone client and desktop packaging use their own directories. |
| Tests, licenses, workflows, examples and platform files | Not all are referenced by the desktop binary. Check test discovery, distribution and legal requirements separately. |

## Memory findings

- [Custom providers](../crates/core/src/custom_provider.rs): borrow model entries and index saved declarations once. A Windows debug run with 2,000 IDs, 2,048 bytes of description per ID and matching saved declarations peaked at 5,294,308 bytes vs. 10,307,198 before. This measures extra live Rust heap requests during parsing and merging, excluding the prepared inputs. It is not process RAM or a guarantee for other catalogs.
- [Session summaries](../crates/app/src/features/sessions/summary.rs): enforce the 16 MiB input budget inside the read, even for one long line. A partial record is skipped, while a complete record ending exactly at the limit is retained. The budget is not a heap cap.
- [Usage](../crates/app/src/features/usage/stats.rs): share immutable session records between the file cache and the screen. Refreshing a changed file replaces its record without mutating an open snapshot.
- Next measurements: retained bytes of large first messages in the 8,192-entry summary cache and event backlog when a [terminal](../crates/app/src/features/terminal/mod.rs) produces output faster than the UI consumes it. Counts alone do not establish leaks. Profile with [isolated data](development.md#isolated-testing), measuring the UI, server and agent processes separately.

## Purposes outside source headers

| Repository path | Why it exists |
| --- | --- |
| `.cursor/rules/*.mdc` | Local editor instructions for working in this checkout. |
| `.github/CODEOWNERS` | Route sensitive changes to required reviewers. |
| `.github/ISSUE_TEMPLATE/bug_report.yml` | Collect reproduction steps and environment details. |
| `.github/ISSUE_TEMPLATE/feature_request.yml` | Capture a requested behavior and the problem it solves. |
| `.github/dependabot.yml` | Schedule dependency and pinned action updates. |
| `.github/pull_request_template.md` | Prompt authors for review context and verification. |
| `.github/solvers.txt` | Authoritative list of users allowed to merge with /solve. |
| `.github/workflows/cache-warm.yml` | Prepare dependency caches for release builds. |
| `.github/workflows/ci.yml` | Test and lint changes on supported platforms. |
| `.github/workflows/comment-guard.yml` | Moderate malicious download instructions on GitHub. |
| `.github/workflows/issue-claims.yml` | Let contributors claim and release work in issue comments. |
| `.github/workflows/release.yml` | Build and publish versioned distribution artifacts. |
| `.github/workflows/security.yml` | Check dependencies, actions and contribution risks. |
| `.github/workflows/solvers.yml` | Maintain the authorized merger list through Actions. |
| `.github/zizmor.yml` | Document exceptions to workflow security checks. |
| `.gitignore` | Keep local state and generated artifacts out of Git. |
| `.mailmap` | Consolidate author identities for history and credits. |
| `AGENTS.md` | Give contributors and agents project constraints and commands. |
| `CONTRIBUTING.md` | Explain the contribution, review and merge process. |
| `CREDITS.md` | Supply contributor acknowledgements for About. |
| `Cargo.lock` | Pin workspace dependency versions for reproducible builds. |
| `Cargo.toml` | Define workspace membership, dependencies, patches and profiles. |
| `README.md` | Introduce the app, its capabilities and installation paths. |
| `SECURITY.md` | Direct vulnerability reports to the appropriate channel. |
| `crates/app/Cargo.toml` | Configure the GPUI desktop binary and platform dependencies. |
| `crates/app/assets/bit/bit-body*.svg` | Draw the mascot body for the indicated activity state. |
| `crates/app/assets/bit/bit-eyes*.svg` | Tint the mascot expression independently of the body. |
| `crates/app/assets/bit/*.svg` | Bundled Bit decoration; verify use before removal as noted above. |
| `crates/app/assets/brand/builderbot-*.svg` | Render the sidebar lockup and the brand sheet's light and dark lockups and marks. |
| `crates/app/assets/brand/GeistMono.ttf` | Render code, paths and numeric metadata using the supplied Latin subset. |
| `crates/app/assets/brand/PlusJakartaSans.ttf` | Provide the offline Latin fallback when Cal Sans UI is absent. |
| `crates/app/assets/brand/OFL.txt` | Preserve licensing and attribution for both embedded typefaces. |
| `crates/app/assets/providers/LICENSE` | Preserve redistribution terms for provider marks. |
| `crates/app/assets/providers/*.svg` | Identify the named provider in the desktop interface. |
| `crates/app/src/platform/desktop_entry/icon-v1.png` | Identify the app in the Linux desktop launcher. |
| `crates/app/src/platform/desktop_entry/launcher-v1.desktop` | Provide the versioned Linux launcher entry managed by the app. |
| `crates/app/themes/*.json` | Supply the named built-in desktop palette. |
| `crates/app/themes/GUIDE.md` | Explain how to create and customize a theme. |
| `crates/app/themes/examples/*.json` | Pair theme colors with a scene and its background settings. |
| `crates/app/themes/scenes/LICENSE` | Preserve the license for adapted background scenes. |
| `crates/app/themes/scenes/cloud-drift.js` | Draw moving cloud layers and a flock of birds behind the workspace. |
| `crates/app/themes/scenes/fireflies.js` | Animate luminous firefly sprites in the theme backdrop. |
| `crates/app/themes/scenes/honu-lagoon.js` | Render the lagoon reef and rising bubbles in a character grid. |
| `crates/app/themes/scenes/jellyfish.js` | Animate colored jellyfish for the underwater backdrop. |
| `crates/app/themes/scenes/koi-pond.js` | Animate koi among lilies, lotus flowers and ripples. |
| `crates/app/themes/scenes/lantern-night.js` | Render the lanterns of the night theme. |
| `crates/app/themes/scenes/moonlit.js` | Paint the Moonlit night sky in the scene runtime. |
| `crates/app/themes/scenes/neon-rain.js` | Animate the neon rain backdrop behind the workspace. |
| `crates/app/themes/scenes/rosefall.js` | Draw the falling petals shared by the Rosefall palettes. |
| `crates/app/themes/scenes/snow-cabin.js` | Render the snow-covered cabin backdrop. |
| `crates/core/Cargo.toml` | Declare the UI-independent rules and parsing library. |
| `crates/core/locales/en.json` | Define interface text keys and the English fallback. |
| `crates/core/locales/es.json` | Provide Spanish translations of the interface catalog. |
| `crates/pi-rpc/Cargo.toml` | Configure the agent process and transport library. |
| `crates/pi-rpc/src/remote/plain.rs` | Exchange protocol versions and server capabilities when opening a plain connection. |
| `crates/server/Cargo.toml` | Configure the standalone headless server without GPUI. |
| `crates/server/web/badge.png` | Identify phone notifications on the status bar. |
| `crates/server/web/icon*.*` | Supply installable web app icons at browser-requested sizes. |
| `crates/server/web/manifest.webmanifest` | Describe how the mobile client installs and launches. |
| `deny.toml` | Define dependency policy for cargo-deny. |
| `docs/.DS_Store` | Finder directory metadata; no project purpose identified. |
| `docs/README.md` | Route development questions to their owning guides. |
| `docs/adr/*.md` | Preserve the rationale and trade-offs of the named design decision. |
| `docs/architecture.md` | Define feature boundaries and allowed dependencies. |
| `docs/assets/brand/sponsor-banner.svg` | Present sponsor attribution in project documentation. |
| `docs/assets/brand/terminal-divider.svg` | Separate documentation sections with terminal artwork. |
| `docs/design-system.md` | Specify reusable components, tokens and responsive layout rules. |
| `docs/design-tokens.svg` | Illustrate the visual design tokens. |
| `docs/development.md` | Explain builds, isolated testing and releases. |
| `docs/features.md` | Describe expected behavior screen by screen. |
| `docs/file-map.md` | Define file purpose rules and record retention and memory findings. |
| `docs/images/gentle-shell-app*.jpg` | Show the desktop interface and session workflow. |
| `docs/images/phone-*.jpg` | Illustrate the named screen of the remote phone client. |
| `docs/install.md` | Guide platform-specific installation. |
| `docs/integrations.md` | Record ownership of engine files and external interfaces. |
| `docs/remote.md` | Explain headless operation and device pairing. |
| `docs/security.md` | Specify secure contribution and release practices. |
| `odd/tasks/*.md` | Preserve the named feature's requirements and implementation notes. |
| `packaging/icons/AppIcon.icns` | Supply the macOS application bundle icon. |
| `packaging/icons/icon-*.png` | Provide raster artwork for packaging at the specified resolution. |
| `packaging/icons/icon.ico` | Supply the Windows application icon. |
| `packaging/icons/icon.svg` | Provide scalable artwork for desktop packaging and rasterization. |
| `packaging/linux/gentle-shell-gpui.desktop` | Register the packaged Linux desktop launcher. |
| `packaging/macos/Info.plist` | Declare macOS bundle metadata and launch settings. |
| `packaging/server/README.md` | Document standalone server distribution and installation. |
| `packaging/windows/cargo-config.toml` | Link the static Windows runtime in distribution builds. |
| `scripts/locale-literals.allow.json` | Explain exceptions to checks for untranslated UI literals. |
| `vendor/xim-ctext/.cargo_vcs_info.json` | Record the upstream revision of the vendored crate. |
| `vendor/xim-ctext/Cargo.lock` | Preserve the upstream standalone dependency resolution. |
| `vendor/xim-ctext/Cargo.toml` | Expose the local XIM text codec patch to Cargo. |
| `vendor/xim-ctext/Cargo.toml.orig` | Preserve the crate author's manifest before normalization. |
| `vendor/xim-ctext/LICENSE` | Retain redistribution rights and attribution for the codec. |
| `vendor/xim-ctext/README.md` | Describe the upstream compound text library. |
| `vendor/xim-ctext/src/lib.rs` | Convert between UTF-8 and X11 compound text. |
| `vendor/xim-ctext/src/main.rs` | Demonstrate upstream encoding with multilingual sample bytes. |
