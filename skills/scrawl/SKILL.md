---
name: scrawl
description: The old name of the Parley skill. Scrawl captures are Parley captures. Use whenever a message contains a Scrawl or Parley capture (a `<scrawl_capture>` or `<parley_capture>` block, a `[scrawl 0:12 · App “Window” · /path/to/….scrawl]` or `[parley 0:12 · App “Window” · /path/to/….parley]` line, a `.scrawl` or `.parley` bundle path, or a contact-sheet.png from one), or when the user says "look at my scrawl". Then follow the parley skill.
---

# Scrawl is now Parley

Scrawl was renamed Parley. This skill is an alias: read and follow the `parley` skill (`skills/parley/SKILL.md`, or `parley skill` prints it).

- The command is `parley` (`parley-dev` for Parley Dev). There is no `scrawl` command in Parley.app.
- A `.scrawl` bundle with `scrawl.json` and a `<scrawl_capture>` paste is a capture made before the rename. Every `parley` command opens it.
