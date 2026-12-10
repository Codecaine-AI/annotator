// The failures of the Hub, as tagged errors (Effect 4). HttpError maps to one HTTP reply: its
// message goes to the client, never a secret or a text. Internal wraps any other failure; the
// handler boundary logs it and answers 500 { error: "internal" }.
import { Data } from "effect";

export class HttpError extends Data.TaggedError("HttpError")<{
  readonly status: number;
  readonly code: string;
  readonly message: string;
  readonly headers: Record<string, string>;
}> {}

/// An HttpError, in the argument order of the plain Bun Hub's `httpError(...)`.
export const httpError = (
  status: number,
  code: string,
  message: string,
  headers: Record<string, string> = {},
): HttpError => new HttpError({ status, code, message, headers });

/// Any failure that is not an HttpError. cause is the thrown value, unchanged.
export class Internal extends Data.TaggedError("Internal")<{ readonly cause: unknown }> {}

/// An HttpError stays one; any other thrown value becomes Internal.
export const toFailure = (error: unknown): HttpError | Internal =>
  error instanceof HttpError ? error : new Internal({ cause: error });

/// The errno-like code of a cause for the error log line, as the plain Bun Hub logged it.
export const codeOf = (cause: unknown) =>
  cause instanceof Error && "code" in cause ? String(cause.code) : "internal";

export const messageOf = (cause: unknown) =>
  cause instanceof Error ? cause.message.slice(0, 300) : "unknown";
