// Test fixtures: a transcripts database made from schema.sql in a temp folder, a mounted share
// (its marker), a token table with two devices, a fixed clock outside the NAS window and a log
// that keeps its lines. No test reads the real config, database or share.
import { Database } from "bun:sqlite";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

export const SCHEMA = join(import.meta.dir, "../schema.sql");
export const TOKEN_A = "a".repeat(48);
export const TOKEN_B = "b".repeat(48);
export const DEVICE_A = "device-a";
export const DEVICE_B = "device-b";
export const NOON_BEFORE = new Date("2026-11-20T08:00:00.000Z");
export const IN_WINDOW = new Date("2026-11-20T11:00:00.000Z");

export const sha = (data: Uint8Array | string) => createHash("sha256").update(data).digest("hex");

export type World = {
  dir: string;
  dbPath: string;
  db: Database;
  shareRoot: string;
  filesRoot: string;
  configDir: string;
  tokensPath: string;
  lines: string[];
  log: (line: string) => void;
  close: () => void;
};

/// A new world. share: whether the share marker is there.
export function world({ share = true } = {}): World {
  const dir = mkdtempSync(join(tmpdir(), "parley-hub-test-"));
  const dbPath = join(dir, "transcripts.sqlite");
  const db = new Database(dbPath, { strict: true, create: true });
  db.run(readFileSync(SCHEMA, "utf8"));
  const shareRoot = join(dir, "share");
  mkdirSync(shareRoot);
  if (share) writeFileSync(join(shareRoot, ".transcriber-hub-share"), "{}\n");
  const configDir = join(dir, "config");
  mkdirSync(configDir);
  const tokensPath = join(configDir, "tokens.json");
  writeFileSync(tokensPath, JSON.stringify({ [sha(TOKEN_A)]: DEVICE_A, [sha(TOKEN_B)]: DEVICE_B }));
  db.run(`insert into devices(device_id, name, owner, "from") values ('${DEVICE_A}', 'MacBook', 'Ford', '2020-01-01')`);
  const lines: string[] = [];
  return {
    dir,
    dbPath,
    db,
    shareRoot,
    filesRoot: join(shareRoot, "files"),
    configDir,
    tokensPath,
    lines,
    log: (line) => lines.push(line),
    close: () => {
      db.close();
      rmSync(dir, { recursive: true, force: true });
    },
  };
}

/// The smallest byte string that the hub takes as a mono FLAC: "fLaC", a STREAMINFO header and
/// 34 bytes whose channel field is 0 (1 channel). seed makes each one differ.
export function monoFlac(seed = 1): Uint8Array {
  const bytes = new Uint8Array(60);
  bytes.set([0x66, 0x4c, 0x61, 0x43, 0x80, 0x00, 0x00, 0x22]);
  bytes[50] = seed & 0xff;
  bytes[51] = (seed >> 8) & 0xff;
  return bytes;
}

export const recordingId = (n: number) => `0000000${n}-1111-4222-8333-444455556666`.slice(-36);

/// A Transcriber archive record as the plain Bun Hub takes it.
export function record(
  n: number,
  opts: { audio?: Uint8Array | null; raw?: string; clean?: string | null; device?: string | null; mode?: string | null } = {},
) {
  const audio = opts.audio === undefined ? monoFlac(n) : opts.audio;
  const raw = opts.raw ?? `raw words of take ${n}`;
  const clean = opts.clean === undefined ? `Clean words of take ${n}.` : opts.clean;
  return {
    recording: {
      recording_id: recordingId(n).toUpperCase(),
      recorded_at: `2026-11-1${n % 10}T10:00:00Z`,
      device_id: opts.device ?? null,
      mode: opts.mode === undefined ? "dictation" : opts.mode,
      status: "done",
      language: "en",
      app: "com.apple.TextEdit",
      duration_seconds: 4.5,
    },
    transcription: {
      provider: "deepgram",
      model: "nova-3",
      model_version: null,
      settings: { language: "en", vocabulary: ["Parley"] },
      processing_seconds: 0.4,
      detected_language: "en",
      text: raw,
    },
    cleanup:
      clean === null
        ? null
        : {
            engine: "Transcriber",
            engine_version: "1.0",
            model: "none",
            model_sha256: null,
            prompt_sha256: null,
            status: "done",
            text: clean,
          },
    audio: audio
      ? {
          sha256: sha(audio),
          source_sha256: sha(`wav ${n}`),
          source_bytes: 1000,
          sample_rate: 16000,
          frame_count: 72000,
          flac_base64: Buffer.from(audio).toString("base64"),
        }
      : null,
  };
}

export const post = (
  hub: { fetch: (req: Request) => Promise<Response> },
  path: string,
  body: unknown,
  token: string | null = TOKEN_A,
  method = "POST",
) =>
  hub.fetch(
    new Request(`https://hub.test${path}`, {
      method,
      headers: {
        ...(token === null ? {} : { authorization: `Bearer ${token}` }),
        "content-type": "application/json",
      },
      ...(method === "GET" || method === "HEAD" ? {} : { body: typeof body === "string" ? body : JSON.stringify(body) }),
    }),
  );

export const get = (
  app: { fetch: (req: Request) => Promise<Response> },
  path: string,
  headers: Record<string, string> = {},
  method = "GET",
) => app.fetch(new Request(`http://viewer.test${path}`, { method, headers }));

export const count = (db: Database, table: string) =>
  db.query<{ n: number }, []>(`select count(*) n from ${table}`).get()!.n;
