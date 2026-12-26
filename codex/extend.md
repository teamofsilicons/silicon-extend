Next: correct the pod-test expectations from the handover, then format, commit, push, and read the GitHub run.

# Extend pod work

- Took over from the Claude manager after `codex/extend-handover.md` appeared.
- HEAD at takeover is `65fd0c1`, branch `next/pods`, clean and already pushed.
- The server-side pairing protection remains in `state.rs`, `routes/mod.rs`, and `routes/device_app.rs`, with coverage in `tests/missing_data.rs`.
- The four open failures are test expectations for known 4.2.0 behavior: pairing TTL validation, wake-rate limiting, an answer with no open request, and queued report status.
- The interrupted-upload check from `65fd0c1` still needs its GitHub run.
