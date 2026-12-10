# Design-system copy

These files are a copy of `@codecaine-ai/design-system` 0.2.2 (commit `da50dfa`), because the
viewer is a static page with no build step and services-01 has no design-system checkout:

- `fonts.css` from `css/fonts.css`, `fonts/` from `fonts/` (the woff2 files and their OFL licenses)
- `tokens.css` from `dist/css/tokens.css`
- `layout.css` from `css/layout.css`

Do not edit them. To take a token change, run `bun scripts/sync-design-system.ts <design-system folder>` in
`server/`, which copies the same files again. The viewer serves them at `/ds/*.css` and `/fonts/*.woff2`
(`src/viewer.ts` STATIC).
