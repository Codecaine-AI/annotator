# Deploy the Hub to services-01

This moves the running Hub from the plain Bun Hub (`Hub/` of the transcriber repo) to `server/` of
this repo. The LaunchDaemon label, the ssh hop, the database, the tokens, the TLS files and the
share stay where they are. Only the app folder that `hub-run` starts changes, and `hub-run` now sets
`HUB_FILES` to the `files/` folder on the share.

| Thing | Path on services-01 | Changes |
|---|---|---|
| LaunchDaemon | `/Library/LaunchDaemons/ai.codecaine.transcriber-hub.plist` | no (reinstalled, same content but a comment) |
| ssh hop | `/usr/local/libexec/transcriber-hub/hub-job`, `hub-run` | `hub-run`: new `app=`, new `HUB_FILES` |
| App folder | `~/apps/parley/server` (a checkout of Codecaine-AI/parley; `NEW_APP` below is its full path) | new |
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

2. Back up the database with `VACUUM INTO`, then check the copy. `VACUUM INTO` reads one
   consistent snapshot of the live WAL database while the Hub runs, and writes a whole copy in
   rollback-journal mode, so the copy opens read-only. (A `.backup` or `cp` copy stays in WAL mode
   with no `-shm` file, and `sqlite3 -readonly` then fails with "unable to open database file".)

   ```sh
   stamp=$(date -u +%Y%m%dT%H%M%SZ); echo "$stamp"
   sqlite3 ~/data/transcripts/transcripts.sqlite "VACUUM INTO '$HOME/data/transcripts/before-cp8-$stamp.sqlite'"
   sqlite3 -readonly ~/data/transcripts/before-cp8-$stamp.sqlite 'pragma journal_mode; pragma integrity_check; select count(*) from recordings;'
   shasum -a 256 ~/data/transcripts/before-cp8-$stamp.sqlite
   ```

   The check must print `delete`, `ok` and the recording count. Write down the stamp and the count.
   Keep the file until step 10 has passed for a day.

