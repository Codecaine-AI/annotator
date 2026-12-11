# Parley

Parley is Codecaine's fork of [kitlangton/scrawl](https://github.com/kitlangton/scrawl) by Kit Langton, forked at v0.3.14.

- The app is `Parley.app` (bundle id `ai.codecaine.parley`). It was named Scrawl upstream and Annotator in this fork before.
- The command-line tool is `parley`, and new captures are `.parley` bundles with a `parley.json` manifest.
  Captures made before the rename (`.scrawl` bundles with `scrawl.json`) still open, and every reader accepts both.
- Data lives in `~/Library/Application Support/parley`, `~/.config/parley`, `~/Library/Logs/Parley` and `~/Movies/Parley`.
  At its first start Parley copies the old `scrawl` folders (and `Scrawl` logs) to these names. The old folders stay.
- Environment variables are `PARLEY_*`. The old `SCRAWL_*` names still work as a fallback.

Show an agent a problem instead of describing it.

Press a shortcut (`⌥⇧S`) and Parley starts recording the screen. Talk, click around, draw on it, and press `⌥⇧S` again to finish. Parley records the screen, your voice, and your marks, then packs them into a compact bundle: a contact sheet of annotated keyframes (`contact-sheet.png`), individual full-resolution keyframes (`frames/frame-XX.png`), a time-aligned transcript and interaction timeline (`summary.md`), and a structured manifest (`parley.json`).

## Install

Parley needs an Apple silicon Mac on macOS 15 or later (live words and Liquid Glass need
macOS 26). There is no DMG, Homebrew cask or auto-update for the fork. Build it from this repo:

1. Run `python3 scripts/setup-local-signing.py` once. It makes the pinned `Annotator Local Development` signing identity and writes `~/.config/annotator/signing.json`.
2. Run `./scripts/install-app.sh`. It builds, installs and signs `/Applications/Parley.app`, links `parley` into `/usr/local/bin` and `~/bin`, and starts the app.
3. Run `./scripts/install-app.sh` again after each change. The pinned signature keeps the Screen Recording, Microphone and Accessibility grants across rebuilds.

- `scripts/check-signing.sh /Applications/Parley.app` checks the signature. It passes when the app and its helper are signed by the pinned certificate with no cdhash.
- `./scripts/install-dev-app.sh` installs **Parley Dev.app** in `~/Applications` (`ai.codecaine.parley.dev`). Use it to test changes while the live app runs.
  - Its Record shortcut is `⌃⌥S`, and its command is `parley-dev`.
  - It keeps its own state: `~/.config/parley-dev/`, `~/Library/Application Support/parley-dev/captures/`, ingest port `47778`.
- `install-app.sh` never deletes upstream's `/Applications/Scrawl.app` or its data. It quits a running Scrawl.app so the two apps do not share the shortcut.
- `install-app.sh` replaces the app of the old name: once the new app is in place and signed, it quits and removes `/Applications/Annotator.app` (`--dev`: `~/Applications/Annotator Dev.app`) and the `scrawl` links that point into it.

## Agents

Install the agent skill for Claude Code, OpenCode, Codex and other agents:

```sh
bunx skills add Codecaine-AI/parley
```

It installs `skills/parley/SKILL.md` (`parley skill` prints it) and `skills/scrawl/SKILL.md`, a thin
alias so an agent that still knows the old name finds the Parley skill.

The `parley` command is the binary inside Parley.app. `install-app.sh` links it into `/usr/local/bin`
and `~/bin`. **Install** beside Command-line tool in Settings › Agents links it into `/opt/homebrew/bin`
or `/usr/local/bin` when you can write there, else `~/.local/bin`. The link always runs the app's
current copy, so it updates with the app.

