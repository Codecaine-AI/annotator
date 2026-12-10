// The old routes of the hub answer as the plain Bun Hub answered: the same paths, status codes,
// JSON bodies, headers and token gate. This file runs unchanged against the plain Bun Hub's
// createHub (only the import differs), which is the proof that the Effect 4 hub answers as before.
import { afterEach, describe, expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { createHub } from "../src/hub.ts";
import {
  count,
  DEVICE_A,
  IN_WINDOW,
  monoFlac,
  NOON_BEFORE,
  post,
  record,
  recordingId,
  sha,
  TOKEN_A,
  TOKEN_B,
  world,
  type World,
} from "./support.ts";

let w: World;
afterEach(() => w?.close());

function hub(opts: { clock?: Date; share?: boolean; syncState?: boolean } = {}) {
  w = world({ share: opts.share ?? true });
  const clock = opts.clock ?? NOON_BEFORE;
  return createHub({
    db: w.db,
    shareRoot: w.shareRoot,
    tokensPath: w.tokensPath,
    ...(opts.syncState ? { syncStatePath: join(w.configDir, "last-sync.json") } : {}),
    clock: () => clock,
    log: w.log,
  });
}

const confirmOf = (n: number, raw = `raw words of take ${n}`, clean: string | null = `Clean words of take ${n}.`) => ({
  recording_id: recordingId(n),
  flac_sha256: sha(monoFlac(n)),
  text_sha256: { raw: sha(raw), clean: clean === null ? null : sha(clean) },
});

describe("GET /healthz", () => {
  test("answers ok with no token, and 405 to another method", async () => {
    const h = hub();
    const res = await h.fetch(new Request("https://hub.test/healthz"));
    expect(res.status).toBe(200);
    expect(await res.text()).toBe("ok");
    const other = await post(h, "/healthz", {}, null);
    expect(other.status).toBe(405);
    expect(await other.json()).toEqual({ error: "method" });
    expect(other.headers.get("cache-control")).toBe("no-store");
    expect(JSON.parse(w.lines[0]!)).toMatchObject({ route: "GET /healthz", status: 200, device_id: null });
  });
});

describe("unknown routes", () => {
  test("answer 404 not_found and log the route as other", async () => {
    const h = hub();
    for (const [method, path] of [
      ["GET", "/v1/records"],
      ["GET", "/nothing"],
      ["PUT", "/v1/search"],
    ] as const) {
      const res = await h.fetch(new Request(`https://hub.test${path}`, { method }));
      expect(res.status).toBe(404);
      expect(await res.json()).toEqual({ error: "not_found" });
    }
    expect(w.lines.map((l) => JSON.parse(l).route)).toEqual(["other", "other", "other"]);
  });
});

describe("POST /v1/records", () => {
  test("stores a record and its FLAC, and confirms what the database holds", async () => {
    const h = hub({ syncState: true });
    const res = await post(h, "/v1/records", record(1));
    expect(res.status).toBe(200);
    expect(res.headers.get("cache-control")).toBe("no-store");
    expect(await res.json()).toEqual(confirmOf(1));
    const flac = monoFlac(1);
    const file = join(w.shareRoot, "artifacts", sha(flac).slice(0, 2), `${sha(flac)}.flac`);
    expect(sha(readFileSync(file))).toBe(sha(flac));
    for (const t of ["recordings", "audio", "transcriptions", "cleanups"]) expect(count(w.db, t)).toBe(1);
    const row = w.db.query<Record<string, unknown>, []>("select * from recordings").get()!;
    expect(row).toEqual({
      recording_id: recordingId(1),
      recorded_at: "2026-11-11T10:00:00.000Z",
      device_id: DEVICE_A,
      mode: "dictation",
      status: "done",
      language: "en",
      app: "com.apple.TextEdit",
      duration_seconds: 4.5,
      audio_sha256: sha(flac),
    });
    expect(w.db.query<{ settings: string }, []>("select settings from transcriptions").get()!.settings).toBe(
      '{"language": "en", "vocabulary": ["Parley"]}',
    );
    expect(JSON.parse(w.lines[0]!)).toEqual({
      time: NOON_BEFORE.toISOString(),
      route: "POST /v1/records",
      device_id: DEVICE_A,
      status: 200,
      recording_id: recordingId(1),
    });
    // The sync state file is written after the reply, through a temp file and a rename.
    for (let i = 0; i < 50 && !existsSync(join(w.configDir, "last-sync.json")); i++) await Bun.sleep(10);
    expect(JSON.parse(readFileSync(join(w.configDir, "last-sync.json"), "utf8"))).toEqual({
      last_sync: NOON_BEFORE.toISOString(),
    });
  });

  test("a replay of the same record changes nothing and confirms the same hashes", async () => {
    const h = hub();
    await post(h, "/v1/records", record(1));
    const again = await post(h, "/v1/records", record(1));
    expect(again.status).toBe(200);
    expect(await again.json()).toEqual(confirmOf(1));
    for (const t of ["recordings", "audio", "transcriptions", "cleanups"]) expect(count(w.db, t)).toBe(1);
  });

  test("a resend with new texts updates the rows of the same IDs", async () => {
    const h = hub();
    await post(h, "/v1/records", record(1));
    const res = await post(h, "/v1/records", record(1, { raw: "new raw", clean: "New clean." }));
    expect(await res.json()).toEqual(confirmOf(1, "new raw", "New clean."));
    expect(count(w.db, "transcriptions")).toBe(1);
    const hits = await post(h, "/v1/search?q=new%20clean", null, TOKEN_A, "GET");
    expect((await hits.json()).results.map((r: { recording_id: string }) => r.recording_id)).toEqual([recordingId(1)]);
  });

  test("a text-only take with no cleanup", async () => {
    const h = hub();
    const res = await post(h, "/v1/records", record(2, { audio: null, clean: null }));
    expect(await res.json()).toEqual({
      recording_id: recordingId(2),
      flac_sha256: null,
      text_sha256: { raw: sha("raw words of take 2"), clean: null },
    });
  });

  test("the token gate: no token, a bad header and an unknown token are 401", async () => {
    const h = hub();
    const none = await post(h, "/v1/records", record(1), null);
    expect(none.status).toBe(401);
    expect(await none.json()).toEqual({ error: "no_token", message: "send Authorization: Bearer <device token>" });
    const unknown = await post(h, "/v1/records", record(1), "c".repeat(48));
    expect(unknown.status).toBe(401);
    expect(await unknown.json()).toEqual({ error: "bad_token", message: "the token is not known" });
    const basic = await h.fetch(
      new Request("https://hub.test/v1/records", { method: "POST", headers: { authorization: "Basic abc" }, body: "{}" }),
    );
    expect(basic.status).toBe(401);
    expect(count(w.db, "recordings")).toBe(0);
    expect(JSON.parse(w.lines[0]!)).toMatchObject({ route: "POST /v1/records", device_id: null, status: 401 });
  });

  test("a body that is not JSON is 400 bad_json", async () => {
    const h = hub();
    const res = await post(h, "/v1/records", "{not json");
    expect(res.status).toBe(400);
    expect(await res.json()).toEqual({ error: "bad_json", message: "the body must be complete JSON" });
  });

  test("a malformed record is 400 bad_record and writes nothing", async () => {
    const h = hub();
    const bodies: [unknown, string][] = [
      [[], "the body must be a JSON object"],
      [{}, "recording must be an object"],
      [{ ...record(1), recording: { ...record(1).recording, recording_id: "nope" } }, "recording_id must be a UUID"],
      [{ ...record(1), recording: { ...record(1).recording, recorded_at: "yesterday" } }, "recorded_at: not an ISO 8601 time: yesterday"],
      [{ ...record(1), transcription: null }, "a cleanup needs a transcription"],
    ];
    for (const [body, message] of bodies) {
      const res = await post(h, "/v1/records", body);
      expect(res.status).toBe(400);
      expect(await res.json()).toEqual({ error: "bad_record", message });
    }
    expect(count(w.db, "recordings")).toBe(0);
  });

  test("FLAC bytes that do not hash to audio.sha256 are 400 bad_hash", async () => {
    const h = hub();
    const body = record(1);
    body.audio!.sha256 = sha("other");
    const res = await post(h, "/v1/records", body);
    expect(res.status).toBe(400);
    expect(await res.json()).toEqual({ error: "bad_hash", message: "the FLAC bytes do not hash to audio.sha256" });
  });

  test("a record that names another device than the token is 403", async () => {
    const h = hub();
    const res = await post(h, "/v1/records", record(1, { device: "someone-else" }));
    expect(res.status).toBe(403);
    expect(await res.json()).toEqual({
      error: "device_mismatch",
      message: "the record names another device than the token",
    });
  });

  test("a recording of another device is 403, other audio is 409", async () => {
    const h = hub();
    await post(h, "/v1/records", record(1));
    const other = await post(h, "/v1/records", record(1), TOKEN_B);
    expect(other.status).toBe(403);
    expect(await other.json()).toEqual({ error: "device_mismatch", message: "the recording belongs to another device" });
    const conflict = await post(h, "/v1/records", record(1, { audio: monoFlac(99) }));
    expect(conflict.status).toBe(409);
    expect(await conflict.json()).toEqual({ error: "audio_conflict", message: "the recording already has other audio" });
  });

  test("the NAS window is 503 nas_window with Retry-After", async () => {
    const h = hub({ clock: IN_WINDOW });
    const res = await post(h, "/v1/records", record(1));
    expect(res.status).toBe(503);
    expect(res.headers.get("retry-after")).toBe("3600");
    expect(await res.json()).toEqual({ error: "nas_window", message: "the NAS is busy from 10:57 to 12:00 UTC" });
  });

  test("a share that is not mounted is 503 share_unavailable and stores no row", async () => {
    const h = hub({ share: false });
    const res = await post(h, "/v1/records", record(1));
    expect(res.status).toBe(503);
    expect(await res.json()).toEqual({ error: "share_unavailable", message: "the transcripts share is not mounted" });
    expect(count(w.db, "recordings")).toBe(0);
  });
});

describe("POST /v1/records/:id/reconfirm", () => {
  const held = (n: number) => ({
    flac_sha256: sha(monoFlac(n)),
    text_sha256: { raw: sha(`raw words of take ${n}`), clean: sha(`Clean words of take ${n}.`) },
    source_sha256: sha(`wav ${n}`),
  });

  test("ok when every hash matches, the FLAC on the share included", async () => {
    const h = hub();
    await post(h, "/v1/records", record(1));
    const res = await post(h, `/v1/records/${recordingId(1).toUpperCase()}/reconfirm`, held(1));
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ ok: true });
    expect(JSON.parse(w.lines[1]!)).toMatchObject({
      route: "POST /v1/records/:id/reconfirm",
      recording_id: recordingId(1),
    });
  });

  test("names each mismatch", async () => {
    const h = hub();
    await post(h, "/v1/records", record(1));
    const flac = monoFlac(1);
    // The FLAC on the share changed under the hub.
    await Bun.write(join(w.shareRoot, "artifacts", sha(flac).slice(0, 2), `${sha(flac)}.flac`), "changed");
    const res = await post(h, `/v1/records/${recordingId(1)}/reconfirm`, {
      flac_sha256: sha(flac),
      text_sha256: { raw: sha("x"), clean: null },
      source_sha256: null,
    });
    expect(await res.json()).toEqual({
      ok: false,
      mismatches: [
        { field: "flac_file", expected: sha(flac), found: sha("changed") },
        { field: "source", expected: null, found: sha("wav 1") },
        { field: "raw", expected: sha("x"), found: [sha("raw words of take 1")] },
        { field: "clean", expected: null, found: [sha("Clean words of take 1.")] },
      ],
    });
  });

  test("a recording the hub does not hold, another device's, and a bad id", async () => {
    const h = hub();
    const missing = await post(h, `/v1/records/${recordingId(5)}/reconfirm`, held(5));
    expect(await missing.json()).toEqual({
      ok: false,
      mismatches: [{ field: "recording", expected: recordingId(5), found: null }],
    });
    await post(h, "/v1/records", record(1));
    const other = await post(h, `/v1/records/${recordingId(1)}/reconfirm`, held(1), TOKEN_B);
    expect(other.status).toBe(403);
    expect(await other.json()).toEqual({ error: "device_mismatch", message: "the recording belongs to another device" });
    const bad = await post(h, "/v1/records/not-a-uuid/reconfirm", held(1));
    expect(bad.status).toBe(400);
    expect(await bad.json()).toEqual({ error: "bad_record", message: "recording_id must be a UUID" });
    const differs = await post(h, `/v1/records/${recordingId(1)}/reconfirm`, { ...held(1), recording_id: recordingId(2) });
    expect(await differs.json()).toEqual({ error: "bad_record", message: "recording_id in the body differs from the path" });
    const none = await post(h, `/v1/records/${recordingId(1)}/reconfirm`, held(1), null);
    expect(none.status).toBe(401);
  });
});

describe("GET /v1/search", () => {
  test("fused keyword search over the cleaned text, with the token gate", async () => {
    const h = hub();
    await post(h, "/v1/records", record(1));
    await post(h, "/v1/records", record(2, { clean: "Something else entirely." }));
    const res = await post(h, "/v1/search?q=take%201", null, TOKEN_A, "GET");
    expect(res.status).toBe(200);
    const body = await res.json();
    expect(body.results.length).toBe(1);
    expect(body.results[0].recording_id).toBe(recordingId(1));
    expect(body.results[0].recorded_at).toBe("2026-11-11T10:00:00.000Z");
    expect(body.results[0].score).toBeCloseTo(2 / 61, 10);
    const empty = await post(h, "/v1/search?q=%20", null, TOKEN_A, "GET");
    expect(empty.status).toBe(400);
    expect(await empty.json()).toEqual({ error: "no_query", message: "send ?q=<words>" });
    const none = await post(h, "/v1/search?q=take", null, null, "GET");
    expect(none.status).toBe(401);
  });
});
