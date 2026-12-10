// The work trail: the migration only adds, runs twice with the same result and leaves the old
// database as it was when it fails; POST /v1/records takes a transcript, an annotation and an app
// shot once each, with its files; the viewer lists and opens the three kinds.
import { Database } from "bun:sqlite";
import { afterEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createHub } from "../src/hub.ts";
import { hasWorkTrail, migrate, schemaOf, workTrailSql } from "../src/migrate.ts";
import { createViewer, openViewerDb } from "../src/viewer.ts";
import { count, get, NOON_BEFORE, post, record, recordingId, sha, TOKEN_A, TOKEN_B, world, type World } from "./support.ts";

let w: World;
let after: (() => void)[] = [];
afterEach(() => {
  for (const f of after) f();
  after = [];
  w?.close();
});

const dump = (db: Database) => JSON.stringify([...schemaOf(db)]);

describe("the migration", () => {
  test("only adds the work trail tables, and a second run changes nothing", () => {
    w = world();
    const before = schemaOf(w.db);
    const first = migrate(w.db);
    expect(first.added.filter((k) => k.startsWith("table "))).toEqual([
      "table annotations",
      "table app_shots",
      "table files",
    ]);
    const once = dump(w.db);
    for (const [key, entry] of before) expect(schemaOf(w.db).get(key)).toEqual(entry);
    expect(migrate(w.db).added).toEqual([]);
    expect(dump(w.db)).toBe(once);
    expect(hasWorkTrail(w.db)).toBe(true);
  });

  test("a failed migration rolls back and leaves the old database as it was", () => {
    w = world();
    w.db.run("insert into recordings(recording_id, device_id, status) values ('r1', 'device-a', 'done')");
    const before = dump(w.db);
    expect(() => migrate(w.db, `${workTrailSql()}\nCREATE TABLE broken (;`)).toThrow();
    expect(dump(w.db)).toBe(before);
    expect(hasWorkTrail(w.db)).toBe(false);
    expect(count(w.db, "recordings")).toBe(1);
  });

  test("a migration that would drop or change an old table is refused and rolled back", () => {
    w = world();
    const before = dump(w.db);
    expect(() => migrate(w.db, "DROP TABLE devices;")).toThrow("devices is gone");
    expect(() => migrate(w.db, "DROP INDEX cleanups_recording; CREATE INDEX cleanups_recording ON cleanups(text);")).toThrow(
      "changed",
    );
    expect(dump(w.db)).toBe(before);
  });
});

function hub(opts: { migrate?: boolean; share?: boolean } = {}) {
  w = world({ share: opts.share ?? true });
  if (opts.migrate ?? true) migrate(w.db);
  return createHub({
    db: w.db,
    shareRoot: w.shareRoot,
    filesRoot: w.filesRoot,
    tokensPath: w.tokensPath,
    clock: () => NOON_BEFORE,
    log: w.log,
  });
}

const png = (n: number) => new Uint8Array([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10, n]);
const b64 = (bytes: Uint8Array | string) => Buffer.from(bytes).toString("base64");

const transcript = (client = "18c2f0a1b2c3d4") => ({
  kind: "transcript",
  client_id: client,
  transcript: {
    recorded_at: "2026-11-19T21:00:00.000Z",
    app: "com.apple.TextEdit",
    duration_seconds: 2.5,
    engine: "deepgram",
    model: "nova-3",
    delivery: "accessibility",
    text: "Dictated words about turnips.",
  },
});

const annotation = (client = "parley-1795000000000-1a2b") => ({
  kind: "annotation",
  client_id: client,
  annotation: {
    created_at: "2026-11-19T21:05:00.000Z",
    duration_seconds: 12.5,
    app: "Safari",
    bundle_id: "com.apple.Safari",
    window_title: "Pricing",
    transcript: "This button should be blue.",
    marks: [{ id: "m1", shape: "circle", description: "the Buy button", t0: 1200, t1: 1800 }],
    summary: "# Capture\nThe Buy button.",
  },
  files: [
    { name: "contact-sheet.png", role: "contact-sheet", content_type: "image/png", base64: b64(png(1)) },
    { name: "frames/frame-01.png", role: "frame", content_type: "image/png", base64: b64(png(2)) },
    { name: "parley.json", role: "manifest", content_type: "application/json", base64: b64('{"id":"x"}') },
  ],
});

