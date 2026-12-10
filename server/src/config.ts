// The Hub's settings, read once with Effect Config from the environment. The names and defaults are
// the plain Bun Hub's, plus HUB_FILES and HUB_TLS:
//   HUB_HOSTS        comma list of addresses to listen on. Required. Never a wildcard.
//   HUB_PORT         default 8797
//   HUB_DB           default ~/data/transcripts/transcripts.sqlite
//   HUB_SHARE        default ~/mnt/nas-transcripts
//   HUB_FILES        the files folder of annotations and app shots. Default ~/data/transcripts/files,
//                    a local folder. On services-01 hub-run sets <HUB_SHARE>/files (the NAS share).
//   HUB_CONFIG       default ~/.config/transcriber-hub (tokens.json, tls/cert.pem, tls/key.pem)
//   HUB_VIEWER_PORT  default 8798
//   HUB_NAS_STATUS   default ~/data/transcripts/nas-status.json
//   HUB_TLS          default "on". "off" serves plain HTTP and is refused unless every address of
//                    HUB_HOSTS is a loopback address (bun dev on a fresh clone).
// An empty value is the default, as `process.env[name] || fallback` was.
import { Config, Data, Effect, Option } from "effect";
import { homedir } from "node:os";
import { join } from "node:path";

export type HubSettings = {
  readonly hosts: readonly string[];
  readonly port: number;
  readonly dbPath: string;
  readonly shareRoot: string;
  readonly filesRoot: string;
  readonly configDir: string;
  readonly viewerPort: number;
  readonly nasStatusPath: string;
  readonly tls: boolean;
};

/// One variable as text, or fallback when it is unset or empty.
export const setting = (name: string, fallback: string): Config.Config<string> =>
  Config.String(name).pipe(
    Config.option,
    Config.map((value) => Option.getOrUndefined(value) || fallback),
  );

const WILDCARDS = new Set(["0.0.0.0", "::", "[::]", ""]);
const LOOPBACK = /^(127\.\d+\.\d+\.\d+|::1|\[::1\]|localhost)$/;

export function parseHosts(text: string): string[] {
  const hosts = text
    .split(",")
    .map((h) => h.trim())
    .filter(Boolean);
  if (!hosts.length) throw new Error("set HUB_HOSTS to the addresses to listen on");
  for (const h of hosts)
    if (WILDCARDS.has(h)) throw new Error(`HUB_HOSTS must not hold the wildcard ${h}`);
  return hosts;
}

function port(text: string, name: string): number {
  const n = Number(text);
  if (!Number.isInteger(n) || n < 0 || n > 65535) throw new Error(`${name} must be a port number`);
  return n;
}

/// The paths every Hub command shares (the server, backup.ts, nas-status.ts, tokens-cli.ts).
export const pathsConfig = (home = homedir()) =>
  Config.all({
    dbPath: setting("HUB_DB", join(home, "data/transcripts/transcripts.sqlite")),
    shareRoot: setting("HUB_SHARE", join(home, "mnt/nas-transcripts")),
    filesRoot: setting("HUB_FILES", join(home, "data/transcripts/files")),
    configDir: setting("HUB_CONFIG", join(home, ".config/transcriber-hub")),
    nasStatusPath: setting("HUB_NAS_STATUS", join(home, "data/transcripts/nas-status.json")),
  });

/// A setting with a value the Hub cannot use. The start stops with its reason.
export class SettingsError extends Data.TaggedError("SettingsError")<{ readonly message: string }> {}

/// The server's settings. A bad value fails with SettingsError.
export const loadHubSettings = (home = homedir()) =>
  Effect.gen(function* () {
    const raw = yield* Config.all({
      paths: pathsConfig(home),
      hosts: setting("HUB_HOSTS", ""),
      port: setting("HUB_PORT", "8797"),
      viewerPort: setting("HUB_VIEWER_PORT", "8798"),
      tls: setting("HUB_TLS", "on"),
    });
    return yield* Effect.try({
      try: (): HubSettings => {
        const hosts = parseHosts(raw.hosts);
        if (raw.tls !== "on" && raw.tls !== "off") throw new Error("HUB_TLS must be on or off");
        const tls = raw.tls === "on";
        if (!tls && !hosts.every((h) => LOOPBACK.test(h)))
          throw new Error("HUB_TLS=off is allowed only when every HUB_HOSTS address is loopback");
        return {
          ...raw.paths,
          hosts,
          port: port(raw.port, "HUB_PORT"),
          viewerPort: port(raw.viewerPort, "HUB_VIEWER_PORT"),
          tls,
        };
      },
      catch: (error) =>
        new SettingsError({ message: error instanceof Error ? error.message : String(error) }),
    });
  });
