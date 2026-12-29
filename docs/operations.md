# Operations

## Several copies

Any copy of the service answers any request. Each pair keeps one WebSocket to the service (a device
several Carbons paired keeps one per pair, at most `EXTEND_MAX_PAIRS_PER_DEVICE`), and that socket is on
one copy. What the copies share is in PostgreSQL (`crates/extend-service/src/hub.rs`):

- Which copy holds a device's connection, and which connection is the newest.
- Commands, answers and other frames on their way from one copy to another: sealed with a key made from
  `EXTEND_DELEGATION_ENCRYPTION_KEY` (so every copy needs the same one), deleted when read, in tables that
  are never in a backup. `NOTIFY` only says "look".
- Turns, so the commands of one session run one after another; the limits (pairing guesses, enrollments,
  reports); and the leases for work only one copy does at a time.

A copy that dies is noticed after 25 s; its devices reconnect to another one within a second or so. A
command that ran on it is answered with "it may have run" and never sent again. A copy told to stop closes
idle sockets at once (the apps reconnect to another copy) and stays until the commands that still run are
answered, at most `EXTEND_STOP_LIMIT_S`.

## What happens on its own

One of the copies does the timed work. It sleeps until the next thing is due, and looks at least every
30 seconds; when it stops, another copy takes over at once, and when it dies, within 30 seconds:

- Pairing codes rotate every 5 minutes while the app waits on its enrollment socket (the copy holding
  that socket does it).
- Sessions end after 5 idle minutes (`idle_timeout`), when a takeover runs past 30 minutes, and when
  a device stays offline for 2 minutes (`device_offline`).
- Every 30 seconds: pairs that went unused longer than their owner allowed end (`pair_expired`);
  files past their self-destruct time are deleted; requests Ting hasn't accepted are retried;
  unclaimed uploads are removed.
- Self-destruct deletes a file as the Silicon that made it, with the Briefcase proof Extend keeps
  for that Silicon (its refresh token sealed with `EXTEND_DELEGATION_ENCRYPTION_KEY` in the
  database, so it survives restarts and the Silicon needn't be using Extend). Without a usable
  proof (a file stored before 4.0, or the Silicon signed out of Extend or removed its access) the
  file waits, and is trashed after the Silicon next uses Extend.
  A file's record is deleted only once Briefcase confirms (a 404 counts as gone); a failure is
  logged at `warn` with `file_id`, `tries`, `retry_in_s`, the error and a hint, recorded once as
  `file_delete_pending` in the device's activity log so the Carbon sees it, and retried after 1
  minute, doubling to once a day. Up to 100 files per pass, not counting ones still backing off. A
  pending request gets 6 attempts, the first send included; the last marks it `failed` with
  `last_error` and logs `request_failed` on the device. Extend sends every Ting as itself (below),
  so no one's sign-in is needed for a retry.
- Every 5 minutes each instance re-reads the API version lifecycle and sunsets a deprecated major
  that has gone 7 consecutive days without a request (`TECHNICAL.md` section 10). Requests are
  counted per major and UTC day in `extend_global.api_version_usage`.
- Stale enrollments are deleted after an hour; a claimed credential that is never collected is
  deleted after 10 minutes.

1.1 adds, on the scheduler's slow pass:

- **Wake requests.** Open requests expire 30 minutes after their last ask. Carbon Tings deferred by
  the hourly limit are sent oldest first once the hour's window frees, if the request is still open
  and no other Ting covers it. Carbon, woken and declined Tings are retried (below).
- **Ting retries.** Requests, wake Tings and their answers are retried with the exact body first
  sent, backing off 30 s, then 1, 2, 4 and 8 minutes, then every 8 minutes. Extend sends every Ting
  as itself (an App verification proof), so no sign-in of anyone involved is needed. Requests give
  up after 6 counted attempts or 24 hours; a Carbon's wake Ting still pending when its request ends
  becomes `failed` ("the request ended before delivery"); woken and declined Tings give up 30 minutes
  after their request ended. A recipient who turned Extend off in Ting stops the retries until "Turn
  on". An `idempotency_conflict` answer counts as delivered. While Ting is off on the server
  (`SILICON_TING_BACKEND_URL` unset), nothing is sent or retried: requests are recorded `failed` with why and
  stay visible on the website, in the CLI and on the device. Requests stored before Extend 4 (no
  frozen body) can't be sent and are marked failed with why.
- At start, after a rollback to 1.0.0, the service restores the grants the down step set aside
  (unless they were revoked or their pair ended since), logging each as `access_granted` with
  `{"restored_after_rollback": true}`.

## Settings

| Variable | Default | What it does |
|---|---|---|
| `EXTEND_MAX_PAIRS_PER_DEVICE` | 8 | Most Carbons one device may be paired to. A guard on sockets per device, not a product rule; the 9th "Pair with another Carbon" answers `409` with that number. |

Extend 3's membership and test settings (`EXTEND_MEMBERSHIP_SWEEP_HOURS`,
`EXTEND_OWNER_CHECK_CACHE_S`, `EXTEND_OWNER_CHECK_AT_USE`, `EXTEND_TEST_LINK_WINDOW_S`,
`EXTEND_LOCAL_IAM_READERS`) do nothing in Extend 4; the service logs any it finds as ignored.

