// The read-only viewer API that main.ts serves on 127.0.0.1:8798 for transcripts.lascari.dev. It
// has its own handler and its own readonly database handle, so no /v1 write route reaches it.
//   GET /, /insights, /nas    Hub/viewer/index.html     GET /app.js, /style.css   Hub/viewer files
//   GET /api/records?q=&source=&mode=&from=&to=&since=&audio=&page=   20 rows per page, newest first.
//                             With q, the fused search of /v1/search, filtered before its top 20 cut.
//                             q has at most 200 characters and 16 words, else 400 q_too_long.
//   GET /api/records/<id>     one recording, its transcriptions, cleanups, audio row and device
//   GET /audio/<sha256>.flac  the FLAC, with 206 for a Range request. 503 nas_window 10:57-12:00 UTC
//   GET /api/insights         words per minute, total words, takes and words per app
//   GET /api/nas              the status file of the daily NAS status job
//   GET /api/items?kind=&from=&to=&since=&page=   the work trail: transcripts, annotations and app
//                             shots, 20 rows per page, newest first. kind is all (default),
//                             transcript, annotation or appshot. Each row carries its length, its
//                             thumbnail file, an app shot's URL, and an annotation's mark and file
//                             counts. since is an ISO time: rows at or after it.
//   GET /api/facets           the counts of the filter rail (kinds, sources, audio, modes) and the
//                             names of known app bundle ids. Kept for 1 min, like insights.
//   GET /api/annotations/<id> one annotation, its marks and transcript, and its files
//   GET /api/appshots/<id>    one app shot, its app, title and text, and its files
//   GET /files/<sha256>       one file of an annotation or app shot, with 206 for a Range request
// Every method but GET and HEAD gets 405. Every response carries Cache-Control: no-store and
// Content-Security-Policy: default-src 'self'. Each route catches its own errors and answers 500, so a
// viewer bug never stops the hub. It logs one line per request (time, listener, route, status) and
// never a query or a text. The handler runs each request as an Effect on one runtime per viewer, and
// turns a failure into its reply at that boundary only.
import { Effect, Layer, ManagedRuntime } from "effect";
import { Database, type SQLQueryBindings } from "bun:sqlite";
import { constants } from "node:fs";
import { lstat, open, realpath, stat, type FileHandle } from "node:fs/promises";
import { join } from "node:path";
import { HttpError, httpError, toFailure } from "./errors.ts";
import { FilesStore } from "./files.ts";
import { hasWorkTrail } from "./migrate.ts";
import { APP_NAMES, insights, type Insights } from "./insights.ts";
import { parseRecordingId, type Sha256 } from "./record.ts";
import { search, snippet, tokens, type RecordingFilter } from "./search.ts";
import { ArtifactReader, type Clock } from "./share.ts";

export type ViewerConfig = {
  db: Database;
  shareRoot: string;
  /// The files folder of annotations and app shots. Default <shareRoot>/files.
  filesRoot?: string;
  /// The folder of index.html, app.js and style.css (cp4).
  staticRoot: string;
  /// The file the daily NAS status job writes (cp5).
  nasStatusPath: string;
  clock?: Clock;
  log?: (line: string) => void;
};

const PAGE_SIZE = 20;
const MAX_PAGE = 100_000;
const INSIGHTS_TTL_MS = 60_000;
const MAX_STATUS_BYTES = 1 << 20;
const MAX_STATIC_BYTES = 8 << 20;
/// The longest search: each word adds FTS5 work that runs on the thread of the client listener.
const MAX_Q_LENGTH = 200;
const MAX_Q_WORDS = 16;
const MIN_YEAR = 2000;
const MAX_YEAR = 2100;
/// Open for reading, never through a link, and never waiting on a FIFO or a device.
const READ_FLAGS = constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK;
const SHA_FLAC = /^\/audio\/([0-9a-f]{64})\.flac$/;
const RECORD = /^\/api\/records\/([^/]+)$/;
const ANNOTATION = /^\/api\/annotations\/([^/]+)$/;
const APP_SHOT = /^\/api\/appshots\/([^/]+)$/;
const FILE = /^\/files\/([0-9a-f]{64})$/;
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const WISPR = "Wispr Flow";

const BASE_HEADERS = {
  "Cache-Control": "no-store",
  "Content-Security-Policy": "default-src 'self'",
  "X-Content-Type-Options": "nosniff",
};

