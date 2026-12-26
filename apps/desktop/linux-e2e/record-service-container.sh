#!/usr/bin/env bash
# Owned test container only. The installed package must supply both runtime and Node.
set -euo pipefail
dpkg -i /tmp/extend-package.deb >/tmp/package-install.log 2>&1
test -f /usr/lib/silicon-extend/engine/linux/x11_composite.py
# The app takes plain http from its own machine only: the host's service answers on 127.0.0.1 here.
port="${EXTEND_E2E_SERVICE##*:}"
python3 /harness/forward-service.py "$EXTEND_E2E_SERVICE" "${port%/}" &
exec runuser -u carbon -- env PATH=/tmp/out:/usr/bin:/bin \
  SILICON_HOME=/tmp/out/agent-home EXTEND_AGENT_CREDENTIAL_STORE=file \
  SILICON_EXTEND_BACKEND_URL="http://127.0.0.1:${port%/}" \
  bash /harness/record-service-desktop.sh
