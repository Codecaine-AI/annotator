// The daily backup covers the work trail: the copy's manifest counts the new tables, the rest file
// holds their rows, every file of an annotation or app shot lands on the share at files/<path>,
// and the restore check and the JSONL checks pass on it and fail when a file goes missing.
import { afterEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { gunzipSync } from "node:zlib";
import { makeBackup, type Day } from "../src/backup.ts";
import { createHub } from "../src/hub.ts";
import { migrate } from "../src/migrate.ts";
import { NOON_BEFORE, post, record, sha, world, type World } from "./support.ts";

let w: World;
afterEach(() => w?.close());

const DAY = "2026-11-20" as Day;
const png = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);

/// A world whose files folder is local (not on the share), with one record of each kind.
async function filled(opts: { migrate?: boolean } = {}) {
  w = world();
  if (opts.migrate ?? true) migrate(w.db);
  const filesRoot = join(w.dir, "local-files");
  const hub = createHub({ db: w.db, shareRoot: w.shareRoot, filesRoot, tokensPath: w.tokensPath, clock: () => NOON_BEFORE, log: () => {} });
  expect((await post(hub, "/v1/records", record(1))).status).toBe(200);
  if (opts.migrate ?? true) {
    const a = await post(hub, "/v1/records", {
      kind: "annotation",
      client_id: "parley-1",
      annotation: { created_at: "2026-11-19T10:00:00Z", transcript: "Look here.", marks: [{ id: "m1" }] },
      files: [{ name: "contact-sheet.png", role: "contact-sheet", content_type: "image/png", base64: Buffer.from(png).toString("base64") }],
    });
    expect(a.status).toBe(200);
    const s = await post(hub, "/v1/records", {
      kind: "appshot",
      client_id: "shot-1",
      app_shot: { taken_at: "2026-11-19T11:00:00Z", app: "Notes", title: "List" },
    });
    expect(s.status).toBe(200);
  }
  const localDir = join(w.dir, "backups");
  mkdirSync(localDir);
  return makeBackup({ dbPath: w.dbPath, localDir, shareRoot: w.shareRoot, filesRoot, clock: () => NOON_BEFORE });
}

describe("the backup and the work trail", () => {
  test("the copy, its manifest and the share files cover the three kinds, and the checks pass", async () => {
    const run = await filled();
    const result = await run.backup(DAY);
    expect(result).toMatchObject({
      event: "backup",
      result: "written",
      counts: { recordings: 1, annotations: 1, app_shots: 1, files: 1 },
      files: { count: 1, bytes: png.length },
      files_copied: 1,
    });
    const manifest = JSON.parse(readFileSync(join(w.shareRoot, "db/transcripts-2026-11-20.json"), "utf8"));
    expect(manifest.counts).toEqual({
      recordings: 1,
      transcriptions: 1,
      cleanups: 1,
      audio: 1,
      devices: 1,
      annotations: 1,
      app_shots: 1,
      files: 1,
    });
    const onShare = join(w.shareRoot, "files", sha(png).slice(0, 2), sha(png));
    expect(sha(readFileSync(onShare))).toBe(sha(png));
    const rest = JSON.parse(gunzipSync(readFileSync(join(w.shareRoot, "db/transcripts-2026-11-20.rest.json.gz"))).toString());
    expect(rest.annotations.map((r: { transcript: string }) => r.transcript)).toEqual(["Look here."]);
    expect(rest.app_shots.map((r: { title: string }) => r.title)).toEqual(["List"]);
    expect(rest.files.length).toBe(1);

    expect(await run.restoreCheck(DAY)).toMatchObject({
      result: "ok",
      counts: { annotations: 1, app_shots: 1, files: 1 },
      files: { count: 1, on_share: "ok" },
    });
    expect(await run.jsonlDayCheck(DAY)).toMatchObject({ result: "ok", counts: { annotations: 1, app_shots: 1, files: 1 } });
    expect(await run.jsonlLiveCheck()).toMatchObject({ result: "ok", against: "live" });
    // A second run of the day keeps what is whole.
    expect(await run.backup(DAY)).toMatchObject({ result: "exists" });

    // A work trail file gone from the share fails the restore check.
    rmSync(onShare);
    await expect(run.restoreCheck(DAY)).rejects.toThrow("files of the copy are missing or changed on the share");
  });

  test("a file in neither the share nor HUB_FILES refuses the copy before any write", async () => {
    const run = await filled();
    rmSync(join(w.dir, "local-files"), { recursive: true });
    await expect(run.backup(DAY)).rejects.toThrow("is neither on the share nor in HUB_FILES");
    expect(existsSync(join(w.shareRoot, "db"))).toBe(false);
  });

  test("a database before the migration backs up and checks as before", async () => {
    const run = await filled({ migrate: false });
    expect(await run.backup(DAY)).toMatchObject({ result: "written", counts: { recordings: 1, annotations: 0, files: 0 } });
    expect(await run.restoreCheck(DAY)).toMatchObject({ result: "ok" });
    expect(await run.jsonlDayCheck(DAY)).toMatchObject({ result: "ok" });
  });
});
