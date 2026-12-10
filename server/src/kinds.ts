// The kinds that POST /v1/records takes besides the plain Bun Hub's record:
//   no "kind"            the Transcriber archive record of record.ts, answered exactly as before
//   kind "transcript"    one Parley dictation:  { kind, client_id, transcript: {...} }
//   kind "annotation"    one Parley capture:    { kind, client_id, annotation: {...}, files: [...] }
//   kind "appshot"       one Parley app shot:   { kind, client_id, app_shot: {...}, files: [...] }
// client_id is the id the client made. With the device of the token it is the idempotency key:
// the stored id is a UUIDv5 of both, and a repeated post of one record makes one row.
// Each file is { name, role, content_type, base64 }. The hub hashes the bytes itself.
import type { Database } from "bun:sqlite";
import { HttpError, httpError } from "./errors.ts";
import { NS, pythonJson, stamp, uuid5 } from "./ids.ts";
import { cleanupId, transcriptionId } from "./ids.ts";
import type { Confirm, DeviceId, RecordingId, Rows, Sha256 } from "./record.ts";
import { sha256Hex } from "./record.ts";

export type Kind = "record" | "transcript" | "annotation" | "appshot";

const bad = (message: string) => httpError(400, "bad_record", message);

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === "object" && v !== null && !Array.isArray(v);

function obj(parent: Obj, key: string): Obj {
  const v = parent[key];
  if (!isObj(v)) throw bad(`${key} must be an object`);
  return v;
}
function str(o: Obj, key: string, max = 1_000_000): string {
  const v = o[key];
  if (typeof v !== "string") throw bad(`${key} must be a string`);
  if (v.length > max) throw bad(`${key} must have at most ${max} characters`);
  return v;
}
function strOrNull(o: Obj, key: string, max = 1_000_000): string | null {
  const v = o[key];
  if (v === null || v === undefined) return null;
  if (typeof v !== "string") throw bad(`${key} must be a string or null`);
  if (v.length > max) throw bad(`${key} must have at most ${max} characters`);
  return v;
}
function numOrNull(o: Obj, key: string): number | null {
  const v = o[key];
  if (v === null || v === undefined) return null;
  if (typeof v !== "number" || !Number.isFinite(v) || v < 0)
    throw bad(`${key} must be a number of 0 or more, or null`);
  return v;
}
function time(o: Obj, key: string): string | null {
  const v = strOrNull(o, key, 64);
  if (v === null) return null;
  try {
    return stamp(v);
  } catch (error) {
    throw bad(`${key}: ${error instanceof Error ? error.message : "not a time"}`);
  }
}

/// The kind of a posted body. A body with no kind is the plain Bun Hub's record.
export function kindOf(body: unknown): Kind {
  if (!isObj(body) || body.kind === undefined) return "record";
  if (body.kind === "transcript" || body.kind === "annotation" || body.kind === "appshot")
    return body.kind;
  throw bad("kind must be transcript, annotation or appshot");
}

const CLIENT_ID = /^[A-Za-z0-9][A-Za-z0-9._:-]{0,127}$/;

function clientId(body: Obj): string {
  const id = body.client_id;
  if (typeof id !== "string" || !CLIENT_ID.test(id))
    throw bad("client_id must be 1 to 128 letters, digits and . _ : -");
  return id;
}

/// The stored id of a record that a device made with a client id.
export const recordId = (kind: Exclude<Kind, "record">, device: DeviceId, client: string) =>
  uuid5(NS, `parley|${kind}|${device}|${client}`);

// ---------------------------------------------------------------- transcript

/// A Parley dictation as rows of the transcripts tables: the recording (mode "dictate", no audio),
/// its transcription and a cleanup of the same text, so search, the viewer and insights treat it
/// like any other take. The text Parley inserted is final, so the cleanup model is "none".
export function parseTranscript(body: unknown, device: DeviceId): { rows: Rows; client: string } {
  if (!isObj(body)) throw bad("the body must be a JSON object");
  const client = clientId(body);
  const t = obj(body, "transcript");
  const id = recordId("transcript", device, client) as RecordingId;
  const at = time(t, "recorded_at");
  const engine = str(t, "engine", 64);
  const model = strOrNull(t, "model", 200) ?? engine;
  const text = str(t, "text");
  const settings: Record<string, unknown> = { source: "parley", client_id: client };
  for (const key of ["delivery", "fallback"]) {
    const v = strOrNull(t, key, 300);
    if (v !== null) settings[key] = v;
  }
  const tid = transcriptionId(id, engine, model, at);
  return {
    client,
    rows: {
      recording: {
        recording_id: id,
        recorded_at: at,
        device_id: device,
        mode: "dictate",
        status: "done",
        language: strOrNull(t, "language", 64),
        app: strOrNull(t, "app", 300),
        duration_seconds: numOrNull(t, "duration_seconds"),
        audio_sha256: null,
      },
      audio: null,
      transcription: {
        transcription_id: tid,
        recording_id: id,
        provider: engine,
        model,
        model_version: null,
        settings: pythonJson(settings),
        created_at: at,
        processing_seconds: null,
        detected_language: null,
        text,
      },
      cleanup: {
        cleanup_id: cleanupId(tid),
        transcription_id: tid,
        recording_id: id,
        engine: "Parley",
        engine_version: null,
        model: "none",
        model_sha256: null,
        prompt_sha256: null,
        created_at: at,
        status: "done",
        text,
      },
    },
  };
}

