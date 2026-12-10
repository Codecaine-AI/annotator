// The hub's routes, as one fetch handler that main.ts serves over TLS and the tests call directly.
//   POST /v1/records                       store one record, reply with the confirm. A body with no
//                                          kind is the Transcriber archive record (record.ts), as the
//                                          plain Bun Hub took it. kind transcript, annotation or
//                                          appshot is a Parley record (kinds.ts).
//   POST /v1/records/{recording_id}/reconfirm  re-hash the FLAC on the share and compare every hash
//                                          (and, when sent, the source WAV's SHA-256)
//   GET  /v1/search?q=...                  keyword search over the cleaned text
//   GET  /healthz                          "ok", no auth
// Every route but /healthz needs a device token, and main.ts serves every route over TLS only.
// Each route is an Effect; an HttpError becomes its JSON reply and any other failure a logged 500,
// at the handler boundary only. It logs one line per request (time, route, device_id, status,
// recording_id) and never a token, a header, a query or a text. After each 200 POST /v1/records it
// writes the time to the sync state file (syncStatePath), through a temp file and a rename, so the
// last client sync survives a log rotation and a restart. A failed state write is logged and never
// fails the sync.
import type { Database } from "bun:sqlite";
import { Effect, Layer, ManagedRuntime } from "effect";
import { randomBytes } from "node:crypto";
import { rename, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { codeOf, httpError, messageOf, toFailure, type HttpError, type Internal } from "./errors.ts";
import { FilesStore } from "./files.ts";
import {
  confirmTranscript,
  confirmWorkTrail,
  kindOf,
  ownerOf,
  parseAnnotation,
  parseAppShot,
  parseTranscript,
  writeWorkTrail,
} from "./kinds.ts";
import { hasWorkTrail } from "./migrate.ts";
import {
  parseHeld,
  parseRecordPost,
  parseRecordingId,
  type DeviceId,
  type RecordingId,
  type Rows,
} from "./record.ts";
import { search } from "./search.ts";
import { assertWindowOpen, Share, type Clock } from "./share.ts";
import { assertWritable, confirmFor, recordingOwner, storedHashes, writeRows } from "./store.ts";
import { deviceFor, readTokens } from "./tokens.ts";

export type HubConfig = {
  db: Database;
  shareRoot: string;
  tokensPath: string;
  /// The files folder of annotations and app shots. Default <shareRoot>/files.
  filesRoot?: string;
  /// The file that holds the time of the last 200 POST /v1/records, as {"last_sync": ISO time}.
  syncStatePath?: string;
  /// Whether the work trail tables are there (the migration ran). Default: read from the database.
  workTrail?: boolean;
  clock?: Clock;
  log?: (line: string) => void;
};

export type LogLine = {
  time: string;
  route: string;
  device_id: string | null;
  status: number;
  recording_id: string | null;
};

type Context = { device: DeviceId | null; recording: string | null };
type Failure = HttpError | Internal;

const json = (body: unknown, status = 200, headers: Record<string, string> = {}) =>
  Response.json(body, { status, headers: { "Cache-Control": "no-store", ...headers } });

const RECONFIRM = /^\/v1\/records\/([^/]+)\/reconfirm$/;

/// A synchronous step whose throw is a Failure.
const attempt = <A>(step: () => A): Effect.Effect<A, Failure> =>
  Effect.try({ try: step, catch: toFailure });
/// An asynchronous step whose rejection is a Failure.
const attemptAsync = <A>(step: () => Promise<A>): Effect.Effect<A, Failure> =>
  Effect.tryPromise({ try: step, catch: toFailure });

export function createHub(config: HubConfig) {
  const clock = config.clock ?? (() => new Date());
  const log = config.log ?? ((line: string) => process.stdout.write(`${line}\n`));
  const share = new Share(config.shareRoot, clock);
  const files = new FilesStore(config.filesRoot ?? join(config.shareRoot, "files"), config.shareRoot, clock);
  const { db } = config;
  const workTrail = config.workTrail ?? hasWorkTrail(db);
  /// The runtime of every request: one per hub, built once (one-runner rule).
  const runtime = ManagedRuntime.make(Layer.empty);
  /// The state writes, one after another, so a later sync never lands before an earlier one.
  let syncWrites: Promise<void> = Promise.resolve();

  /// Write the time of a sync to the state file. It never throws and is never awaited by a request.
  function recordSync(time: Date) {
    const path = config.syncStatePath;
    if (!path) return;
    syncWrites = syncWrites.then(async () => {
      const temp = `${path}.${randomBytes(6).toString("hex")}.tmp`;
      try {
        await writeFile(temp, `${JSON.stringify({ last_sync: time.toISOString() })}\n`, {
          mode: 0o600,
          flag: "wx",
        });
        await rename(temp, path);
      } catch (error) {
        await rm(temp, { force: true }).catch(() => {});
        try {
          process.stderr.write(
            `${JSON.stringify({ time: clock().toISOString(), event: "error", route: "sync state", message: messageOf(error) })}\n`,
          );
        } catch {
          // A failed log line never fails the sync.
        }
      }
    });
  }

  const authenticate = (req: Request, ctx: Context) =>
    attemptAsync(async () => {
      ctx.device = deviceFor(await readTokens(config.tokensPath), req.headers.get("authorization"));
      return ctx.device;
    });

  const windowOpen = attempt(() => assertWindowOpen(clock()));

  const body = (req: Request) =>
    Effect.tryPromise({
      try: async () => (await req.json()) as unknown,
      catch: () => httpError(400, "bad_json", "the body must be complete JSON"),
    });

  const assertOwner = (id: RecordingId, device: DeviceId) =>
    attempt(() => {
      const owner = recordingOwner(db, id);
      if (owner && owner.device_id !== device)
        throw httpError(403, "device_mismatch", "the recording belongs to another device");
      return owner;
    });

  /// Store the rows of one take: the plain Bun Hub's write, for the archive record and a Parley
  /// transcript alike.
  const storeRows = (rows: Rows) =>
    Effect.gen(function* () {
      // Refuse early, before the FLAC upload. writeRows checks again inside its write lock.
      yield* attempt(() => assertWritable(db, rows));
      const audio = rows.audio;
      if (audio) yield* attemptAsync(() => share.putFlac(audio.sha256, audio.flac));
      yield* attempt(() => writeRows(db, rows));
      return yield* attempt(() => confirmFor(db, rows));
    });

  const postRecord = (req: Request, ctx: Context) =>
    Effect.gen(function* () {
      const device = yield* authenticate(req, ctx);
      yield* windowOpen;
      const posted = yield* body(req);
      const kind = yield* attempt(() => kindOf(posted));
      if (kind === "record") {
        const rows = yield* attempt(() => parseRecordPost(posted, device));
        ctx.recording = rows.recording.recording_id;
        return json(yield* storeRows(rows));
      }
      if (kind === "transcript") {
        const { rows, client } = yield* attempt(() => parseTranscript(posted, device));
        ctx.recording = rows.recording.recording_id;
        return json(confirmTranscript(yield* storeRows(rows), client));
      }
      if (!workTrail)
        return yield* Effect.fail(
          httpError(503, "schema_not_ready", "the hub database has no work trail tables yet"),
        );
      const post = yield* attempt(() =>
        kind === "annotation" ? parseAnnotation(posted, device, clock()) : parseAppShot(posted, device, clock()),
      );
      ctx.recording = post.id;
      const owner = yield* attempt(() => ownerOf(db, post.kind, post.id));
      if (owner !== null && owner !== device)
        return yield* Effect.fail(
          httpError(403, "device_mismatch", "the record belongs to another device"),
        );
      // The files go first, then the rows, as the FLAC does: a row never names a missing file.
      // A repeat of a stored record writes no file.
      const paths = new Map<string, string>();
      if (owner === null)
        for (const f of post.files)
          if (!paths.has(f.sha256))
            paths.set(f.sha256, (yield* attemptAsync(() => files.put(f.sha256, f.bytes))).path);
      yield* attempt(() => writeWorkTrail(db, post, paths));
      return json(yield* attempt(() => confirmWorkTrail(db, post)));
    });

  const reconfirm = (req: Request, ctx: Context, rawId: string) =>
    Effect.gen(function* () {
      const device = yield* authenticate(req, ctx);
      yield* windowOpen;
      const id = yield* attempt(() => parseRecordingId(decodeURIComponent(rawId)));
      ctx.recording = id;
      const posted = yield* body(req);
      const held = yield* attempt(() => parseHeld(posted, id));
      const owner = yield* assertOwner(id, device);
      if (!owner)
        return json({ ok: false, mismatches: [{ field: "recording", expected: id, found: null }] });
      // Read the stored hashes after the awaited FLAC hash, so a concurrent re-send cannot leave
      // the text hashes stale.
      const before = yield* attempt(() => storedHashes(db, id));
      const nasPath = before.nas_path;
      const onShare =
        before.audio_sha256 && nasPath ? yield* attemptAsync(() => share.hash(nasPath)) : null;
      const stored = yield* attempt(() => storedHashes(db, id));
      const mismatches: {
        field: string;
        expected: string | null;
        found: string | string[] | null;
      }[] = [];
      if (held.flac_sha256 !== stored.audio_sha256)
        mismatches.push({
          field: "flac_row",
          expected: held.flac_sha256,
          found: stored.audio_sha256,
        });
      if (stored.audio_sha256 && onShare !== stored.audio_sha256)
        mismatches.push({ field: "flac_file", expected: stored.audio_sha256, found: onShare });
      if (held.source_sha256 !== undefined && held.source_sha256 !== stored.source_sha256)
        mismatches.push({
          field: "source",
          expected: held.source_sha256,
          found: stored.source_sha256,
        });
      for (const field of ["raw", "clean"] as const) {
        const want = held.text_sha256[field];
        const have = stored[field];
        if (want === null ? have.length > 0 : !have.includes(want))
          mismatches.push({ field, expected: want, found: have });
      }
      return json(mismatches.length ? { ok: false, mismatches } : { ok: true });
    });

  const searchRoute = (req: Request, ctx: Context, url: URL) =>
    Effect.gen(function* () {
      yield* authenticate(req, ctx);
      const q = url.searchParams.get("q")?.trim() ?? "";
      if (!q) return yield* Effect.fail(httpError(400, "no_query", "send ?q=<words>"));
      return json({ results: yield* attempt(() => search(db, q)) });
    });

  const route = (
    req: Request,
    url: URL,
    ctx: Context,
  ): Effect.Effect<readonly [string, Response], Failure> => {
    const { pathname } = url;
    if (pathname === "/healthz")
      return Effect.succeed([
        "GET /healthz",
        req.method === "GET" ? new Response("ok") : json({ error: "method" }, 405),
      ]);
    if (pathname === "/v1/records" && req.method === "POST")
      return Effect.map(postRecord(req, ctx), (res) => ["POST /v1/records", res] as const);
    const m = RECONFIRM.exec(pathname);
    if (m && req.method === "POST")
      return Effect.map(
        reconfirm(req, ctx, m[1]!),
        (res) => ["POST /v1/records/:id/reconfirm", res] as const,
      );
    if (pathname === "/v1/search" && req.method === "GET")
      return Effect.map(searchRoute(req, ctx, url), (res) => ["GET /v1/search", res] as const);
    return Effect.succeed(["other", json({ error: "not_found" }, 404)]);
  };

  /// The handler boundary: the one place a Failure becomes a reply.
  const reply = (failure: Failure, name: string): Response => {
    if (failure._tag === "HttpError")
      return json({ error: failure.code, message: failure.message }, failure.status, failure.headers);
    process.stderr.write(
      `${JSON.stringify({ time: clock().toISOString(), event: "error", route: name, code: codeOf(failure.cause), message: messageOf(failure.cause) })}\n`,
    );
    return json({ error: "internal" }, 500);
  };

  const handle = (req: Request) =>
    Effect.gen(function* () {
      const ctx: Context = { device: null, recording: null };
      const url = new URL(req.url);
      const first = `${req.method} ${url.pathname.startsWith("/v1/records/") ? "/v1/records/:id/reconfirm" : url.pathname}`;
      const [name, res] = yield* route(req, url, ctx).pipe(
        Effect.catch((failure) => Effect.sync(() => [first, reply(failure, first)] as const)),
      );
      const line: LogLine = {
        time: clock().toISOString(),
        route: name,
        device_id: ctx.device,
        status: res.status,
        recording_id: ctx.recording,
      };
      log(JSON.stringify(line));
      if (name === "POST /v1/records" && res.status === 200) {
        try {
          recordSync(clock());
        } catch {
          // A failed state write never fails the sync.
        }
      }
      return res;
    });

  const fetch = (req: Request): Promise<Response> => runtime.runPromise(handle(req));

  return { fetch, dispose: () => runtime.dispose() };
}