3. Get the code, install it and test it.

   ```sh
   mkdir -p ~/apps && cd ~/apps
   [ -d parley ] || git clone https://github.com/Codecaine-AI/parley.git
   cd parley && git fetch origin && git checkout --detach <merged commit>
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

6. Stop the old Hub and free its ports. The new `hub-run` stops only a Hub whose path is its own
   `app=`, so a Hub of `OLD_APP` keeps ports 8797 and 8798, and the new Hub then exits at its start
   with `"route":"listen"` and `"code":"EADDRINUSE"` in `hub.err.log`.

   a. Stop the daemon (from the MacBook):

   ```sh
   fleet-sudo services-01 /bin/launchctl bootout system/ai.codecaine.transcriber-hub
   ```

   b. On services-01, wait until no Hub of either folder runs and both ports are free. Go on only
      when it prints `free`:

   ```sh
   for i in $(seq 1 60); do
     if ! pgrep -f "/opt/homebrew/bin/bun (<OLD_APP>|<NEW_APP>)/src/main.ts" >/dev/null &&
        ! lsof -nP -iTCP:8797 -iTCP:8798 -sTCP:LISTEN >/dev/null; then echo free; break; fi
     sleep 1
   done
   ```

   When it does not print `free`, `lsof -nP -iTCP:8797 -iTCP:8798 -sTCP:LISTEN` names the process
   that holds a port. Stop that process (`kill <pid>`, as services-admin) and run the loop again.

7. Install the new `hub-run` and start the daemon from the new folder (from the MacBook).

   ```sh
   fleet-sudo services-01 /usr/bin/env HUB_APP=/Users/services-admin/apps/parley/server \
     HUB_HOSTS=<HOSTS> HUB_PORT=<PORT> \
     /bin/bash /Users/services-admin/apps/parley/server/deploy/install-daemon.sh
   ```

   It boots out the daemon if it still runs (it waits up to 60 s) and loads the new one.

8. Check the start.

   ```sh
   tail -n 30 ~/transcriber-hub-logs/hub.log ~/transcriber-hub-logs/hub.err.log
   sqlite3 -readonly ~/data/transcripts/transcripts.sqlite '.tables'
   ```

   The log must show the `"event":"migration"` line with `"result":"ok"` and the hub listening on
   each host. A listener that cannot start logs one `"route":"listen"` line with its `listener`,
   `host`, `port` and the error. A failed `hub` listener makes the Hub exit 1. A failed `viewer`
   listener leaves the Hub running with no viewer. In both cases go back to step 6. The tables must include
   `annotations`, `app_shots` and `files`. No Hub of the old app folder may still run (the new
   `hub-run` stops only Hubs of its own folder):

   ```sh
   pgrep -fl "/opt/homebrew/bin/bun <OLD_APP>/src/main.ts" || echo "no old hub"
   ```

9. Run the live checks.

   a. From the MacBook, in `server/` of a checkout of the same commit, with the test device tokens
      (as for the plain Bun Hub):

   ```sh
   HUB_CA=~/.config/transcriber-hub-client/hub-cert.pem HUB_TOKEN_FILE=<test token> HUB_TOKEN_FILE_2=<test token 2> \
     bun deploy/live-check.ts <lan address> <tailnet address>
   ```

   b. On services-01, in `~/apps/parley/server`, against a `VACUUM INTO` copy of the database and
      the share (outside the NAS window):

   ```sh
   sqlite3 ~/data/transcripts/transcripts.sqlite "VACUUM INTO '/tmp/cp8-viewer-check.sqlite'"
   bun deploy/viewer-check.ts /tmp/cp8-viewer-check.sqlite ~/mnt/nas-transcripts
   rm -f /tmp/cp8-viewer-check.sqlite
   ```

   Every line of both must have `"pass":true`, and each must exit 0. `live-check.ts` now also posts a
   test annotation and app shot twice each.

10. Check the first daily copy (the next day after 03:00 local time).

   ```sh
   cat ~/.config/transcriber-hub/last-backup-day
   ls -t ~/mnt/nas-transcripts/db/ | head
   ```

   The newest manifest must hold `annotations`, `app_shots` and `files` counts and a `files` entry
   whose `on_share` is `ok` in the restore check log line.

11. Parley on each Mac sends on its own once the Hub answers: the live Parley reads the Transcriber
    Hub client's addresses, certificate, pin and token. Its log shows `Hub: sending to …`, then
    `Hub: sent <n>`. The viewer (port 8798) lists the three kinds.

## Rollback

The old Hub ignores the new tables and the new manifest keys, so it runs on the migrated database.

1. Turn Parley's sender off on each Mac, so the old Hub's 400 answers do not set records aside:
   set `"hubUrl": "off"` in `~/.config/parley/config.json`.
2. Stop the new Hub and free its ports as in step 6 of the steps. Then put the old app folder
   back (from the MacBook):

   ```sh
   fleet-sudo services-01 /usr/bin/env HUB_APP=<OLD_APP> HUB_HOSTS=<HOSTS> HUB_PORT=<PORT> \
     /bin/bash <OLD_APP>/deploy/install-daemon.sh
   ```

3. Check `~/transcriber-hub-logs/hub.log` and run the old `deploy/live-check.ts`.
4. Only when the database itself is bad: put the step-2 backup back. No step deletes or moves a
   database file or its `-wal` or `-shm` file: every record written since the backup is first kept
   in a whole copy.

   a. Stop the daemon (from the MacBook):

   ```sh
   fleet-sudo services-01 /bin/launchctl bootout system/ai.codecaine.transcriber-hub
   ```

   b. On services-01, wait until the daemon is unloaded and no Hub process is left. Go on only when
      it prints `stopped`:

   ```sh
   for i in $(seq 1 60); do
     if ! launchctl print system/ai.codecaine.transcriber-hub >/dev/null 2>&1 &&
        ! pgrep -f "/opt/homebrew/bin/bun (<OLD_APP>|<NEW_APP>)/src/main.ts" >/dev/null; then echo stopped; break; fi
     sleep 1
   done
   ```

   c. Keep what the live database holds now, then put the backup in its place through SQLite:

   ```sh
   cd ~/data/transcripts
   sqlite3 transcripts.sqlite 'pragma wal_checkpoint(TRUNCATE);'
   sqlite3 transcripts.sqlite "VACUUM INTO '$HOME/data/transcripts/transcripts.after-cp8.sqlite'"
   sqlite3 -readonly transcripts.after-cp8.sqlite 'pragma integrity_check; select count(*) from recordings;'
   sqlite3 transcripts.sqlite ".restore '$HOME/data/transcripts/before-cp8-<stamp>.sqlite'"
   sqlite3 transcripts.sqlite 'pragma integrity_check; select count(*) from recordings;'
   ```

   The checkpoint must print `0|…` (`0` means it was not blocked). The kept copy must print `ok`
   and a count of at least the step-2 count. After `.restore`, the live database must print `ok`
   and exactly the step-2 count. Stop at the first line that does not.

   d. Start the daemon (from the MacBook):

   ```sh
   fleet-sudo services-01 /bin/launchctl bootstrap system /Library/LaunchDaemons/ai.codecaine.transcriber-hub.plist
   ```

   Records written after the backup are then only in `transcripts.after-cp8.sqlite`. Transcriber
   clients resend theirs on the next sync. Parley does not resend what the Hub confirmed: remove
   `~/Library/Application Support/parley/hub/sent/` on a Mac to send its app shots and
   annotations again (dictations that left the queue are not resent).
5. To return to the new Hub later, run steps 6 to 9 again, then remove `"hubUrl": "off"`. Records
   that a Hub refused wait in `~/Library/Application Support/parley/hub/rejected/`: move
   `rejected/transcript/*.json` back to `~/Library/Application Support/parley/dictations/` and remove
   the folder to send them again.

## Move the app folder

Use this when the app folder moves, such as `~/apps/annotator/server` to `~/apps/parley/server`
after the repo rename. Only `app=` in `hub-run` changes. The database
(`~/data/transcripts/transcripts.sqlite`), the tokens and the TLS files
(`~/.config/transcriber-hub/`), the share and the logs live outside the app folder and stay where
they are.

1. Read the settings to keep, and stop the old Hub before the folder moves. The daemon restarts a
   Hub of the old folder for as long as it is loaded, so a moved folder leaves it in a restart
   loop on a missing path.

   ```sh
   grep -E '^(app=|export HUB_)' /usr/local/libexec/transcriber-hub/hub-run
   ```

   Then stop the old Hub and free ports 8797 and 8798 as in step 6. This step is required for a
   second reason: `hub-run` stops only a Hub whose path matches its new `app=`, so a Hub of the
   old folder keeps the ports and the new Hub exits at its start.
2. Put the code in the new folder: `mv` the old folder, or make a fresh clone as in step 3. Set
   its remote to `https://github.com/Codecaine-AI/parley.git`, and run
   `bun install --frozen-lockfile` in its `server/`. With a fresh clone you can do this step
   before step 1, to keep the stop short.
3. Reinstall the daemon with the new `HUB_APP` and the `HUB_HOSTS` and `HUB_PORT` that step 1
   printed (from the MacBook):

   ```sh
   fleet-sudo services-01 /usr/bin/env HUB_APP=/Users/services-admin/apps/parley/server \
     HUB_HOSTS=<HOSTS> HUB_PORT=<PORT> \
     /bin/bash /Users/services-admin/apps/parley/server/deploy/install-daemon.sh
   ```

4. Check the start and run the live checks as in steps 8 and 9. After a fresh clone, remove the
   old folder when the checks pass.
