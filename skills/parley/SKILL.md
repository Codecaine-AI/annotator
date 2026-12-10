---
name: parley
description: Read and dig into Parley screen captures (called Scrawl before the rename), where someone recorded their screen while talking, clicking and drawing red marks on it. Use whenever a message contains a Parley or Scrawl capture (a `<parley_capture>` or `<scrawl_capture>` block, an older `[parley 0:12 · App “Window” · /path/to/….parley]` or `[scrawl 0:12 · App “Window” · /path/to/….scrawl]` line, a `.parley` or `.scrawl` bundle path, or a contact-sheet.png from one), when the user says "look at my parley" or "look at my scrawl" or refers to something they just recorded or drew, or when you need the `parley` CLI (formerly `scrawl`) to zoom into a moment, pull frames, send a capture to a session, or export one as video.
---

# Parley captures

Parley records someone's screen, voice, clicks and red ink, then packs the result into a `.parley` folder (a bundle). They send it to show you a problem instead of describing it, so the capture is the bug report. Read it closely before you answer, and don't ask them to explain again what the capture already shows. If something is unclear, look closer with `parley zoom` first.

Captures made before the rename are `.scrawl` folders with `scrawl.json` in place of `parley.json`, and their paste is a `<scrawl_capture>` block. Read them the same way: every `parley` command takes them too.

## What a paste looks like

```xml
<parley_capture id="parley-1792432139176" duration="0:33">
    <instructions>
        First, open /Users/me/Library/Application Support/parley/captures/parley-1792432139176.parley/contact-sheet.png.
        It shows every moment on one image, numbered by the white chip in its corner. ...
    </instructions>

    <source app="OpenCode" window="Settings" cropped_to="OpenCode" uncropped="frames-full/" />
    <bundle path="/Users/me/Library/Application Support/parley/captures/parley-1792432139176.parley" />

    <moments count="4">
        <moment n="1" t="0:04">
            <image>/Users/me/Library/Application Support/parley/captures/parley-1792432139176.parley/frames/frame-01.png</image>
            <action>clicked button “New tab”</action>
            <said>
                Command T makes a new session, but here it should make a tab.
            </said>
        </moment>
        <moment n="3" t="0:10">
            <image>/Users/me/Library/Application Support/parley/captures/parley-1792432139176.parley/frames/frame-03.png</image>
            <action>flagged this moment</action>
            <marks>
                - 0:09 circled
                - 0:10 pin 1
            </marks>
            <said>
                It says command shift B makes a new tab.
            </said>
        </moment>
        ...
    </moments>
</parley_capture>
```

- `<source>` names the app and window recorded, and the crop. `<bundle path>` is the bundle folder.
- `<instructions>` names the contact sheet by its absolute path and asks you to open it first. Do: the text is only what was said and done, and a problem can show in a frame without being marked or mentioned.
- Each `<moment>` is a keyframe. `n` is the number on its image's white chip, and `t` is its time.
  - `<image>` is its frame file, by absolute path, and `<action>` is what cut it (a click, a tap, a flag, a screen change).
  - `<marks>` lists the red ink drawn on that screen. `<events>` lists app events and, with app state on, clicks, keys, drags and windows.
  - `<said>` is what they said while it was on screen.