With the skill, an agent that gets a Parley paste reads the contact sheet and transcript, opens the
keyframes the narration points at, and uses the command to look closer: `parley zoom <bundle> --at
0:12` (or `--at "a phrase you said"`, or `--mark 2` for the mark the text shows as ✎②; `parley
inspect --marks` lists them) makes a dense sheet of frames around a moment, `parley
frames` pulls a range, `parley send` queues a capture into an OpenCode session, and `parley export`
makes a shareable `.mp4`. `parley appshot` prints the app state saved with a keyframe (see
[App state and app shots](#app-state-and-app-shots)). `parley skill` prints the skill without installing anything.

## Usage

```sh
# Launch the GPUI menu-bar and review app (press ⌥⇧S to record)
cargo run -- app

# Generate a realistic multi-frame demo bundle and print its agent summary
cargo run -- demo --out /tmp/demo.parley

# Open a bundle (or `latest`) in the native GPUI review window
cargo run -- preview /tmp/demo.parley

# Print the agent summary or JSON manifest for a bundle
cargo run -- inspect /tmp/demo.parley
cargo run -- inspect /tmp/demo.parley --json

# Extract frames in a time window for an agent to look closer
cargo run -- frames /tmp/demo.parley --from 0:02 --to 0:07

# Copy the paste text (summary.md) to the clipboard or send to OpenCode V2
cargo run -- send /tmp/demo.parley --clipboard
cargo run -- send /tmp/demo.parley --session ses_...

# Which session a capture of a dev site would go to (without sending)
cargo run -- route --url http://localhost:5173/

# Capture a cabled iPhone for 8 seconds from the terminal (mirror window + native video)
cargo run -- record --iphone --duration 8
cargo run -- devices

# Build a bundle from a ParleyKit in-app recording (newest pair in ~/Downloads by default)
cargo run -- import
cargo run -- import ~/Downloads/20261013T164000.mp4 --timeline ~/Downloads/20261013T164000.json

# Rebuild an existing bundle with the current transcriber and keyframe rules
cargo run -- reprocess latest --out /tmp/again.parley

# Build a capture whose build never ran (the app died first), in place; the app does this at launch
cargo run -- recover ~/Library/Application\ Support/parley/captures/parley-….parley

# Tune auto-crop on a Screen capture, live
cargo run -- autocrop latest --serve --open

# Export a bundle as a shareable .mp4 (crop to the activity, ink burned in, audio; --zoom for auto-zoom)
cargo run -- export latest --zoom --out /tmp/demo.mp4

# Print the app state saved with each keyframe, or one keyframe's window as a text outline
cargo run -- appshot latest
cargo run -- appshot latest --frame 2

# Clean up old captures now (the app does it hourly when a limit is set), or keep one forever
cargo run -- clean --dry-run
cargo run -- pin latest
```

## Welcome and permissions

On first launch Parley opens a welcome window with four screens: a welcome, how ⌥⇧S works, one
screen with every permission Parley needs, and a first capture. Each permission is a row with a
button that shows the macOS prompt (or, once asked, opens System Settings) and a check that appears
by itself when macOS grants it (the window re-reads the grants every 0.5 s). Screen Recording is
first and its button is filled in; after that the next row's button is. Grant them in any order;
Continue unlocks once all three are on, and the screen is skipped when they already are.

| Permission | Used for | When it's asked for |
|---|---|---|
| Screen & System Audio Recording | Recording the screen (ScreenCaptureKit) | onboarding, required |
| Microphone | Your narration | onboarding, required |
| Accessibility ("Device Control and Data Access" on macOS 27) | The key event tap (⌘Z, Esc, ⌘-shortcuts in the window log), keeping a `⇧`-click or `⇧`-drag from the app, and app state | onboarding, required |
| Camera | The cabled iPhone mirror (macOS treats it as a camera) | the first time you pick iPhone |

Parley never asks for Input Monitoring. Clicks, drags and scrolls in other apps come from an AppKit
global mouse monitor (`NSEvent.addGlobalMonitorForEvents`), which needs no permission; ⇧ for ink
and whether ⌥⇧ is still held after ⌥⇧S come from polled modifier flags, which need none either; key presses
come from an active event tap, which Accessibility allows. macOS applies an Accessibility grant to
a running app at once (System Settings shows no "Quit & Reopen" for it), and Parley makes the tap
within half a second of it.

Screen Recording and Accessibility are lists you drag an app into, so their button skips Apple's
prompt: it opens the pane in System Settings, and a card flies from the button to just below the
Settings window (or, with no room on screen there, over the window's empty lower area), with its
Parley row lined up under the list. Drag that row into the list. The card follows the window,
steps aside when another app is in front, and shows "Parley is allowed" once a fresh process sees
the grant (a drop alone proves nothing). The row drags the `Parley.app` that contains the helper,
the bundle macOS grants. With Reduce Motion on, the card fades in place. Microphone and Camera
can't be dragged in, so they use the macOS prompt.

Camera is asked for in the same window, with just its row, when first needed. Speech recognition
isn't asked for: SpeechAnalyzer transcribes without it. The ⌥⇧S hotkey itself needs
no permission (Carbon `RegisterEventHotKey`).

Until the required permissions are on, ⌥⇧S starts nothing (no picker or overlay that
could sit over a macOS prompt): once the keys are released it brings the permissions window
forward.

A Screen Recording grant may not reach a running app, and macOS offers **Quit & Reopen** or
**Later** as soon as it's granted. Either way nobody reopens Parley by hand. If you pick **Quit &
Reopen**, macOS restarts Parley and the tour opens on the permissions screen again, Screen
Recording checked. If you pick **Later** (or nothing), Parley checks whether it can capture anyway
(a one-frame ScreenCaptureKit screenshot, tried only once a fresh helper reports the grant), and if
it can't, the row shows "Reopening Parley" for a second and the app relaunches itself into the same
screen. It only does that once in two minutes (`relaunchedAt` in the config); if a fresh copy
still can't capture, the row's button becomes **Reopen Parley**. The relaunch waits for this copy
to exit and opens the app without `-n`, so if macOS's Quit & Reopen got there first there's still
one Parley. `parley sck-probe [--watch SECONDS]` and `parley-helper sck-probe` try the same
capture from the command line.

Progress is `"onboarding"` in `~/.config/parley/config.json`, including the screen the tour is on,
so it picks up there whatever quits Parley. Once seen, the tour only comes back from **Welcome
tour** in Settings › About, but a required permission that was granted and is gone again reopens the
permissions screen at launch. `PARLEY_NO_ONBOARDING=1` skips it.

To replay it from scratch:

```sh
tccutil reset All ai.codecaine.parley.dev
jq 'del(.onboarding)' ~/.config/parley-dev/config.json > /tmp/c.json && mv /tmp/c.json ~/.config/parley-dev/config.json
# then quit and reopen Parley Dev.app
```

Do this only with Parley Dev.app. Never reset the live app's grants.

Preview every screen without the app, including the permissions screen with none, some and all
granted and each on-demand sheet: `target/debug/parley-helper onboarding --render /tmp/onboarding
--icon assets/AppIcon-1024.png`.

## Settings

**Settings…** in the menu bar (⌘, while the menu is open) opens one window for every mode, with seven panes:

- **General**: Launch at login, Send dev-site captures to OpenCode, Bar position (bottom or top, `"barPosition"`), and Lower other audio while recording.
- **Recording**: the microphone and its input level, the transcriber (Deepgram nova-3, Apple Speech
  with its language, Hex while it runs, or Command when it's configured), Show live audio, Show live
  words, Save app state and, under Experimental, Video export.
- **Shortcuts**: the keys of all three modes: Dictate, Annotate and Capture (see [Shortcuts](#shortcuts)).
- **Storage**: how long recordings are kept, where new captures go (Change…/Reset on macOS, `"capturesDir"` in
  `~/.config/parley/config.json` everywhere; captures already made stay put, and an unusable folder falls back to the built-in one), how much space they take, and Show in Finder.
- **Permissions**: the onboarding checklist, so a permission can be turned on later.
- **Agents**: Install or Uninstall the `parley` command (see [Agents](#agents)), and the skill's
  install command with Copy. A `parley` that belongs to another program is left alone.
- **About**: the version, links, and the welcome tour. Parley has no auto-update, so About and the
  menu show no Check for Updates….

The menu names the three modes with their keys: Annotate Screen, Choose What to Record…, Capture
App Shot and Dictate (which opens Settings › Shortcuts). Then Open Latest Capture, History…, Export
Last Capture as Video… (when on), Settings… and Quit Parley.

![Settings › Recording pane mockup](design/mockups/images/30-recording.png)

*Settings › Recording: Deepgram nova-3, live audio on, live words off, Save app state shown on in the approved design mockup. It is off by default.*

### Shortcuts

Settings › Shortcuts holds the keys of all three modes, in one section each:

| Mode | Row | Default | What it takes | Config |
|---|---|---|---|---|
| Dictate | Dictate keys | `Right ⌥` (`Right ⌃` in Parley Dev) | A list of Right ⌥, Right ⌃, fn and F13 to F20: ＋ adds the next key pressed, ✕ removes one (never the last) | `"dictateKeys"` (an older `"dictateKey"` still loads) |
| Dictate | Press | Tap | Tap (tap to start, tap to insert) or Hold (hold to talk), for every key of the list | `"dictateMode"` |
| Annotate | Record | `⌥⇧S` (`⌃⌥S` in Parley Dev) | Any combination. Press it again to finish. | `"shortcuts".record` |
| Annotate | Draw | `⇧` | One modifier: ⇧, ⌥, ⌃ or ⌘. | `"shortcuts".draw` |
| Annotate | Undo stroke | `⌘Z` | Any combination. Works only while you record. | `"shortcuts".undo` |
| Annotate | Cancel recording | `Esc` | Esc or F1 to F12. The first press pauses, the next cancels. | `"shortcuts".cancel` |
| Capture | Capture | `⌥⇧C` (`⌃⌥C` in Parley Dev) | Any combination. | `"shortcuts".capture` |
| Capture | Dictate after Capture | On | On or off | `"captureDictates"` |
| Capture | Server | `KS_API_URL`, else `https://knowledge.lascari.dev` | An http or https address | `"captureServer"` |

To change Record, Undo or Capture, click its keys and press the new combination; `Esc` cancels.
They need ⌘, ⌥ or ⌃ (a function key can stand alone). Parley turns down ⌘ with one key,
combinations macOS uses, a key another row of any mode has, and anything another app has already
taken. A refused key names the row that has it ("⌥⇧S is already Annotate › Record. Pick another
key."). The ↺ button puts the default back. While the recorder listens, Parley's own shortcuts are
paused. All of them are saved in the one config, `~/.config/parley/config.json`; an absent key is
its default, so an older config with only Annotate's shortcuts loads with the default Dictate and
Capture keys. A change works at once, with no restart.

![Settings › Shortcuts pane mockup](design/mockups/images/20-shortcuts.png)

*Settings › Shortcuts with its five rows (approved design mockup). The app's Cancel recording caption
now reads "Press once to pause. Press again to cancel."*

**Microphone** lists the connected inputs, with System default first, which follows whatever macOS
uses as it changes. The list updates as devices are plugged in or out. A chosen device is saved by
its CoreAudio UID as `"microphone": {"id", "name"}`; if it isn't connected when you record, Parley
records from the default instead and says so under the popup (and once in the log). The level
meter runs only while the Recording pane is on screen and Microphone is allowed. Cabled-iPhone
narration uses the same microphone.

**Show live audio** (on by default, `"liveAudio": false` hides it) puts a waveform beside the timer
while you record, so you can see the microphone is hearing you: dim dots are silence, and a flat red
line means the microphone has sent nothing for 600 ms. It shows for a cabled iPhone too.

**Show live words** (off by default, `"liveWords": true`) adds a row under the controls with the
words as you say them, about a second behind. The words come from Apple Speech on macOS 26 whatever
the transcriber is, and they need the waveform on. They are only for you: the transcript is still
made from the finished recording.

![Recording capsule mockup](design/mockups/images/10-capsule.png)

*The recording capsule: waveform on by default, live words as a setting, and the waveform's states (approved design mockup).* From the terminal, `parley mic list` shows the inputs and the
one recordings will use, `parley mic set <id|default>` chooses, and `parley mic watch` prints the
list again on every change.

Preview every pane, dark and light, with the recorder listening and a combination turned down:
`target/debug/parley-helper settings --render /tmp/settings --icon assets/AppIcon-1024.png`.

## Capture Controls

- **Press `⌥⇧S`**: record the display under the pointer as soon as you let go, however long you
  held it, auto-cropped (see below). Press it again to finish; a press within 0.4 s of the start is
  ignored, so a double press doesn't leave an empty capture. `⌃⌥⇧S` also works (only while `⌥⇧S` is the
  shortcut; see [Shortcuts](#shortcuts) to change it). As it starts, the island opens onto the modes (Area · Window ·
  **Screen** · iPhone when one is cabled) for about 3.5 s, or until you click, scroll or draw;
  hovering keeps them. Click Window or Area to retarget (the first seconds are dropped and the
  picker takes over: click a window or drag an area), iPhone to record the phone instead, or just
  carry on.
- **Choose What to Record…** in the menu bar: the picker (Area, Window, Screen, iPhone) opens on
  the display under the pointer. Click a mode, click a window or drag an area; `Esc` cancels.
- **Finish**: the capture goes on the clipboard as text. Press `⌘V` in your agent. The text opens with "First, open <absolute path of contact-sheet.png>.", so the agent reads the image before the words. **Copy image** on the finished capsule (or in the Review window) puts the contact sheet on the clipboard as a PNG instead, for an app that takes an image but not a path
- **Normal pointer**: Clicks and scrolls pass straight through to the app underneath
- **Hold `⇧` (Shift) + move**: Draw a red marker stroke (`#ff3b30`) on screen that fades out after release. `⇧` is the default draw modifier; Settings › Shortcuts can make it ⌥, ⌃ or ⌘
- **`⇧`-click**: Drop a numbered pin where you click (a press that moves under 12 pt and lets go within 1 s). It shows on screen as a red circle, 22 pt across, with the pin's number in white (1, 2, 3 in the order you drop them): whole for 2 s, then it fades out over 0.5 s. The recorded video never shows it, and the same numbered circle lands on the keyframes, the contact sheet and exported videos. Every `⇧`-click drops a pin, also after you've drawn in the same `⇧` hold: the line stays and ends at the pin. Keep `⇧` down and click more places to drop more pins, with the lines between them; let go of `⇧` between clicks for pins alone
- **`⇧`-drag**: Mark a region with a red box in a Mac screen recording. Hold `⇧`, press, drag at least 12 pt across and 12 pt down, and let go. A quick flick under 24 pt that lets go within 1 s is still a pin. The box needs Accessibility, so the key tap can keep the press from the app. The box shows its outline while you drag and lands on the keyframes and the contact sheet as a mark of its own. The app under the pointer never gets the press. With `"blockDrawClicks": false`, or in the iPhone mirror, the same drag is ink
- **`⌘Z`**: Undo the last stroke
- **`Esc`**: Close the picker. While recording, the first press pauses; the next press, however long after, cancels the capture. Esc still reaches the app under the pointer. Paused time is cut out of the video, the audio, the transcript and every timeline at finish
- **`⌥⇧S` while paused**: resumes the recording. While it records, `⌥⇧S` finishes it
- **Finish while paused**: the Finish button ends a paused recording as usual

The recording bar sits at the bottom of the screen in use, centred above the Dock. Set
`"barPosition": "top"` in `~/.config/parley/config.json` to put it below the menu bar instead
(`"bottom"` is the default). The bar names the mode that runs ("Annotate") beside the timer.

While recording, the bar shows the key of each control that works now: Pause `esc` and Finish
`⌥⇧S`. While paused: Resume `⌥⇧S` and Cancel `esc`. The keys come from Settings › Shortcuts.
While paused, the dot dims, the timer stops, and the waveform and words leave.

![Capsule keys mockup](design/mockups/images/25-capsule-keys.png)

*The capsule shows the key for each control (approved design mockup).*

While picking a target, the island shows the modes **Area**, **Window**, **Screen**, and **iPhone**
(when one is cabled). It opens on the mode you used last:

- `1`–`4` jump to a mode; `Tab`/`→` and `⇧Tab`/`←` step through them; `Space` toggles Area and Window
- Area: drag a region. Window: click a window. Screen and iPhone: `⏎`, `S`, `⌥⇧S`, **Record**, or
  clicking the selected mode again starts recording (`⏎`/`⌥⇧S` record the full screen from Area and
  Window too)

## History and the Review video

**History…** in the menu opens a window with every capture, newest first. Each row shows:

- the date, in local time;
- the apps: for a Screen capture, every app that was in front, in order (three, then "+N"; the tooltip shows all);
- the length;
- "Video cleaned" when the video file is gone.

Double-click a row, or press Return, to open it in Review. Review shows a **Video** tab while the
capture's video file exists, and a row with its video opens on that tab. The tab plays the movie
in a native player (`parley-helper play`). For a paused recording it plays the cut movie.

![History window mockup](design/mockups/images/40-history.png)

*The History window and its menu item (approved design mockup).*

![Review Video tab mockup](design/mockups/images/50-review-video.png)

*The Review window's Video tab (approved design mockup).*

## App state and app shots

**Save app state** in Settings › Recording is off by default (`"appState"`). It saves what
is under each click and mark, and an app shot of the window each keyframe shows. An app shot is
the window's app, bundle id, title, URL and a text outline of its Accessibility tree, one element
per line (`button "Save" #save`). Shots go in the bundle's `appshots/` folder and stay after the
video is cleaned.

`summary.md` stays short. When a capture has shots it gets one section:
`<app_shots command="parley appshot <id> --frame N" />`.

```sh
parley appshot [BUNDLE] [--frame N] [--json]
```

- Without `--frame` it lists each keyframe's app, window, URL and node count.
- With `--frame N` it prints that keyframe's window as a text outline.
- BUNDLE is a capture id, a path or `latest` (the default).

Everything app state saves goes through one privacy policy (`src/shared/privacy.rs`). It never stores:

- what is typed in a text field, text area, search field or password field;
- a URL's query, fragment or `user:password@` login;
- anything from a password manager (1Password, Bitwarden, Keychain Access, Passwords, LastPass) except its name;
- a browser's own pages (`chrome://`, `about:` and the like);
- a key of a listed shape: an AWS access key id (`AKIA`, `ASIA`), a GitHub token (`ghp_`, `gho_`,
  `ghu_`, `ghs_`, `ghr_`, `github_pat_`), a Slack token (`xoxa-`, `xoxb-`, `xoxe-`, `xoxp-`,
  `xoxr-`, `xoxs-`), a Google API key (`AIza`), an `sk-` key with a vendor label (`ant-api03-`,
  `ant-admin01-`, `ant-oat01-`, `proj-`, `svcacct-`, `admin-`, `or-v1-`), a bare `sk-` key of 32 or
  more letters and digits with at least one digit, a JWT (`eyJ…`) and a PEM block. Each becomes
  `[***]` before the length cut, and the picker's window labels mask them too.

An element identifier keeps up to 200 characters. Labels keep their old limits.

The key filter is a list of shapes, not a secret scanner. It does not cover:

- a key of another shape, or a bare `sk-` key of letters only;
- text cut before it reaches the policy (the page SDK cuts labels first);
- the iPhone timeline import, the routing files and the logs;
- the video, the keyframes and the speech;
- a key in the host name of a stored URL (the host stays whole so the URL still routes).

Details are in `docs/10-system-design/40-app-state-and-privacy`.

![App shot CLI mockup](design/mockups/images/60-appshot.png)

*`parley appshot` output and the App shots line (approved design mockup).*

## Capture

Press `⌥⇧C` (`⌃⌥C` in Parley Dev), or pick **Capture App Shot** in the menu bar menu, and
Parley takes one app shot of the front window and sends it to the Knowledge server's Intake.
T3 Code then comes to the front on the new intake thread, the focus goes into the thread's
composer, and a dictation starts in the bar. Talk, then tap the Dictate key: the words go into
the composer, and you send the message yourself. Parley never presses Enter. `Esc` pauses the
dictation and a second `Esc` cancels it, as in Dictate. Otherwise the bar says "Capture · Sent
to Intake", or why it was not sent. While a recording or its finished bar is up, the message
waits and shows once the bar is free.

- A failed post, a password manager and a browser's own page start no dictation. Neither does
  a launch that names no thread, a recording or dictation that has the bar, or
  `"captureDictates": false` in the config.
- The dictation starts only once T3 Code is in front (within 10 s), its page shows the new
  thread (the web area's route `#/<environment>/<thread>` names the opened thread), and that
  page's composer has the focus (both within 5 s more). Parley puts the focus in the page's
  last text area only once the route matches, so the composer of another thread never takes
  the words. A wait that runs out says so in the bar.
- The words go in by Dictate's own insert, with its password field rule.

- The app shot holds the app, bundle id, window title, the selected text (at most 8,000
  characters), the browser tab's URL or the document's path, a text outline and a PNG of the
  front window alone. Popovers, AutoFill panels, sheets and drawers are never in its text.
- A window that may have a sheet or a drawer attached (a sign-in, password or save dialog)
  keeps its text but gives no image: `shot.json` says `"imageWithheld": "sheet"`.
- When no window of the front app can be proven to be the front one, the app shot has only the
  app name, marked "no window", and no image.
- A password manager (1Password, Bitwarden, Keychain Access, Passwords, LastPass) gives only
  its app name: no title, selection, URL, outline or image.
- Selected text in a text field, a search field, a number field or a secure field is left out.
  Keys and URL queries are masked as everywhere else in app state, also a key that a line break
  wraps.
- A browser's own page (`chrome://`, `edge://`, `brave://`, `vivaldi://`,
  `chrome-extension://`, `about:`, `safari-resource:`) keeps its title and URL, with no
  outline, selection or image. A blank frame inside a normal page does not count.
- A browser's URL needs the Automation grant for that browser. Without it the app shot has the
  page's own address or none, and is still sent.
- `shot.json` and `window.png` stay in `~/Library/Caches/<bundle id>/capture/` for 7 days,
  also when the post fails. Parley clears older ones at launch, on each press and every 6 hours,
  except one that a set Hub has not taken yet: it stays until the Hub sender marks it.
- The server is `"captureServer"` in the config, else `KS_API_URL` from the environment or
  `~/.config/codecaine/env`, else `https://knowledge.lascari.dev`. It is posted to
  `POST /api/intakes` with trigger `appshot`. A server that does not answer is a message in the
  bar, never an error at start.
- The chord is stored as `shortcuts.capture` next to the Record shortcut.

## Dictate

Tap Right Option (Right Control in Parley Dev) and Parley listens. Tap it again and the words go
into the field that has focus. The bar shows "Dictate" with a timer while it listens, Paused,
then Processing while the words are made, and a red message when they could not go in.

- A tap is the key alone, down and up. Right Option with a letter (an accented letter, a
  shortcut) starts nothing.
- `Esc` pauses, and the next `Esc` cancels at any delay: nothing is inserted. A tap of the key
  resumes a paused dictation. The bar's Pause, Cancel and Finish buttons do the same.
- `"dictateMode": "hold"` makes it hold to talk: the key down starts (or resumes), up inserts.
- `"dictateKeys": ["fn", "f20", "f18"]` makes each of those keys the Dictate key (names:
  `rightOption`, `rightControl`, `fn`, `f13` … `f20`). Settings › Shortcuts edits the list. An
  older config's one `"dictateKey"` loads as a list of that key.
  - fn (globe) counts only as a press of fn alone: fn with an arrow, a letter, a media key, a
    click or another modifier starts nothing. macOS may also act on a tap of fn (System
    Settings › Keyboard › "Press 🌐 key to"); set that to "Do Nothing" to use fn here.
  - A function key of the list (F18 from a remap or a pedal) never reaches the front app, and a
    held key's repeats do nothing. With ⌘, ⌃, ⌥ or ⇧ held it is the app's key.
- The words come from the same speech path as a recording's narration: Deepgram nova-3 when
  `DEEPGRAM_API_KEY` is on this Mac (see Transcription), else Apple Speech. Settings ›
  Recording names the engine in use and why it is not Deepgram. Nothing heard during a pause
  reaches either engine.
- A native text field or text area (its parents lead to its window, no web area) gets the
  words by an Accessibility write. Any other field (a web page, Chrome, an Electron app such as
  T3 Code) gets a paste, as Transcriber sends it: the app's Edit › Paste item, else `⌘V` to the
  app. The clipboard then gets back what it held, unless something newer was copied meanwhile.
- No answer is trusted: afterwards the caret must sit just past the words, or the field's
  length must grow by them (only lengths are read, never text). A write that answered success
  but did not move the caret is pasted instead; a write that may have landed is never
  followed by a paste. A paste into a web or Electron field that shows neither caret nor
  length counts as done ("Paste, not verified"), as in Transcriber. Any other paste that is
  not confirmed shows as failed on the bar and leaves the words on the clipboard.
- An Electron app such as T3 Code is asked to build its Accessibility tree
  (`AXManualAccessibility`) when a dictation starts and again before the words go in.
- A password field, a field that could be one, or a password manager in front gets nothing,
  and those words are not kept. With no field in focus the words are left on the clipboard.
- Each dictation is kept as a JSON file (mode 0600) in
  `~/Library/Application Support/parley/dictations/` (`parley-dev` in Parley Dev), where it
  waits for the Hub (see Work trail to the Hub).
- The key needs Accessibility: the key event tap that sees Esc sees it too.

## Work trail to the Hub

Parley sends each dictation, each finished annotation and each app shot to the Hub, the
server in `server/` that runs on services-01. The Hub stores them, and its viewer lists all
three kinds.

- Each record goes from the copy Parley keeps anyway: the dictation queue, the app shot cache
  and the captures folder. A dictation leaves the queue once the Hub has it. An app shot or an
  annotation is marked as sent in `~/Library/Application Support/parley/hub/` (`parley-dev` in
  Parley Dev).
- Each record carries the id Parley gave it, so a post that goes twice makes one record.
- An annotation goes once its bundle is finished (no transcript or recovery still to come),
  with its transcript, marks, summary, contact sheet, frames, audio and video. A bundle over
  300 MB goes without its video, then its audio. Annotations made before the first send stay
  local.
- While the Hub is away (asleep, the NAS window, no network), records wait. Parley tries again
  after 1 minute, then waits twice as long each time, up to 30 minutes. A record the Hub
  refuses is set aside in `hub/rejected/` and logged.
- The address is `"hubUrl"` in Parley's config, else the addresses of the Transcriber Hub
  client (`~/.config/transcriber-hub-client/config.json`). Parley Dev uses only its own
  `hubUrl`. An https address is checked against that folder's `hub-cert.pem` and its key pin.
  Plain http is taken only for this Mac (`cd server && bun dev`).
- The device token is that folder's `token` (mode 600), or the file `"hubTokenFile"` names.
  With no address or no token, or `"hubUrl": "off"`, nothing is sent and Parley runs as before.

## Sending captures of a dev site to its session

A capture that ends with a browser in front showing a project's dev site goes straight to that
project's OpenCode session, the same way iPhone recordings do. It is still copied to the clipboard.
The island says "Sending to PARLEY…", then "Sent to PARLEY", or "Copied · couldn't reach PARLEY"
when OpenCode didn't take it (the app retries it, as for iPhone recordings). Window captures use the
captured window's app instead of the one in front. Brave, Chrome, Arc, Edge, Vivaldi, Chromium, and
Safari work; macOS asks once whether Parley may control the browser, so it can read the tab's
address. If you decline, captures stay on the clipboard.

Parley picks the session in this order:

1. **The page registered itself.** Add one dev-only line to the page:

   ```html
   <script src="http://127.0.0.1:47777/sdk.js" data-session="ses_…"></script>
   ```

   or `data-directory="/abs/path/to/project"` to use that project's most recently active session.
   The script comes from Parley itself. It registers the tab, sends a heartbeat every 30 s while the
   tab is visible, and unregisters when the tab closes (a registration lasts 2 minutes after its
   last heartbeat). With Vite, inject it only in dev:

   ```ts
   // vite.config.ts
   plugins: [{
     name: "parley",
     apply: "serve",
     transformIndexHtml: () => [{
       tag: "script",
       attrs: { src: "http://127.0.0.1:47777/sdk.js", "data-directory": process.cwd() },
       injectTo: "head",
     }],
   }]
   ```

   The script does nothing unless the page is on `localhost`, `*.localhost`, `127.x`, or `[::1]`.
   Parley accepts a registration without a token only from a loopback origin calling from this Mac,
   and only for that origin. A page anywhere else (a `*.ts.net` dev host, say) must also set
   `data-token` to the ingest token (`ingestToken` in `~/.config/parley/config.json`).
2. **Zero setup for localhost.** If the tab is on a loopback host and no page registered, Parley
   finds the process listening on that port (`lsof`), its working directory and that directory's
   git root, and sends to the most recently active open root session in the repository (any folder
   in it). Outside a git repository only a session in that exact folder counts.
3. Otherwise the capture is copied to the clipboard only, as before.

The destination is recorded in `parley.json` (`destination: {session, title, via: "sdk" |
"localhost", url, directory}`) and in `summary.md`
(`<destination session="ses_…" title="PARLEY" page="http://localhost:5173/" />`). `parley send` without `--session`
sends to it again, and refuses a different `--session` unless you pass `--reroute`.

To see where a capture of a URL would go, without sending anything:

```sh
parley route --url http://localhost:5173/
parley route --browser com.brave.Browser   # the browser's front tab
```

Turn it off with **Send dev-site captures to OpenCode** in Settings › General, or `"autoSend": false` in
`~/.config/parley/config.json`. `PARLEY_NO_OPENCODE=1` also turns it off.

## Auto-crop (Screen captures)

Instead of picking an area up front, record the whole screen: tap `⌥⇧S`, or choose **Screen**.
Area and Window captures aren't cropped.
Parley works out where you were gesturing and crops each keyframe to it. While a Screen capture
records, Parley logs:

- **`windows`** in `parley.json`: the on-screen windows, front to back (id, app, bundle ID, title,
  bounds in capture points, layer, frontmost), including the menu bar and the Dock's strip. A
  snapshot is taken at the start, when a click, ink stroke or shortcut starts, when the frontmost
  app changes, at most every 500 ms while the cursor moves and every 2 s otherwise, and stored only
  when the list changed. Each snapshot costs about 0.5 ms. Titles stay in `parley.json`; they never
  go into `summary.md` or the clipboard.
- **`cursor`**: the cursor at up to 15 Hz while it moves, as `[t, x, y]` (normalized), so dwell
  counts.

When the capture finishes, each keyframe gets the slice of the timeline halfway to its neighbours,
and `src/autocrop.rs` weighs what happened in it: ink, clicks, drags and scrolls first, then where
the cursor rested and what changed on screen (a cursor wandering far from the ink is ignored). The
crop is then:

- **the window** holding the activity (two at most, for an arrow from one to the other), including
  a menu it opened and the touched part of the menu bar;
- or, when that window is most of the screen (maximized, full screen), **the activity inside it**
  with some context, its edges moved into nearby white space and past the ends of any lines of
  text they cross (up to the window's edge), so they don't cut words in half;
- or the previous crop, for a keyframe with only talk.

Neighbouring crops that mostly overlap become one, so the sheet doesn't jitter. A crop covering
most of the screen isn't worth it, and the keyframe stays whole.

The bundle then has:

- `frames/frame-XX.png` and `contact-sheet.png`: cropped from the full-resolution frames (Screen
  keyframes are decoded from the 2560 px wide recording), with the ink and keyframe numbers redrawn at the crop's scale;
- `frames-full/frame-XX.png` and `contact-sheet-full.png`: the uncropped versions;
- the crop on `<source>` in `summary.md`, e.g. `cropped_to="Ghostty + Safari" uncropped="frames-full/"`;
- `autocrop` in `parley.json`: each keyframe's crop in points, its kind and reason, and the
  changed regions that fed it.

`parley zoom` crops its cells like the nearest keyframe (`--full` for the whole screen).
`parley reprocess <bundle> --out <dir>` re-runs it on an existing Screen capture from its video.
To turn it off, or change a setting, use `~/.config/parley/config.json`:

```json
{ "autocrop": false }
{ "autocrop": { "padding": 24, "minW": 480 } }
```

### Tuning

`parley autocrop <bundle|latest> --serve --open` opens a playground that runs the same Rust crop as
you move its sliders: each keyframe with its windows, activity, cursor heat, outliers and crop, the
cropped frame, and the cropped contact sheet. **Copy settings** gives the JSON for the config.
Without `--serve` it writes `autocrop/index.html` with the presets only.

The settings were tuned on simulated captures with hand-labelled ideal crops: one maximized
terminal, two windows side by side, an arrow from one window to another, a tiny badge in a huge
window, a menu-bar menu, talk-only keyframes, a dragged window, overlapping windows, thirty seconds
hopping between three windows, a stray cursor, a full-screen app, and a scrolling page.
`scripts/autocrop-corpus.mjs` renders them with Playwright (from `node_modules`), `parley
fixture` builds each into a real bundle through the capture pipeline, `parley autocrop-eval` scores
the crops (coverage of the ink and clicks, overlap with the ideal, context, legibility in the sheet,
stability; `--sweep` searches the settings), and `scripts/autocrop-gallery.mjs` renders a gallery to
judge them by eye:

```sh
bun scripts/autocrop-corpus.mjs /tmp/corpus
for s in /tmp/corpus/*/scenario.json; do
  parley fixture "$s" --out "/tmp/bundles/$(basename "$(dirname "$s")").parley"
done
parley autocrop-eval /tmp/bundles --json /tmp/scores.json   # add --sweep to search
bun scripts/autocrop-gallery.mjs /tmp/gallery /tmp/bundles --scores /tmp/scores.json
```

`autocrop-eval --export src/autocrop-corpus.json` refreshes the corpus the unit tests score.

## iPhone

Plug an iPhone in with a cable (unlocked, trusted) and the picker shows **iPhone** next to Area,
Window, and Screen. Choosing it opens a floating mirror of the
phone on the right of the screen and starts recording:

- The phone's own video is recorded natively (1320×2868 at up to 60 fps on an iPhone Pro Max) with
  your narration from the Mac's microphone, into the bundle as `recording.mov`. Keyframes are
  decoded from that video, never from a screenshot of the mirror. A minute after the capture the
  video is re-encoded to HEVC at the keyframes' 1600 px (see [Keeping captures small](#keeping-captures-small)).
- The laser, ink, pins, and clicks work over the mirror exactly as over a window. The mirror's
  on-screen rect is the capture target, so everything you draw is stored in phone-screen
  coordinates and lands in the right place on the phone keyframes. Move or resize the mirror
  freely; the mapping follows it.
- Press **M** with the mirror focused to flag a moment ("look here"); flags always get a keyframe
  and show as `⚑` in the summary.
- Finish from the island as usual. Unplugging the phone finishes the capture with what was recorded.

Phone bundles are ordinary bundles: `parley.json` adds `"source": "iphone"` and a `device` object
(name, capture `mirror` or `parleykit`, id, native size, screen points and scale, app and version
for SDK recordings), and the target's `mode` is `device`. Keyframes fit a 1600 px long edge
(736×1600 for a 1320×2868 phone); `parley frames` and `parley zoom` extract more frames from the
video when you need them.

### ParleyKit (iOS)

`ParleyKit` (`Sources/ParleyKit`) is a Swift package (iOS 18+) for recording inside your own iOS app:
video of the app with narration, touches and freehand red strokes, markers, and app events on the
same clock, sent straight to Parley on your Mac.

Add this repo as a Swift package dependency (product `ParleyKit`) and attach `.parley()` to your root
view:

```swift
import ParleyKit

WindowGroup { ContentView().parley() }   // three-finger long press starts and stops
Parley.event("Done tapped")              // optional: what the app did, on the timeline
```

The host app needs `NSMicrophoneUsageDescription` in its Info.plist for narration (both capture
methods use the microphone). Set `Parley.shared.narration = false` to record without it.

`Parley.shared.captureMethod` picks how the video is made:

- **`.appFrames`** (default): ParleyKit draws the app's own windows into an H.264 `.mp4` at 30 fps
  and 2× (880×1912 on a 440×956-point phone), with the microphone recorded alongside. There is no
  screen-recording prompt; the microphone asks once and iOS remembers the answer. If it's denied, the
  recording is video only and the timeline says `"audio": false`. The strip and ink are left out of
  the video (Parley on the Mac draws touches and strokes from the timeline), but so is
  anything the app doesn't draw itself: system alerts and permission prompts, and some layers (video
  players, camera previews, some Metal or backdrop effects) may be blank or look different. The
  system keyboard is drawn by another process, so its keys can't be captured: a plain panel labelled
  "Keyboard" stands in for it, following it as it slides (taps on the keyboard never reach the app,
  so they aren't on the timeline either). Sending the app to the background finishes and sends the
  recording.
- **`.replayKit`**: ReplayKit's in-app screen recording, the exact pixels on screen with the strip
  and the keyboard in them. iOS asks "Record screen and microphone?" unless you allowed it in the
  last ~8 minutes, and again after every reinstall.

The timeline records which was used (`"capture": "appFrames"` or `"replayKit"`). With either, the
context records the keyboard: `keyboard: visible` if it was up at the start, and
`keyboard → visible` / `keyboard → hidden` when it comes and goes.

On paired devices, the three-finger trigger turns off iOS's three-finger text-editing gestures in
the app (UIKit's `editingInteractionConfiguration` answers `.none` for the app's windows), because
the same press would otherwise open the Undo · Cut · Copy · Redo bar when a text field is focused.
The cost is that three-finger undo, redo, cut, copy, and paste don't work in that app on a paired
phone. Set `Parley.shared.suppressesSystemEditingGestures = false` to keep them. Unpaired devices
are unaffected.

While recording, a slim strip sits on the right edge (drag its dot to move it up or down or over to
the left edge; it remembers where you left it). From top to bottom: the recording dot (hold it to see
the elapsed time), Draw (tap to turn drawing red strokes on or off), Discard (with a few seconds to
Undo), and Send. Doing the three-finger trigger again also sends. The strip moves like liquid (the
"Liquid morph" prototype): it stretches out of a droplet, pours into
the button you tap to become a status circle, buds the "Sent to …", "Discarded · Undo" or "Mac didn't
answer · Share" bubble off on a neck, and stretches as you throw it. On iOS 26 it's Liquid Glass and
the neck is the glass itself blending; Reduce Motion cross-fades instead.

Drawn strokes are smooth and fade on their own:

- **Sampling.** Every coalesced touch is a sample, at the touch's own timestamp, so a busy main
  thread doesn't make strokes jagged. A one-euro filter (one cutoff from the 2D speed) takes out
  jitter as they come in, and a centered smoothing takes out the rest behind the tip without lag.
- **Look.** The line is a centripetal Catmull-Rom curve, 4.6 pt wide when drawn slowly and down to
  55% when fast (from speed, never pressure, like the Mac's ink), with tapered ends.
- **Drawing.** Finished stretches go into layers that never change, so each touch redraws only the
  live tip, which runs ahead through iOS's predicted touches. Predicted points are dropped on the
  next touch and never recorded.
- **Fading.** A stroke fades out (300 ms, ease-out) 1.5 s after the pen last lifted. Putting the pen
  down again before then holds every stroke on screen, so a circle and then an arrow fade together.
- **Timeline.** It gets the smoothed, unpredicted points, plus `fadeAt` (when the stroke began
  fading) on each stroke that faded during the recording. On keyframes the Mac draws a stroke from
  when it began until 1.2 s after it ended, or with the rest of its mark.

Touches aren't drawn on screen in either capture method. Each touch goes on the timeline (position,
phase, and the label of the element under it) and Parley on the Mac draws taps and swipes from it.

ParleyKit stays completely inert on devices that haven't been configured (no gesture recognizers,
overlay window, network calls, files, or background `URLSession`). To pair your iPhone with this Mac, print a setup link (and
terminal QR code) and open it on the phone:

```sh
parley link --scheme updown [--session ses_…]
# updown://parley?url=http%3A%2F%2F100.64.0.12%3A47777&url=http%3A%2F%2F192.168.1.20%3A47777&token=…
```

`parley link` reads (or generates with mode `0600`) `ingestToken` in
`~/.config/parley/config.json` and defaults to this Mac's Tailscale and LAN IPs on port `47777`.
Opening `<scheme>://parley?reset=1` on the phone clears its Keychain config (`ai.codecaine.parley`).
For cabled USB fallback via `devicectl` (`Documents/Parley`), list the app bundle IDs in
`~/.config/parley/config.json` under `"usbApps": ["com.kitlangton.UpDown"]`.

The Mac answers an upload once it has built the bundle and queued it into the OpenCode session (or
after up to 45 s), so the strip says what happened:

| On the Mac | Reply | The strip |
| --- | --- | --- |
| Queued into the session | `delivered: true, state: "sent"` | Sent to UP DOWN |
| Bundle saved, OpenCode didn't take it (retried from the Mac) | `delivered: false, state: "queued"` | On your Mac · Sends to UP DOWN when it can |
| Still building or sending when the wait ran out | `delivered: false, state: "processing"` | On your Mac · Sending to UP DOWN… |
| Bundle saved, no session for this app (or routing off) | `delivered: false, state: "saved"` | Saved on your Mac |
| Bundle couldn't be built | HTTP 500 | Mac didn't answer · Share |

A queued bundle gets `.deliver.json` and the Mac retries it every 15 s, backing off to 30 min, for
a day (then it's renamed `.deliver-failed.json`; both are logged to `~/Library/Logs/Parley/parley.log`).
The phone doesn't upload it again. Over USB the Mac writes the same reply to `<stamp>.delivery`
before `<stamp>.sent`. Replies without `delivered` (Macs from before this) read as sent.

You can also AirDrop the `.mp4` and `.json` pair to the Mac and run `parley import`:

- Touches become taps and swipes, drawn on keyframes as ripples and finger trails and listed in the
  review timeline. Each tap or swipe is a keyframe candidate, like a click.
- Markers become flags.
- App events (`Parley.event("Done tapped")`) appear in `summary.md` under the keyframe that was on
  screen when they happened (`  · 0:12 app: Done tapped`).

#### Destination and recovery

The original `timeline.json` stores the paired destination in its top-level `session` field.
`context.session`, when the app supplies it, describes the session being viewed and does not choose
the recipient. For example, recording OpenCode Settings while viewing another project's session
can still send to the paired OpenCode iOS coordinator. Automatic Mac ingest resolves the top-level
destination first; without one, it uses the app/session fallback in `resolve_opencode_session`.

When recovering a failed delivery, read that original top-level field and check whether the capture
already arrived before sending again. `parley send --session` explicitly overrides the recipient;
do not fill it from `context.session`. If there is no recorded destination and ownership is unclear,
ask before forwarding. Keep private-project endpoints and recipients unchanged.

#### Sending to an HTTPS endpoint

A setup link can point at a hosted endpoint instead of a Mac, for phones that aren't on your LAN or
tailnet (for example `ledger://parley?url=https%3A%2F%2Fproblems.example.com%2Fapi%2Fparley%2Fledger&token=pbcap_…`).
It speaks the same protocol as the Mac: `GET {url}/health` and `POST {url}/ingest` with a bearer
token, where the body is a 4-byte big-endian timeline length, the timeline JSON, then the MP4. When
any configured URL is `https`, recordings go through a durable outbox instead of the LAN path
(plain `http` URLs keep the direct POST plus USB fallback):

- **Saved before sending.** On Send, the framed payload and a small metadata file (target,
  `recordedAt`, attempts, last error) are written to `Application Support/ScrawlOutbox` (its name from before the rename, so older queued recordings still send). They're
  protected until the phone's first unlock, so uploads can run while it's locked, and excluded from
  backup. The recording never goes to `Documents/Parley` (it's staged in `tmp`) and isn't added to
  `Parley.shared.recordings`. An entry is deleted only after a 2xx.
- **Background upload.** Uploads are file uploads on a background `URLSession`
  (`dev.kitlangton.scrawl.outbox.<bundle ID>`, kept from before the rename), so they survive the app being suspended or killed
  and never load the movie into memory. The session is recreated whenever the app is configured, and
  it picks up uploads still in flight from an earlier launch.
- **Retries.** A 401 or 403 (the link was revoked), a 413 (too large) and any other 4xx except 408
  and 429 (the server rejected these exact bytes) are permanent: the entry stays on disk, marked
  failed, with Share. Anything else (offline, timeouts, 408, 429, 5xx) is retried
  with backoff (15 s, doubling up to 30 min), and immediately when the network comes back, the app
  comes to the foreground, or it launches. An entry never uploads twice at once. The server dedupes
  on person and `recordedAt`, so resending after a lost reply is safe. Opening a new setup link
  retries the entries that failed with the old one.
- **Strip.** While the upload runs on a working network (`NWPathMonitor` says `.satisfied`), the
  strip stays up as a small status circle with a progress ring, saying "Sending…" however long it
  takes. Touches on it reach the app. With no bytes going out for 30 seconds it says "Still
  sending…", never "Queued". When the upload lands it turns into "Sent to …" with a success haptic.
  "Queued · sends when online" (with a success haptic, since the recording is safe on the phone) is
  only for no network or a failed attempt waiting to retry; it leaves after a few seconds, and if a
  retry starts while it's up it goes back to "Sending…". If the upload lands after the strip has
  gone (a new recording took over, it was queued, or the app was in the background), the strip comes
  back briefly with "Sent to …", as soon as the app is in front. Permanent failures say "Parley link
  expired · Ask Kit for a new one", "Too large to send" or "Couldn't send", with Share, which shares
  copies of the recording and leaves the entry queued.
- **Revoked links.** The `/health` check at the start of a recording also goes to the HTTPS
  endpoint. A 401 there shows "Parley link expired" beside the strip, but the recording carries on
  and is kept in the outbox, marked failed, until the link is renewed.

The endpoint rejects bodies over 95 MB, so HTTPS recordings are smaller and capped:

| Capture | Video | Audio | Per second | Cap | At the cap |
| --- | --- | --- | --- | --- | --- |
| `.appFrames` to a Mac | 6 Mbps | 96 kbps | ≈ 0.76 MB | none | — |
| `.appFrames` to HTTPS | 3 Mbps | 96 kbps | ≈ 0.39 MB | 3:00 | ≈ 70 MB |
| `.replayKit` to HTTPS | not settable (est. 8–12 Mbps) | | ≈ 1–1.5 MB | 0:45 | ≈ 45–68 MB |

3 Mbps at 880×1912 and 30 fps is about 0.06 bits per pixel. That's plenty for app UI, which is mostly
static between scrolls and transitions, and the 25 MB of headroom covers the encoder overshooting its
average. Ten seconds before the cap, the strip shows "Length limit · Sending in 10 s" with a warning
haptic, then sends. A payload that's still over the limit is never uploaded: it's marked "Too large
to send" and kept for Share.

Apps with an app delegate can optionally forward background session events, so iOS can relaunch a
killed app to finish reporting uploads. Without this, finished uploads are picked up at the next
launch:

```swift
func application(_: UIApplication, handleEventsForBackgroundURLSession identifier: String,
                 completionHandler: @escaping () -> Void) {
  Parley.handleBackgroundURLSessionEvents(identifier: identifier, completionHandler: completionHandler)
}
```

#### App context

The app can say which screen it's on and add its own key/values, so the agent doesn't have to guess
from pixels. ParleyKit sends only what the app passes in, plus its bundle ID, name, version, and build.

```swift
SettingsView().parleyScreen("Settings › Experimental")   // while visible; restores the previous on disappear
SessionView().parleyContext("session", session.id)       // follows the value; nil leaves it to enclosing views
Parley.screen("Onboarding")                              // or set either one directly (nil clears)
Parley.context("server", "studio")
```

The most recently appeared screen that is still visible wins, so pushed screens, sheets, and tabs
work. The timeline gets `shortVersion`, `context` (values at the start), `contextChanges`
(`[{"t", "key", "value"}]`, `null` when cleared), and `screens` (`[{"t", "name"}]`, the first at `0`).
The bundle keeps them as `context`, `contextChanges`, and `screens` spans (`{t0, t1, name}`), and
`summary.md` (and the prompt queued into OpenCode) shows them:

```xml
<source device="iPhone" app="OpenCode" version="1.4" build="354" screen="Sessions" />
<bundle path="/…/20261014-101500.parley" />
<context>
    - server: studio
    - session: ses_3f…
</context>

<moments count="4">
    <moment n="1" t="0:01">
        <image>/…/20261014-101500.parley/frames/frame-01.png</image>
        <said>
            So here.
        </said>
    </moment>
    <moment n="3" t="0:08" screen="Settings › Experimental">
        <image>/…/20261014-101500.parley/frames/frame-03.png</image>
        <action>tapped “Back”</action>
        <events>
            - 0:09 server → mini
        </events>
        <said>
            Go back.
        </said>
    </moment>
    ...
</moments>
```

### Headless ingest server (`parley serve`)

On an always-on Mac (such as a Mac Studio reachable over Tailscale), run `parley serve` to accept
authenticated ParleyKit uploads, build `.parley` bundles, and route them straight into local
OpenCode sessions without running the GUI app:

```sh
parley serve [--port 47777] [--usb]
```

## Export as video

`parley export` turns a bundle into one shareable `.mp4`: H.264 (`--hevc` for HEVC) with AAC audio in
sync, the red ink, pins, laser and click ripples burned in at the times they happened, cropped to
where the activity was. It runs in `parley-helper` on AVFoundation (hardware decode and encode, Core
Image for the crop, Core Graphics for the ink), so nothing is decoded into Rust and ffmpeg isn't
needed.

```sh
parley export latest                              # ~/Movies/Parley/<bundle>.mp4
parley export latest --out demo.mp4 --zoom        # with Screen Studio-style auto-zoom
parley export latest --crop full --size 1280      # whole capture, 1280 px long edge
parley export latest --crop 0.1,0.2,0.6,0.5       # x,y,w,h as fractions, or pixels of the video
```

- **Crop** (`--crop auto|full|x,y,w,h`): `auto`, the default, is auto-crop's whole-recording crop for
  Screen captures and everything for window, area and iPhone captures. The output keeps the crop's
  aspect with even sides, is capped at `--size` (1920) on its long edge, and is never scaled up.
- **Zoom** (`--zoom`): the camera eases to ~1.5–1.8× toward clicks, drags, marks and laser points,
  holds while activity stays nearby (2.5 s after the last), follows the cursor once it leaves a
  central safe zone, and eases back out. It never starts a zoom while the cursor is travelling fast.
  The path is a pure function of the bundle (`src/export/camera.rs`, critically damped springs,
  no bounce); the helper only renders each frame's rectangle.
- **Audio**: `audio.wav` starts where the video does (`videoOffsetMs`); a cabled iPhone's movie
  uses its own audio track. `--no-ink` and `--no-clicks` leave the annotations out, `--fps` sets the
  rate (default 60 for a 60 fps recording).
- **Menu**: with **Video export** on in Settings › Recording (`"videoExport": true` in
  `~/.config/parley/config.json`, default off), the menu shows **Export Last Capture as Video…**. It saves to `~/Movies/Parley/<name>.mp4`, shows progress
  beside the menu bar icon, and reveals the file in Finder. The command works without the flag.

## Keeping captures small

Captures are kept forever unless you pick a limit. With a limit, the app cleans up shortly after
launch and then hourly, at low priority, and logs what it did:

- **Video, audio and full-size frames** (`recording.mp4`/`.mov`, `audio.wav`, `frames-full/`),
  plus the `zoom/` sheets made from them, go to the Trash after `mediaDays`, as one `<bundle> media`
  folder. The prompt (`summary.md`, `parley.json`, `contact-sheet.png`, `frames/`) stays, so
  pasting and reading still work; `parley zoom` says the video was cleaned up.
- **Whole bundles** go to the Trash after `bundleDays`.
- **Keep recordings** in Settings › Storage picks Forever (the default), Video for 7 Days (bundles
  30) or Video for 30 Days (bundles 90). It's stored as `"retention": {"mediaDays": 7, "bundleDays": 30}` in
  `~/.config/parley/config.json`; `null` or a missing field keeps forever. The same pane shows how much the captures
  take and opens the folder in Finder.
- Never touched: a bundle under a day old or changed in the last day (a copy just arrived from
  another Mac, a zoom), one whose media is still copying (`.media-pending` there, `.media-sending`
  here; a marker over a day old is ignored), one being recorded or re-encoded, and one with a
  `.pinned` file (`parley pin`, `parley pin --off`).
- **iPhone video** from the cable is ~18 Mbps at 1320×2868. A minute after the capture (after any
  copy to another Mac finishes, and never during a recording) `parley-helper shrink` re-encodes it
  to HEVC at a 1600 px long edge, audio copied as is and every frame at its original time, and
  swaps it in place: a 4.5-minute capture goes from 750 MB to 72 MB in about 20 s. One pass a day
  shrinks any native iPhone video that was missed.

`parley clean --dry-run` prints what a pass would do now.

## Transcription

On macOS, Parley transcribes narration with **Deepgram nova-3** by default (`"transcriber": "deepgram"`):

- The key is `DEEPGRAM_API_KEY` from the environment, else from `~/.config/codecaine/env` (`KEY=value` lines).
- The key goes to `curl` on stdin only. It never goes in arguments, a log or an error.
- No key, no answer within 120 s, an error or an empty result means Apple Speech transcribes that recording, and the transcript's `"fallback"` says why. Settings › Recording names the engine in use and shows why until the next Deepgram success.
- Dictate uses the same speech path (`src/shared/speech`), unless `"transcriber"` is `"apple"`.
- The transcript says `"source": "deepgram:nova-3"`, with measured word times.

Apple Speech is the fallback. Apple Speech runs on device: Apple's
SpeechAnalyzer on macOS 26, or the older on-device `SFSpeechRecognizer` on macOS 15. On macOS 15
onboarding asks for Speech Recognition, and Dictation's on-device model has to be on the Mac (System
Settings › Keyboard › Dictation); Apple Speech never uses Apple's servers. Every engine reports when
each word was spoken. The word timings drive two things:

- **Text per keyframe.** Each keyframe's text runs from the start of the clause in progress when
  its moment began (the action, the transition, or the spoken cue) until the next keyframe, so the
  transcript is split at sentence and clause boundaries, in order, with nothing repeated or lost.
- **Spoken cues.** Saying "now", "here", "look", or "watch" is a deliberate cue: if the screen
  changes around the word, that settled view becomes a keyframe; otherwise the frame as you said it.
  A cue only cuts a keyframe if its image differs from every keyframe already chosen, so talking
  over an unchanged screen still produces one frame. "This", "that", "these", "those", "see", and
  "there" count only when they coincide with a change, because they are usually filler. Speech
  pauses never cut keyframes.

### Deepgram, Apple or Hex

Pick the engine in Settings › Recording › **Engine**. Apple Speech prepares its language model
automatically. If you use Hex
(2.2 or later, running), Parley can transcribe with it instead and with whichever model Hex has
ready: Settings › Recording › **Transcription** → **Hex**, then pick a model under **Hex model**.
Or in
`~/.config/parley/config.json`:

```json
{ "transcriber": "hex", "hexModel": "whisper_large_v3_turbo", "hexLanguage": "nl" }
```

`"transcriber"` is `"deepgram"` (default on macOS), `"apple"`, `"hex"` or `"command"` (below); `hexModel` defaults to the
first ready one of `parakeet_unified_en`, `parakeet_v3`, `parakeet_v2`, `whisper_large_v3_turbo`.
Parley never downloads or prepares a Hex model: install it in Hex first.

**Language** in Settings › Recording picks the language Apple Speech transcribes; **Automatic**
(the default) follows the Mac's language. In config it's `"appleLocale"`, e.g. `"zh-TW"` for
Traditional Chinese (Taiwan). Parley downloads that language's model in the background, and a
language this Mac doesn't support falls back to Automatic (Settings names the one it uses).

**Hex language** in Settings › Recording (or `"hexLanguage"` in config) sets the language
code sent to Hex. It defaults to `en` to preserve existing behavior; use `nl` for Dutch or
`auto` for automatic detection when the model supports it. Press Return or Apply to save;
a blank field resets to `en`. Codes are not restricted to a list in Parley: Hex validates
model/language support. If Hex rejects a language/model combination, Parley uses the existing
Apple Speech fallback. This setting does not inherit Hex's dictation language. Whisper uses the selected
language to guide recognition; models such as Parakeet v3 determine language from audio
and ignore the hint.

- Hex is optional. When it isn't running, **Hex** is greyed out as "Hex (not running)" and Parley
  uses Apple, whatever the saved preference. If Hex fails on a recording, that recording falls back
  to Apple Speech (see `~/Library/Logs/Parley`).
- Hex returns text without word times, so Parley sends each stretch of speech separately and
  spreads its words across it by length. The transcript says `"source": "hex:<model>"` and
  `"estimated": true`; because those times are approximate, spoken cues ("now", "here") don't cut
  keyframes from a Hex transcript. Marks, clicks, laser and scene changes still do.
- `parley hex status` shows whether Hex is connected, its ready models and what the next recording
  will use. `parley reprocess <bundle> --out … --transcriber deepgram|hex|apple|command` (also
  `parley import`) picks an engine for one run.

### Your own model (command)

Any other local model (whisper.cpp, MLX Whisper, faster-whisper, Parakeet, a Core ML model…) can
transcribe through a small wrapper program. Parley runs it on the recording's audio and reads a
JSON transcript from its stdout; it knows nothing about the model, adds no network requests and
doesn't sandbox the program. In `~/.config/parley/config.json` (Settings shows **Command** once it is set; editing it
stays in the file):

```json
{
  "transcriber": "command",
  "transcribeCommand": ["/Users/me/bin/whisper-parley", "--model", "large-v3-turbo", "{audio}"],
  "transcribeTimeoutSeconds": 600
}
```

- `transcribeCommand` is an argv array run directly: no shell, quoting, `~`, variables or globbing.
  `argv[0]` must be an absolute path. Every `{audio}` in the other arguments becomes the audio path;
  without one, the path is the last argument. Put your model's language in it too (`--language nl`):
  Settings' **Language** is Apple Speech's alone. These keys are read on their own, so a mistake in
  them never resets the rest of the config.
- `transcribeTimeoutSeconds` is optional, a positive number of seconds: by default the limit is
  `max(300, 60 + 10 × audio seconds)`, wall clock from the start, model loading included.
- The program gets the whole recording as one 16 kHz mono 16-bit WAV, `PARLEY_TRANSCRIBE_VERSION=1`
  and `PARLEY_AUDIO=<path>`, stdin `/dev/null`, and its own process group. Its stderr is discarded.
  It must not change the audio, daemonize or leave processes behind, and must cope with two runs at
  once. On timeout or more than 8 MiB of output Parley kills the group.
- It exits 0 and prints exactly one JSON object:

  ```json
  {
    "version": 1,
    "model": "whisper-large-v3-turbo",
    "text": "Click here.",
    "segments": [{ "t0": 300, "t1": 980, "text": "Click here." }],
    "words": [{ "t0": 300, "t1": 610, "text": "Click" }, { "t0": 640, "t1": 980, "text": "here." }],
    "estimated": false
  }
  ```

  `version` (the integer 1) and `text` (empty means no speech) are required; the rest may be
  omitted or `null`, and unknown fields (or a `model` or `estimated` of another type) are ignored. Times are integer milliseconds from the first
  sample. `segments` and `words`, when given, cover the whole text. `estimated` is `false` only if
  the word times were measured (by the recognizer or an aligner); it defaults to `true`, and spoken
  cues only cut keyframes from measured words. Without `words`, Parley spreads the text over the
  segments (or the whole recording) and marks those times estimated, as it does for Hex.
- Spans may overlap or be zero-length; Parley sorts them by `t0`. Ends up to 500 ms past the audio
  are clamped. A negative, fractional or reversed span, or one further past the end, makes Parley
  drop that array and keep the text, spreading it as above when `words` are dropped.
- The transcript says `"source": "command:<file name of argv[0]>"`. Anything else going wrong (a
  malformed `transcribeCommand` or timeout, the program missing, a non-zero exit, a timeout, invalid
  JSON, another version) means Apple Speech transcribes that recording. Each problem is one line in
  `~/Library/Logs/Parley` (a malformed config only once), never with the program's output,
  arguments or what was said.

## Helper

`parley-helper` is a small Swift executable built by `build.rs` from `helper/` and shipped inside
`Parley.app` next to `parley`. It owns the Swift-only or unbound Apple frameworks: SpeechAnalyzer,
CoreMediaIO/AVFoundation iPhone capture with the mirror window, AVFoundation movie decoding, and the
SwiftUI welcome window (`onboarding`).
Parley runs it as a subprocess (JSON on stdout; `stop`/`cancel` on stdin for the mirror). Run it
directly to test a piece in isolation:

```sh
target/debug/parley-helper devices
target/debug/parley-helper permissions
target/debug/parley-helper transcribe audio.wav
target/debug/parley-helper frames recording.mov --out-dir /tmp/f --at 1000,2000 --max-edge 1600
target/debug/parley-helper shrink recording.mov --out /tmp/small.mov --max-edge 1600
target/debug/parley-helper export plan.json   # the plan `parley export` writes (src/export)
target/debug/parley-helper permission-panel --permission screen-recording --preview   # the drag card, no grant polling
```

`permission-panel --permission screen-recording|accessibility [--from X,Y,W,H]`
(`--from` is the button's frame in global top-left points) prints JSON lines: `docked`, `dropped`,
then `granted` or `cancelled` with a `reason` (`back`, `settings-closed`, `no-settings-window`,
`parent`, `timeout`), and exits. On stdin it takes `cancel`, `back` and `granted`.
`permission-panel --check P` prints `{"granted":…}` from a fresh process. `permission-panel --plan --settings
X,Y,W,H --visible X,Y,W,H` prints where the card would dock (`below`, `inside`, `right`, `left` or
`clamped`); `scripts/check-permission-panel-dock.sh` checks the cases.

## Testing

```sh
taskpolicy -c utility cargo test -j 3 --offline -- --test-threads=2
./scripts/install-dev-app.sh
```

Test in Parley Dev.app (`⌃⌥S`), never in the live Parley.app.

- **iPhone:** connect a phone, press `⌃⌥S` in Parley Dev, click the iPhone chip, talk, draw over the mirror, press M,
  Finish. Inspect the bundle's `summary.md`, `parley.json` (`source`, `device`), contact sheet, and
  frames.
- **ParleyKit:** `parley import` on a recording and its timeline (or hand-write a timeline for any
  phone video), then check the ripples and trails on frames and the app-event lines in the summary.
  `swift test` runs the outbox tests on the Mac against a `URLProtocol` stub of the ingest endpoint
  (persisting, retry classification, resends, deletion only on 2xx, and what the strip says through
  slow uploads, no network, and retries).
- **Transcription:** `parley-helper transcribe <wav or movie>` prints words with timings;
  `parley reprocess <bundle> --out …` reruns transcription and keyframe selection on a real bundle.

## License

MIT. See [LICENSE](LICENSE).

### THIRD_PARTY

`helper/PermissionPanel.swift` adapts code and tuning from two MIT-licensed projects:

- [AskForPermission](https://github.com/riko2chen/AskForPermission), Copyright (c) 2026 Riko: the
  flight along a quadratic Bézier, waiting for the System Settings window to settle, following it
  through the window server, and the race that resolves a drop.
- [PermissionFlow](https://github.com/jaywcjlove/PermissionFlow), Copyright (c) 2026 小弟调调: the
  Privacy pane deep links and macOS 27's "Device Control and Data Access" name for Accessibility.

Both are under the MIT License: permission is hereby granted, free of charge, to any person
obtaining a copy of this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to use, copy, modify,
merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to
whom the Software is furnished to do so, subject to the following conditions: The above copyright
notice and this permission notice shall be included in all copies or substantial portions of the
Software. THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED,
INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES
OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
