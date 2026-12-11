# Parley: Agent Instructions

Parley is the human-to-agent half of a feedback loop: the agent builds, the human looks, points, talks and draws, and the agent understands what was meant and acts. A capture (`⌥⇧S` on macOS, a cabled iPhone (mirror plus native video), or ParleyKit's three-finger long press inside an iOS app) records the screen, voice, cursor, clicks and `⇧` ink, and Parley compiles it into a compact `.parley` bundle (`contact-sheet.png`, `frames/frame-XX.png`, `summary.md`, `parley.json`, `recording.mp4` or `recording.mov`, and `audio.wav`) in `~/Library/Application Support/parley/captures/`. The Mac app is Rust + GPUI with a Swift helper (`parley-helper`); ParleyKit recordings are imported with `parley import` (`Sources/ParleyKit`). See README for the iPhone, ParleyKit and testing.

## The rename

Parley was Scrawl upstream and Annotator in this fork. Old data must keep working:
- Captures made before the rename are `.scrawl` folders with `scrawl.json`, and their paste starts `<scrawl_capture>` (older: `[scrawl 0:12 · …]`). Every reader accepts both names (`app_identity::is_bundle_path`, `app_identity::manifest_path`).
- At each start `migrate::run_at_start` copies the old `scrawl` config, Application Support and `Scrawl` log folders to their Parley names once, under a lock, and keeps the old ones. A failed config or Application Support copy stops the start (the app shows an alert and quits) so the next start can copy again.
- `PARLEY_*` environment variables fall back to `SCRAWL_*` (`app_identity::env_os`).
- The `scrawl` skill (`skills/scrawl`) is a thin alias of `skills/parley`.

## Principles

1. **The human's time is the scarce resource.** Starting (`⌥⇧S`), marking (`⇧`) and delivering (auto-routing or `⌘V` of the clipboard) should feel instant and take as few steps as possible.
2. **Don't make the agent guess what Parley can capture.** When the OS, window server, Accessibility tree, browser page or host app knows which window, element, URL or session is on screen, record that fact instead of leaving the agent to infer it from pixels and words like "this part" or "here".
3. **Images stay visual and text carries meaning.** `contact-sheet.png` and `frames/*.png` show the screen, red ink, click ripples and each keyframe's number in a small white corner chip (no `#`, no time), with no rasterized captions or card chrome. `summary.md` and the clipboard carry the time-aligned transcript, interaction events and absolute file paths as plain text that pastes cleanly into a terminal or a GUI composer. Details are in `docs/10-system-design/20-capture-bundle` and `docs/10-system-design/30-keyframes-and-images`.
4. **Spend the agent's context where the signal is.** Cut keyframes only on real actions, marks or visual changes (never on speech pauses over a static screen), crop to the active region while keeping full frames on disk, and point the agent at `parley zoom` for a closer look around a moment.
5. **Inspect real bundles after every change.** Whenever working on Parley or after Kit tests a capture, inspect the latest bundles in `~/Library/Application Support/parley/captures/` (both `summary.md` / `parley.json` and visual `contact-sheet.png` / `frames/*.png` via `read`). Proactively surface concrete improvements whenever you spot issues in the output or UX, such as redundant or noisy text in `summary.md`, cluttered or low-density `contact-sheet.png` layouts, unnecessary keyframes (e.g. static frames cut on speech pauses), ghost strokes or misaligned annotations, slow startup or post-processing latency, or clipboard/paste friction.

## Build, test and install

- Keep `Cargo.toml` and `Cargo.lock` stable and build/test with `taskpolicy -c utility cargo build -j 3 --offline` and `taskpolicy -c utility cargo test -j 3 --offline -- --test-threads=2`.
- After changing Rust code, rebuild with `cargo build` before running `target/debug/parley`: `cargo test` does not rebuild the binary.
- Keep everything local on `main` unless asked otherwise.
- **Pull requests go to `Codecaine-AI/parley` only.** The repo left the `kitlangton/scrawl` fork network on GitHub, and the checkout has no `upstream` remote. Never open a PR, issue or comment on `kitlangton/scrawl`.
  - Kit's repo stays a reference. To see what changed there, fetch it by URL without adding a remote: `git fetch https://github.com/kitlangton/scrawl main`, then compare with `FETCH_HEAD`.
  - Bring a change over only when Ford asks, through a normal PR on this repo.
- **No experiment flags:** a new feature ships on, as the default. A feature Ford does not want is removed, not hidden behind a flag or an off-by-default setting. Bug fixes ship normally. A bad value for any config key drops only that key, and tests never read the config file (`handoff::app_state` and the like return their defaults under `cfg!(test)`).
- **Feature map:** `features.json` lists every user-facing feature with its status (`stable@<version>`, `main`, `branch:<name>`, `review:#<pr>`), platforms, shortcuts, config keys and docs. A PR that adds, removes, renames or changes the status of a user-facing feature updates it in the same PR. `cargo test feature_map` fails when a config key the code reads has no entry, or an entry names one that's gone.
- **Always install and launch via `./scripts/install-app.sh` (`/Applications/Parley.app`)**: Never run `target/debug/parley` directly as the background daemon because `hivemind clean` purges `target/` directories, which unlinks the binary on disk and causes macOS `tccd` to revoke Screen Recording and Microphone access. `./scripts/install-app.sh` copies the binary into `/Applications/Parley.app` (`ai.codecaine.parley`, no Sparkle), signs it with the pinned `Annotator Local Development` certificate from `~/.config/annotator/signing.json` (made once by `python3 scripts/setup-local-signing.py`) so TCC permissions persist across rebuilds, links `/usr/local/bin/parley` and `~/bin/parley`, quits any running Scrawl.app, Annotator.app or Parley.app, removes the old `/Applications/Annotator.app` (and its `scrawl` links) once the new app is in place and signed, and starts Parley.app. It refuses to sign ad hoc. Never delete the upstream `/Applications/Scrawl.app` or its data.
- **Agents test in Parley Dev.app, never in the live Parley.app.** Ford uses the live app every day.
  - Install: `./scripts/install-dev-app.sh` (the same as `./scripts/install-app.sh --dev`). It builds, installs `~/Applications/Parley Dev.app` (`ai.codecaine.parley.dev`, helper `ai.codecaine.parley.dev.helper`), signs it with the same pinned identity, links `~/bin/parley-dev`, quits only Parley Dev.app (and the old Annotator Dev.app, which it then removes) and starts it. It never quits, replaces or relinks the live app, Scrawl.app, `/usr/local/bin/parley` or `~/bin/parley`.
  - Run: `open -a "$HOME/Applications/Parley Dev.app"`. Use `parley-dev` for its command-line tool.
  - Its own state comes from its bundle id (`src/app_identity.rs`), so both apps run at the same time: config `~/.config/parley-dev/`, captures `~/Library/Application Support/parley-dev/captures/`, logs `~/Library/Logs/Parley Dev/`, exports `~/Movies/Parley Dev/`, ingest port `47778`, and the Record shortcut `⌃⌥S` (the live `⌥⇧S` also answers to `⌃⌥⇧S`, so Dev cannot use that).
  - Any build that is not the live bundle id uses the Dev state, `target/debug/parley` included.
  - Grants: Parley Dev.app asks for Screen Recording, Microphone and Accessibility once. They then persist across rebuilds, like the live app's.
- **Signing check:** `scripts/check-signing.sh <app>` passes when the app and its helper have a designated requirement of only their identifier and the pinned certificate leaf (no cdhash). Run it after any change to signing or the install script.
- Agents: `install-app.sh` starts the app from your shell, and the agent's shell tool can kill it when the command returns. If `pgrep -fl Parley.app` shows nothing afterwards, relaunch with `open -a /Applications/Parley.app`.
- **Installing on another Mac:** `./scripts/install-app-remote.sh` is upstream's script for Kit's Macs and is stale in this fork (it does not know Parley.app or the pinned identity). Do not use it.

## Safety and recovery

- Never `tccutil reset` Kit's real grants to test permissions (preview the permission panel instead; see `docs/10-system-design/70-onboarding-and-settings`).
- Test more than one display with a `CGVirtualDisplay` (`scripts/virtual-display.swift`), never on Kit's desk Mac.
- Never wake or flash Kit's displays: no `caffeinate -d`/`-u`, no real-screen recordings or benchmarks on the Studio (`perf/screen-guard.sh` refuses there). Use the MacBook Pro under `/tmp/pro-gui.lock`, a virtual display or a macvm VM.
- Never play audio out loud on Kit's Macs (`say`, `afplay`, speaker playback) to test the mic or transcription: feed recorded WAVs (`parley reprocess <bundle> --out …` transcribes a bundle's `audio.wav`), use a silent virtual loopback device you remove afterwards, or use the Mac mini VMs (`macvm`).
- Tests never post to a real OpenCode session: swap the outside steps through `IngestHooks` (ParleyKit ingest) and `routing::Hooks` (dev-site routing).
- **Delivery recovery:** Read the original `timeline.json` before re-sending an imported capture. Its top-level `session` is the configured destination; `context.session` only names the session visible in the recorded app. Never use the latter to choose `parley send --session`. `parley send` without `--session` uses the top-level destination and refuses a different `--session` unless `--reroute` is passed (`handoff::recorded_destination`). Preserve an explicit destination during recovery, check whether it already received the capture, and ask before overriding it. If no destination is recorded and app ownership is ambiguous, ask rather than guessing from the viewed session or recent activity. Do not change a private project's endpoint or recipient as a recovery shortcut.

