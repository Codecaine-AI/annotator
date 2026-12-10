# Deploy the Hub to services-01

This moves the running Hub from the plain Bun Hub (`Hub/` of the transcriber repo) to `server/` of
this repo. The LaunchDaemon label, the ssh hop, the database, the tokens, the TLS files and the
share stay where they are. Only the app folder that `hub-run` starts changes, and `hub-run` now sets
`HUB_FILES` to the `files/` folder on the share.

| Thing | Path on services-01 | Changes |
|---|---|---|
| LaunchDaemon | `/Library/LaunchDaemons/ai.codecaine.transcriber-hub.plist` | no (reinstalled, same content but a comment) |
| ssh hop | `/usr/local/libexec/transcriber-hub/hub-job`, `hub-run` | `hub-run`: new `app=`, new `HUB_FILES` |
| App folder | `~/apps/annotator/server` (a checkout of Codecaine-AI/annotator) | new |
| Database | `~/data/transcripts/transcripts.sqlite` | gains 3 tables at the first start |
| Tokens, TLS | `~/.config/transcriber-hub/tokens.json`, `tls/` | no |
| Share | `~/mnt/nas-transcripts` | gains `files/` |
| Logs | `~/transcriber-hub-logs/` | no |

Run every step as `services-admin` on services-01 unless the step says `fleet-sudo`. Do not run any
step in the NAS window, 10:57 to 12:00 UTC. Avoid 03:00 to 04:00 local time, when the daily copy runs.

## Steps

1. Record the running setup. Keep the output for the rollback.

   ```sh
   grep -E '^(app=|export HUB_)' /usr/local/libexec/transcriber-hub/hub-run
   cp /usr/local/libexec/transcriber-hub/hub-run ~/data/transcripts/hub-run.before-cp8
   ```

   `app=` is the old app folder (`OLD_APP` below). `HUB_HOSTS` and `HUB_PORT` are the values to
   keep (`HOSTS` below).

2. Back up the database, then check the copy.

   ```sh
   stamp=$(date -u +%Y%m%dT%H%M%SZ)
   sqlite3 ~/data/transcripts/transcripts.sqlite ".backup '$HOME/data/transcripts/before-cp8-$stamp.sqlite'"
   sqlite3 -readonly ~/data/transcripts/before-cp8-$stamp.sqlite 'pragma integrity_check; select count(*) from recordings;'
   shasum -a 256 ~/data/transcripts/before-cp8-$stamp.sqlite
   ```

   The check must print `ok` and the recording count. Keep the file until step 9 has passed for a day.

3. Get the code, install it and test it.

   ```sh
   mkdir -p ~/apps && cd ~/apps
   [ -d annotator ] || git clone https://github.com/Codecaine-AI/annotator.git
   cd annotator && git fetch origin && git checkout --detach <merged commit>
   cd server && bun install --frozen-lockfile && bun run typecheck && bun test
   ```

   All tests must pass. The tests use temp folders only.

4. Rehearse the migration on a second copy of the backup.

   ```sh
   cp ~/data/transcripts/before-cp8-$stamp.sqlite /tmp/cp8-rehearsal.sqlite
   bun src/migrate.ts /tmp/cp8-rehearsal.sqlite
   rm -f /tmp/cp8-rehearsal.sqlite*
   ```

   It must print `"work_trail":true` and `"again":[]`. The live database is migrated by the Hub at
   its first start, in one transaction (see `src/migrate.ts`).

5. Make the files folder on the share.

   ```sh
   test -f ~/mnt/nas-transcripts/.transcriber-hub-share && mkdir -p -m 700 ~/mnt/nas-transcripts/files
   ```

6. Install the new `hub-run` and restart the daemon from the new folder (from the MacBook).

   ```sh
   fleet-sudo services-01 /usr/bin/env HUB_APP=/Users/services-admin/apps/annotator/server \
     HUB_HOSTS=<HOSTS> HUB_PORT=<PORT> \
     /bin/bash /Users/services-admin/apps/annotator/server/deploy/install-daemon.sh
   ```

   It boots out the old daemon (it waits up to 60 s) and loads the new one.

