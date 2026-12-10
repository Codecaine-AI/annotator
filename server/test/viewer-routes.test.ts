// The old routes of the viewer answer as the plain Bun viewer answered. Like hub-routes.test.ts,
// this file runs unchanged against the plain Bun viewer (only the imports differ).
import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createHub } from "../src/hub.ts";
import { createViewer, openViewerDb } from "../src/viewer.ts";
import { IN_WINDOW, monoFlac, NOON_BEFORE, post, get, record, recordingId, sha, world, type World } from "./support.ts";

let w: World;
let closeViewer = () => {};
afterEach(() => {
  closeViewer();
  w?.close();
});

/// A world with three takes stored through the hub, and the viewer on a readonly handle.
async function viewer(opts: { clock?: Date; status?: unknown } = {}) {
  w = world();
  const hub = createHub({ db: w.db, shareRoot: w.shareRoot, tokensPath: w.tokensPath, clock: () => NOON_BEFORE, log: () => {} });
  await post(hub, "/v1/records", record(1));
  await post(hub, "/v1/records", record(2, { audio: null, clean: "Another cleaned take about parsnips." }));
  await post(hub, "/v1/records", record(3, { mode: null }));
  const statusPath = join(w.dir, "nas-status.json");
  if (opts.status !== undefined) writeFileSync(statusPath, JSON.stringify(opts.status));
  const staticRoot = join(w.dir, "viewer");
  mkdirSync(staticRoot);
  writeFileSync(join(staticRoot, "index.html"), "<!doctype html><title>t</title>");
  writeFileSync(join(staticRoot, "app.js"), "console.log(1)");
  writeFileSync(join(staticRoot, "style.css"), "body{}");
  const db = openViewerDb(w.dbPath);
  closeViewer = () => db.close();
  const clock = opts.clock ?? NOON_BEFORE;
  return createViewer({ db, shareRoot: w.shareRoot, staticRoot, nasStatusPath: statusPath, clock: () => clock, log: w.log });
}

const HEADERS = {
  "cache-control": "no-store",
  "content-security-policy": "default-src 'self'",
  "x-content-type-options": "nosniff",
};
const expectBase = (res: Response) => {
  for (const [k, v] of Object.entries(HEADERS)) expect(res.headers.get(k)).toBe(v);
};

describe("static files", () => {
  test("/, /insights and /nas serve index.html; app.js and style.css their files", async () => {
    const v = await viewer();
    for (const path of ["/", "/index.html", "/insights", "/nas"]) {
      const res = await get(v, path);
      expect(res.status).toBe(200);
      expect(res.headers.get("content-type")).toBe("text/html; charset=utf-8");
      expectBase(res);
      expect(await res.text()).toBe("<!doctype html><title>t</title>");
    }
    expect((await get(v, "/app.js")).headers.get("content-type")).toBe("text/javascript; charset=utf-8");
    expect((await get(v, "/style.css")).headers.get("content-type")).toBe("text/css; charset=utf-8");
    const missing = await get(v, "/secret.txt");
    expect(missing.status).toBe(404);
    expect(await missing.json()).toEqual({ error: "not_found" });
  });

  test("each stylesheet and font the real index.html loads is served with its type", async () => {
    w = world();
    const db = openViewerDb(w.dbPath);
    closeViewer = () => db.close();
    const staticRoot = join(import.meta.dir, "../viewer");
    const v = createViewer({ db, shareRoot: w.shareRoot, staticRoot, nasStatusPath: join(w.dir, "none.json"), log: () => {} });
    const html = readFileSync(join(staticRoot, "index.html"), "utf8");
    const sheets = [...html.matchAll(/<link rel="stylesheet" href="([^"]+)"/g)].map((m) => m[1]!);
    expect(sheets).toEqual(["/ds/fonts.css", "/ds/tokens.css", "/ds/layout.css", "/style.css"]);
    for (const path of sheets) {
      const res = await get(v, path);
      expect(res.status).toBe(200);
      expect(res.headers.get("content-type")).toBe("text/css; charset=utf-8");
    }
    // fonts.css names its fonts relative to /ds/fonts.css.
    const fonts = [...(await (await get(v, "/ds/fonts.css")).text()).matchAll(/url\("([^"]+)"\)/g)].map(
      (m) => new URL(m[1]!, "http://viewer.test/ds/fonts.css").pathname,
    );
    expect(fonts.length).toBeGreaterThan(0);
    for (const path of fonts) {
      const res = await get(v, path);
      expect(res.status).toBe(200);
      expect(res.headers.get("content-type")).toBe("font/woff2");
    }
  });

  test("every method but GET and HEAD is 405 with Allow", async () => {
    const v = await viewer();
    const res = await get(v, "/api/records", {}, "POST");
    expect(res.status).toBe(405);
    expect(res.headers.get("allow")).toBe("GET, HEAD");
    expectBase(res);
    expect(await res.json()).toEqual({ error: "method" });
    expect(JSON.parse(w.lines.at(-1)!)).toMatchObject({ listener: "viewer", route: "POST method", status: 405 });
  });
});