## Waking a device

A Silicon's wake request is accepted whenever the device isn't known to be awake, including offline.
The limits are the defaults the Carbon accepted, fixed in `extend-protocol`:

- one open request per physical device and Silicon; asking again within 5 minutes is `429`, after
  that it refreshes the request; a request expires 30 minutes after the last ask;
- the device sounds for at most one request every 15 minutes (the others show silently);
- one Carbon Ting per pair every 15 minutes (later asks are "covered");
- at most 6 wake Tings per Carbon per hour: an ask over that is accepted and its Ting deferred, never
  refused;
- a Carbon can turn wake requests off for a device or for one Silicon on it.

Extend never wakes a device. Awake never refuses a command; a command that fails on a device that
isn't awake gets the wake hint.

## Extend's Ting types

Extend sends four notification types through Ting (when `SILICON_TING_BACKEND_URL` is set):

| Type | Description it is registered with |
|---|---|
| `extend.deviceRequested` | A Silicon asks to use a device another Silicon is using |
| `extend.deviceWakeRequested` | A Silicon asks its Carbon to wake a device |
| `extend.deviceWoken` | A device a Silicon asked to wake is awake |
| `extend.deviceWakeDeclined` | A Carbon turned down a request to wake a device |

Ting takes only names of ASCII letters and digits after the app id. Extend registers the four types
itself, with an App verification proof (`types.manage`), each time a copy takes over the timed work,
and again every 5 minutes while that fails. Ting keeps a type it has: another description or schema
for the same name is refused (409) and logged, so change those only together with the name.

Until 26 December 2026 the names were `extend.device.requested` and the like, which Ting refuses. A
notification stored under such a name is never sent: it ends as failed, with the reason.

A Ting refused because its type is missing is recorded
(`ting_types`) and shown, never retried silently: in Settings, in `extend ting status`, in the
delivery line of `request send` and `device wake`, and in `GET /api/v2/ting-registration`. It is
retried every 10 minutes, and the next successful Ting of that type clears it. Accounts are enrolled
to receive Extend's notifications with their own User verification proof: a Carbon at their first
pairing or grant, a Silicon at its sessions and wake requests, anyone with "Turn on".

## Logs and signals

`EXTEND_LOG_FORMAT=json`, `EXTEND_LOG=info`. The `credential` frame, credentials and raw hardware ids
are never logged. `connection_replaced` in a pair's activity log means another connection with that
pair's credential took over a live one: on a computer several Carbons paired, suspect a copied
credential (the next rotation, at the end of the next session there, makes the copy useless). Every response has `X-Request-ID`; errors carry it too,
so a CLI error message can be traced to its log lines. Extend records no telemetry (since 4.1): the
`telemetry` table of earlier releases stays in the database untouched, nothing writes to it, and the
service names `EXTEND_SPACE_STATION_KEY` at startup as a variable to remove.

