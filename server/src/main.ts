// Serve the hub over TLS on each address of HUB_HOSTS (the LAN and tailnet addresses), never on a
// wildcard address, and the read-only viewer on 127.0.0.1. The settings are in config.ts.
// The start: open the database, run the work trail migration (migrate.ts), then listen. A failed
// migration rolls back, is logged, and leaves the old database in use: the hub serves every old
// route and kind, and answers 503 schema_not_ready to an annotation or an app shot.
// The viewer listener (viewer.ts) starts after the client listeners, on 127.0.0.1:HUB_VIEWER_PORT
// over plain HTTP for Caddy, with its own readonly database handle. A failure to start it is logged
// and leaves the client listeners serving.
// The hub writes the time of each 200 POST /v1/records to HUB_CONFIG/last-sync.json, which the NAS
// status job (nas-status.ts) reads.
// One runner: the whole server is one scoped Layer that BunRuntime.runMain launches. On SIGTERM or
// SIGINT the scope closes: the listeners stop (requests in flight get at most 60 s), then the
// databases close.
import { BunRuntime } from "@effect/platform-bun";
import type { Database } from "bun:sqlite";
import { Cause, Effect, Layer } from "effect";
import { join } from "node:path";
import { loadHubSettings } from "./config.ts";
import { messageOf } from "./errors.ts";
import { createHub } from "./hub.ts";
import { migrate } from "./migrate.ts";
import { openStore } from "./store.ts";
import { createViewer, openViewerDb } from "./viewer.ts";

const say = (line: Record<string, unknown>) =>
  process.stdout.write(`${JSON.stringify({ time: new Date().toISOString(), ...line })}\n`);
/// The error inside a wrapper such as Effect.try's UnknownError, else the error itself.
const causeOf = (error: unknown): unknown =>
  error instanceof Error && error.cause !== undefined ? error.cause : error;
const sayError = (line: Record<string, unknown>) =>
  process.stderr.write(`${JSON.stringify({ time: new Date().toISOString(), event: "error", ...line })}\n`);

type Server = ReturnType<typeof Bun.serve>;

/// Stop servers, letting requests in flight finish for at most 60 s.
const stopAll = (servers: Server[]) =>
  Effect.promise(() =>
    Promise.race([Promise.all(servers.map((s) => s.stop())), Bun.sleep(60_000)]),
  );

const openDb = (open: () => Database) =>
  Effect.acquireRelease(Effect.try(open), (db) => Effect.sync(() => db.close()));

const server = Effect.gen(function* () {
  const s = yield* loadHubSettings();
  const db = yield* openDb(() => openStore(s.dbPath));
  const migration = yield* Effect.result(Effect.try(() => migrate(db)));
  if (migration._tag === "Success") say({ event: "migration", result: "ok", added: migration.success.added });
  else sayError({ listener: "hub", route: "migration", message: messageOf(migration.failure.cause) });
  const hub = createHub({
    db,
    shareRoot: s.shareRoot,
    filesRoot: s.filesRoot,
    tokensPath: join(s.configDir, "tokens.json"),
    syncStatePath: join(s.configDir, "last-sync.json"),
    workTrail: migration._tag === "Success",
  });
  const tls = s.tls
    ? {
        tls: {
          cert: Bun.file(join(s.configDir, "tls/cert.pem")),
          key: Bun.file(join(s.configDir, "tls/key.pem")),
        },
      }
    : {};
  yield* Effect.acquireRelease(
    Effect.try(() =>
      s.hosts.map((hostname) =>
        Bun.serve({
          hostname,
          port: s.port,
          ...tls,
          maxRequestBodySize: 512 * 1024 * 1024,
          idleTimeout: 120,
          fetch: hub.fetch,
        }),
      ),
    ),
    stopAll,
  );
  say({ event: "listening", hosts: s.hosts, port: s.port, tls: s.tls });

  // The viewer: a failure here is logged and the client listeners keep serving.
  const viewer = yield* Effect.result(
    Effect.gen(function* () {
      const viewerDb = yield* openDb(() => openViewerDb(s.dbPath));
      const app = createViewer({
        db: viewerDb,
        shareRoot: s.shareRoot,
        filesRoot: s.filesRoot,
        staticRoot: join(import.meta.dir, "../viewer"),
        nasStatusPath: s.nasStatusPath,
      });
      yield* Effect.acquireRelease(
        Effect.try(() => [
          Bun.serve({
            hostname: "127.0.0.1",
            port: s.viewerPort,
            idleTimeout: 120,
            maxRequestBodySize: 64 * 1024,
            fetch: app.fetch,
            error: () =>
              Response.json(
                { error: "internal" },
                {
                  status: 500,
                  headers: {
                    "Cache-Control": "no-store",
                    "Content-Security-Policy": "default-src 'self'",
                  },
                },
              ),
          }),
        ]),
        stopAll,
      );
    }),
  );
  if (viewer._tag === "Success")
    say({ event: "listening", listener: "viewer", host: "127.0.0.1", port: s.viewerPort });
  // Effect.try wraps the thrown error: log the error itself, as the migration line does.
  else sayError({ listener: "viewer", message: messageOf(causeOf(viewer.failure)) });
});

/// The one place a failed start becomes output: one JSON error line on stderr, then exit 1.
const report = (cause: Cause.Cause<unknown>) =>
  Cause.hasInterruptsOnly(cause)
    ? Effect.void
    : Effect.sync(() => sayError({ listener: "hub", route: "start", message: messageOf(Cause.squash(cause)) }));

Layer.launch(Layer.effectDiscard(server)).pipe(
  Effect.tapCause(report),
  BunRuntime.runMain({ disableErrorReporting: true }),
);