// ---------------------------------------------------------------- files

/// The content types a file may have. The viewer serves each with this type, never as HTML.
export const CONTENT_TYPES = new Set([
  "image/png",
  "image/jpeg",
  "video/mp4",
  "video/quicktime",
  "audio/wav",
  "application/json",
  "text/markdown",
  "text/plain",
]);
const ROLES = new Set(["image", "frame", "contact-sheet", "video", "audio", "manifest", "summary"]);
const FILE_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]*(\/[A-Za-z0-9][A-Za-z0-9._-]*){0,3}$/;
const MAX_FILES = 200;

export type FileIn = {
  name: string;
  role: string;
  content_type: string;
  sha256: Sha256;
  bytes: Uint8Array;
};

function parseFiles(body: Obj): FileIn[] {
  const list = body.files ?? [];
  if (!Array.isArray(list)) throw bad("files must be a list");
  if (list.length > MAX_FILES) throw bad(`files must hold at most ${MAX_FILES} files`);
  const names = new Set<string>();
  return list.map((f, i) => {
    if (!isObj(f)) throw bad(`files[${i}] must be an object`);
    const name = str(f, "name", 200);
    if (!FILE_NAME.test(name) || name.split("/").some((p) => p === "." || p === ".."))
      throw bad(`files[${i}].name must be a relative path of letters, digits and . _ -`);
    if (names.has(name)) throw bad(`files[${i}].name repeats ${name}`);
    names.add(name);
    const role = str(f, "role", 40);
    if (!ROLES.has(role)) throw bad(`files[${i}].role must be one of ${[...ROLES].join(", ")}`);
    const type = str(f, "content_type", 100);
    if (!CONTENT_TYPES.has(type))
      throw bad(`files[${i}].content_type must be one of ${[...CONTENT_TYPES].join(", ")}`);
    const encoded = str(f, "base64", 1 << 30);
    // As record.ts: decode, then require the canonical re-encode to give back the same text.
    const decoded = Buffer.from(encoded, "base64");
    if (decoded.toString("base64") !== encoded) throw bad(`files[${i}].base64 must be base64`);
    const bytes = new Uint8Array(decoded);
    return { name, role, content_type: type, sha256: sha256Hex(bytes), bytes };
  });
}

// ---------------------------------------------------------------- annotation and app shot

export type AnnotationRow = {
  annotation_id: string;
  device_id: DeviceId;
  client_id: string;
  created_at: string | null;
  received_at: string;
  duration_seconds: number | null;
  app: string | null;
  bundle_id: string | null;
  window_title: string | null;
  transcript: string;
  marks: string;
  summary: string | null;
};

export type AppShotRow = {
  app_shot_id: string;
  device_id: DeviceId;
  client_id: string;
  taken_at: string | null;
  received_at: string;
  app: string;
  bundle_id: string | null;
  title: string;
  url: string | null;
  selection: string | null;
  document: string | null;
  outline: string | null;
  withheld: string | null;
  image_withheld: string | null;
};

export type WorkTrailPost =
  | { kind: "annotation"; id: string; client: string; row: AnnotationRow; files: FileIn[] }
  | { kind: "appshot"; id: string; client: string; row: AppShotRow; files: FileIn[] };