const HTML = { file: "index.html", type: "text/html; charset=utf-8" };
const STATIC = new Map<string, { file: string; type: string }>([
  ["/", HTML],
  ["/index.html", HTML],
  ["/insights", HTML],
  ["/nas", HTML],
  ["/app.js", { file: "app.js", type: "text/javascript; charset=utf-8" }],
  ["/style.css", { file: "style.css", type: "text/css; charset=utf-8" }],
  // The design-system copy (viewer/ds/README.md says where it comes from).
  ...["fonts.css", "tokens.css", "layout.css"].map(
    (name) => [`/ds/${name}`, { file: `ds/${name}`, type: "text/css; charset=utf-8" }] as const,
  ),
  ...[
    "IBMPlexMono-Medium",
    "IBMPlexMono-Regular",
    "IBMPlexMono-SemiBold",
    "Inter-Bold",
    "Inter-Medium",
    "Inter-Regular",
    "Inter-SemiBold",
  ].map((name) => [`/fonts/${name}.woff2`, { file: `ds/fonts/${name}.woff2`, type: "font/woff2" }] as const),
]);

const json = (body: unknown, status = 200, headers: Record<string, string> = {}) =>
  Response.json(body, { status, headers: { ...BASE_HEADERS, ...headers } });

/// The viewer's database handle: opened readonly, and query_only on top, so no statement can write.
export function openViewerDb(path: string): Database {
  const db = new Database(path, { readonly: true, strict: true });
  db.exec("PRAGMA query_only = ON");
  db.exec("PRAGMA busy_timeout = 10000");
  return db;
}

/// The filters of /api/records, parsed. Each one is absent or a known value.
type Filters = {
  source?: "transcriber" | "wispr-flow" | "parley";
  mode?: { kind: "none" } | { kind: "value"; value: string };
  from?: string;
  to?: string;
  since?: string;
  audio?: boolean;
};

const PARAMS = new Set(["q", "source", "mode", "from", "to", "since", "audio", "page"]);
const DAY = /^(\d{4})-(\d{2})-(\d{2})$/;

const badFilter = (message: string) => httpError(400, "bad_filter", message);

/// The UTC start of a day given as YYYY-MM-DD in the years 2000 to 2100, plus a number of days, as
/// stored in recorded_at. The year bound keeps the result a 4-digit year that sorts as text.
function dayStart(value: string, name: string, plusDays = 0): string {
  const m = DAY.exec(value);
  const [y, mo, d] = m ? [Number(m[1]), Number(m[2]), Number(m[3])] : [0, 0, 0];
  const time = new Date(Date.UTC(y, mo - 1, d));
  if (!m || time.getUTCFullYear() !== y || time.getUTCMonth() !== mo - 1 || time.getUTCDate() !== d)
    throw badFilter(`${name} must be a date YYYY-MM-DD`);
  if (y < MIN_YEAR || y > MAX_YEAR)
    throw badFilter(`${name} must be in the years ${MIN_YEAR} to ${MAX_YEAR}`);
  return new Date(time.getTime() + plusDays * 86_400_000).toISOString();
}

/// An ISO time in the years 2000 to 2100, as stored in recorded_at (toISOString).
function sinceTime(value: string): string {
  const time = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(:\d{2}(\.\d{1,3})?)?(Z|[+-]\d{2}:\d{2})$/.test(value)
    ? new Date(value)
    : new Date(Number.NaN);
  if (Number.isNaN(time.getTime())) throw badFilter("since must be an ISO time such as 2026-12-01T00:00:00Z");
  const y = time.getUTCFullYear();
  if (y < MIN_YEAR || y > MAX_YEAR)
    throw badFilter(`since must be in the years ${MIN_YEAR} to ${MAX_YEAR}`);
  return time.toISOString();
}

function parseFilters(db: Database, params: URLSearchParams): Filters {
  for (const key of params.keys())
    if (!PARAMS.has(key)) throw badFilter(`unknown parameter ${key.slice(0, 40)}`);
  const filters: Filters = {};
  const source = params.get("source") ?? "";
  if (source === "transcriber" || source === "wispr-flow" || source === "parley") filters.source = source;
  else if (source) throw badFilter("source must be transcriber, wispr-flow or parley");
  const mode = params.get("mode") ?? "";
  if (mode === "none") filters.mode = { kind: "none" };
  else if (mode) {
    const known = db
      .query<{ mode: string }, []>("select distinct mode from recordings where mode is not null")
      .all()
      .map((r) => r.mode);
    if (!known.includes(mode)) throw badFilter(`mode must be none or one of ${known.join(", ")}`);
    filters.mode = { kind: "value", value: mode };
  }
  const from = params.get("from") ?? "";
  if (from) filters.from = dayStart(from, "from");
  const to = params.get("to") ?? "";
  if (to) filters.to = dayStart(to, "to", 1);
  const since = params.get("since") ?? "";
  if (since) filters.since = sinceTime(since);
  const audio = params.get("audio") ?? "";
  if (audio === "1" || audio === "0") filters.audio = audio === "1";
  else if (audio) throw badFilter("audio must be 1 or 0");
  return filters;
}