- A `screen="…"` on a moment means the app reported a new screen.
- Optional sections near the top: `<destination>` (the session Parley sent it to), `<app_shots>` (the command that prints a keyframe's app state, see below), `<context>` with app values, `<note>`, and `<no_transcript>`.
- The text has no coordinates. The images show where.

When you answer, refer to moments as "#3 (0:10)", so the person can find them on the contact sheet.

## Reading a bundle

1. Open `contact-sheet.png` first, at the path the `<instructions>` give. It shows every keyframe in time order, left to right and top to bottom, each with its number `N` in a small white chip in a top corner (the `n` of its `<moment>` in `summary.md`).
2. Read the transcript lines next to it. Speech recognition mishears names and code terms, so trust the screen when the two disagree.
3. Open `frames/frame-NN.png` for any keyframe you need at full size (`frame-03.png` is #3). When `<source>` has `cropped_to`, the uncropped screens are in `frames-full/`.

The person can pause a recording (Esc) and resume it (the record shortcut); a second Esc while paused cancels it. Paused time is cut out of the video, the audio, the transcript and every time in the bundle, so times run on without a gap. A sudden change between two keyframes can be a pause.

What the drawings mean:

- Red strokes, circles, underlines and arrows are the person's marks, and they point at the problem. Marks drawn on the same screen all show on one keyframe. The text lists them in drawing order with their times; the image shows only the ink, so use `parley zoom --mark` to see which ink is which.
- A red disc in a white ring with a white number is a pin: a deliberate "here". Pins are numbered 1, 2, 3 in the order they were dropped in the whole recording, and the text calls them `pin N`. A pin number is not a mark number: `parley inspect --marks` lists each pin's mark id (`m3`), and `parley zoom --mark m3` zooms to it.
- A ripple around the cursor shows a click or tap, and a finger trail shows a swipe.
- A glowing red trail that tapers off is the laser pointer, used to point without leaving a mark.

Other files: `parley.json` is the full manifest (keyframes, `marks` with shape and box, `events`, `transcript.words` with times, app `context`, and `autocrop`). `recording.mp4` or `recording.mov` and `audio.wav` are the source media. A `.media-pending` file means the video is still being copied from another Mac. `appshots/` holds the app state of Mac captures: `shot-NN.json` is one window's app, title, URL and text outline (`tree`), `timeline.json` says when each was seen, and a keyframe's `appshot` in `parley.json` names its file. It stays after the video is cleaned.

## The parley CLI

`parley` is the app's own binary (Parley.app, or upstream's Scrawl.app). If `command -v parley` finds nothing, use `/Applications/Parley.app/Contents/MacOS/parley` (or upstream's `/Applications/Scrawl.app/Contents/MacOS/scrawl`), and tell the person they can put it on PATH with Install in the app's Settings › Agents. Parley Dev.app's command is `parley-dev`, with its own captures. It runs only on the Mac with Parley installed. Anywhere else, read `contact-sheet.png`, `frames/` and `parley.json` (`scrawl.json` in an old bundle) directly. Every command takes a bundle path, and most default to `latest`, the newest capture. Quote the path, because it usually contains `Application Support`.

### Look closer at a moment

Use `zoom` when the problem is motion (an animation, a jump, a flicker) or happens between keyframes, or when you can't tell what a mark points at:

```sh
parley zoom <bundle> --at 0:21                 # a time, M:SS or seconds
parley zoom <bundle> --at "the width changes"  # or a phrase they said
parley zoom <bundle> --at 0:21 --span 1 --frames 16 --full
parley zoom <bundle> --mark m2                 # a mark id from parley inspect --marks
parley zoom <bundle> --mark 1 --frame 4        # keyframe #4's first mark in drawing order
```

It prints the path of a PNG sheet of frames around that moment, the time of each cell, and what was said. Open the PNG and look at it before you act on the feedback. `--span` is the seconds covered (default 2, a quarter of it before the moment), `--frames` the number of cells (default 12), and `--full` shows the whole screen instead of the crop. The cells are numbered from #1 within the sheet, so those numbers aren't keyframe numbers.

`--mark` takes a mark's id (`m2`), or its number in drawing order on a keyframe, and centres the sheet on the time it was drawn, with only that mark's ink, drawn whole from the moment it starts. `parley inspect <bundle> --marks` lists every mark (`#2 ✎② 0:09 marked (2 strokes) · m2`: keyframe, number, time, shape, what it was drawn on, id), and `--marks --json` gives the same as JSON.

### Measure sizes and spacing

When the person talks about size, width, height, spacing, a gap, padding, alignment, or something that looks too big, too small or off, measure it before you answer or change code. Never estimate a size from the image.

1. Find the keyframe that shows the component, from their words and their marks.
2. Pick a point on the component's surface, or a region around the parts to compare. Give each as fractions of that keyframe's image (`frames/frame-NN.png`), from 0 to 1. On a flat fill, a point a few pixels off finds the same box.
3. Run `parley measure`:

```sh
parley measure <bundle> --frame 3 --at 0.42,0.31                # the box that holds the point (no gaps)
parley measure <bundle> --frame 3 --region 0.1,0.2,0.9,0.6      # every box in the region and the gaps between them
parley measure <bundle> --frame 3 --at 0.42,0.31 --json
```

A point gives one box and no gaps. For a gap, a padding or the distance between two parts, draw a region around both and read `gap`. A region over text gives one box per word (a one-letter word can join the next), so draw the region tight around the parts you compare.

Put a point on the component's fill, not on its text. A point is measured with four pixels close to it, so one noisy pixel of the recording does not decide the box. Every `note:` line says what the box is, so read them before you use the size. The notes flag the known traps, not every wrong box: check each box against the keyframe image before you use it.

- `the point was on text, a glyph or a thin line: this is the surface around it`: the point was on a label, in the hole of a letter such as "o", or on a divider. The box is the surface next to it. A point on a faint 1 px border can get the `more than one color` or `not a solid shape` note instead.
- `this is a small part under the point`: a part under 12 pt on a side, such as a 3 to 8 pt status dot, a count badge, an icon or a pill, measures itself. For the surface it sits on, move the point off it. A dot that sits on an icon or an avatar can give the surface round them instead: then measure it with a tight region.
- `the point is on text, an icon or a line inside this box`: the box is the component. The point was not on its fill.
- `the box ends at lines`: a list row between dividers, a table cell or an outlined card. The box is the fill between the lines. A faint line lets it run on, so check it against the image.
- `more than one color borders this box`: a panel between other panels, or a gradient fill, which gives only a part of the component. Check it with a tight region.
- `the box includes a border, a shadow or a part against its fill`: the box has them, and the note gives the size of the fill alone.
- `no box: the point is on the page background`: use a region for the parts on it.
- `box N touches the region edge and may be cut off there`: the size is only what the region holds. Draw a wider region.
- `the box is a thin strip`: under 6 pt on one side. It can be a stroke of a letter or a slice of the component, not all of it. Check it against the image, or use a region.
- `the box covers over half the image`: the component's edge was too faint to find, such as a white card on a near-white page. The box is not the component: draw a tight region around it.
- `points close to this one give other boxes`: the point is at an edge, or on text or a small part. The box is the point's own. Check it against the image, or put the point well inside the fill.
- `points close to this one give this box, and the point itself gave W×H`: the point was on text, a small part or noise in the recording. The box is the one its neighbors give. Check it against the image, or use a region.
- `the box is a glyph or a thin line, not a component`: the point was on text or a line and no surface was found round it. Do not use the size: put the point on the component's fill.
- `no box: the point is on text or a thin line and no surface was found around it`: there is no size. Put the point on a fill.

How to read the output:

- On a part with a clear edge, a point and a region usually give the same box within 1 to 2 px, with and without the movie. With a border, both give the box with its border when the page has another color. They can differ:
  - On a white card on a near-white page, or one with a faint 1 px border, a point can give the whole window. Then trust a tight region.
  - Neither mode measures a small chip or tag whose fill is close to the page color, such as a code chip in a chat. A region gives its text, and a point can give the whole window. Read its size in the source code, or give the text's size and say so.
- Text over 20 pt tall, such as a title, is a part of its own: a point on a letter can give that letter with no note. Put the point on the fill round the title, or use a region.
- A region joins parts up to 1.5 pt apart into one box, so two boxes that close show as one. A point on each gives each box.
- Rows split by clear dividers: a point in a row gives that row. A region over the rows gives the whole list as one box, because the dividers join them. With faint dividers, a point in a row can give the whole window, and a region gives the parts inside the rows: measure a row's height from the gap between the parts of two rows.
- A region shows at most 30 boxes and says how many it left out. A shown box next to a left-out one gets no gap, so draw a tighter region.
- `no boxes found` names the cause: one plain color, or only parts under 6 pt on a side (a thin line, small text). Neither mode measures a line under 6 pt thick: read its width in the source code.
- A faint 1 px border can give the area past it, up to the whole window. The note says the box ends at lines or has more than one color round it: check the box against the image, and try a second point or a tight region.
- Sizes come in pt, which match SwiftUI points and CSS px at 100% browser zoom, and in px of the recording (not the screen's pixels). Positions are in the full recording frame, which the keyframe image is a crop of, so read sizes and gaps rather than positions. An iPhone capture without a screen size (every cabled iPhone capture) gives px only. One of its notes says which px per pt the size limits used, an estimate from the frame's size (2 or 3 on an iPhone): divide the px by it for a rough pt value, and say that it is an estimate. Compare each pt value with the project's design tokens, such as its spacing scale and max widths, and name the token that fits or the one it misses. When the source code sets the value, read it there too: the measure shows what rendered on screen.

### Other commands

```sh
parley inspect <bundle>               # summary.md, the text above
parley inspect <bundle> --json        # parley.json
parley inspect <bundle> --marks       # the marks, numbered as in the text [--json]
parley appshot <bundle>               # each keyframe's app, window, URL and tree size [--json]
parley appshot <bundle> --frame 2     # keyframe #2's window as a text outline [--json]
parley frames <bundle> --from 0:04 --to 0:06 [--fps 4]   # plain PNGs of a range; prints their paths
parley send <bundle> --session ses_…  # queue the capture into an OpenCode session
parley send <bundle> --clipboard      # copy the summary text to the clipboard
parley export <bundle> [--out demo.mp4] [--zoom] [--crop auto|full|x,y,w,h] [--size 1920]
```

- `appshot` prints what the app itself knew about the window a keyframe shows: use it when the picture leaves a name, a label or a URL unclear, or to find the element to change. `<bundle>` can be the capture's id from the `<app_shots>` section. The outline is one element per line, indented by depth, such as `button "Save" #save` (role, label, identifier). A text field shows its name, never what was typed in it, and a URL has no query. A header's `cut: nodes` (or `depth`, `bytes`, `timeout`) means the outline stops early. `no app shots in this capture` means it was made with app state off or on Windows; a keyframe without a shot says which window it expected.
- `zoom` and `frames` write into `<bundle>/zoom/`. Leave the rest of the bundle as it is, because Parley manages those files and cleans them up.
- `send` without `--session` goes to the session the capture was addressed to (the `<destination>` section), and otherwise to the most recently active session. With a recorded destination it refuses a different `--session` unless you pass `--reroute`, so check with the person before rerouting.
- `export` writes one `.mp4` with the ink and clicks burned in and the audio in sync (default `~/Movies/Parley/<bundle>.mp4`). `--zoom` eases in toward the activity. `--no-ink`, `--no-clicks`, `--hevc` and `--fps` are also available.
- Captures are kept forever unless the person set a limit in Settings › Storage. Once video and audio are cleaned, `zoom`, `frames` and `export` can't read the video, but `frames/`, the contact sheet, `parley.json` and `appshots/` remain.
- `parley <command> --help` lists every flag, and `parley skill` prints this guide as the installed version knows it.
