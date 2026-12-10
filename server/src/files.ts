// The files folder of the work trail: the images, videos, audio and bundle files of annotations and
// app shots, one file per SHA-256 at <root>/<2 hex>/<sha256>. Its root is HUB_FILES. On services-01
// that is a folder on the transcripts share (<HUB_SHARE>/files), and every step then checks the
// share marker and the NAS window as the FLAC writes do, so the bare mount point is never written.
// Any other root (the local default of a fresh clone) is a plain folder, made on the first write.
// A write goes through a temp file, an fsync and a rename, and is read back; a path that already
// holds the same bytes is kept.
import { createHash, randomBytes } from "node:crypto";
import { constants } from "node:fs";
import { lstat, mkdir, open, realpath, rename, rm, stat, type FileHandle } from "node:fs/promises";
import { dirname, join, relative, resolve, sep } from "node:path";
import { httpError } from "./errors.ts";
import type { Sha256 } from "./record.ts";
import { assertWindowOpen, SHARE_MARKER, windowWait, type Clock } from "./share.ts";

const CHUNK = 1 << 20;

export const filePath = (sha: Sha256) => `${sha.slice(0, 2)}/${sha}`;

/// Whether root lies inside shareRoot (or is it).
export function isInside(root: string, shareRoot: string): boolean {
  const rel = relative(resolve(shareRoot), resolve(root));
  return rel === "" || (!rel.startsWith("..") && !rel.startsWith(sep) && rel !== "..");
}

export type OpenFile = { file: FileHandle; size: number };

export class FilesStore {
  /// Whether the root is on the transcripts share, so each step checks the marker and the window.
  readonly onShare: boolean;

  constructor(
    readonly root: string,
    private readonly shareRoot: string,
    private readonly clock: Clock,
  ) {
    this.onShare = isInside(root, shareRoot);
  }

  private async guard() {
    if (!this.onShare) return;
    assertWindowOpen(this.clock());
    try {
      await stat(join(this.shareRoot, SHARE_MARKER));
    } catch {
      throw httpError(503, "share_unavailable", "the transcripts share is not mounted");
    }
    assertWindowOpen(this.clock());
  }

  private window() {
    if (this.onShare) assertWindowOpen(this.clock());
  }

  /// SHA-256 of the file at a path under the root, or null when there is none.
  async hash(rel: string): Promise<Sha256 | null> {
    await this.guard();
    let file: FileHandle;
    try {
      file = await open(join(this.root, rel), constants.O_RDONLY | constants.O_NOFOLLOW);
    } catch (error) {
      if (error instanceof Error && "code" in error && error.code === "ENOENT") return null;
      throw error;
    }
    try {
      const h = createHash("sha256");
      const buffer = new Uint8Array(CHUNK);
      for (;;) {
        this.window();
        const { bytesRead } = await file.read(buffer, 0, buffer.length, null);
        if (bytesRead === 0) break;
        h.update(buffer.subarray(0, bytesRead));
      }
      return h.digest("hex") as Sha256;
    } finally {
      await file.close();
    }
  }

  /// Put bytes whose SHA-256 is sha at <2 hex>/<sha>. Returns whether it wrote.
  async put(sha: Sha256, bytes: Uint8Array): Promise<{ wrote: boolean; path: string }> {
    const rel = filePath(sha);
    if ((await this.hash(rel)) === sha) return { wrote: false, path: rel };
    const final = join(this.root, rel);
    await this.guard();
    await mkdir(dirname(final), { recursive: true, mode: 0o700 });
    const temp = join(dirname(final), `.${sha}.${randomBytes(6).toString("hex")}.partial`);
    await this.guard();
    try {
      const file = await open(temp, "wx", 0o600);
      try {
        for (let at = 0; at < bytes.length; ) {
          this.window();
          at += (await file.write(bytes, at, Math.min(CHUNK, bytes.length - at))).bytesWritten;
        }
        this.window();
        await file.sync();
      } finally {
        await file.close();
      }
      await this.guard();
      await rename(temp, final);
    } catch (error) {
      // As Share.write: on the share, no delete in the NAS window. The partial file stays, under
      // a dot name that no file row points at.
      if (!this.onShare || windowWait(this.clock()) === 0)
        await rm(temp, { force: true }).catch(() => {});
      throw error;
    }
    if ((await this.hash(rel)) !== sha) {
      await this.guard();
      await rm(final, { force: true });
      throw httpError(502, "readback_mismatch", `the file read back from ${rel} holds other bytes`);
    }
    return { wrote: true, path: rel };
  }

  /// Open the file of sha for reading, or null when there is none. It never follows a link, and
  /// the real path must lie in the root. The caller closes it.
  async open(sha: Sha256): Promise<OpenFile | null> {
    const rel = filePath(sha);
    const path = join(this.root, rel);
    const refuse = () => httpError(403, "link_refused", "the file path is a link or leaves the files folder");
    await this.guard();
    let file: FileHandle;
    try {
      file = await open(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
    } catch (error) {
      if (error instanceof Error && "code" in error) {
        if (error.code === "ENOENT") return null;
        if (error.code === "ELOOP" || error.code === "ENXIO" || error.code === "EOPNOTSUPP") throw refuse();
      }
      throw error;
    }
    try {
      const info = await file.stat();
      if (!info.isFile()) throw httpError(403, "not_a_file", "the file path is not a regular file");
      for (const folder of [this.root, dirname(path)]) {
        await this.guard();
        if (!(await lstat(folder)).isDirectory()) throw refuse();
      }
      const real = await realpath(path);
      if (real !== join(await realpath(this.root), rel)) throw refuse();
      const same = await stat(real);
      if (same.dev !== info.dev || same.ino !== info.ino) throw refuse();
      return { file, size: info.size };
    } catch (error) {
      await file.close();
      throw error;
    }
  }

  /// The bytes start to end (both included) of an open file, in chunks that each check the window.
  stream({ file }: OpenFile, start: number, end: number): ReadableStream<Uint8Array> {
    let at = start;
    let closed = false;
    const close = async () => {
      if (closed) return;
      closed = true;
      await file.close().catch(() => {});
    };
    return new ReadableStream<Uint8Array>({
      pull: async (controller) => {
        try {
          if (at > end) {
            await close();
            controller.close();
            return;
          }
          this.window();
          const want = Math.min(CHUNK, end - at + 1);
          const buffer = new Uint8Array(want);
          const { bytesRead } = await file.read(buffer, 0, want, at);
          if (bytesRead === 0) throw new Error("the file ended before the range");
          at += bytesRead;
          controller.enqueue(buffer.subarray(0, bytesRead));
          // The last chunk closes the file at once: a reader that stops at Content-Length never
          // pulls again.
          if (at > end) {
            await close();
            controller.close();
          }
        } catch (error) {
          await close();
          controller.error(error);
        }
      },
      cancel: close,
    });
  }

  /// The whole file of sha, for the backup copy.
  async read(sha: Sha256): Promise<Uint8Array | null> {
    const opened = await this.open(sha);
    if (!opened) return null;
    try {
      const chunks: Uint8Array[] = [];
      for (;;) {
        this.window();
        const buffer = new Uint8Array(CHUNK);
        const { bytesRead } = await opened.file.read(buffer, 0, CHUNK, null);
        if (bytesRead === 0) break;
        chunks.push(buffer.subarray(0, bytesRead));
      }
      return Buffer.concat(chunks);
    } finally {
      await opened.file.close();
    }
  }
}
