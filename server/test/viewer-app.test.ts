// The viewer's list choice, run from viewer/app.js itself: the function between
// "function listOf(" and "// end listOf" is taken out of the file and called.
import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";

const source = readFileSync(new URL("../viewer/app.js", import.meta.url), "utf8");
const start = source.indexOf("function listOf(");
const end = source.indexOf("// end listOf");
const listOf = new Function(`${source.slice(start, end)}; return listOf;`)() as (values: {
  kind: string;
  q?: string;
  source?: string;
  mode?: string;
  audio?: string;
}) => "items" | "records";

describe("the viewer's list", () => {
  test("an explicit Annotations or App shots choice lists that kind, whatever the transcript filters hold", () => {
    expect(start).toBeGreaterThan(0);
    expect(end).toBeGreaterThan(start);
    expect(listOf({ kind: "annotation", q: "turnips" })).toBe("items");
    expect(listOf({ kind: "appshot", source: "parley", mode: "dictate", audio: "1" })).toBe("items");
  });

  test("a search or a transcript filter lists transcripts, and no filter lists every kind", () => {
    expect(listOf({ kind: "all", q: "turnips" })).toBe("records");
    expect(listOf({ kind: "all", source: "parley" })).toBe("records");
    expect(listOf({ kind: "transcript" })).toBe("records");
    expect(listOf({ kind: "all", q: "  " })).toBe("items");
  });
});
