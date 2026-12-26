Next: push the upload-reservation cleanup fix, then read the fresh restart, API, migrate and upgrade summaries.

# Extend pod work

- Took over on `next/pods` after `codex/extend-handover.md` appeared. The takeover found no uncommitted work to preserve.
- HEAD at takeover was `65fd0c1`. The pairing safeguard remains in `state.rs`, the device routes, and `tests/missing_data.rs`. An empty or incomplete database returns a service-unavailable response so paired device apps do not discard their credentials.
- Corrected the pod-test expectations to match the established API contract: the accepted pair TTL is 30 days, the second wake is rate limited, an answered request without an open request is a conflict, and a report is accepted asynchronously.
- `cargo fmt --all -- --check` passed locally. Clippy passed on Saket's Mac with the repository's Rust toolchain.
- The isolated pod integration suite passed on Saket's Mac against Postgres 18. It covered accounts, device flows, migrations, concurrent requests, multi-carbon behavior, waking, and the incomplete-data tests.
- The earlier GitHub pod run `51886502674` timed out before producing a failure log. The image harness also needs a fresh GitHub run because the remote Mac's Docker storage is full and its temporary volume is not visible to Colima. No application change was made for that machine-only condition.

- Added the manager-required readiness contract. `/healthz` and `/readyz` return 200 when healthy, while `/live` and `/ready` retain their legacy 204 responses. The pod call matrix now checks those exact statuses.
- Added a real open wake-request case from a second Silicon and a 200 answer by the device owner. The later empty-request 409 remains covered.
- The changed Rust targets compiled successfully on Saket's Mac with `cargo check --locked`.

- GitHub run `51897779895` cancelled at the 60-minute job limit without a failed-step log, repeating the earlier timeout. The pod workflow now uses BuildKit with a GitHub cache and a 75-minute limit instead of a background raw Docker build, so image completion is visible and bounded.

- The log for run `51904638806` showed `calls` passed, `restart` failed because `pair_expires_at` naturally advanced, and `upgrade` hung waiting for `dead 1` after the old 4.2.0 process ignored TERM. `deploy/pods/test.sh` now bounds each part to eight minutes and force-cleans after 30 seconds so a stuck part reports its own name.

- Run `51912839893` named the first real failure. Restart lost no data, but the comparison treated the naturally advancing `pair_expires_at` as data loss. The snapshot allowlist now ignores that timestamp like the other moving fields.

- Run `51916159657` showed the session row was still present, but its `command_count` had advanced from 2 to 32 during restart work. The snapshot allowlist now treats that counter as moving data, preserving the session identity and all durable content checks.

- Run `51919717959` confirmed the session row persisted while its lifecycle changed during the restart rounds. Session-only moving fields now include state, end metadata, command timestamps, command count, and takeover data.
- The same run confirmed the old 4.2.0 binary was the `dead 1` hang. Its server listens for Ctrl-C, so the harness now sends SIGINT only to that old copy and keeps SIGTERM for current images. Current-copy markers are cleared on every start.
- Saket's Mac was unreachable for the follow-up compile check. GitHub remains the build proof.
- Run `51922573705` proved the file survived restart with the same id, command, timestamp and size. Its only difference was `name`: the snapshot held the device name `Mac 45`, while the restarted API correctly returned `shot.png`. The server records the device-produced filename before returning the command result. The test's recursive device-name update had overwritten file metadata because files also carry `device_id`; it now skips objects with `file_id` and has a regression check. No shutdown or durability change was made.

- Run `51925605897` passed calls, both earlier SIGTERM restart rounds, upgrade, and practice. Its first remaining failure was the SIGKILL command round leaving one relay frame and no upload objects. A short command completed after the killed copy disappeared; the new copy used its old `waits` row and queued the answer to the dead copy. Answers now expire with the 25-second copy liveness window, while command and device frames keep their existing lifetimes. This preserves delivery to a live copy and removes an answer that cannot have a recipient.

- Run `51929118570` passed calls, both SIGTERM restart rounds, the SIGKILL command round, upgrade and practice. The next restart phase exposed 186 unfinished upload reservations before its one deliberate in-progress upload. Commands reserve four IDs, and successful results with no files left unused rows until expiry. The command handler now releases unreceived slots after a final result, following the protocol's upload-before-result order. The remote Mac was unavailable, so GitHub remains the build proof.
