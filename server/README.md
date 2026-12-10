# The Hub

The Hub stores the work trail: each transcript, annotation and app shot that Parley makes, and the
Transcriber archive records that the plain Bun Hub stored before it. It runs on services-01 from
this folder, on Bun and Effect 4. `DEPLOY.md` holds the steps.

## Run it on this Mac

```sh
bun install
bun dev
```

`bun dev` makes `.data/` here (a database, a share folder, a files folder and a dev token, mode
600), then runs the Hub on `http://127.0.0.1:18797` and the viewer on `http://127.0.0.1:18798`,
with no TLS and no `.env`. To send from Parley Dev, set `"hubUrl": "http://127.0.0.1:18797"` and
`"hubTokenFile"` to the printed token path in `~/.config/parley-dev/config.json`.

## Routes

| Route | Does |
|---|---|
| `GET /healthz` | Answers `ok`. No token. |
| `POST /v1/records` | Stores one record. No `kind`: a Transcriber archive record, as before. `kind` `transcript`, `annotation` or `appshot`: a Parley record. |
| `POST /v1/records/{id}/reconfirm` | Hashes a stored FLAC again and compares. |
| `GET /v1/search` | Keyword search over the cleaned text. |
| Viewer `GET /api/records`, `/api/records/{id}`, `/audio/{sha}.flac`, `/api/insights`, `/api/nas` | As before. `/api/records` also takes `since`, an ISO time. |
| Viewer `GET /api/items` | The three kinds, newest first (`kind`, `from`, `to`, `since`, `page`), each row with its length, thumbnail file, URL, mark count and file count. |
| Viewer `GET /api/facets` | The counts of the filter rail (kinds, sources, audio, modes) and the names of known app bundle ids. Kept for 1 min. |
| Viewer `GET /ds/*.css`, `/fonts/*.woff2` | The design-system copy in `viewer/ds/` (its README says where it comes from). |
| Viewer `GET /api/annotations/{id}`, `/api/appshots/{id}` | One record with its files. |
| Viewer `GET /files/{sha256}` | One stored file, with Range. |

Every Hub route but `/healthz` needs `Authorization: Bearer <device token>`, and the Hub serves
TLS only (`HUB_TLS=off` is for loopback hosts). The viewer is read-only and listens on 127.0.0.1
only, as before. A Parley record's id is a UUIDv5 of its kind, the token's device and the client's
own id, so a record posted twice is stored once.

## Settings

None is secret, and each but `HUB_HOSTS` has a default (`bun dev` sets it). `HUB_PORT` (8797),
`HUB_VIEWER_PORT` (8798), `HUB_DB`, `HUB_SHARE`, `HUB_FILES` (default
`~/data/transcripts/files`; hub-run sets the share's `files/`), `HUB_CONFIG`, `HUB_TLS` (`on`, or
`off` for loopback hosts only). `src/config.ts` lists them.

## Tests

```sh
bun run typecheck
bun test
```

The tests make temp folders and made-up tokens. `test/hub-routes.test.ts` and
`test/viewer-routes.test.ts` pin the plain Bun Hub's answers. `deploy/live-check.ts` and
`deploy/viewer-check.ts` check a deployed Hub and need the test device tokens (`HUB_TOKEN_FILE`,
`HUB_TOKEN_FILE_2`).
