// Copy the design-system files the viewer loads into viewer/ds/ (see viewer/ds/README.md).
//   bun scripts/sync-design-system.ts <design-system folder>
import { copyFileSync, mkdirSync, readdirSync } from "node:fs";
import { join } from "node:path";

const from = process.argv[2];
if (!from) throw new Error("usage: bun scripts/sync-design-system.ts <design-system folder>");
const to = join(import.meta.dir, "../viewer/ds");
mkdirSync(join(to, "fonts"), { recursive: true });
copyFileSync(join(from, "css/fonts.css"), join(to, "fonts.css"));
copyFileSync(join(from, "dist/css/tokens.css"), join(to, "tokens.css"));
copyFileSync(join(from, "css/layout.css"), join(to, "layout.css"));
for (const name of readdirSync(join(from, "fonts")))
  if (name.endsWith(".woff2") || name.startsWith("OFL-")) copyFileSync(join(from, "fonts", name), join(to, "fonts", name));
console.log(`copied the design-system files into ${to}`);