const appShot = (client = "shot-1795000000001") => ({
  kind: "appshot",
  client_id: client,
  app_shot: {
    taken_at: "2026-11-19T21:10:00.000Z",
    app: "Messages",
    bundle_id: "com.apple.MobileSMS",
    title: "Reid",
    selection: "can you send the deck",
    outline: "Reid\ncan you send the deck",
  },
  files: [{ name: "window.png", role: "image", content_type: "image/png", base64: b64(png(3)) }],
});

describe("POST /v1/records with a kind", () => {
  test("a Parley transcript lands in the transcripts tables once, and search finds it", async () => {
    const h = hub();
    const first = await post(h, "/v1/records", transcript());
    expect(first.status).toBe(200);
    const confirm = await first.json();
    expect(confirm).toMatchObject({
      kind: "transcript",
      client_id: "18c2f0a1b2c3d4",
      flac_sha256: null,
      text_sha256: { raw: sha("Dictated words about turnips."), clean: sha("Dictated words about turnips.") },
    });
    expect(confirm.id).toBe(confirm.recording_id);
    const again = await post(h, "/v1/records", transcript());
    expect(await again.json()).toEqual(confirm);
    for (const t of ["recordings", "transcriptions", "cleanups"]) expect(count(w.db, t)).toBe(1);
    const row = w.db.query<Record<string, unknown>, []>("select mode, device_id, app from recordings").get();
    expect(row).toEqual({ mode: "dictate", device_id: "device-a", app: "com.apple.TextEdit" });
    const hits = await (await post(h, "/v1/search?q=turnips", null, TOKEN_A, "GET")).json();
    expect(hits.results.map((r: { recording_id: string }) => r.recording_id)).toEqual([confirm.id]);
    // The same client id from another device is another record.
    const other = await (await post(h, "/v1/records", transcript(), TOKEN_B)).json();
    expect(other.id).not.toBe(confirm.id);
    expect(count(w.db, "recordings")).toBe(2);
  });

  test("an annotation and its files are taken once", async () => {
    const h = hub();
    const res = await post(h, "/v1/records", annotation());
    expect(res.status).toBe(200);
    const confirm = await res.json();
    expect(confirm.kind).toBe("annotation");
    expect(confirm.files).toEqual([
      { name: "contact-sheet.png", sha256: sha(png(1)), bytes: 9 },
      { name: "frames/frame-01.png", sha256: sha(png(2)), bytes: 9 },
      { name: "parley.json", sha256: sha('{"id":"x"}'), bytes: 10 },
    ]);
    const stored = join(w.filesRoot, sha(png(1)).slice(0, 2), sha(png(1)));
    expect(readFileSync(stored)).toEqual(Buffer.from(png(1)));
    for (let i = 0; i < 3; i++) expect(await (await post(h, "/v1/records", annotation())).json()).toEqual(confirm);
    expect(count(w.db, "annotations")).toBe(1);
    expect(count(w.db, "files")).toBe(3);
    expect(JSON.parse(w.lines.at(-1)!)).toMatchObject({ route: "POST /v1/records", status: 200, recording_id: confirm.id });
  });

  test("an app shot and its image are taken once", async () => {
    const h = hub();
    const confirm = await (await post(h, "/v1/records", appShot())).json();
    expect(confirm).toMatchObject({ kind: "appshot", client_id: "shot-1795000000001" });
    await post(h, "/v1/records", appShot());
    expect(count(w.db, "app_shots")).toBe(1);
    expect(count(w.db, "files")).toBe(1);
    const row = w.db.query<Record<string, unknown>, []>("select app, title, selection, device_id from app_shots").get();
    expect(row).toEqual({ app: "Messages", title: "Reid", selection: "can you send the deck", device_id: "device-a" });
  });

  test("the token gate, the NAS share check and the body checks cover the new kinds", async () => {
    const h = hub({ share: false });
    expect((await post(h, "/v1/records", appShot(), null)).status).toBe(401);
    expect((await post(h, "/v1/records", appShot(), "x".repeat(48))).status).toBe(401);
    const unmounted = await post(h, "/v1/records", appShot());
    expect(unmounted.status).toBe(503);
    expect((await unmounted.json()).error).toBe("share_unavailable");
    expect(count(w.db, "app_shots")).toBe(0);
    const refusals: [unknown, string][] = [
      [{ kind: "video" }, "kind must be transcript, annotation or appshot"],
      [{ ...appShot(), client_id: "../x" }, "client_id must be 1 to 128 letters, digits and . _ : -"],
      [
        { ...appShot(), files: [{ name: "a.html", role: "image", content_type: "text/html", base64: "" }] },
        "files[0].content_type must be one of image/png, image/jpeg, video/mp4, video/quicktime, audio/wav, application/json, text/markdown, text/plain",
      ],
      [
        { ...appShot(), files: [{ name: "../a.png", role: "image", content_type: "image/png", base64: "" }] },
        "files[0].name must be a relative path of letters, digits and . _ -",
      ],
      [{ ...appShot(), files: [{ name: "a.png", role: "image", content_type: "image/png", base64: "!!" }] }, "files[0].base64 must be base64"],
    ];
    for (const [body, message] of refusals) {
      const res = await post(h, "/v1/records", body);
      expect(res.status).toBe(400);
      expect(await res.json()).toEqual({ error: "bad_record", message });
    }
  });

  test("before the migration an annotation is 503 schema_not_ready and old records still work", async () => {
    const h = hub({ migrate: false });
    const res = await post(h, "/v1/records", annotation());
    expect(res.status).toBe(503);
    expect((await res.json()).error).toBe("schema_not_ready");
    expect((await post(h, "/v1/records", record(1))).status).toBe(200);
    expect((await post(h, "/v1/records", transcript())).status).toBe(200);
  });
});