7. Check the start.

   ```sh
   tail -n 30 ~/transcriber-hub-logs/hub.log ~/transcriber-hub-logs/hub.err.log
   sqlite3 -readonly ~/data/transcripts/transcripts.sqlite '.tables'
   ```

   The log must show the `"event":"migration"` line with `"result":"ok"` and the hub listening on each host. The
   tables must include `annotations`, `app_shots` and `files`.

8. Run the live checks from the MacBook (the test device tokens, as for the plain Bun Hub).

   ```sh
   cd server
   HUB_CA=~/.config/transcriber-hub-client/hub-cert.pem HUB_TOKEN_FILE=<test token> HUB_TOKEN_FILE_2=<test token 2> \
     bun deploy/live-check.ts <lan address> <tailnet address>
   bun deploy/viewer-check.ts
   ```

   Every line must have `"pass":true`. `live-check.ts` now also posts a test annotation and app shot
   twice each.

9. Check the first daily copy (the next day after 03:00 local time).

   ```sh
   cat ~/.config/transcriber-hub/last-backup-day
   ls -t ~/mnt/nas-transcripts/db/ | head
   ```

   The newest manifest must hold `annotations`, `app_shots` and `files` counts and a `files` entry
   whose `on_share` is `ok` in the restore check log line.

10. Parley on each Mac sends on its own once the Hub answers: the live Parley reads the Transcriber
    Hub client's addresses, certificate, pin and token. Its log shows `Hub: sending to …`, then
    `Hub: sent <n>`. The viewer (port 8798) lists the three kinds.

## Rollback

The old Hub ignores the new tables and the new manifest keys, so it runs on the migrated database.

1. Turn Parley's sender off on each Mac, so the old Hub's 400 answers do not set records aside:
   set `"hubUrl": "off"` in `~/.config/parley/config.json`.
2. Put the old app folder back (from the MacBook):

   ```sh
   fleet-sudo services-01 /usr/bin/env HUB_APP=<OLD_APP> HUB_HOSTS=<HOSTS> HUB_PORT=<PORT> \
     /bin/bash <OLD_APP>/deploy/install-daemon.sh
   ```

3. Check `~/transcriber-hub-logs/hub.log` and run the old `deploy/live-check.ts`.
4. Only when the database itself is bad: stop the daemon, move the live database aside, copy the
   step-2 backup in its place and start the daemon again.

   ```sh
   fleet-sudo services-01 /bin/launchctl bootout system/ai.codecaine.transcriber-hub
   mv ~/data/transcripts/transcripts.sqlite ~/data/transcripts/transcripts.after-cp8.sqlite
   rm -f ~/data/transcripts/transcripts.sqlite-wal ~/data/transcripts/transcripts.sqlite-shm
   cp ~/data/transcripts/before-cp8-<stamp>.sqlite ~/data/transcripts/transcripts.sqlite
   fleet-sudo services-01 /bin/launchctl bootstrap system /Library/LaunchDaemons/ai.codecaine.transcriber-hub.plist
   ```

   Records written after the backup are then only in `transcripts.after-cp8.sqlite`. Transcriber
   clients resend theirs on the next sync. Parley does not resend what the Hub confirmed: remove
   `~/Library/Application Support/parley/hub/sent/` on a Mac to send its app shots and
   annotations again (dictations that left the queue are not resent).
5. To return to the new Hub later, run steps 6 to 8 again, then remove `"hubUrl": "off"`. Records
   that a Hub refused wait in `~/Library/Application Support/parley/hub/rejected/`: move
   `rejected/transcript/*.json` back to `~/Library/Application Support/parley/dictations/` and remove
   the folder to send them again.
