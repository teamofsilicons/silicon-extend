#!/usr/bin/env bash
# One backend test against the finished image: with a read-only disk, on its own Postgres and S3.
#
#   deploy/pods/run.sh IMAGE TEST
#
# TEST is one of
#   calls        every call of the API, in four cases: as meant, signed out, as somebody else, with wrong input
#   restart      a copy is stopped, and killed, in the middle of work, with no other one there: nothing is lost
#   upgrade      a database made by 4.2.0 on Postgres 17: move, migrate, start, and the way back
#   practice     made-up secrets on a full database: nothing is deleted, refreshed, sent or mailed
#   two-copies   two copies at once
#
# TEST_BIN  the built `pod_test` example, for this machine's own Linux. Unset: it is built in a container.
# OLD_BIN   the 4.2.0 server, built the same way (for upgrade). Unset: its image is built from the repository's history.
# Everything it starts is called extend-pods-<number>-…, and is removed at the end, also after a failure.
set -euo pipefail
cd "$(dirname "$0")/../.."

run=extend-pods-$$
image=${1:?Which image? Usage: deploy/pods/run.sh IMAGE TEST}
test=${2:?Which test? calls, restart, upgrade, practice or two-copies}
echo "=== $test"
ctl=$(mktemp -d "${TMPDIR:-/tmp}/$run.XXXX")
chmod 777 "$ctl"

clean() {
  local code=$?
  if [ "$code" != 0 ]; then
    for c in 1 2; do
      docker inspect "$run-copy$c" >/dev/null 2>&1 || continue
      echo "--- the last lines of copy $c"
      docker logs --tail 60 "$run-copy$c" 2>&1 || true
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
# 4.2.0 can't be told another address for Postmark; this way it reaches nobody.
docker run -d --name "$run-postgres" --add-host api.postmarkapp.com:127.0.0.1 -e POSTGRES_USER=extend -e POSTGRES_PASSWORD=extend -e POSTGRES_DB=extend \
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
  -e EXTEND_POSTMARK_SERVER_TOKEN=pm_two_copies -e EXTEND_POSTMARK_URL=http://127.0.0.1:7000
  -e EXTEND_REPORT_RECIPIENTS=reports@example.org
  -e EXTEND_TING_MODE=off
  -e SILICON_ACCOUNTS_BACKEND_URL=http://127.0.0.1:7000
  -e SILICON_BRIEFCASE_BACKEND_URL=http://127.0.0.1:7000
  -e SILICON_BRIEFCASE_URL=http://127.0.0.1:7000
  -e SILICON_CONTACTS_BACKEND_URL=http://127.0.0.1:7000
  -e SILICON_ORGANIZATIONS_BACKEND_URL=http://127.0.0.1:7000
  -e EXTEND_UPLOADS_BUCKET=extend-uploads -e EXTEND_S3_ENDPOINT=http://127.0.0.1:9090
  -e AWS_REGION=us-east-1 -e AWS_ACCESS_KEY_ID=test -e AWS_SECRET_ACCESS_KEY=test
)
# As a pod is run: nothing writable but a small /tmp, no rights, little memory.
box=(--read-only --tmpfs /tmp:size=16m --cap-drop ALL --security-opt no-new-privileges --memory 256m --cpus 1)

# What 4.2.0 runs on: Postgres 17, with the database in it that the upgrade moves over and back.
old_postgres=postgres://extend:extend@127.0.0.1:5433/extend
if [ "$test" = upgrade ]; then
  docker run -d --name "$run-before" "${net[@]}" -e POSTGRES_USER=extend -e POSTGRES_PASSWORD=extend -e POSTGRES_DB=extend \
    "${OLD_POSTGRES_IMAGE:-postgres:17-alpine}" -c port=5433 >/dev/null
  timeout 60 sh -c "until docker exec $run-before pg_isready -q -h 127.0.0.1 -p 5433 -U extend; do sleep 0.5; done"