/// A Wispr Flow take: one with a Wispr Flow transcription, or a take with no mode and no
/// transcription at all. Wispr Flow takes with empty text have no transcription row (importer.py
/// and hub-sync archive.ts store none), and every Wispr Flow take has no mode. A Transcriber take
/// with a transcription is never matched, so its source stays transcriber.
const IS_WISPR =
  "(exists (select 1 from transcriptions t where t.recording_id = r.recording_id and t.provider = ?)" +
  " or (r.mode is null and not exists" +
  " (select 1 from transcriptions t where t.recording_id = r.recording_id)))";

/// A Parley dictation (kinds.ts parseTranscript): mode dictate with a cleanup by the engine "Parley".
/// No Transcriber or Wispr Flow take has that cleanup, so their source reads as before.
const IS_PARLEY =
  "(r.mode = 'dictate' and exists (select 1 from cleanups c where c.recording_id = r.recording_id" +
  " and c.engine = 'Parley'))";

/// The source of a take: parley, wispr-flow or transcriber.
const SOURCE_OF = (isWispr: string) =>
  `case when ${IS_PARLEY} then 'parley' when ${isWispr} then 'wispr-flow' else 'transcriber' end`;

function filterSql(filters: Filters): RecordingFilter {
  const where: string[] = [];
  const args: SQLQueryBindings[] = [];
  if (filters.source === "parley") where.push(IS_PARLEY);
  else if (filters.source) {
    where.push(
      filters.source === "wispr-flow"
        ? `${IS_WISPR} and not ${IS_PARLEY}`
        : `not ${IS_WISPR} and not ${IS_PARLEY}`,
    );
    args.push(WISPR);
  }
  if (filters.mode?.kind === "none") where.push("r.mode is null");
  if (filters.mode?.kind === "value") {
    where.push("r.mode = ?");
    args.push(filters.mode.value);
  }
  if (filters.from) {
    where.push("r.recorded_at >= ?");
    args.push(filters.from);
  }
  if (filters.to) {
    where.push("r.recorded_at < ?");
    args.push(filters.to);
  }
  if (filters.since) {
    where.push("r.recorded_at >= ?");
    args.push(filters.since);
  }
  if (filters.audio !== undefined)
    where.push(filters.audio ? "r.audio_sha256 is not null" : "r.audio_sha256 is null");
  return { where: where.length ? where.join(" and ") : "1", args };
}

type ListRow = {
  recording_id: string;
  recorded_at: string | null;
  source: string;
  mode: string | null;
  status: string;
  app: string | null;
  duration_seconds: number | null;
  has_audio: number;
  text: string | null;
};

/// The columns of one list row. text is the newest cleanup, or the newest raw text without one.
const LIST_COLUMNS =
  "select r.recording_id, r.recorded_at," +
  ` ${SOURCE_OF(IS_WISPR)} as source,` +
  " r.mode, r.status, r.app, r.duration_seconds, r.audio_sha256 is not null as has_audio," +
  " coalesce((select c.text from cleanups c where c.recording_id = r.recording_id" +
  "   order by c.created_at desc, c.rowid desc limit 1)," +
  "  (select t.text from transcriptions t where t.recording_id = r.recording_id" +
  "   order by t.created_at desc, t.rowid desc limit 1)) as text" +
  " from recordings r";

const PREVIEW_LENGTH = 200;

const ITEM_PARAMS = new Set(["kind", "from", "to", "since", "page"]);
const ITEM_KINDS = new Set(["all", "transcript", "annotation", "appshot"]);

type ItemRow = {
  kind: "transcript" | "annotation" | "appshot";
  id: string;
  at: string | null;
  app: string | null;
  title: string | null;
  source: string | null;
  has_image: number;
  has_audio: number;
  duration_seconds: number | null;
  image_sha256: string | null;
  url: string | null;
  marks: number | null;
  files: number | null;
  text: string | null;
};

/// The file a list row shows as its thumbnail: an annotation's contact sheet (else its first frame),
/// or an app shot's image.
const THUMBNAIL = (kind: string, id: string) =>
  `(select f.sha256 from files f where f.owner_kind = '${kind}' and f.owner_id = ${id}` +
  "   and f.role in ('contact-sheet', 'frame', 'image')" +
  "   order by case f.role when 'contact-sheet' then 0 when 'image' then 0 else 1 end, f.name limit 1)";
const FILE_COUNT = (kind: string, id: string) =>
  `(select count(*) from files f where f.owner_kind = '${kind}' and f.owner_id = ${id})`;

/// The three kinds as rows of one list: kind, id, time, app, title, source, image, audio, length,
/// thumbnail, URL, mark count, file count and text.
const TRANSCRIPT_ITEMS =
  "select 'transcript' as kind, r.recording_id as id, r.recorded_at as at, r.app as app," +
  " null as title," +
  ` ${SOURCE_OF(IS_WISPR.replace("t.provider = ?", "t.provider = 'Wispr Flow'"))} as source,` +
  " 0 as has_image, r.audio_sha256 is not null as has_audio," +
  " r.duration_seconds as duration_seconds, null as image_sha256, null as url, null as marks," +
  " null as files," +
  " coalesce((select c.text from cleanups c where c.recording_id = r.recording_id" +
  "   order by c.created_at desc, c.rowid desc limit 1)," +
  "  (select t.text from transcriptions t where t.recording_id = r.recording_id" +
  "   order by t.created_at desc, t.rowid desc limit 1)) as text" +
  " from recordings r";
