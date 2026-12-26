# Extend's server as a pod

Last updated: 26 December 2026

`crates/extend-service` as one program, in the image the `Dockerfile` in the root builds. It serves the API, the
sockets of the devices and of the pairing screens, and does the timed work. The website, the CLI and the apps are not in
it. `deploy/pod.yaml` says what it needs, `crates/extend-service/.env.example` lists every setting.

```
/server migrate     brings the database up to date; the only thing that changes tables
/server serve       serves on port 8080; refuses to start on a database that was not migrated
```

Everything that has to last is in Postgres, and a device's files wait in S3 until they are in Briefcase. Any copy
answers any request. The disk is read only; `/tmp` stays empty.

## Run the tests

```sh
cargo build --locked -p extend-service --example pod_test
docker build -t extend .
TEST_BIN=target/debug/examples/pod_test deploy/pods/test.sh extend   # on Linux
deploy/pods/test.sh extend                                           # elsewhere: builds the test in a container
```

`test.sh` is all backend tests against a finished image. It ends with 0 only if every one of them ran and passed. Each
starts its own Postgres 18, an S3 stand-in and stand-ins for the other apps, and removes them again:

| Test | What it shows |
| --- | --- |
| `calls` | `migrate` on an empty database, then every route of the router: as meant, signed out, as somebody else, with wrong input. A route it doesn't call is a failure |
| `restart` | A copy is stopped, or killed, with no other one there, while names, files and commands are saved, during an upload and during the timed work. Nothing saved is lost, nothing happens twice |
| `upgrade` | A database that 4.2.0 made on Postgres 17: copied, migrated, used, and the way back below |
| `practice` | A practice copy deletes, refreshes, sends and mails nothing |
| `two-copies` | Two copies at once: a device on one, its commands arriving at the other, files through either one, timed work done once. One copy is stopped during a command, and one is killed: no request fails, and the device works on through the other |

To look around yourself, put `sleep 3600` before the last line of `run.sh` and use `docker exec`. The same runs on GitHub
for every pull request and every push to `main` that changes the backend (`.github/workflows/pod.yml`).

## How the copies work together

- **A device is connected to one copy.** `extend_global.connections` says to which. A command that arrives elsewhere goes
  through `extend_global.relay`, and `NOTIFY` tells the other copy that something waits. What is in that table is
  encrypted with a key made from `EXTEND_DELEGATION_ENCRYPTION_KEY`, is deleted when read, and is in no backup.
- **Commands of one session run one after the other,** whichever copies they arrive at.
- **Timed work is done by the copy that holds the lease `timed-work`:** ending idle sessions, deleting files whose time
  is over in Briefcase, sending Tings and bug report mails again, tidying up. If that copy dies, another one takes over within 30 s.
- **Limits** (wrong pairing codes, new pairing codes, reports) are counted in the database, for all copies together.

## Stopping a copy

After `SIGTERM` the copy says "not ready", takes no new command, and closes every socket on which nothing runs with code
1012: the apps connect again within seconds, to another copy, and stay paired. A socket whose command still runs stays
open until the answer is there, and so does the request that waits for it. The copy ends as soon as nothing runs, at the
latest after `EXTEND_STOP_LIMIT_S` (330 s: a command may take 300). Whoever is still waiting then is told that the command may have run.

**Extend runs as one to six copies** (`deploy/pod.yaml`: `scale`), more when the processor is busy. In an update the new copy starts
first, and the old one ends when its commands are done, so nobody waits for it. `stop_seconds: 345` gives it 330 s for commands,
5 for the timed work and 10 to spare. Being killed is no catastrophe either: `restart` and `two-copies` test that too.

## Moving in, and the way back

1. Stop the server that ran before, copy its database, run `migrate`, and **compare the number of rows in every table before any
   device can reach the new server.** Then start it.
   Right before that start, run [`after-the-pause.sql`](after-the-pause.sql) once on the new database, with the time the old server stopped.
   Pairings that nobody uses run out after 1 to 30 days, and nobody could use one in the pause. This gives them that time back.
2. The way back: stop the new server, copy **the new database** back, start 4.2.0 on that copy. 4.2.0 runs on it as it is.

**Never start the old server on its old database again once devices have used the new one.** It doesn't know the devices
paired since, or the keys replaced since. It would tell them that they aren't paired; the apps then forget their
pairing, and people have to pair again.

A dump of Postgres 18 goes back to 17 only as text, and made by `pg_dump` 18. The older one refuses a newer server and can't read its archives:

```sh
pg_dump --no-owner --no-privileges -d "$NEW" -f extend.sql                  # version 18
psql -v ON_ERROR_STOP=1 --single-transaction -d "$OLD" -f extend.sql     # into an empty database
```

`upgrade` does exactly this, in both directions, with a device whose key was replaced and one that was paired in between.

## A practice copy

On a copy of the real database, while the real server still runs, Extend must reach nothing real. It gets none of the
real secrets, only the address of its own database, and these values instead (`practice_stand_ins` in `deploy/pod.yaml`):

| Name | Form |
| --- | --- |
| `EXTEND_APP_SECRET` | any text that isn't empty, like `sa_app_practice` |
| `EXTEND_ACCOUNTS_WEBHOOK_SECRET`, `EXTEND_ACCOUNTS_WEBHOOK_PREVIOUS_SECRET` | any text that isn't empty, like `whsec_practice` |
| `EXTEND_POSTMARK_SERVER_TOKEN` | any text that isn't empty, like `practice` |
| `EXTEND_DELEGATION_ENCRYPTION_KEY` | 32 bytes as base64url without `=`: 43 characters, like `UFJBQ1RJQ0VQUkFDVElDRVBSQUNUSUNFUFJBQ1RJQ0U` |

With another key it can't open a stored proof, so it can't delete a file in Briefcase or use up a proof's refresh token,
which works only once. Rows it can't open stay as they are. Without the app secret Accounts gives it no proof, so no Ting goes out. The
test runs such a copy on a database where files and proofs are due, and then the real values, to show that the same files are deleted then.

## What surprises people

- **Without its data the server answers 503 to devices, not 401.** An installed app that is told "not paired" forgets its pairing for
  good. So when a key is unknown and there is no device at all, or the database is gone or not migrated, the answer is 503 or
  another 5xx, and the app tries again. 401 is for a key that is unknown while other devices are there. The protection ends as soon as
  one device pairs, so it doesn't replace counting the rows. Whatever answers at Extend's addresses while no server runs must not say 401, 403 or 404 either.
- **`EXTEND_DELEGATION_ENCRYPTION_KEY` must stay the value it is.** With another one no stored proof can be opened, and files
  stay in Briefcase after their time until their Silicon uses Extend again.
- **`serve` never changes tables.** On a database that isn't ready it says so and ends.
- **Up to 5 database connections per copy** (`EXTEND_DATABASE_CONNECTIONS`, at least 2). One listens to the other copies all the time.
- **The bucket needs a rule that deletes objects and unfinished uploads after a day.** Extend deletes files itself; the rule is for a copy
  that died in between. When S3 refuses, nothing is counted as lost: the row stays, and deleting is tried again.
- **Tings are off** unless `SILICON_TING_BACKEND_URL` is set.
- **An idle device costs no query.** Whether it is there is known in memory; a copy says "I am here" for all its devices every 10 s.
  When a copy dies, its devices count as offline after 25 s at the latest.
- **`deploy/aws` and `deploy/shared-host` belong to the server Extend ran on before,** with their own Dockerfile.
