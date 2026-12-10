-- The work trail: annotations and app shots beside the transcripts, and the files they carry.
-- This file only adds. Every statement uses IF NOT EXISTS, so a second run changes nothing.
-- src/migrate.ts runs it in one transaction and checks that no table or column of before is gone
-- or changed; on any error the transaction rolls back and the database stays as it was.

-- One row per annotation (a Parley capture bundle) that a device sent.
CREATE TABLE IF NOT EXISTS annotations (
  annotation_id    TEXT PRIMARY KEY,        -- UUIDv5 of the device and the client id
  device_id        TEXT NOT NULL,
  client_id        TEXT NOT NULL,           -- the id the client made: its idempotency key
  created_at       TEXT,                    -- ISO time the capture was made
  received_at      TEXT NOT NULL,           -- ISO time the hub first stored it
  duration_seconds REAL,
  app              TEXT,
  bundle_id        TEXT,
  window_title     TEXT,
  transcript       TEXT NOT NULL DEFAULT '',
  marks            TEXT NOT NULL DEFAULT '[]', -- JSON: the bundle's marks
  summary          TEXT,                    -- the bundle's summary.md
  UNIQUE (device_id, client_id)
);

-- One row per app shot (a Capture press) that a device sent. It holds only what Parley's privacy
-- rules passed into shot.json.
CREATE TABLE IF NOT EXISTS app_shots (
  app_shot_id    TEXT PRIMARY KEY,          -- UUIDv5 of the device and the client id
  device_id      TEXT NOT NULL,
  client_id      TEXT NOT NULL,
  taken_at       TEXT,
  received_at    TEXT NOT NULL,
  app            TEXT NOT NULL,
  bundle_id      TEXT,
  title          TEXT NOT NULL DEFAULT '',
  url            TEXT,
  selection      TEXT,
  document       TEXT,
  outline        TEXT,
  withheld       TEXT,
  image_withheld TEXT,
  UNIQUE (device_id, client_id)
);

-- One row per file of an annotation or an app shot. The bytes live once per SHA-256 under the
-- files root (HUB_FILES) at path.
CREATE TABLE IF NOT EXISTS files (
  owner_kind   TEXT NOT NULL CHECK (owner_kind IN ('annotation', 'appshot')),
  owner_id     TEXT NOT NULL,               -- annotation_id or app_shot_id
  name         TEXT NOT NULL,               -- its path in the bundle, such as frames/frame-01.png
  role         TEXT NOT NULL,               -- image, frame, contact-sheet, video, audio, manifest, summary
  content_type TEXT NOT NULL,
  sha256       TEXT NOT NULL,
  bytes        INTEGER NOT NULL,
  path         TEXT NOT NULL,               -- <2 hex>/<sha256> under the files root
  PRIMARY KEY (owner_kind, owner_id, name)
);

CREATE INDEX IF NOT EXISTS annotations_created ON annotations(created_at);
CREATE INDEX IF NOT EXISTS app_shots_taken ON app_shots(taken_at);
CREATE INDEX IF NOT EXISTS files_sha256 ON files(sha256);