describe("the viewer and the three kinds", () => {
  async function full() {
    const h = hub();
    await post(h, "/v1/records", record(1));
    const t = await (await post(h, "/v1/records", transcript())).json();
    const a = await (await post(h, "/v1/records", annotation())).json();
    const s = await (await post(h, "/v1/records", appShot())).json();
    const staticRoot = join(w.dir, "viewer");
    mkdirSync(staticRoot);
    const db = openViewerDb(w.dbPath);
    after.push(() => db.close());
    const v = createViewer({
      db,
      shareRoot: w.shareRoot,
      filesRoot: w.filesRoot,
      staticRoot,
      nasStatusPath: join(w.dir, "none.json"),
      clock: () => NOON_BEFORE,
      log: () => {},
    });
    return { v, t, a, s };
  }

  test("/api/items lists the three kinds newest first, with each row's thumbnail and counts, and filters by kind and time", async () => {
    const { v, t, a, s } = await full();
    const body = await (await get(v, "/api/items")).json();
    expect(body).toMatchObject({ kind: "all", total: 4, page: 1, page_size: 20 });
    expect(body.items.map((i: { kind: string; id: string }) => [i.kind, i.id])).toEqual([
      ["appshot", s.id],
      ["annotation", a.id],
      ["transcript", t.id],
      ["transcript", recordingId(1)],
    ]);
    expect(body.items[0]).toEqual({
      kind: "appshot",
      id: s.id,
      at: "2026-11-19T21:10:00.000Z",
      app: "Messages",
      title: "Reid",
      source: null,
      has_image: true,
      has_audio: false,
      duration_seconds: null,
      image_sha256: sha(png(3)),
      url: null,
      marks: null,
      files: 1,
      preview: "can you send the deck",
    });
    // An annotation's thumbnail is its contact sheet, not its frame.
    expect(body.items[1]).toMatchObject({ duration_seconds: 12.5, image_sha256: sha(png(1)), marks: 1, files: 3 });
    expect(body.items[2]).toMatchObject({ duration_seconds: 2.5, image_sha256: null, marks: null, files: null });
    const only = await (await get(v, "/api/items?kind=annotation")).json();
    expect(only.items.map((i: { id: string }) => i.id)).toEqual([a.id]);
    const since = await (await get(v, "/api/items?since=2026-11-19T21:05:00Z")).json();
    expect(since.items.map((i: { id: string }) => i.id)).toEqual([s.id, a.id]);
    expect((await get(v, "/api/items?since=yesterday")).status).toBe(400);
    expect((await get(v, "/api/items?kind=video")).status).toBe(400);
    expect((await get(v, "/api/items?q=x")).status).toBe(400);
    // The old list still lists only the transcripts.
    expect((await (await get(v, "/api/records")).json()).total).toBe(2);
  });

  test("/api/facets counts every kind, source, audio state and mode, and names known apps", async () => {
    const { v } = await full();
    const body = await (await get(v, "/api/facets")).json();
    expect(body).toMatchObject({
      kinds: { all: 4, transcript: 2, annotation: 1, appshot: 1 },
      sources: { transcriber: 1, "wispr-flow": 0, parley: 1 },
      audio: { with: 1, without: 1 },
      modes: [
        { mode: "dictate", n: 1 },
        { mode: "dictation", n: 1 },
      ],
      no_mode: 0,
    });
    expect(body.app_names["com.t3tools.t3code"]).toBe("T3 Code");
  });

  test("a Parley dictation reads as source parley, and the source filter keeps the others apart", async () => {
    const { v, t } = await full();
    const items = (await (await get(v, "/api/items?kind=transcript")).json()).items;
    expect(items.map((i: { id: string; source: string }) => [i.id, i.source])).toEqual([
      [t.id, "parley"],
      [recordingId(1), "transcriber"],
    ]);
    const ids = async (source: string) =>
      (await (await get(v, `/api/records?source=${source}`)).json()).items.map(
        (i: { recording_id: string }) => i.recording_id,
      );
    expect(await ids("parley")).toEqual([t.id]);
    expect(await ids("transcriber")).toEqual([recordingId(1)]);
    expect(await ids("wispr-flow")).toEqual([]);
    expect((await (await get(v, `/api/records/${t.id}`)).json()).recording.source).toBe("parley");
  });

  test("one annotation opens with its transcript, marks and files", async () => {
    const { v, a } = await full();
    const body = await (await get(v, `/api/annotations/${a.id}`)).json();
    expect(body.annotation).toMatchObject({
      annotation_id: a.id,
      transcript: "This button should be blue.",
      marks: [{ id: "m1", shape: "circle", description: "the Buy button", t0: 1200, t1: 1800 }],
      window_title: "Pricing",
    });
    expect(body.files.map((f: { name: string }) => f.name)).toEqual(["contact-sheet.png", "frames/frame-01.png", "parley.json"]);
    expect(body.device).toMatchObject({ name: "MacBook" });
    expect((await get(v, `/api/annotations/${recordingId(1)}`)).status).toBe(404);
  });

  test("one app shot opens with its app, title and image", async () => {
    const { v, s } = await full();
    const body = await (await get(v, `/api/appshots/${s.id}`)).json();
    expect(body.app_shot).toMatchObject({ app: "Messages", title: "Reid" });
    const image = body.files[0];
    const res = await get(v, `/files/${image.sha256}`);
    expect(res.status).toBe(200);
    expect(res.headers.get("content-type")).toBe("image/png");
    expect(res.headers.get("content-security-policy")).toBe("default-src 'self'");
    expect(Buffer.from(await res.arrayBuffer()).equals(Buffer.from(png(3)))).toBe(true);
  });

  test("/files serves text files as plain text, and refuses what it does not hold", async () => {
    const { v } = await full();
    const manifest = await get(v, `/files/${sha('{"id":"x"}')}`);
    expect(manifest.headers.get("content-type")).toBe("text/plain; charset=utf-8");
    expect(await manifest.text()).toBe('{"id":"x"}');
    expect((await get(v, `/files/${sha("none")}`)).status).toBe(404);
    expect((await get(v, "/files/zz")).status).toBe(400);
    const part = await get(v, `/files/${sha(png(3))}`, { Range: "bytes=1-3" });
    expect(part.status).toBe(206);
    expect(await part.text()).toBe("PNG");
  });

  test("a viewer on a database before the migration lists the transcripts only", async () => {
    w = world();
    const db = openViewerDb(w.dbPath);
    after.push(() => db.close());
    const v = createViewer({ db, shareRoot: w.shareRoot, staticRoot: w.dir, nasStatusPath: join(w.dir, "x"), log: () => {} });
    const body = await (await get(v, "/api/items")).json();
    expect(body.total).toBe(0);
    expect((await get(v, `/api/annotations/${recordingId(1)}`)).status).toBe(404);
    expect(existsSync(w.filesRoot)).toBe(false);
    writeFileSync(join(w.dir, "unused"), "");
  });
});