const ANNOTATION_ITEMS =
  "select 'annotation' as kind, a.annotation_id as id, a.created_at as at, a.app as app," +
  " a.window_title as title, null as source," +
  " exists (select 1 from files f where f.owner_kind = 'annotation' and f.owner_id = a.annotation_id" +
  "   and f.role in ('contact-sheet', 'image')) as has_image," +
  " exists (select 1 from files f where f.owner_kind = 'annotation' and f.owner_id = a.annotation_id" +
  "   and f.role in ('audio', 'video')) as has_audio," +
  " a.duration_seconds as duration_seconds," +
  ` ${THUMBNAIL("annotation", "a.annotation_id")} as image_sha256, null as url,` +
  " case when json_valid(a.marks) and json_type(a.marks) = 'array' then json_array_length(a.marks)" +
  "   else 0 end as marks," +
  ` ${FILE_COUNT("annotation", "a.annotation_id")} as files,` +
  " a.transcript as text from annotations a";
const APP_SHOT_ITEMS =
  "select 'appshot' as kind, s.app_shot_id as id, s.taken_at as at, s.app as app," +
  " s.title as title, null as source," +
  " exists (select 1 from files f where f.owner_kind = 'appshot' and f.owner_id = s.app_shot_id" +
  "   and f.role = 'image') as has_image," +
  " 0 as has_audio, null as duration_seconds," +
  ` ${THUMBNAIL("appshot", "s.app_shot_id")} as image_sha256, s.url as url, null as marks,` +
  ` ${FILE_COUNT("appshot", "s.app_shot_id")} as files,` +
  " coalesce(s.selection, s.url, s.outline) as text from app_shots s";

/// The type each stored content type is served with. Text kinds go as plain text, never as HTML.
const SERVED_TYPE: Record<string, string> = {
  "image/png": "image/png",
  "image/jpeg": "image/jpeg",
  "video/mp4": "video/mp4",
  "video/quicktime": "video/quicktime",
  "audio/wav": "audio/wav",
  "application/json": "text/plain; charset=utf-8",
  "text/markdown": "text/plain; charset=utf-8",
  "text/plain": "text/plain; charset=utf-8",
};

function listItem({ text, has_audio, ...row }: ListRow) {
  return { ...row, has_audio: has_audio === 1, preview: text?.slice(0, PREVIEW_LENGTH) ?? null };
}

/// The parts of a Range header that this server serves: one range of bytes.
type Range =
  { kind: "full" } | { kind: "part"; start: number; end: number } | { kind: "unsatisfiable" };

/// One range "bytes=a-b", "bytes=a-" or "bytes=-n". Any other header (several ranges, another
/// unit, bad syntax) is ignored, as RFC 9110 allows, and the whole file is sent.
function parseRange(header: string | null, size: number): Range {
  const m = header ? /^bytes=(\d*)-(\d*)$/.exec(header.trim()) : null;
  if (!m || (!m[1] && !m[2])) return { kind: "full" };
  if (!m[1]) {
    const suffix = Number(m[2]);
    if (suffix === 0 || size === 0) return { kind: "unsatisfiable" };
    return { kind: "part", start: Math.max(0, size - suffix), end: size - 1 };
  }
  const start = Number(m[1]);
  const last = m[2] ? Number(m[2]) : null;
  if (last !== null && last < start) return { kind: "full" };
  if (start >= size) return { kind: "unsatisfiable" };
  return { kind: "part", start, end: Math.min(last ?? size - 1, size - 1) };
}

