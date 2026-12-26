# Silicon Extend website

Next.js 16, React 19 and Silicon UI (`@teamofsilicons/silicon-ui`), in the look of Silicon Accounts (`DESIGN.md`). The product pages call the real Extend API through a same-origin server proxy. Silicon Accounts tokens stay in a sealed, HttpOnly cookie; the browser never receives an access or refresh token in JavaScript. Sign-in uses PKCE and state, token claims are checked against Accounts JWKS, and writes require a same-origin request.

## Run locally

Use Node 24 or later and pnpm 10.33.0. Copy `.env.example` to `.env.local`, set the app secret and a random session secret, and register `http://127.0.0.1:4220/auth/callback` on the local Accounts app `extend`. Start the real app backend on 4221 and the shared local Accounts stack first.

```sh
pnpm install --frozen-lockfile
pnpm dev
```

## Environment

`APP_ID=extend`, `APP_SECRET` and `SESSION_SECRET` (at least 32 random bytes) are read on the server at request time. Never put these secrets in a `NEXT_PUBLIC_` variable.

The addresses are read the same way, so one build serves any company. Their defaults are all in `lib/endpoints.ts`, and only `https` is accepted, except on localhost:

| Variable | What it is | Default |
| --- | --- | --- |
| `SILICON_EXTEND_BACKEND_URL` | Extend's backend, which this site's server calls | `https://backend.extend.teamofsilicons.com` |
| `SILICON_EXTEND_URL` | this site | `https://extend.teamofsilicons.com` |
| `SILICON_ACCOUNTS_BACKEND_URL` | the backend of Silicon Accounts; its sign-in page is read from its `/.well-known/openid-configuration` | `https://backend.accounts.teamofsilicons.com` |
| `SILICON_APPS_URL` | the Silicon Apps website, which the pages link to | `https://apps.teamofsilicons.com` |

A browser's sign-in belongs to the Accounts backend that issued it. After that address changes, everybody signs in again. The names `APP_API_URL`, `PUBLIC_URL`, `ACCOUNTS_URL` and `ACCOUNTS_API_URL` are no longer read: the server refuses to start when an address is set only under one of them.

`EXTRA_IMG_ORIGINS` extends trusted profile image origins; `EXTRA_ORIGINS` is only for another explicitly trusted website origin. Production uses HTTPS and Secure cookies.

## Verification

```sh
pnpm typecheck
pnpm lint
pnpm test
pnpm build
TEST_STACK_JSON=/private/path/test-stack.json pnpm test:e2e
```

Browser tests use the real Accounts hosted sign-in and app API, including the product mutations, refresh, logout, responsive layouts and axe WCAG 2.2 AA checks. `scripts/e2e_accounts.py` in the repository rehearses backend and CLI behavior. Extend browser product tests also need the `fake_device` native protocol example built under `target/mig`. Screenshots are written to ignored `screens/`; credentials and browser state stay under ignored test outputs. See `docs/migration/web-verification.md` for recorded results.

## Deployment

The Vercel project root is `web`, framework Next.js, build command `pnpm build`, install command `pnpm install --frozen-lockfile`; clear the old Vite output directory and all VITE_ settings. `vercel.json` records these choices. Configure the server environment in Vercel before promotion. The device download URLs and versions remain those of the existing device releases; native device applications do not change with this website.

Register the production `SILICON_EXTEND_URL/auth/callback` before switching traffic. Keep one website build and secret for a deployment; changing SESSION_SECRET signs browsers out. Sign-in redirects, refreshed sessions, actual product writes and sign-out must be checked on the deployed origin. Production release is coordinated by the migration cutover runbook; these local tests do not deploy it.

## Durable browser sessions

`lib/server/refresh-store.ts` and `refresh-state.ts` hold the current session and a random refresh operation key before
calling Accounts. A compare-and-set update prevents late responses from overwriting newer tokens or a saved sign-out.
Existing sealed cookies are adopted atomically. Cookies remain HttpOnly and encrypted; server state is encrypted with
`SESSION_SECRET`, with a separate purpose for each record. Keep that secret stable across deployments.

Production requires either `REFRESH_STATE_TABLE` plus `REFRESH_STATE_REGION` (DynamoDB, consistent reads and conditional
writes), or `REFRESH_STATE_PATH` on a durable, private local volume shared by all web processes on one host. Vercel
requires DynamoDB; `REFRESH_STATE_ROLE_ARN` selects an app-specific Vercel OIDC role with GetItem/PutItem permissions.
EC2 can use its instance role. Never share a development store with production. Development defaults to
`.dev/refresh-state.sqlite`; its parent directory and database are private. Configure DynamoDB TTL on `expires`.

Storage failures, transport failures, 5xx and recovery conflicts preserve the session and return a retryable error.
Recovered absolute access-token expiry is respected, including zero remaining lifetime: the successor is saved before
rotating again. Only a definitive `invalid_grant` ends the sign-in. Sign-out is saved before the cookie is cleared.
Tests in `tests/refresh-recovery.test.ts` cover competing refreshes, process restart, lost replies, expired recovery,
stale cookies, storage failure and sign-out racing a refresh. All replicas must use this protocol before traffic is
switched; do not roll back to the old token-refresh code once these sessions are in use.