describe("GET /api/records", () => {
  test("lists newest first with the old row shape", async () => {
    const v = await viewer();
    const res = await get(v, "/api/records");
    expect(res.status).toBe(200);
    expectBase(res);
    const body = await res.json();
    expect(body).toMatchObject({ total: 3, page: 1, page_size: 20 });
    expect(body.items.map((i: { recording_id: string }) => i.recording_id)).toEqual([3, 2, 1].map(recordingId));
    expect(body.items[2]).toEqual({
      recording_id: recordingId(1),
      recorded_at: "2026-11-11T10:00:00.000Z",
      source: "transcriber",
      mode: "dictation",
      status: "done",
      app: "com.apple.TextEdit",
      duration_seconds: 4.5,
      has_audio: true,
      preview: "Clean words of take 1.",
    });
  });

  test("filters, search and their refusals", async () => {
    const v = await viewer();
    const audio = await (await get(v, "/api/records?audio=0")).json();
    expect(audio.items.map((i: { recording_id: string }) => i.recording_id)).toEqual([recordingId(2)]);
    const mode = await (await get(v, "/api/records?mode=none")).json();
    expect(mode.total).toBe(1);
    const days = await (await get(v, "/api/records?from=2026-11-12&to=2026-11-12")).json();
    expect(days.items.map((i: { recording_id: string }) => i.recording_id)).toEqual([recordingId(2)]);
    const since = await (await get(v, "/api/records?since=2026-11-12T10:00:00Z")).json();
    expect(since.items.map((i: { recording_id: string }) => i.recording_id)).toEqual([3, 2].map(recordingId));
    const hit = await (await get(v, "/api/records?q=parsnips")).json();
    expect(hit).toMatchObject({ query: "parsnips", total: 1, page: 1, page_size: 20 });
    expect(hit.items[0].snippet).toEqual({ text: "Another cleaned take about parsnips.", marks: [[27, 35]] });
    const bad: [string, number, string][] = [
      ["/api/records?nope=1", 400, "bad_filter"],
      ["/api/records?source=x", 400, "bad_filter"],
      ["/api/records?mode=weird", 400, "bad_filter"],
      ["/api/records?from=2026-02-30", 400, "bad_filter"],
      ["/api/records?audio=2", 400, "bad_filter"],
      ["/api/records?page=0", 400, "bad_filter"],
      ["/api/records?since=2026-11-12", 400, "bad_filter"],
      ["/api/records?since=1999-12-31T00:00:00Z", 400, "bad_filter"],
      [`/api/records?q=${"word ".repeat(17)}`, 400, "q_too_long"],
    ];
    for (const [path, status, error] of bad) {
      const res = await get(v, path);
      expect(res.status).toBe(status);
      expect((await res.json()).error).toBe(error);
    }
  });
});