export function createViewer(config: ViewerConfig) {
  const clock = config.clock ?? (() => new Date());
  const log = config.log ?? ((line: string) => process.stdout.write(`${line}\n`));
  const reader = new ArtifactReader(config.shareRoot, clock);
  const { db } = config;
  let cached: { at: number; value: Insights } | null = null;
  let facetsCache: { at: number; value: ReturnType<typeof countFacets> } | null = null;
  /// The one insights run in progress. Requests that come during a run wait for it.
  let running: Promise<{ at: number; value: Insights }> | null = null;

  function records(url: URL) {
    const params = url.searchParams;
    const filter = filterSql(parseFilters(db, params));
    const q = params.get("q")?.trim() ?? "";
    const pageText = params.get("page") ?? "1";
    const page = /^\d{1,6}$/.test(pageText) ? Number(pageText) : 0;
    if (page < 1 || page > MAX_PAGE) throw badFilter(`page must be 1 to ${MAX_PAGE}`);
    if (q.length > MAX_Q_LENGTH || tokens(q).length > MAX_Q_WORDS)
      throw httpError(
        400,
        "q_too_long",
        `q must have at most ${MAX_Q_LENGTH} characters and ${MAX_Q_WORDS} words`,
      );
    if (q) {
      // The fused search gives one page: the top 20, as /v1/search does.
      const one = db.query<ListRow, SQLQueryBindings[]>(`${LIST_COLUMNS} where r.recording_id = ?`);
      const items =
        page === 1
          ? search(db, q, filter).flatMap((hit) => {
              const row = one.get(WISPR, hit.recording_id);
              if (!row) return [];
              const item = listItem(row);
              return [
                {
                  ...item,
                  score: hit.score,
                  snippet: row.text === null ? null : snippet(row.text, q),
                },
              ];
            })
          : [];
      return json({ query: q, total: items.length, page, page_size: PAGE_SIZE, items });
    }
    const total =
      db
        .query<{ n: number }, SQLQueryBindings[]>(
          `select count(*) as n from recordings r where ${filter.where}`,
        )
        .get(...filter.args)?.n ?? 0;
    const rows = db
      .query<ListRow, SQLQueryBindings[]>(
        `${LIST_COLUMNS} where ${filter.where}` +
          " order by r.recorded_at desc, r.recording_id limit ? offset ?",
      )
      .all(WISPR, ...filter.args, PAGE_SIZE, (page - 1) * PAGE_SIZE);
    return json({ total, page, page_size: PAGE_SIZE, items: rows.map(listItem) });
  }

  function record(rawId: string) {
    let id: string;
    try {
      id = parseRecordingId(decodeURIComponent(rawId));
    } catch {
      throw httpError(404, "not_found", "no recording has this id");
    }
    const recording = db
      .query<Record<string, unknown>, [string, string]>(
        "select r.*," +
          ` ${SOURCE_OF(IS_WISPR)} as source` +
          " from recordings r where r.recording_id = ?",
      )
      .get(WISPR, id);
    if (!recording) throw httpError(404, "not_found", "no recording has this id");
    const transcriptions = db
      .query<Record<string, unknown>, [string]>(
        "select transcription_id, recording_id, provider, model, model_version, settings," +
          " created_at, processing_seconds, detected_language, text" +
          " from transcriptions where recording_id = ? order by created_at, rowid",
      )
      .all(id);
    const cleanups = db
      .query<Record<string, unknown>, [string]>(
        "select * from cleanups where recording_id = ? order by created_at, rowid",
      )
      .all(id);
    const audio = db
      .query<Record<string, unknown>, [string]>(
        "select a.* from audio a join recordings r on a.sha256 = r.audio_sha256" +
          " where r.recording_id = ?",
      )
      .get(id);
    // A take with no recorded_at has no device, as in export.ts: it never guesses a later owner.
    const device =
      db
        .query<Record<string, unknown>, [string]>(
          "select d.* from devices d join recordings r on d.device_id = r.device_id" +
            ' where r.recording_id = ? and d."from" <= r.recorded_at' +
            ' order by d."from" desc limit 1',
        )
        .get(id) ?? null;
    return json({ recording, transcriptions, cleanups, audio, device });
  }

  async function audio(req: Request, sha: Sha256) {
    const row = db
      .query<{ n: number }, [string]>("select 1 as n from audio where sha256 = ?")
      .get(sha);
    if (!row) throw httpError(404, "no_audio", "no audio row has this sha256");
    const artifact = await reader.open(sha);
    if (!artifact) throw httpError(404, "not_on_share", "the FLAC is not on the share");
    const range = parseRange(req.headers.get("range"), artifact.size);
    const headers: Record<string, string> = {
      ...BASE_HEADERS,
      "Content-Type": "audio/flac",
      "Accept-Ranges": "bytes",
    };
    if (range.kind === "unsatisfiable") {
      await artifact.file.close();
      return new Response(null, {
        status: 416,
        headers: { ...headers, "Content-Range": `bytes */${artifact.size}` },
      });
    }
    const [start, end] = range.kind === "part" ? [range.start, range.end] : [0, artifact.size - 1];
    headers["Content-Length"] = String(Math.max(0, end - start + 1));
    if (range.kind === "part") headers["Content-Range"] = `bytes ${start}-${end}/${artifact.size}`;
    const status = range.kind === "part" ? 206 : 200;
    if (req.method === "HEAD" || artifact.size === 0) {
      await artifact.file.close();
      return new Response(null, { status, headers });
    }
    return new Response(reader.stream(artifact, start, end), { status, headers });
  }

  const files = new FilesStore(
    config.filesRoot ?? join(config.shareRoot, "files"),
    config.shareRoot,
    clock,
  );

  /// The work trail list: transcripts, annotations and app shots, newest first.
  function items(url: URL) {
    const params = url.searchParams;
    for (const key of params.keys())
      if (!ITEM_PARAMS.has(key)) throw badFilter(`unknown parameter ${key.slice(0, 40)}`);
    const kind = params.get("kind") || "all";
    if (!ITEM_KINDS.has(kind))
      throw badFilter("kind must be all, transcript, annotation or appshot");
    const pageText = params.get("page") ?? "1";
    const page = /^\d{1,6}$/.test(pageText) ? Number(pageText) : 0;
    if (page < 1 || page > MAX_PAGE) throw badFilter(`page must be 1 to ${MAX_PAGE}`);
    const from = params.get("from") ? dayStart(params.get("from")!, "from") : null;
    const to = params.get("to") ? dayStart(params.get("to")!, "to", 1) : null;
    const since = params.get("since") ? sinceTime(params.get("since")!) : null;
    const trail = hasWorkTrail(db);
    const parts: string[] = [];
    if (kind === "all" || kind === "transcript") parts.push(TRANSCRIPT_ITEMS);
    if (trail && (kind === "all" || kind === "annotation")) parts.push(ANNOTATION_ITEMS);
    if (trail && (kind === "all" || kind === "appshot")) parts.push(APP_SHOT_ITEMS);
    if (!parts.length) return json({ total: 0, page, page_size: PAGE_SIZE, items: [] });
    const where: string[] = [];
    const args: SQLQueryBindings[] = [];
    if (from) {
      where.push("at >= ?");
      args.push(from);
    }
    if (to) {
      where.push("at < ?");
      args.push(to);
    }
    if (since) {
      where.push("at >= ?");
      args.push(since);
    }
    const body = `select * from (${parts.join(" union all ")})${where.length ? ` where ${where.join(" and ")}` : ""}`;
    const total =
      db.query<{ n: number }, SQLQueryBindings[]>(`select count(*) as n from (${body})`).get(...args)?.n ?? 0;
    const rows = db
      .query<ItemRow, SQLQueryBindings[]>(`${body} order by at desc, id limit ? offset ?`)
      .all(...args, PAGE_SIZE, (page - 1) * PAGE_SIZE);
    return json({
      kind,
      total,
      page,
      page_size: PAGE_SIZE,
      items: rows.map(({ text, has_image, has_audio, ...row }) => ({
        ...row,
        has_image: has_image === 1,
        has_audio: has_audio === 1,
        preview: text?.slice(0, PREVIEW_LENGTH) ?? null,
      })),
    });
  }

  /// The device row of a record: the owner period that starts at or before its time.
  function deviceAt(deviceId: unknown, at: unknown) {
    return (
      db
        .query<Record<string, unknown>, [string, string]>(
          'select * from devices where device_id = ? and "from" <= ? order by "from" desc limit 1',
        )
        .get(String(deviceId), String(at)) ?? null
    );
  }

  function filesOf(kind: "annotation" | "appshot", id: string) {
    return db
      .query<Record<string, unknown>, [string, string]>(
        "select name, role, content_type, sha256, bytes from files" +
          " where owner_kind = ? and owner_id = ? order by name",
      )
      .all(kind, id);
  }

  function trailRecord(kind: "annotation" | "appshot", rawId: string) {
    const id = (() => {
      try {
        return decodeURIComponent(rawId).toLowerCase();
      } catch {
        return "";
      }
    })();
    const missing = () => httpError(404, "not_found", `no ${kind === "appshot" ? "app shot" : kind} has this id`);
    if (!UUID.test(id) || !hasWorkTrail(db)) throw missing();
    const table = kind === "annotation" ? "annotations" : "app_shots";
    const key = kind === "annotation" ? "annotation_id" : "app_shot_id";
    const row = db
      .query<Record<string, unknown>, [string]>(`select * from ${table} where ${key} = ?`)
      .get(id);
    if (!row) throw missing();
    const at = kind === "annotation" ? row.created_at : row.taken_at;
    const device = at === null ? null : deviceAt(row.device_id, at);
    if (kind === "annotation") {
      let marks: unknown = [];
      try {
        marks = JSON.parse(String(row.marks));
      } catch {
        marks = [];
      }
      return json({ annotation: { ...row, marks }, files: filesOf(kind, id), device });
    }
    return json({ app_shot: row, files: filesOf(kind, id), device });
  }

  async function serveFile(req: Request, sha: Sha256) {
    const row = hasWorkTrail(db)
      ? db
          .query<{ content_type: string }, [string]>(
            "select content_type from files where sha256 = ? limit 1",
          )
          .get(sha)
      : null;
    if (!row) throw httpError(404, "no_file", "no file row has this sha256");
    const opened = await files.open(sha);
    if (!opened) throw httpError(404, "not_stored", "the file is not in the files folder");
    const range = parseRange(req.headers.get("range"), opened.size);
    const headers: Record<string, string> = {
      ...BASE_HEADERS,
      "Content-Type": SERVED_TYPE[row.content_type] ?? "application/octet-stream",
      "Accept-Ranges": "bytes",
    };
    if (range.kind === "unsatisfiable") {
      await opened.file.close();
      return new Response(null, {
        status: 416,
        headers: { ...headers, "Content-Range": `bytes */${opened.size}` },
      });
    }
    const [start, end] = range.kind === "part" ? [range.start, range.end] : [0, opened.size - 1];
    headers["Content-Length"] = String(Math.max(0, end - start + 1));
    if (range.kind === "part") headers["Content-Range"] = `bytes ${start}-${end}/${opened.size}`;
    const status = range.kind === "part" ? 206 : 200;
    if (req.method === "HEAD" || opened.size === 0) {
      await opened.file.close();
      return new Response(null, { status, headers });
    }
    return new Response(files.stream(opened, start, end), { status, headers });
  }

  /// The counts of the filter rail. Each count is over the whole database, not the current filter.
  function countFacets() {
    const n = (sql: string) => db.query<{ n: number }, []>(sql).get()?.n ?? 0;
    const trail = hasWorkTrail(db);
    const transcript = n("select count(*) as n from recordings");
    const annotation = trail ? n("select count(*) as n from annotations") : 0;
    const appshot = trail ? n("select count(*) as n from app_shots") : 0;
    const sources = { transcriber: 0, "wispr-flow": 0, parley: 0 };
    for (const row of db
      .query<{ source: keyof typeof sources; n: number }, [string]>(
        `select ${SOURCE_OF(IS_WISPR)} as source, count(*) as n from recordings r group by 1`,
      )
      .all(WISPR))
      sources[row.source] = row.n;
    const withAudio = n("select count(*) as n from recordings where audio_sha256 is not null");
    const modes = db
      .query<{ mode: string; n: number }, []>(
        "select mode, count(*) as n from recordings where mode is not null group by mode order by n desc, mode",
      )
      .all();
    return {
      kinds: { all: transcript + annotation + appshot, transcript, annotation, appshot },
      sources,
      audio: { with: withAudio, without: transcript - withAudio },
      modes,
      no_mode: n("select count(*) as n from recordings where mode is null"),
      app_names: Object.fromEntries(APP_NAMES),
    };
  }

  function facets() {
    const now = clock().getTime();
    if (!facetsCache || now - facetsCache.at > INSIGHTS_TTL_MS || now < facetsCache.at)
      facetsCache = { at: now, value: countFacets() };
    return json({ computed_at: new Date(facetsCache.at).toISOString(), ...facetsCache.value });
  }

  async function insightsRoute() {
    const now = clock().getTime();
    if (!cached || now - cached.at > INSIGHTS_TTL_MS || now < cached.at) {
      running ??= insights(db)
        .then((value) => ({ at: now, value }))
        .finally(() => (running = null));
      cached = await running;
    }
    return json({ computed_at: new Date(cached.at).toISOString(), ...cached.value });
  }

  /// A small regular file opened with READ_FLAGS, or null when there is none. It never follows a
  /// link and never waits on a FIFO. The caller closes the handle.
  async function openSmallFile(path: string, max: number, refuse: () => HttpError) {
    let file: FileHandle;
    try {
      file = await open(path, READ_FLAGS);
    } catch (error) {
      if (error instanceof Error && "code" in error) {
        if (error.code === "ENOENT") return null;
        if (error.code === "ELOOP" || error.code === "ENXIO" || error.code === "EOPNOTSUPP")
          throw refuse();
      }
      throw error;
    }
    const info = await file.stat().catch(async (error: unknown) => {
      await file.close();
      throw error;
    });
    if (!info.isFile() || info.size > max) {
      await file.close();
      throw refuse();
    }
    return { file, info };
  }

  async function nas() {
    const refuse = () =>
      httpError(500, "bad_status_file", "nas-status.json is not a small regular file");
    const opened = await openSmallFile(config.nasStatusPath, MAX_STATUS_BYTES, refuse);
    if (!opened)
      return json({
        available: false,
        reason: "not_yet",
        message: "The NAS status job has not written nas-status.json yet.",
      });
    const { file, info } = opened;
    try {
      const status: unknown = JSON.parse(await file.readFile("utf8"));
      return json({ available: true, file_time: info.mtime.toISOString(), status });
    } finally {
      await file.close();
    }
  }

  async function staticFile(pathname: string) {
    const entry = STATIC.get(pathname);
    if (!entry) return null;
    const path = join(config.staticRoot, entry.file);
    const refuse = () =>
      httpError(403, "link_refused", `${entry.file} is a link, not a file, or not in viewer/`);
    // The viewer folder itself must be a real folder, not a link, or realpath below would
    // follow it and approve a file outside it.
    const root = await lstat(config.staticRoot).catch(() => null);
    if (!root) throw httpError(404, "not_found", `${entry.file} is not built yet`);
    if (root.isSymbolicLink() || !root.isDirectory()) throw refuse();
    const opened = await openSmallFile(path, MAX_STATIC_BYTES, refuse);
    if (!opened) throw httpError(404, "not_found", `${entry.file} is not built yet`);
    const { file, info } = opened;
    try {
      // The file must be the one in the real viewer folder: its real path is <viewer>/<name>,
      // and the open handle is that same file.
      const real = await realpath(path);
      if (real !== join(await realpath(config.staticRoot), entry.file)) throw refuse();
      const same = await stat(real);
      if (same.dev !== info.dev || same.ino !== info.ino) throw refuse();
      const bytes = await file.readFile();
      return new Response(bytes, { headers: { ...BASE_HEADERS, "Content-Type": entry.type } });
    } finally {
      await file.close();
    }
  }

  /// The route of a request. It names the route in at before it runs it, so the log line of a
  /// failed request names the route too.
  async function route(req: Request, url: URL, at: { name: string }): Promise<Response> {
    const { pathname } = url;
    if (req.method !== "GET" && req.method !== "HEAD") {
      at.name = "method";
      return json({ error: "method" }, 405, { Allow: "GET, HEAD" });
    }
    if (pathname === "/api/records") {
      at.name = "/api/records";
      return records(url);
    }
    const r = RECORD.exec(pathname);
    if (r) {
      at.name = "/api/records/:id";
      return record(r[1]!);
    }
    if (pathname.startsWith("/audio/")) {
      at.name = "/audio/:sha";
      const m = SHA_FLAC.exec(pathname);
      if (!m) throw httpError(400, "bad_sha", "send /audio/<64 lowercase hex>.flac");
      return await audio(req, m[1]! as Sha256);
    }
    if (pathname === "/api/insights") {
      at.name = "/api/insights";
      return await insightsRoute();
    }
    if (pathname === "/api/nas") {
      at.name = "/api/nas";
      return await nas();
    }
    if (pathname === "/api/facets") {
      at.name = "/api/facets";
      return facets();
    }
    if (pathname === "/api/items") {
      at.name = "/api/items";
      return items(url);
    }
    const an = ANNOTATION.exec(pathname);
    if (an) {
      at.name = "/api/annotations/:id";
      return trailRecord("annotation", an[1]!);
    }
    const sh = APP_SHOT.exec(pathname);
    if (sh) {
      at.name = "/api/appshots/:id";
      return trailRecord("appshot", sh[1]!);
    }
    if (pathname.startsWith("/files/")) {
      at.name = "/files/:sha";
      const f = FILE.exec(pathname);
      if (!f) throw httpError(400, "bad_sha", "send /files/<64 lowercase hex>");
      return await serveFile(req, f[1]! as Sha256);
    }
    if (STATIC.has(pathname)) at.name = pathname;
    const file = await staticFile(pathname);
    if (file) return file;
    return json({ error: "not_found" }, 404);
  }

  /// The handler boundary: the one place a failure becomes a reply.
  const reply = (error: unknown, at: { name: string }): Response => {
    const failure = toFailure(error);
    if (failure._tag === "HttpError")
      return json({ error: failure.code, message: failure.message }, failure.status, failure.headers);
    const cause = failure.cause;
    const code = cause instanceof Error && "code" in cause ? String(cause.code) : "internal";
    const message = cause instanceof Error ? cause.message.slice(0, 300) : "unknown";
    process.stderr.write(
      `${JSON.stringify({ time: clock().toISOString(), event: "error", listener: "viewer", route: at.name, code, message })}\n`,
    );
    return json({ error: "internal" }, 500);
  };

  const handle = (req: Request) =>
    Effect.gen(function* () {
      const at = { name: "other" };
      let res = yield* Effect.tryPromise({
        try: () => route(req, new URL(req.url), at),
        catch: (error) => error,
      }).pipe(Effect.catch((error) => Effect.sync(() => reply(error, at))));
      // A HEAD reply keeps the status and headers, and the Content-Length of the GET body, and
      // drops the body. The audio and file routes set their own Content-Length and send no body
      // on HEAD.
      if (req.method === "HEAD" && res.body) {
        const headers = new Headers(res.headers);
        const bytes = yield* Effect.promise(() =>
          res.arrayBuffer().then(
            (b) => b.byteLength,
            () => null,
          ),
        );
        if (bytes === null) headers.delete("Content-Length");
        else headers.set("Content-Length", String(bytes));
        res = new Response(null, { status: res.status, headers });
      }
      try {
        log(
          JSON.stringify({
            time: clock().toISOString(),
            listener: "viewer",
            route: `${req.method.slice(0, 10)} ${at.name}`,
            status: res.status,
          }),
        );
      } catch {
        // A failed log line never fails the request.
      }
      return res;
    });

  /// One runtime per viewer, built once (one-runner rule).
  const runtime = ManagedRuntime.make(Layer.empty);
  const fetch = (req: Request): Promise<Response> => runtime.runPromise(handle(req));

  return { fetch, dispose: () => runtime.dispose() };
}
