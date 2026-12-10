// bun dev: run the hub on this machine with no .env, no key and no token from outside.
// It keeps everything in server/.data/ (git ignores it): a transcripts database made from
// schema.sql, a share folder with its marker, a local files folder, and a config folder with a
// tokens.json for one dev device. The dev device's token is made once, at random, and kept in
// .data/config/dev-token (mode 600); this script prints its path, never the token.
// The hub listens on 127.0.0.1:18797 over plain HTTP (HUB_TLS=off, which main.ts allows only on
// loopback addresses), and the viewer on 127.0.0.1:18798.
import { Database } from "bun:sqlite";
import { createHash, randomBytes } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const root = join(import.meta.dir, "..");
const data = join(root, ".data");
const share = join(data, "share");
const config = join(data, "config");
for (const dir of [data, share, config]) mkdirSync(dir, { recursive: true, mode: 0o700 });
const marker = join(share, ".transcriber-hub-share");
if (!existsSync(marker)) writeFileSync(marker, '{"share":"dev"}\n');

const dbPath = join(data, "transcripts.sqlite");
if (!existsSync(dbPath)) {
  const db = new Database(dbPath, { create: true, strict: true });
  db.run(readFileSync(join(root, "schema.sql"), "utf8"));
  db.run(`insert into devices(device_id, name, owner, "from") values ('dev-device', 'Dev', 'dev', '2000-01-01')`);
  db.close();
}

const tokenPath = join(config, "dev-token");
if (!existsSync(tokenPath)) {
  const token = randomBytes(32).toString("hex");
  writeFileSync(tokenPath, `${token}\n`, { mode: 0o600 });
  const hash = createHash("sha256").update(token).digest("hex");
  writeFileSync(join(config, "tokens.json"), `${JSON.stringify({ [hash]: "dev-device" }, null, 2)}\n`, { mode: 0o600 });
}

console.log(`dev hub: http://127.0.0.1:18797 (device token in ${tokenPath}), viewer: http://127.0.0.1:18798`);
const child = Bun.spawn(["bun", "--watch", join(root, "src/main.ts")], {
  cwd: root,
  stdio: ["inherit", "inherit", "inherit"],
  env: {
    PATH: Bun.env.PATH ?? "/usr/bin:/bin",
    HOME: Bun.env.HOME ?? root,
    HUB_HOSTS: "127.0.0.1",
    HUB_PORT: "18797",
    HUB_VIEWER_PORT: "18798",
    HUB_TLS: "off",
    HUB_DB: dbPath,
    HUB_SHARE: share,
    HUB_FILES: join(data, "files"),
    HUB_CONFIG: config,
    HUB_NAS_STATUS: join(data, "nas-status.json"),
  },
});
for (const signal of ["SIGINT", "SIGTERM"] as const) process.on(signal, () => child.kill(signal));
process.exitCode = await child.exited;
