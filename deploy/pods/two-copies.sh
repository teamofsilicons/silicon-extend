#!/usr/bin/env bash
# The two copies test: the finished image, twice, with a read-only disk, on one Postgres and one S3.
#
#   deploy/pods/two-copies.sh [IMAGE]     builds the image when none is given
#
# TEST_BIN  the built `pod_test` example, for this machine's own Linux. Unset: it is built in a container.
# Everything it starts is called extend-pods-<number>-…, and is removed at the end, also after a failure.
set -euo pipefail
cd "$(dirname "$0")/../.."

run=extend-pods-$$
image=${1:-}
ctl=$(mktemp -d "${TMPDIR:-/tmp}/$run.XXXX")
chmod 777 "$ctl"

clean() {
  local code=$?
  if [ "$code" != 0 ]; then
    for c in 1 2; do
      echo "--- the last lines of copy $c"
      docker logs --tail 40 "$run-copy$c" 2>&1 || true
    done
  fi
  docker ps -aq --filter "name=^$run-" | xargs docker rm -f -v >/dev/null 2>&1 || true
  rm -rf "$ctl"
  exit "$code"
}
trap clean EXIT
trap 'exit 130' INT TERM

if [ -z "$image" ]; then
  image=extend-pods-test
  docker build -t "$image" .
fi
echo "image: $(docker image inspect -f '{{.Size}}' "$image" | awk '{printf "%.1f MB", $1 / 1000000}')"

# One network for all of them: the stand-ins answer on 127.0.0.1, the only place production allows without HTTPS.
docker run -d --name "$run-postgres" -e POSTGRES_USER=extend -e POSTGRES_PASSWORD=extend -e POSTGRES_DB=extend \
  "${POSTGRES_IMAGE:-postgres:18-alpine}" >/dev/null
net=(--network "container:$run-postgres")
docker run -d --name "$run-s3" "${net[@]}" -e COM_ADOBE_TESTING_S3MOCK_STORE_INITIAL_BUCKETS=extend-uploads \
  adobe/s3mock >/dev/null
for _ in $(seq 60); do
  docker exec "$run-postgres" pg_isready -q -h 127.0.0.1 -U extend && break
  sleep 0.5
done

settings=(
  -e EXTEND_DATABASE_URL=postgres://extend:extend@127.0.0.1:5432/extend
  -e EXTEND_APP_SECRET=sa_app_two_copies
  -e EXTEND_ACCOUNTS_WEBHOOK_SECRET=whsec_two_copies_0123456789
  -e EXTEND_DELEGATION_ENCRYPTION_KEY=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA
  -e EXTEND_POSTMARK_SERVER_TOKEN=unused
  -e EXTEND_TING_MODE=off
  -e SILICON_ACCOUNTS_BACKEND_URL=http://127.0.0.1:7000
  -e SILICON_BRIEFCASE_BACKEND_URL=http://127.0.0.1:7000
  -e SILICON_BRIEFCASE_URL=http://127.0.0.1:7000
  -e EXTEND_UPLOADS_BUCKET=extend-uploads -e EXTEND_S3_ENDPOINT=http://127.0.0.1:9090
  -e AWS_REGION=us-east-1 -e AWS_ACCESS_KEY_ID=test -e AWS_SECRET_ACCESS_KEY=test
)
# As a pod is run: nothing writable but a small /tmp, no rights, little memory.
box=(--read-only --tmpfs /tmp:size=16m --cap-drop ALL --security-opt no-new-privileges --memory 256m --cpus 1)

docker run --rm --name "$run-migrate" "${net[@]}" "${box[@]}" "${settings[@]}" "$image" migrate

copy() { # NUMBER: a new container every time, so nothing is kept
  docker rm -f -v "$run-copy$1" >/dev/null 2>&1 || true
  docker run -d --name "$run-copy$1" "${net[@]}" "${box[@]}" "${settings[@]}" -e "EXTEND_BIND=127.0.0.1:808$1" \
    "$image" serve >/dev/null
}

test_env=(-e COPY1=http://127.0.0.1:8081 -e COPY2=http://127.0.0.1:8082 -e STAND_INS=127.0.0.1:7000 -e CTL=/ctl
  -e EXTEND_DATABASE_URL=postgres://extend:extend@127.0.0.1:5432/extend)
if [ -n "${TEST_BIN:-}" ]; then
  docker run -d --name "$run-test" "${net[@]}" -v "$ctl:/ctl" -v "$(realpath "$TEST_BIN"):/pod_test:ro" \
    "${test_env[@]}" ubuntu:24.04 /pod_test >/dev/null
else
  docker build -q -t extend-pods-driver -f deploy/pods/test.Dockerfile . >/dev/null
  docker run -d --name "$run-test" "${net[@]}" -v "$ctl:/ctl" "${test_env[@]}" extend-pods-driver >/dev/null
fi
docker logs -f "$run-test" 2>&1 &

# The test asks for what only something outside the containers can do.
while [ "$(docker inspect -f '{{.State.Running}}' "$run-test")" = true ]; do
  if [ -f "$ctl/ask" ]; then
    read -r what number <"$ctl/ask"
    case "$what" in
      start) copy "$number" ;;
      term) docker kill -s TERM "$run-copy$number" >/dev/null ;;
      kill) docker kill -s KILL "$run-copy$number" >/dev/null ;;
      gone)
        code=$(docker wait "$run-copy$number")
        [ "$code" = 0 ] || { echo "copy $number ended with $code"; exit 1; }
        ;;
    esac
    rm -f "$ctl/ask"
  fi
  sleep 0.1
done
wait
code=$(docker inspect -f '{{.State.ExitCode}}' "$run-test")
[ "$code" = 0 ] || exit "$code"

# What a copy with nothing to do needs.
copy 1
sleep 20
docker stats --no-stream --format 'idle: {{.MemUsage}}, {{.CPUPerc}} CPU' "$run-copy1"
if docker logs "$run-copy1" 2>&1 | head -1 | grep -q '^{'; then echo "PASS logs are JSON"; else exit 1; fi
echo "two copies: all passed"