## Test commands

Run every command from the repo root. The Rust suite and the Swift suite run on macOS. Neither suite runs on Linux.

**Tier 1, every change:** `taskpolicy -c utility cargo build -j 3 --offline`, then `taskpolicy -c utility cargo test -j 3 --offline <module or test name> -- --test-threads=2` for the changed module. The tests are inline `#[cfg(test)]` blocks in each `src/` file. For `Sources/ParleyKit`, run `swift test --filter <TestName>` (see Known failures).

**Tier 2, before a PR:** there is no changed-files gate and no CI. Diff base: `origin/main`. Run the suite of each area the diff touches:

| Area | Owns | Command | Size, wall time on the MacBook |
|---|---|---|---|
| Rust app (macOS only) | every subsystem of the map below | `cargo test --locked` | 651 tests in 59 files (642 run, 9 ignored), about 20 s warm |
| CA roots (macOS only) | the trusted roots of the binary | `cargo build --locked && scripts/check-ca-roots.sh target/debug/parley` | under 1 s warm |
| ParleyKit (macOS only) | `Sources/ParleyKit`, the iPhone capture kit | `swift test` | 6 files |

Routing rules:
- A change in `src/` runs the Rust app suite. `cargo test feature_map` must pass when a config key changes.
- A change in `Sources/ParleyKit` runs ParleyKit, and the Rust app suite for `src/phone.rs` and `src/ingest_http.rs`.
- A change in `Cargo.toml` or `Cargo.lock` also runs the CA roots check.
- A change only in `docs/` runs no tests.