describe("GET /api/records/:id", () => {
  test("one recording with its rows and device, and 404 for an unknown or bad id", async () => {
    const v = await viewer();
    const res = await get(v, `/api/records/${recordingId(1)}`);
    expect(res.status).toBe(200);
    const body = await res.json();
    expect(Object.keys(body)).toEqual(["recording", "transcriptions", "cleanups", "audio", "device"]);
    expect(body.recording.source).toBe("transcriber");
    expect(body.transcriptions[0].text).toBe("raw words of take 1");
    expect(body.cleanups[0].text).toBe("Clean words of take 1.");
    expect(body.audio.sha256).toBe(sha(monoFlac(1)));
    expect(body.device).toMatchObject({ device_id: "device-a", name: "MacBook" });
    for (const id of [recordingId(9), "nope"]) {
      const miss = await get(v, `/api/records/${id}`);
      expect(miss.status).toBe(404);
      expect(await miss.json()).toEqual({ error: "not_found", message: "no recording has this id" });
    }
  });
});

describe("GET /audio/:sha.flac", () => {
  test("the whole FLAC, a range, HEAD, an unsatisfiable range and the refusals", async () => {
    const v = await viewer();
    const flac = monoFlac(1);
    const path = `/audio/${sha(flac)}.flac`;
    const full = await get(v, path);
    expect(full.status).toBe(200);
    expect(full.headers.get("content-type")).toBe("audio/flac");
    expect(full.headers.get("accept-ranges")).toBe("bytes");
    expect(Buffer.from(await full.arrayBuffer()).equals(Buffer.from(flac))).toBe(true);
    const part = await get(v, path, { Range: "bytes=0-3" });
    expect(part.status).toBe(206);
    expect(part.headers.get("content-range")).toBe(`bytes 0-3/${flac.length}`);
    expect(await part.text()).toBe("fLaC");
    const head = await get(v, path, {}, "HEAD");
    expect(head.status).toBe(200);
    expect(head.headers.get("content-length")).toBe(String(flac.length));
    const none = await get(v, path, { Range: "bytes=999-" });
    expect(none.status).toBe(416);
    expect(none.headers.get("content-range")).toBe(`bytes */${flac.length}`);
    const bad = await get(v, "/audio/xyz.flac");
    expect(bad.status).toBe(400);
    expect(await bad.json()).toEqual({ error: "bad_sha", message: "send /audio/<64 lowercase hex>.flac" });
    const unknown = await get(v, `/audio/${sha("nothing")}.flac`);
    expect(unknown.status).toBe(404);
    expect((await unknown.json()).error).toBe("no_audio");
  });

  test("503 nas_window in the NAS window", async () => {
    const v = await viewer({ clock: IN_WINDOW });
    const res = await get(v, `/audio/${sha(monoFlac(1))}.flac`);
    expect(res.status).toBe(503);
    expect((await res.json()).error).toBe("nas_window");
  });
});

describe("GET /api/insights and /api/nas", () => {
  test("insights carry each number with its formula", async () => {
    const v = await viewer();
    const body = await (await get(v, "/api/insights")).json();
    expect(body.computed_at).toBe(NOON_BEFORE.toISOString());
    expect(body.takes).toEqual({ value: 3, days: 3, formula: "recordings, all machines" });
    expect(body.total_words.value).toBe(5 + 5 + 5);
    expect(Object.keys(body)).toEqual(["computed_at", "words_per_minute", "total_words", "takes", "apps"]);
  });

  test("nas status: not yet, and the file with its time", async () => {
    const none = await viewer();
    expect(await (await get(none, "/api/nas")).json()).toEqual({
      available: false,
      reason: "not_yet",
      message: "The NAS status job has not written nas-status.json yet.",
    });
    closeViewer();
    w.close();
    const v = await viewer({ status: { ok: 1 } });
    const body = await (await get(v, "/api/nas")).json();
    expect(body.available).toBe(true);
    expect(body.status).toEqual({ ok: 1 });
    expect(typeof body.file_time).toBe("string");
  });
});