export function parseAnnotation(body: unknown, device: DeviceId, now: Date): WorkTrailPost {
  if (!isObj(body)) throw bad("the body must be a JSON object");
  const client = clientId(body);
  const a = obj(body, "annotation");
  const marks = a.marks ?? [];
  if (!Array.isArray(marks)) throw bad("marks must be a list");
  let marksJson: string;
  try {
    marksJson = JSON.stringify(marks);
  } catch {
    throw bad("marks must be JSON");
  }
  const id = recordId("annotation", device, client);
  return {
    kind: "annotation",
    id,
    client,
    files: parseFiles(body),
    row: {
      annotation_id: id,
      device_id: device,
      client_id: client,
      created_at: time(a, "created_at"),
      received_at: now.toISOString(),
      duration_seconds: numOrNull(a, "duration_seconds"),
      app: strOrNull(a, "app", 300),
      bundle_id: strOrNull(a, "bundle_id", 300),
      window_title: strOrNull(a, "window_title", 2000),
      transcript: strOrNull(a, "transcript") ?? "",
      marks: marksJson,
      summary: strOrNull(a, "summary"),
    },
  };
}

export function parseAppShot(body: unknown, device: DeviceId, now: Date): WorkTrailPost {
  if (!isObj(body)) throw bad("the body must be a JSON object");
  const client = clientId(body);
  const s = obj(body, "app_shot");
  const id = recordId("appshot", device, client);
  return {
    kind: "appshot",
    id,
    client,
    files: parseFiles(body),
    row: {
      app_shot_id: id,
      device_id: device,
      client_id: client,
      taken_at: time(s, "taken_at"),
      received_at: now.toISOString(),
      app: str(s, "app", 300),
      bundle_id: strOrNull(s, "bundle_id", 300),
      title: strOrNull(s, "title", 2000) ?? "",
      url: strOrNull(s, "url", 4000),
      selection: strOrNull(s, "selection", 20_000),
      document: strOrNull(s, "document", 4000),
      outline: strOrNull(s, "outline"),
      withheld: strOrNull(s, "withheld", 100),
      image_withheld: strOrNull(s, "image_withheld", 100),
    },
  };
}

const TABLE = { annotation: "annotations", appshot: "app_shots" } as const;
const KEY = { annotation: "annotation_id", appshot: "app_shot_id" } as const;

/// The device that holds a record id, or null when there is no row.
export function ownerOf(db: Database, kind: "annotation" | "appshot", id: string): string | null {
  return (
    db
      .query<{ device_id: string }, [string]>(
        `select device_id from ${TABLE[kind]} where ${KEY[kind]} = ?`,
      )
      .get(id)?.device_id ?? null
  );
}

/// Write one annotation or app shot and its file rows, in one BEGIN IMMEDIATE transaction with
/// INSERT OR IGNORE: a repeated post changes nothing, and the first post of an id wins.
export function writeWorkTrail(db: Database, post: WorkTrailPost, paths: Map<string, string>) {
  db.transaction(() => {
    const owner = ownerOf(db, post.kind, post.id);
    if (owner !== null && owner !== post.row.device_id)
      throw httpError(403, "device_mismatch", "the record belongs to another device");
    const row: Record<string, string | number | null> = post.row;
    const keys = Object.keys(row);
    db.query(
      `insert or ignore into ${TABLE[post.kind]}(${keys.join(", ")}) values (${keys.map(() => "?").join(", ")})`,
    ).run(...keys.map((k) => row[k] ?? null));
    // Files only with the first post of the record: a repeat adds no file rows.
    if (owner !== null) return;
    for (const f of post.files)
      db.query(
        "insert or ignore into files(owner_kind, owner_id, name, role, content_type, sha256, bytes, path)" +
          " values (?, ?, ?, ?, ?, ?, ?, ?)",
      ).run(post.kind, post.id, f.name, f.role, f.content_type, f.sha256, f.bytes.length, paths.get(f.sha256)!);
  }).immediate();
}

export type WorkTrailConfirm = {
  kind: "annotation" | "appshot";
  id: string;
  client_id: string;
  files: { name: string; sha256: string; bytes: number }[];
};

/// The confirm of a stored annotation or app shot, read from the stored rows.
export function confirmWorkTrail(db: Database, post: WorkTrailPost): WorkTrailConfirm {
  const files = db
    .query<{ name: string; sha256: string; bytes: number }, [string, string]>(
      "select name, sha256, bytes from files where owner_kind = ? and owner_id = ? order by name",
    )
    .all(post.kind, post.id);
  return { kind: post.kind, id: post.id, client_id: post.client, files };
}

/// The confirm of a Parley transcript: the record confirm, with its kind and client id.
export const confirmTranscript = (confirm: Confirm, client: string) => ({
  kind: "transcript" as const,
  id: confirm.recording_id,
  client_id: client,
  ...confirm,
});

export const isHttpError = (e: unknown): e is HttpError => e instanceof HttpError;
