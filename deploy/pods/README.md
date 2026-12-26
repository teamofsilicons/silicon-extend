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

`test.sh` is all backend tests against a finished image; it ends with 0 only if all of them ran and passed.
`two-copies.sh`, the part it runs now, starts Postgres 18, an S3 stand-in, `migrate`, and two copies with a read-only
disk and 256 MB of memory. To look around in two copies yourself, put `sleep 3600` before its last line and use
`docker exec`. The same runs on GitHub with every push to `next/pods` (`.github/workflows/pod.yml`).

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

**With one copy only** (`update: stop_first`, `scale: { min: 1, max: 1 }`) the new copy starts after the old one ended, so
one long command would keep every device offline for as long as it runs. Then set `stop_seconds: 30` and
`EXTEND_STOP_LIMIT_S` to 25: devices are away for about half a minute, and a command that takes longer is cut off with the
answer that it may have run. With two copies or more, 330 is right: nobody waits for the copy that ends.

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
