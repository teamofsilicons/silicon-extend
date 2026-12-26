# Extend on the shared host

Since 2026-12-25 the Extend service runs on `silicon-small-apps`, an ARM64 EC2 machine in `us-east-1` that it shares
with other products. It runs as one systemd service, not as the container in [`deploy/aws`](../aws/README.md).
Administration is through SSM.

These files are Extend's part of that machine, read from it on 2026-12-26. Nothing here installs them.

| File here | On the machine |
|---|---|
| `extend.service` | `/etc/systemd/system/extend.service` (the same bytes) |
| `Caddyfile` | Extend's site in `/etc/caddy/Caddyfile`, which also holds other products' sites |

Extend's backend is `backend.extend` and nothing else. On 2026-12-26 the machine still had a second site,
`api.extend`, for the same service. It is gone from the file here. When the version that uses only `backend.extend`
goes live, remove that site from `/etc/caddy/Caddyfile`, and rename the addresses in `/etc/extend/api.env` as
[`docs/deployment.md`](../../docs/deployment.md) says: the service refuses to start with the old names.

Also on the machine, and not in Git:

- `/opt/extend/extend-service`: the program, run as the system user `extend`. On 2026-12-26 it was version 4.2.0 with
  SHA-256 `c55a905ffddc3dcc588ac8fb95c4dd50c5186646ce31520e802b8399f33a3698`. It contains the service changes of
  `e982e84`, the last commit to change the service's code. The machine doesn't record the exact commit it was built from.
- `/etc/extend/api.env`: settings and secrets, readable by root only. Never commit it. `EXTEND_BIND` is `127.0.0.1:8103`.
- `/var/lib/extend/data`: the service's data directory.

There is no written release procedure for this machine yet. `deploy/aws/standalone.yaml` and `deploy/parallel/install.py`
target the previous one.
