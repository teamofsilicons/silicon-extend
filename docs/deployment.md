# Deployment

How the pieces ship:

- the service, as pods in the cluster of Team of Silicons ([`deploy/pods/README.md`](../deploy/pods/README.md),
  [`deploy/pod.yaml`](../deploy/pod.yaml)): `.github/workflows/backend.yml` tests and stores the image on `staging`
  and releases it on `main`;
- the website, on Vercel;
- the `extend` CLI, through Silicon Apps, which installs it and keeps it up to date;
- the device apps, on the [releases page](https://github.com/teamofsilicons/silicon-extend/releases).

The production switch from Extend 3 to Extend 4 has its own runbook:
[docs/migration/cutover.md](migration/cutover.md). How releases were made before Extend 4 is in
[docs/history/deployment-1.x-3.x.md](history/deployment-1.x-3.x.md).

## Service (`backend.extend.teamofsilicons.com`)

- Image: `docker build -t silicon-extend .` (`/server serve`, port 8080, `/healthz` and `/readyz`;
  `deploy/pods/README.md`). It sets `EXTEND_ENVIRONMENT=production` and carries `LICENSE`, `THIRD_PARTY_NOTICES.md` and `THIRD_PARTY_LICENSES.txt` in `/usr/share/doc/silicon-extend/`. Run `/server migrate` before each release starts: `serve` changes no tables, and
  says so and stops when the database is older than it needs. Migrations only add things, so the version
  still running keeps working.
- **Run as many copies as you like** on one database (see [operations.md](operations.md) and
  `deploy/pods/README.md`). More than one needs `EXTEND_UPLOADS_BUCKET`. Whatever terminates HTTPS in
  front of them (a load balancer) needs a WebSocket idle
  timeout ≥ 300 s (the service pings an idle device every 240 s), and its address in `TRUSTED_PROXY_NETWORKS`.
- Stopping (`SIGTERM`) takes as long as the commands that still run, at most `EXTEND_STOP_LIMIT_S`
  (330 s); with none running, about 3 s. Give the process that long before killing it.
- PostgreSQL 17 or newer (CI runs 18). Extend's data is in the `extend` schema (and `extend_global`). Since
  4.0 there are no test environments; the `extend_test_<uuid>` schemas older versions made stay until
  a manual cleanup drops them.
- Files a device sends wait for seconds in the S3 bucket `EXTEND_UPLOADS_BUCKET` before they go to
  Briefcase; the process writes nothing to disk. (A single server may set `EXTEND_DATA_DIR` to a writable
  folder instead.) Give the bucket a rule that deletes objects and unfinished uploads after a day.

Required environment in production (`EXTEND_ENVIRONMENT=production` refuses the local stand-ins and
plain-http URLs; `crates/extend-service/.env.example` lists every variable):

| Variable | Value |
|---|---|
| `EXTEND_ENVIRONMENT` | `production`. Required everywhere: an unset value refuses to start rather than guess (`development` and `test` run with the local stand-ins). The Docker image sets it. |
| `EXTEND_DATABASE_URL` | PostgreSQL URL |
| `EXTEND_APP_ID`, `EXTEND_APP_SECRET` | Extend's app in Silicon Apps (`extend`) and its app secret, for introspection, lookups and proofs |
| `EXTEND_ACCOUNTS_WEBHOOK_SECRET` | The signing secret of Extend's webhook in Silicon Accounts (`POST /webhooks/accounts`; `EXTEND_ACCOUNTS_WEBHOOK_PREVIOUS_SECRET` during a rotation). Production refuses to start without it. |
| `EXTEND_DELEGATION_ENCRYPTION_KEY` | 32 random bytes, unpadded base64url: seals the Briefcase proof refresh tokens Extend keeps. Production refuses to start without it. |
| `EXTEND_POSTMARK_SERVER_TOKEN` | For `extend report` emails. Production refuses to start without it. |
| `EXTEND_CORS_ORIGINS` | Optional: origins allowed to call the API from a page directly (the website calls it from its own server) |
| `TRUSTED_PROXY_NETWORKS` | The proxy or load balancer addresses (comma-separated CIDRs) whose `X-Forwarded-For` Extend believes, so the per-address enrollment limit counts clients, not the proxy |

Addresses. Each has a default, so production sets none of them; another company's Extend sets its own:

| Variable | Default |
|---|---|
| `SILICON_EXTEND_BACKEND_URL` | `https://backend.extend.teamofsilicons.com`: this service, as everybody calls it. Outside production it must be set. |
| `SILICON_EXTEND_URL` | `https://extend.teamofsilicons.com`: the website, for links. This service serves no pages and never fetches one. |
| `SILICON_ACCOUNTS_BACKEND_URL` | `https://backend.accounts.teamofsilicons.com`: Silicon Accounts. Its tokens' `iss` is `https://accounts.teamofsilicons.com`, a name that never changes with the address. Another Accounts says its own at `/.well-known/openid-configuration`, which the service reads at start. |
| `SILICON_BRIEFCASE_BACKEND_URL`, `SILICON_BRIEFCASE_URL` | `https://backend.briefcase.teamofsilicons.com` for files, and `https://briefcase.teamofsilicons.com` for the links that open them |
| `SILICON_CONTACTS_BACKEND_URL`, `SILICON_ORGANIZATIONS_BACKEND_URL` | `https://backend.contacts.teamofsilicons.com`, `https://backend.organizations.teamofsilicons.com` |
| `SILICON_TING_BACKEND_URL` | None. Unset, notifications through Ting are off (requests and wake requests stay on the website, in the CLI and on the device). |

The names from before are no longer read, and the service doesn't start while an address is set only
under one of them: it says which, and the new name. Rename them before starting the new version:

| Before | Now |
|---|---|
| `EXTEND_PUBLIC_URL` | `SILICON_EXTEND_BACKEND_URL` |
| `EXTEND_WEBSITE_URL`, `EXTEND_DOCS_URL` | `SILICON_EXTEND_URL` (the docs are its `/docs`) |
| `ACCOUNTS_API_URL`, `ACCOUNTS_URL` | `SILICON_ACCOUNTS_BACKEND_URL` |
| `EXTEND_BRIEFCASE_URL`, `EXTEND_BRIEFCASE_WEB_URL` | `SILICON_BRIEFCASE_BACKEND_URL`, `SILICON_BRIEFCASE_URL` |
| `EXTEND_CONTACTS_URL`, `EXTEND_ORGANIZATIONS_URL`, `EXTEND_TING_URL` | `SILICON_CONTACTS_BACKEND_URL`, `SILICON_ORGANIZATIONS_BACKEND_URL`, `SILICON_TING_BACKEND_URL` |

Optional, for API versioning (TECHNICAL.md section 10): `EXTEND_DEPRECATED_API_VERSIONS` (a comma
list of majors to deprecate, applied at start; never the newest one this build serves),
`EXTEND_API_V{n}_CLIENT_CRATE` and `EXTEND_API_V{n}_CLI` (the compatible version ranges the matrix
reports; API v1 defaults to `>=1.0.0, <4.0.0` and API v2 to `>=4.0.0, <5.0.0`), and
`EXTEND_DEVICE_APP_MIN_VERSION` (default `1.0.0`).
`EXTEND_REPORT_RECIPIENTS` says who gets bug reports by email, as a comma list. It has no default: unset, the
service warns once at start, and reports are stored but not emailed. `EXTEND_MAX_PAIRS_PER_DEVICE` (default 8)
limits Carbons per device. Variables of 3.x (`EXTEND_IAM_*`, `EXTEND_HONEYCOMB_SERVICE_TOKEN`,
`EXTEND_LOCAL_MEMBERS`, the membership-sweep and owner-check settings, `EXTEND_TEST_LINK_WINDOW_S`) are
ignored, and the service logs each one it finds at start.

Extend is the app `extend` in Silicon Apps and Silicon Accounts (its app secret goes in
`EXTEND_APP_SECRET`). In Silicon Accounts it has:

- its sign-in setup: the website's callback (`https://extend.teamofsilicons.com/auth/callback`) and
  the CLI as a public client (device flow, and short-lived tokens from Silicons);
- the webhook `https://backend.extend.teamofsilicons.com/webhooks/accounts` with the events
  `account.id_changed`, `account.updated`, `account.deleted`, `membership.signed_out`,
  `membership.access_removed` and `silicon.custodian_changed`; its signing secret goes in
  `EXTEND_ACCOUNTS_WEBHOOK_SECRET`.

Briefcase accepts User verification proofs from `extend` for `briefcase.uploads.reserve`,
`briefcase.uploads.commit`, `briefcase.uploads.status`, `briefcase.uploads.cancel`,
`briefcase.files.read`, `briefcase.invitations.create` and `briefcase.entries.trash` (Briefcase's
allow-list). When Ting delivery is turned on (`SILICON_TING_BACKEND_URL`), Extend uses App
verification proofs for `types.manage` and `tings.send` and User verification proofs for
`subscriptions.register` at Ting. Nothing is set up by hand there: Extend registers its four types
(`extend.deviceRequested`, `extend.deviceWakeRequested`, `extend.deviceWoken`,
`extend.deviceWakeDeclined`) itself when it starts.

### Moving a 3.x deployment to Extend 4

The service migrates the data in place (schema 9, additive), and the old public ids are re-keyed
to Silicon Accounts uuids with `extend-service identity suggest` and `identity apply`. A 3.x
service can't run on schema 9, so snapshot the database first: rolling back is restoring it. Every
step, in order, with its checks and its rollback, is in [the cutover runbook](migration/cutover.md).

## Website (`extend.teamofsilicons.com`)

The Vercel project `silicon-extend-web` (root directory `web/`) serves the website at
`extend.teamofsilicons.com`. Extend 4's website is a Next.js server that signs Carbons in through
Silicon Accounts' hosted pages and calls the service with their access token from its own server:
the browser never holds a token, and the app secret and the session key are server-only Vercel
settings, never in the repository. Silicon Accounts must list
`https://extend.teamofsilicons.com/auth/callback` among Extend's redirect URIs. Its settings are
`APP_ID` (`extend`), `APP_SECRET` (Extend's app secret) and `SESSION_SECRET` (a new
`openssl rand -base64 48`). Its addresses have defaults and are read on the server when a page is
asked for, so one build works for any company: `SILICON_EXTEND_BACKEND_URL`, `SILICON_EXTEND_URL`
(this site), `SILICON_ACCOUNTS_BACKEND_URL` and `SILICON_APPS_URL`. The names from before,
`APP_API_URL`, `PUBLIC_URL`, `ACCOUNTS_URL` and `ACCOUNTS_API_URL`, stop the site with a message when
they are set alone: rename them in Vercel before the new version is deployed. `web/README.md` has how to run and check it. (The Next.js
site is built in the migration's web stages; until it lands, `web/` still holds Extend 3's Vite
site, which can't sign in to the 4.0 service.)

## CLI (Silicon Apps)

The `extend` CLI is the app `extend` in Silicon Apps. Silicons install it with
`silicon-apps install extend`; Silicon Apps' updater moves every installed copy to a new production
release within about a minute, so the CLI has no updater of its own and never asks anyone to update
by hand (`silicon-apps update extend` checks at once). A release is one `.tar.gz` per target, each
with an `apps.yaml` that lists only that target, the binary at `bin/extend` (`bin/extend.exe` on
Windows) and `licences/`; the version is the CLI crate's (`crates/extend-cli/Cargo.toml`).

**Build the archives.** Tag `cli-v<CLI version>` and push the tag (a tag `v<workspace version>`, for the
device apps, builds them too, at the version the CLI crate has then); `.github/workflows/release.yml` builds the
six targets (Linux on Ubuntu 24.04, so the binaries need glibc 2.39 at most), checks each binary on
the runner that built it, and packs the archives with `scripts/package-apps.sh`. Its artifact
`extend-silicon-apps-release` holds `extend-<version>-<target>.tar.gz`, a `.sha256` for each and
`SHA256SUMS`. It publishes nothing. To pack one by hand:

```sh
cargo build --release --locked -p silicon-extend-cli
scripts/package-apps.sh 4.1.0 macos-aarch64 target/release/extend   # dist/apps/extend-4.1.0-macos-aarch64.tar.gz
```

The script refuses a version other than the CLI crate's, a binary built for another system or
processor, a Linux binary that needs a newer glibc, and, where this machine can run the binary, one
that doesn't answer `extend --help`, `extend accounts --json` and `extend login status --json` the
way Silicon Apps requires in an empty home. `python3 -m unittest discover -s scripts -p 'test_*.py'`
tests it (the full pack only where `silicon-apps` 0.2 is installed:
`cargo install --locked silicon-apps-cli --version 0.2.0`).

**Upload and release**, from a Carbon session that is an author of `extend` (run at release time):

```sh
silicon-apps login --slt "$(silicon-accounts login --app silicon-apps -q)"
sha256sum --check SHA256SUMS                     # in the downloaded artifact
silicon-apps upload extend --target linux-x86_64 extend-4.1.0-linux-x86_64.tar.gz
silicon-apps upload extend --target linux-aarch64 extend-4.1.0-linux-aarch64.tar.gz
silicon-apps packages extend                     # both accepted: the three commands passed on their workers
silicon-apps release extend --version 4.1.0 --package <linux-x86_64 id> --package <linux-aarch64 id>
silicon-apps install 'extend>dev' --yes          # on a test machine: the development release works
silicon-apps promote extend <development release id> --version 4.1.0
```

Today Silicon Apps validates only Linux targets (the Silicon fleet runs `linux-x86_64` and
`linux-aarch64`); an upload for macOS or Windows is refused until its validation worker is live
(`silicon-apps capabilities` shows which are). Keep those four archives from the same run and
upload them, then cut a release that includes them, once their workers answer. A bad release is
withdrawn with `silicon-apps withdraw extend <release id> --reason "…"`; installed copies move off it
on their next check.

**Crates.** Publish `silicon-extend-protocol`, then `silicon-extend-client`, then
`silicon-extend-cli` (each depends on the one before), waiting for each to appear on crates.io:
`cargo publish --locked -p <crate>` from the release tag after
`cargo package --locked -p silicon-extend-protocol -p silicon-extend-client -p silicon-extend-cli`.
For a CLI-only patch, change only `crates/extend-cli/Cargo.toml` (and `Cargo.lock`), tag
`cli-v<version>`, publish only `silicon-extend-cli`, and create its GitHub release with
`--latest=false` so the releases page keeps showing the device apps' release as the latest. The website's
downloads name their release tags, so they don't move by themselves.

## Device apps

The device apps don't sign in to Silicon Accounts: they pair with a code and keep their own Extend
device credential. The device wire keeps its names (`/api/v1/device…`, `/api/v1/enrollments…` and the
WebSocket frames), and what 1.3 adds to it is optional, so installed apps keep working without an
update. Apps 1.2 that were installed fresh call `api.extend.teamofsilicons.com`: keep that name answering
while any are in use. The apps stay on GitHub Releases and the website's download pages, because Silicon
Apps distributes command-line apps.

**Versions.** The Mac, Linux and Windows apps take the workspace version in `Cargo.toml` (1.3.0; run
`cargo update --workspace --offline` after changing it, for `Cargo.lock`). Android has its own two numbers in
`apps/android/app/build.gradle.kts`: `versionName` 1.3.0 and `versionCode` 8, which must grow with every
release or Android refuses the update.

**What the tag does.** Pushing `v1.3.0` starts `.github/workflows/release.yml`, which refuses a tag that
isn't the workspace version. It publishes nothing: it creates no GitHub release and leaves only workflow
artifacts:

| Artifact | Files |
|---|---|
| `desktop-linux-x64` | `silicon-extend-1.3.0-linux-x64.tar.gz`, `silicon-extend_1.3.0_amd64.deb` |
| `desktop-linux-arm64` | `silicon-extend-1.3.0-linux-arm64.tar.gz`, `silicon-extend_1.3.0_arm64.deb` |
| `desktop-windows-x64` | `Silicon-Extend-1.3.0-windows-x64.zip` (not signed) |
| `desktop-windows-arm64` | `Silicon-Extend-1.3.0-windows-arm64.zip` (not signed) |
| `windows-native-verification-x64`, `-arm64` | Logs of the Windows checks: not for the release |
| `extend-silicon-apps-release`, and one per CLI target | The `extend` CLI built again at its own version: not for the release |

The CLI is built again because every `v` tag does it. If that CLI version is released already, don't upload
those archives to Silicon Apps. The workflow doesn't build the Mac app or the Android app, and makes no
checksum file for the device apps. To build only the Linux and Windows apps, for a rehearsal before the tag,
start the workflow by hand: `gh workflow run release.yml --ref <branch> -f desktop_only=true`.

**Release the device apps**, in this order:

1. Merge the version, the notices and the release notes (`docs/releases/device-1.3.0.md`), and wait for CI.
2. Run the rehearsal above on that commit.
3. Tag the commit `v1.3.0`, push the tag and wait for the Linux and Windows jobs. Download their four
   `desktop-*` artifacts.
4. On a Mac with Apple silicon, from the same commit, build the Mac app with the Developer ID and the
   notary profile ([`apps/desktop/README.md`](../apps/desktop/README.md)). Take only
   `Silicon-Extend-1.3.0-macos-arm64.zip`. `-unnotarized` and `-adhoc` zips are for testing.
5. From the same commit, build the Android app (`./gradlew :app:assembleRelease` in `apps/android`) with
   `EXTEND_ANDROID_SIGNING_PROPERTIES` set, check it with `apksigner verify --min-sdk-version 26 --print-certs -v`
   (v2 must be `true`, and the certificate the one of the release before, or no installed app can update),
   and rename `app-release.apk` to `Silicon-Extend-Android-1.3.0.apk`. This needs no Mac.
6. Install each app over the released one on a real device: it must stay paired.
7. Put the seven desktop files in one folder, run `sha256sum *.zip *.tar.gz *.deb > SHA256SUMS` there
   (`shasum -a 256` on a Mac), and create the GitHub release `v1.3.0` with the seven files and `SHA256SUMS`.
8. Create the GitHub release `android-v1.3.0` on the same commit, with `--latest=false`, the APK and a
   `SHA256SUMS` of its own. That tag starts no workflow.
9. Only then change the website: the versions, the two release addresses and the file names in
   `web/lib/product/downloads.ts`. The download pages link to exactly those names and to `SHA256SUMS` in each of the
   two releases, so an earlier change gives broken links. Release the website and open every link.

**Android signing.** The package is `com.teamofsilicons.extend`. A release APK is signed
only when `EXTEND_ANDROID_SIGNING_PROPERTIES` names a properties file with `storeFile`,
`storePassword`, `keyAlias` and `keyPassword` (a relative `storeFile` is resolved against
`apps/android/app`); otherwise it is left unsigned (`app-release-unsigned.apk`), never debug-signed.

**Mac signing.** `build-app.sh` gives the zip its plain name only after Apple accepted the notarization and
the ticket is stapled. Releases use the existing Developer ID Application identity of Apple Developer team
`LTBSK59BJ2`. Changing the signing identity can reset the Accessibility and Screen Recording grants Carbons
gave the app.

**Windows checks.** A tag runs both native fixtures (window and terminal) on x64 and ARM64. If the ARM64
runner's privacy setup screen blocks the window fixture, a run by hand with `windows_only`, `windows_arch=arm64`
and `windows_verification=terminal-only` leaves it out; the release notes must then say that the window
control of that package wasn't checked.

## Licences in what ships

Every artifact carries Team of Silicons' MIT licence and third-party code
([`THIRD_PARTY_NOTICES.md`](../THIRD_PARTY_NOTICES.md), which says where each artifact keeps them).
Every Silicon Apps archive of the CLI (in `licences/`), the service image and the Mac, Linux
and Windows packages ship `LICENSE`,
`THIRD_PARTY_NOTICES.md` and `THIRD_PARTY_LICENSES.txt` (every Rust crate's licence text, from
`cargo about`); the Mac and Linux packages also ship the device engine's licence (the MIT licence of
the project it is forked from, `vendor/extend-engine/LICENSE`) and Node.js's; the Android app shows
its notices (`apps/android/tools/notices/generate_notices.py` writes them). The Mac and Linux apps also
contain libwebp, whose licence is in `THIRD_PARTY_NOTICES.md`; that file lists the website's packages too.
