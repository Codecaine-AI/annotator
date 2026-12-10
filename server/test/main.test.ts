// The server process: it migrates the database at start, serves every route over TLS when HUB_TLS
// is on (the default), and refuses plain HTTP on any address that is not loopback.
import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync } from "node:fs";
import { createServer } from "node:net";
import { join } from "node:path";
import { hasWorkTrail } from "../src/migrate.ts";
import { record, TOKEN_A, world, type World } from "./support.ts";

let w: World;
let procs: ReturnType<typeof Bun.spawn>[] = [];
afterEach(async () => {
  for (const p of procs) {
    p.kill("SIGTERM");
    await p.exited;
  }
  procs = [];
  w?.close();
});

const freePort = () =>
  new Promise<number>((resolve) => {
    const s = createServer();
    s.listen(0, "127.0.0.1", () => {
      const { port } = s.address() as { port: number };
      s.close(() => resolve(port));
    });
  });

async function start(env: Record<string, string>) {
  const port = await freePort();
  const viewerPort = await freePort();
  const p = Bun.spawn([process.execPath, join(import.meta.dir, "../src/main.ts")], {
    env: {
      PATH: "/usr/bin:/bin:/opt/homebrew/bin",
      HOME: w.dir,
      HUB_HOSTS: "127.0.0.1",
      HUB_PORT: String(port),
      HUB_VIEWER_PORT: String(viewerPort),
      HUB_DB: w.dbPath,
      HUB_SHARE: w.shareRoot,
      HUB_FILES: w.filesRoot,
      HUB_CONFIG: w.configDir,
      HUB_NAS_STATUS: join(w.dir, "nas-status.json"),
      ...env,
    },
    stdout: "pipe",
    stderr: "pipe",
  });
  procs.push(p);
  return { p, port, viewerPort };
}

async function waitFor(url: string, init: RequestInit = {}) {
  for (let i = 0; i < 100; i++) {
    try {
      return await fetch(url, init);
    } catch {
      await Bun.sleep(50);
    }
  }
  throw new Error(`${url} did not answer`);
}

describe("main.ts", () => {
  test("a viewer port in use is logged with the error itself, and the hub keeps serving", async () => {
    w = world();
    w.db.close();
    const busy = createServer();
    const taken = await new Promise<number>((resolve) =>
      busy.listen(0, "127.0.0.1", () => resolve((busy.address() as { port: number }).port)),
    );
    try {
      const { p, port } = await start({ HUB_TLS: "off", HUB_VIEWER_PORT: String(taken) });
      expect(await (await waitFor(`http://127.0.0.1:${port}/healthz`)).text()).toBe("ok");
      p.kill("SIGTERM");
      await p.exited;
      const err = await new Response(p.stderr as ReadableStream).text();
      const line = err.split("\n").find((l) => l.includes('"listener":"viewer"'));
      expect(line).toBeDefined();
      const message = JSON.parse(line!).message as string;
      expect(message).not.toContain("Effect.try");
      expect(message).toMatch(/in use|EADDRINUSE/i);
    } finally {
      busy.close();
    }
  });

  test("a hub port in use stops the start and logs the listener, host, port and cause", async () => {
    w = world();
    w.db.close();
    const busy = createServer();
    const taken = await new Promise<number>((resolve) =>
      busy.listen(0, "127.0.0.1", () => resolve((busy.address() as { port: number }).port)),
    );
    try {
      const { p } = await start({ HUB_TLS: "off", HUB_PORT: String(taken) });
      expect(await p.exited).not.toBe(0);
      const err = await new Response(p.stderr as ReadableStream).text();
      const line = err.split("\n").find((l) => l.includes('"route":"listen"'));
      expect(line).toBeDefined();
      const logged = JSON.parse(line!);
      expect(logged).toMatchObject({ listener: "hub", host: "127.0.0.1", port: taken, code: "EADDRINUSE" });
      expect(logged.message).toMatch(/in use|EADDRINUSE/i);
    } finally {
      busy.close();
    }
  });

  test("with HUB_TLS=off on loopback it migrates the database and serves the hub and the viewer", async () => {
    w = world();
    w.db.close();
    const { port, viewerPort } = await start({ HUB_TLS: "off" });
    expect(await (await waitFor(`http://127.0.0.1:${port}/healthz`)).text()).toBe("ok");
    const res = await fetch(`http://127.0.0.1:${port}/v1/records`, {
      method: "POST",
      headers: { authorization: `Bearer ${TOKEN_A}` },
      body: JSON.stringify(record(1)),
    });
    expect(res.status).toBe(200);
    const items = await (await waitFor(`http://127.0.0.1:${viewerPort}/api/items`)).json();
    expect(items.total).toBe(1);
    const { Database } = await import("bun:sqlite");
    const db = new Database(w.dbPath, { readonly: true });
    expect(hasWorkTrail(db)).toBe(true);
    db.close();
    // Reopened for the World's close.
    w.db = new Database(w.dbPath);
  });

  test("HUB_TLS=off on an address that is not loopback stops the start", async () => {
    w = world();
    const { p } = await start({ HUB_TLS: "off", HUB_HOSTS: "10.0.0.1" });
    expect(await p.exited).not.toBe(0);
    expect(await new Response(p.stderr as ReadableStream).text()).toContain("HUB_TLS=off is allowed only");
  });

  test("a wildcard address stops the start", async () => {
    w = world();
    const { p } = await start({ HUB_HOSTS: "0.0.0.0" });
    expect(await p.exited).not.toBe(0);
  });

  test("with TLS on, every route answers over TLS only", async () => {
    const openssl = Bun.which("openssl");
    if (!openssl) {
      console.warn("skipped: openssl is not on PATH");
      return;
    }
    w = world();
    const tls = join(w.configDir, "tls");
    mkdirSync(tls);
    const make = Bun.spawnSync([
      openssl, "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes",
      "-keyout", join(tls, "key.pem"), "-out", join(tls, "cert.pem"), "-days", "1",
      "-subj", "/CN=hub-test", "-addext", "subjectAltName=IP:127.0.0.1",
      "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,digitalSignature,keyCertSign",
    ]);
    if (make.exitCode !== 0) {
      console.warn("skipped: openssl could not make a test certificate");
      return;
    }
    const { port } = await start({});
    const ca = await Bun.file(join(tls, "cert.pem")).text();
    const res = await waitFor(`https://127.0.0.1:${port}/v1/records`, {
      method: "POST",
      headers: { authorization: `Bearer ${TOKEN_A}` },
      body: JSON.stringify(record(1)),
      tls: { ca },
    } as RequestInit);
    expect(res.status).toBe(200);
    await expect(fetch(`http://127.0.0.1:${port}/healthz`)).rejects.toThrow();
  });
});