**Tier 3, before a release or a big merge:** all of the above, and `cargo test --locked -- --ignored` for the benchmarks and the live tests on a Mac that allows them (see Safety and recovery).

**Keeper tests:** every test whose name starts with `privacy_`, and each test of `src/shared/privacy.rs` and `src/handoff.rs` config writes (mode 0600, other keys kept). A prune must keep them, test by test.

**Known failures on main:**
- `cargo test`: `command_transcriber::tests::a_program_that_closes_stdout_and_keeps_running_is_killed_at_the_deadline` fails in the full parallel run (the pid file is missing) and passes alone.
- `cargo test`: `appshot::tests::appshot_cli_lists_each_keyframes_shot_without_its_tree` can fail in the full parallel run. `temp("cli")` names its folder by pid and millisecond, so 2 tests can share it. It passes alone.
- `swift test`: does not compile with Swift 6.3.3 (type-check timeout at `Tests/ParleyKitTests/InkTests.swift:176`). No ParleyKit test runs.

**Quarantine:** none. Each entry needs the test title, an owner and an expiry date.

## Subsystem map

The docs are a Docs System corpus in `docs/` (`codecaine.docs.json`): Foundation, System Design, Implementation and Guides. Read and edit them only through the docs-system MCP tools, never by writing `doc.json`. Read the matching page before changing a subsystem, and update it in the same change. Each page holds that area's invariants, CLI tools and test commands.