fi
# As deploy/pods/README.md says it: the newer pg_dump, as text, because the older one can't read a newer server or its archives.
move() { # over (17 to 18) or back (18 to 17)
  local from=5433 to=5432
  if [ "$1" = back ]; then from=5432 to=5433; fi
  docker exec -e PGPASSWORD=extend "$run-postgres" sh -ec "
    psql -q -h 127.0.0.1 -p $to -U extend -d postgres -c 'DROP DATABASE IF EXISTS extend WITH (FORCE)' -c 'CREATE DATABASE extend'
    pg_dump -h 127.0.0.1 -p $from -U extend --no-owner --no-privileges -d extend -f /tmp/extend.sql
    psql -q -v ON_ERROR_STOP=1 --single-transaction -h 127.0.0.1 -p $to -U extend -d extend -f /tmp/extend.sql >/dev/null
    rm /tmp/extend.sql"
}

gives_back() { # PORT TIME: the pairings get the time back since the old server stopped
  docker exec -i -e PGPASSWORD=extend "$run-postgres" psql -X -h 127.0.0.1 -p "$1" -U extend -d extend \
    -v "stopped=$2" -f - <deploy/pods/after-the-pause.sql
}

serves() { # NAME MORE…: the image in its box, until it ends by itself; what it said is in $ctl/said
  local name=$1
  shift
  timeout 60 docker run --rm --name "$run-$name" "${net[@]}" "${box[@]}" "${settings[@]}" "$@" >"$ctl/said" 2>&1
}
migrate() { serves migrate "$image" migrate || { cat "$ctl/said"; exit 1; }; }

if [ "$test" = calls ]; then
  if serves wrong -v "$ctl/tls/other.pem:/other.pem:ro" \
    -e "EXTEND_DATABASE_URL=postgres://extend:extend@localhost:5432/extend?sslmode=verify-full&sslrootcert=/other.pem" "$image" migrate; then
    echo "it connected to a database with the wrong certificate"
    exit 1
  fi
  grep -qi certificate "$ctl/said" || { cat "$ctl/said"; exit 1; }
  if serves early -e EXTEND_REPORT_RECIPIENTS= "$image" serve; then echo "it served a database that was not migrated"; exit 1; fi
  grep -q 'extend-service migrate' "$ctl/said" || { cat "$ctl/said"; exit 1; }
  echo "PASS on a database without migrate it doesn't start, and says why"
  [ "$(grep -c EXTEND_REPORT_RECIPIENTS "$ctl/said")" = 1 ] || { cat "$ctl/said"; exit 1; }
  echo "PASS without anybody to send bug reports to it says so once, and goes on"
  migrate
  echo "PASS migrate on an empty database, connected as Amazon's databases want it; a wrong certificate is refused"
elif [ "$test" != upgrade ]; then
  migrate
fi

