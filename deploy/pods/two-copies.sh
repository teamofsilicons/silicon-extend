#!/usr/bin/env bash
# The two copies test: the finished image, twice, with a read-only disk, on one Postgres and one S3.
#
#   deploy/pods/two-copies.sh IMAGE
#
# TEST_BIN  the built `pod_test` example, for this machine's own Linux. Unset: it is built in a container.
# Everything it starts is called extend-pods-<number>-…, and is removed at the end, also after a failure.
set -euo pipefail
cd "$(dirname "$0")/../.."

run=extend-pods-$$
image=${1:?Which image? Usage: deploy/pods/two-copies.sh IMAGE}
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

echo "image: $(docker image inspect -f '{{.Size}}' "$image" | awk '{printf "%.1f MB", $1 / 1000000}')"

# Postgres takes connections as Amazon's does: with a certificate that has to be the right one.
mkdir "$ctl/tls"
certificate() { # NAME: a root certificate of its own, and one for the server from it
  openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=$1" -keyout "$ctl/tls/$1.key" -out "$ctl/tls/$1.pem" 2>/dev/null
}
certificate rds
certificate other
openssl req -newkey rsa:2048 -nodes -subj /CN=localhost -keyout "$ctl/tls/server.key" -out "$ctl/tls/server.csr" 2>/dev/null
openssl x509 -req -in "$ctl/tls/server.csr" -CA "$ctl/tls/rds.pem" -CAkey "$ctl/tls/rds.key" -CAcreateserial -days 2 \
  -extfile <(printf 'subjectAltName=DNS:localhost\nbasicConstraints=CA:FALSE\n') -out "$ctl/tls/server.pem" 2>/dev/null
chmod 644 "$ctl"/tls/*

# One network for all of them: the stand-ins answer on 127.0.0.1, the only place production allows without HTTPS.
docker run -d --name "$run-postgres" -e POSTGRES_USER=extend -e POSTGRES_PASSWORD=extend -e POSTGRES_DB=extend \
  -v "$ctl/tls:/tls:ro" --entrypoint sh "${POSTGRES_IMAGE:-postgres:18-alpine}" -c '
    install -o postgres -g postgres -m 600 /tls/server.key /etc/server.key
    install -o postgres -g postgres -m 644 /tls/server.pem /etc/server.pem
    exec docker-entrypoint.sh postgres -c ssl=on -c ssl_key_file=/etc/server.key -c ssl_cert_file=/etc/server.pem' >/dev/null
net=(--network "container:$run-postgres")
docker run -d --name "$run-s3" "${net[@]}" -e COM_ADOBE_TESTING_S3MOCK_STORE_INITIAL_BUCKETS=extend-uploads \
  adobe/s3mock >/dev/null
for _ in $(seq 120); do
  docker exec "$run-postgres" sh -c 'pg_isready -q -h 127.0.0.1 -U extend && nc -z 127.0.0.1 9090' && break
  sleep 0.5
done

settings=(
  -e "EXTEND_DATABASE_URL=postgres://extend:extend@localhost:5432/extend?sslmode=verify-full&sslrootcert=/certificates/rds.pem"
  -v "$ctl/tls/rds.pem:/certificates/rds.pem:ro"
  -e TRUSTED_PROXY_NETWORKS=10.0.0.0/8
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

if docker run --rm --name "$run-wrong" "${net[@]}" "${box[@]}" -v "$ctl/tls/other.pem:/other.pem:ro" "${settings[@]}" \
  -e "EXTEND_DATABASE_URL=postgres://extend:extend@localhost:5432/extend?sslmode=verify-full&sslrootcert=/other.pem" \
  "$image" migrate >"$ctl/wrong" 2>&1; then
  echo "it connected to a database with the wrong certificate"
  exit 1
fi
grep -qi certificate "$ctl/wrong" || { cat "$ctl/wrong"; exit 1; }
docker run --rm --name "$run-migrate" "${net[@]}" "${box[@]}" "${settings[@]}" "$image" migrate
echo "PASS 0: it connects to the database with verify-full and Amazon's way of naming the certificate, and refuses a wrong one"

copy() { # NUMBER [MORE SETTINGS]: a new container every time, so nothing is kept
  local number=$1
  shift
  docker rm -f -v "$run-copy$number" >/dev/null 2>&1 || true
  docker run -d --name "$run-copy$number" "${net[@]}" "${box[@]}" "${settings[@]}" "$@" \
    -e "EXTEND_BIND=127.0.0.1:808$number" "$image" serve >/dev/null
}
# What deploy/pod.yaml calls practice_stand_ins, in the form deploy/pods/README.md gives. Tings are on here, as the worst case.
practice=(-e EXTEND_APP_SECRET=sa_app_practice -e EXTEND_DELEGATION_ENCRYPTION_KEY=UFJBQ1RJQ0VQUkFDVElDRVBSQUNUSUNFUFJBQ1RJQ0U
  -e EXTEND_ACCOUNTS_WEBHOOK_SECRET=whsec_practice -e EXTEND_ACCOUNTS_WEBHOOK_PREVIOUS_SECRET=whsec_practice
  -e EXTEND_POSTMARK_SERVER_TOKEN=practice -e EXTEND_TING_MODE=ting -e SILICON_TING_BACKEND_URL=http://127.0.0.1:7000)

test_env=(-e COPY1=http://127.0.0.1:8081 -e COPY2=http://127.0.0.1:8082 -e STAND_INS=127.0.0.1:7000 -e CTL=/ctl
  -e EXTEND_DATABASE_URL=postgres://extend:extend@127.0.0.1:5432/extend)
if [ -n "${TEST_BIN:-}" ]; then
  docker run -d --name "$run-test" "${net[@]}" -v "$ctl:/ctl" -v "$(realpath "$TEST_BIN"):/pod_test:ro" \
    -v /etc/ssl/certs/ca-certificates.crt:/etc/ssl/certs/ca-certificates.crt:ro \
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
      practice) copy "$number" "${practice[@]}" ;;
      peak)
        peak=/sys/fs/cgroup/system.slice/docker-$(docker inspect -f '{{.Id}}' "$run-copy$number").scope/memory.peak
        if [ -r "$peak" ]; then echo "     copy $number used at most $(($(cat "$peak") / 1048576)) MiB of memory"; fi
        ;;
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