| Subsystem | Code | Read first |
|---|---|---|
| Shortcuts (a press records the screen; the menu opens the picker), Mac recording, pause and resume, more than one display | `src/shortcut.rs`, `src/pause.rs`, `src/capture.rs`, `src/capture/macos.rs`, `src/screens.rs`, `src/ui.rs` | `docs/10-system-design/10-capture` |
| The bundle files, `parley.json` and the paste (`summary.md`) | `src/model.rs`, `src/sketch.rs`, `src/agent_context.rs` | `docs/10-system-design/20-capture-bundle` |
| Keyframe selection, frames, contact sheet, auto-crop and `parley measure` | `src/keyframes.rs`, `src/render.rs`, `src/autocrop.rs`, `src/measure.rs` | `docs/10-system-design/30-keyframes-and-images` |
| Transcription (Deepgram, SpeechAnalyzer, Hex, command): one speech path for every mode in `src/shared/speech` | `src/shared/speech/`, `src/transcribe.rs`, `src/hex.rs`, `src/command_transcriber.rs`, `src/speech_model.rs`, `src/live_transcribe.rs` | `docs/10-system-design/35-transcription` |
| App state: what clicks and marks land on, app shots (`parley appshot`), and the privacy policy every stored string goes through | `src/ax.rs`, `src/appshot.rs`, `src/shared/ax/`, `src/shared/privacy.rs`, `src/agent_context.rs`, `src/page.rs` | `docs/10-system-design/40-app-state-and-privacy` |
| Capture (`⌥⇧C`, `⌃⌥C` in Dev): one app shot of the front window, posted to the Knowledge server's Intake, T3 Code opens on the thread, and a dictation starts into its composer (`src/ui/capture_dictation.rs`, `src/shared/t3code.rs`). Builds only on `src/shared/` | `src/features/capture/`, `src/shared/t3code.rs`, `src/shared/ax/front.rs`, `src/shared/screen.rs`, `src/shared/hotkeys/` | `docs/10-system-design/10-capture/20-capture-mode` |
| Dictate (a list of keys in `dictateKeys`: Right Option by default, Right Control in Dev, or fn and F13 to F20; tap, or hold with `dictateMode`): speech into the focused field, a local queue of dictations. Builds only on `src/shared/` and the bar's pause rule (`src/pause.rs`) | `src/features/dictate/`, `src/shared/speech/`, `src/shared/hotkeys/trigger.rs`, `src/shared/hotkeys/modifier.rs` | `docs/10-system-design/10-capture/30-dictate-mode` |
| Onboarding, permissions, Settings, command-line tool and agent skill | `src/onboarding.rs`, `src/settings.rs`, `src/command_line.rs`, `helper/Onboarding.swift`, `helper/PermissionPanel.swift`, `helper/Settings.swift` | `docs/10-system-design/70-onboarding-and-settings` |
| Dev-site routing, delivery and `sdk.js` | `src/routing.rs`, `src/delivery.rs`, `src/web.rs`, `src/sdk.js` | `docs/10-system-design/50-routing-and-delivery` |
| iPhone capture, ParleyKit ingest and `parley serve` | `src/phone.rs`, `src/ingest_http.rs`, `Sources/ParleyKit/`, `helper/` | `docs/10-system-design/60-iphone-and-scrawlkit` |
| Capsule motion, the pill lab, tuning | `src/ui/lab.rs`, `src/ui/motion.rs`, `perf/pill/` | `docs/10-system-design/85-capsule-motion` |
| Video export, retention and shrinking | `src/export/`, `src/retention.rs`, `helper/Export.swift`, `helper/Media.swift` | `docs/10-system-design/80-export-and-retention` |
| Hub server and work trail (dictations, app shots, finished annotations) | `src/shared/hub.rs`, `server/`, `server/viewer/` | `docs/30-implementation/30-hub-and-work-trail` |
