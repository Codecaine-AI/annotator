// The migration that adds the work trail tables (migrations/0001-work-trail.sql) to the transcripts
// database. It only adds: the check below refuses it when a table, column, index or trigger that
// was there before is gone or changed.
// It runs in one BEGIN IMMEDIATE transaction on the live file. A failed statement or a failed check
// rolls the whole transaction back, so the database stays exactly as it was and the hub keeps
// serving the old kinds from it (the new kinds answer 503 schema_not_ready). It never migrates a
// copy and never swaps files. A second run changes nothing: every statement uses IF NOT EXISTS.
import type { Database } from "bun:sqlite";
import { readFileSync } from "node:fs";

export const WORK_TRAIL_SQL_PATH = new URL("../migrations/0001-work-trail.sql", import.meta.url);

export const workTrailSql = () => readFileSync(WORK_TRAIL_SQL_PATH, "utf8");

/// The tables the migration adds.
export const WORK_TRAIL_TABLES = ["annotations", "app_shots", "files"] as const;

/// Every schema object by type and name, with its SQL and, for tables, its columns.
type SchemaEntry = { type: string; name: string; sql: string | null; columns: string[] };

export function schemaOf(db: Database): Map<string, SchemaEntry> {
  const out = new Map<string, SchemaEntry>();
  for (const row of db
    .query<{ type: string; name: string; sql: string | null }, []>(
      "select type, name, sql from sqlite_master order by type, name",
    )
    .all()) {
    const columns =
      row.type === "table"
        ? db
            .query<{ name: string; type: string; notnull: number; dflt_value: string | null; pk: number }, []>(
              `select name, type, "notnull", dflt_value, pk from pragma_table_info('${row.name.replaceAll("'", "''")}')`,
            )
            .all()
            .map((c) => JSON.stringify([c.name, c.type, c.notnull, c.dflt_value, c.pk]))
        : [];
    out.set(`${row.type} ${row.name}`, { ...row, columns });
  }
  return out;
}

/// The reasons a schema after a migration is not the schema before plus new objects and columns.
export function onlyAdds(before: Map<string, SchemaEntry>, after: Map<string, SchemaEntry>): string[] {
  const problems: string[] = [];
  for (const [key, old] of before) {
    const now = after.get(key);
    if (!now) {
      problems.push(`${key} is gone`);
      continue;
    }
    if (old.type !== "table") {
      if (old.sql !== now.sql) problems.push(`${key} changed`);
      continue;
    }
    // A table may only gain columns at its end, and keeps each old column as it was.
    if (old.columns.some((c, i) => now.columns[i] !== c)) problems.push(`${key} changed a column`);
  }
  return problems;
}

export type MigrationResult = { added: string[] };

/// Run the migration in one transaction. Throws, with the database unchanged, when a statement
/// fails or the result is more than an addition.
export function migrate(db: Database, sql: string = workTrailSql()): MigrationResult {
  let added: string[] = [];
  db.transaction(() => {
    const before = schemaOf(db);
    db.run(sql);
    const after = schemaOf(db);
    const problems = onlyAdds(before, after);
    if (problems.length) throw new Error(`the migration would change the schema: ${problems.join("; ")}`);
    added = [...after.keys()].filter((k) => !before.has(k));
  }).immediate();
  return { added };
}

/// Whether the database holds the work trail tables.
export function hasWorkTrail(db: Database): boolean {
  const have = new Set(
    db
      .query<{ name: string }, []>("select name from sqlite_master where type = 'table'")
      .all()
      .map((r) => r.name),
  );
  return WORK_TRAIL_TABLES.every((t) => have.has(t));
}

// The rehearsal on a copy, before a deploy (DEPLOY.md step 4), as services-admin:
//   bun src/migrate.ts <database file>
// It migrates that file in place, twice, and prints one JSON line: what the first run added, and that
// the second run added nothing. It exits 1 when either run fails. main.ts runs the same migration
// on the live database at every start.
if (import.meta.main) {
  const { BunRuntime } = await import("@effect/platform-bun");
  const { Database } = await import("bun:sqlite");
  const { Effect } = await import("effect");
  const program = Effect.gen(function* () {
    const path = process.argv[2];
    if (!path) return yield* Effect.fail(new Error("usage: bun src/migrate.ts <database file>"));
    const db = yield* Effect.acquireRelease(
      Effect.try(() => new Database(path, { readwrite: true, create: false })),
      (db) => Effect.sync(() => db.close()),
    );
    const first = yield* Effect.try(() => migrate(db));
    const second = yield* Effect.try(() => migrate(db));
    console.log(
      JSON.stringify({ event: "migrate", added: first.added, again: second.added, work_trail: hasWorkTrail(db) }),
    );
  });
  BunRuntime.runMain(Effect.scoped(program));
}