# Every copy runs with the time to stop that the program has by itself. Only `restart` shortens it: it wants to see
# commands cut off, and would wait 330 s for that.
stop_limit=()
if [ "$test" = restart ]; then stop_limit=(-e EXTEND_STOP_LIMIT_S=20); fi
copy() { # NUMBER [MORE SETTINGS]: a new container every time, so nothing is kept
  local number=$1
  shift
  docker rm -f -v "$run-copy$number" >/dev/null 2>&1 || true
  rm -f "$ctl/old-$number"
  docker run -d --name "$run-copy$number" "${net[@]}" "${box[@]}" "${settings[@]}" "$@" \
    ${stop_limit[@]+"${stop_limit[@]}"} -e "EXTEND_BIND=127.0.0.1:808$number" "$image" serve >/dev/null
}
# The server that ran before, under the names its settings had. It brings its own tables.
old() {
  local number=$1
  docker rm -f -v "$run-copy$number" >/dev/null 2>&1 || true
  local program=("${OLD_IMAGE:-}")
  if [ -n "${OLD_BIN:-}" ]; then
    program=(-v "$(realpath "$OLD_BIN"):/old:ro" -v /etc/ssl/certs/ca-certificates.crt:/etc/ssl/certs/ca-certificates.crt:ro
      --entrypoint /old ubuntu:24.04)
  fi
  docker run -d --name "$run-copy$number" "${net[@]}" "${settings[@]}" -e "EXTEND_DATABASE_URL=$old_postgres" \
    -e EXTEND_ENVIRONMENT=production -e "EXTEND_BIND=127.0.0.1:808$number" -e EXTEND_LOG_FORMAT=json -e EXTEND_DATA_DIR=/tmp/data \
    -e EXTEND_PUBLIC_URL=https://backend.extend.teamofsilicons.com -e ACCOUNTS_URL=https://accounts.example.org -e ACCOUNTS_API_URL=http://127.0.0.1:7000 \
    -e EXTEND_BRIEFCASE_URL=http://127.0.0.1:7000 -e EXTEND_BRIEFCASE_WEB_URL=http://127.0.0.1:7000 \
    -e EXTEND_CONTACTS_URL=http://127.0.0.1:7000 -e EXTEND_ORGANIZATIONS_URL=http://127.0.0.1:7000 \
    "${program[@]}" serve >/dev/null
  # 4.2.0 listened for Ctrl-C, while the current pod handles SIGTERM.
  : >"$ctl/old-$number"
}
if [ "$test" = upgrade ] && [ -z "${OLD_BIN:-}" ]; then
  OLD_IMAGE=extend-pods-before
  old_commit=5a67f49486984acca1c2ee164cb028b9508bfdea
  # The shared workflows check out one commit only. The tag before-pods stays on the old server's commit.
  if ! git cat-file -e "$old_commit^{commit}" 2>/dev/null; then
    git fetch --no-tags --depth=1 origin refs/tags/before-pods
  fi
  git cat-file -e "$old_commit^{commit}"
  git archive "$old_commit" | docker build -q -t "$OLD_IMAGE" - >/dev/null
fi
# What deploy/pod.yaml calls practice_stand_ins, in the form deploy/pods/README.md gives. Tings are on here, as the worst case.
practice=(-e EXTEND_APP_SECRET=sa_app_practice -e EXTEND_DELEGATION_ENCRYPTION_KEY=UFJBQ1RJQ0VQUkFDVElDRVBSQUNUSUNFUFJBQ1RJQ0U
  -e EXTEND_ACCOUNTS_WEBHOOK_SECRET=whsec_practice -e EXTEND_ACCOUNTS_WEBHOOK_PREVIOUS_SECRET=whsec_practice
  -e EXTEND_POSTMARK_SERVER_TOKEN=practice -e EXTEND_TING_MODE=ting -e SILICON_TING_BACKEND_URL=http://127.0.0.1:7000)

second=8081
if [ "$test" = two-copies ]; then second=8082; fi
test_env=(-e "TEST=$test" -e COPY1=http://127.0.0.1:8081 -e "COPY2=http://127.0.0.1:$second" -e STAND_INS=127.0.0.1:7000 -e CTL=/ctl
  -e EXTEND_DATABASE_URL=postgres://extend:extend@127.0.0.1:5432/extend -e "OLD_DATABASE_URL=$old_postgres")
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
      old) old "$number" ;;
      migrate) migrate ;;
      move) move "$number" ;;
      pause)
        if gives_back 5433 "$number"; then echo "it changed the old server's own database"; exit 1; fi
        gives_back 5432 "$number"
        ;;
      dead) docker wait "$run-copy$number" >/dev/null ;;
      practice) copy "$number" "${practice[@]}" ;;
      idle) docker stats --no-stream --format '     a copy with nothing to do: {{.MemUsage}}, {{.CPUPerc}} CPU' "$run-copy$number" ;;
      peak)
        peak=/sys/fs/cgroup/system.slice/docker-$(docker inspect -f '{{.Id}}' "$run-copy$number").scope/memory.peak
        if [ -r "$peak" ]; then echo "     copy $number used at most $(($(cat "$peak") / 1048576)) MiB of memory"; fi
        ;;
      term)
        signal=TERM
        if [ -e "$ctl/old-$number" ]; then signal=INT; fi
        docker kill -s "$signal" "$run-copy$number" >/dev/null
        ;;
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

docker logs "$run-copy1" >"$ctl/said" 2>&1
if head -1 "$ctl/said" | grep -q '^{'; then echo "PASS logs are JSON"; else echo "the logs are not JSON"; exit 1; fi
echo "$test: all passed"