## Rate limits

Pairing-code claims are limited per Carbon (5 failed per 10 minutes; the per-address limit
`TECHNICAL.md` proposes was never built), bug reports to 10 per account per hour, and new
enrollments to 60 per hour per client address (read from `X-Forwarded-For` only when the peer is in `TRUSTED_PROXY_NETWORKS`; a request whose address the proxy doesn't say isn't counted),
"Pair with another Carbon" included. 1.1 adds: at most 3 waiting "Pair with another Carbon" codes per
device, one setup retry per device every 5 s, and the wake limits above.
The counters live in the process's memory, so a restart resets them. Several end-to-end runs against one shared development service use up the
enrollment limit within minutes (HTTP 429 `rate_limited`, with a retry time); run test lanes against
their own service instance.

## Revocation

Extend receives Silicon Accounts' events over two paths:

- The `account_events` stream (`EventReceiver`, shared receiver name `main`, held by the copy with
  the `accounts-events` lease), which replays missed events after a disconnect and triggers a catch-up
  on reset.
- Signed webhooks at `POST /webhooks/accounts`, verified over the exact raw body
  (`EXTEND_ACCOUNTS_WEBHOOK_SECRET`, then `EXTEND_ACCOUNTS_WEBHOOK_PREVIOUS_SECRET` during a rotation;
  5 minutes of tolerance).

Events from either path are de-duplicated by event id and applied one at a time per account (an
advisory lock); an event is recorded only after its effects apply, and every effect is idempotent,
so a failure retries cleanly. Production refuses to start without the webhook secret. What each event
does is in `docs/migration/contracts/TECHNICAL.md` §9 (the review copy) and
`crates/extend-service/src/lifecycle.rs`.

Read requests (`GET`/`HEAD`) check tokens through `TokenChecker::check`, which caches verified
answers while connected to Silicon Accounts' `sign_outs` feed (and falls back to a short bounded
window if disconnected), alongside the `revoked_before` database check. Mutating requests (session
start, commands, pairing, access changes) always ask Silicon Accounts live (`check_live`). While a
command runs on a device, Extend re-checks Accounts and (for organization devices) Organizations
10 seconds after the last confirmed check—and immediately when team access or a Silicon's custodian
changes—retrying until 15 seconds and cancelling the command if access ended or cannot be confirmed.
For organization devices, a command whose access token would expire before its timeout is refused
with `401 token_expired` before starting so clients refresh and retry. Once an hour Extend also asks
Silicon Accounts which accounts are deleted or took Extend's access away, and catches up on any
missed event. Pairs and grants outlive a sign-out, so a device stays connected.

- **Logout.** `POST /api/v2/auth/logout` by a Carbon (the website's Sign out, `extend logout`) ends
  both the running sessions of the Silicons that Carbon gave access to (on that Carbon's side only)
  and the Carbon's own sessions on organization devices; by a Silicon, its own sessions. When a
  client could only revoke its sign-in at Silicon Accounts directly, the `membership.signed_out`
  event that follows (reason `app_revoked`) ends the same sessions (those started before the logout).
  Either way the account's other sign-ins stay valid.
- **Custodian changes** end the grants the previous custodian gave the Silicon, trigger an immediate
  re-check of the Silicon's running commands on organization devices, and end its sessions if it no
  longer has a custodian; other Carbons' grants stay, and their devices' logs say the custodian
  changed.
- **Organization team changes** end sessions on that device (and its attached devices) that no
  longer match any remaining team and trigger an immediate re-check of remaining running commands.

## Test environments

Extend 4 has none. A request that still sends `X-Testing-Application-Secret` is refused (`401
testing_secret_invalid`); the old `extend_test_*` schemas and `extend_global.test_environments` stay
until a manual cleanup drops them.
