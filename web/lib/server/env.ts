/**
 * The server's settings, read from the environment at request time (never baked into the build, so one build serves any
 * stack) and checked together: instrumentation.ts stops the server at boot when anything is missing or malformed, with
 * one exact line per problem, and a route that needs a setting answers the same words instead of guessing.
 *
 *   APP_ID             this app's Silicon Accounts app_id                   [default: appConfig.appId]
 *   APP_SECRET         the app secret (sa_app_…). Server only: the code exchange, refresh and revoke send it (HTTP Basic)
 *   SESSION_SECRET     at least 32 bytes of randomness; seals the session cookies (openssl rand -base64 48)
 *
 * The addresses, each with its default in lib/endpoints.ts (https, or http on localhost):
 *
 *   SILICON_EXTEND_BACKEND_URL     Extend's backend; /api/* and apiFetch() call it with Authorization: Bearer
 *   SILICON_EXTEND_URL             this site's origin; the redirect URI registered at Accounts is exactly
 *                                  {SILICON_EXTEND_URL}/auth/callback
 *   SILICON_ACCOUNTS_BACKEND_URL   the backend of Silicon Accounts, server to server; it says where its sign-in page is
 *                                  (lib/server/accounts.ts). A session belongs to the one that issued it
 *   SILICON_APPS_URL               the website of Silicon Apps, which the pages link to
 *
 *   EXTRA_IMG_ORIGINS  optional, comma separated: more origins the CSP lets images load from (a local mock Iris)
 *   EXTRA_ORIGINS      optional, comma separated: more origins allowed to send state-changing requests (CSRF guard)
 *
 * Framework-free (no Next imports), so the unit tests and the boot check use it directly.
 */
import { appConfig } from "../app.config";
import { ACCOUNTS_BACKEND, APPS_WEBSITE, EXTEND_BACKEND, EXTEND_WEBSITE } from "../endpoints";

export interface ServerEnv {
  appId: string;
  appSecret: string;
  /** The backend of Silicon Accounts (no trailing slash). */
  accountsBackendUrl: string;
  /** Extend's backend (no trailing slash; may carry a path prefix). */
  extendBackendUrl: string;
  /** The website of Silicon Apps (no trailing slash). */
  appsUrl: string;
  sessionSecret: string;
  /** This site's origin (no trailing slash). */
  publicUrl: string;
  extraImgOrigins: string[];
  extraOrigins: string[];
  production: boolean;
}

/** Thrown when the environment cannot run the kit; `problems` has one exact sentence per setting. */
export class EnvError extends Error {
  readonly problems: string[];
  constructor(problems: string[]) {
    super(
      `${appConfig.name} cannot start: ${problems.length === 1 ? "one setting is" : `${problems.length} settings are`} missing or wrong.\n` +
        problems.map(problem => `  - ${problem}`).join("\n") +
        "\nSee .env.example and README.md (Environment) for what each one is.",
    );
    this.name = "EnvError";
    this.problems = problems;
  }
}

export const APP_ID_PATTERN = /^[a-z0-9][a-z0-9_-]{1,39}$/;
const LOOPBACK = new Set(["localhost", "127.0.0.1", "[::1]"]);

/** An address may be https, or http on this machine: tokens and secrets never travel unencrypted. */
export function isSafeAddress(raw: string): boolean {
  try {
    const { protocol, hostname, username, password } = new URL(raw);
    return !username && !password && (protocol === "https:" || (protocol === "http:" && LOOPBACK.has(hostname)));
  } catch {
    return false;
  }
}

/** Names that are no longer read. Set alone, they stop the server: running on a default instead would be a surprise. */
const RENAMED = [
  ["APP_API_URL", "SILICON_EXTEND_BACKEND_URL", "the address of Extend's backend"],
  ["ACCOUNTS_API_URL", "SILICON_ACCOUNTS_BACKEND_URL", "the address of the Silicon Accounts backend"],
  ["ACCOUNTS_URL", "SILICON_ACCOUNTS_BACKEND_URL", "the address of the Silicon Accounts backend"],
  ["PUBLIC_URL", "SILICON_EXTEND_URL", "this site's own origin"],
] as const;

type Source = Record<string, string | undefined>;

function value(source: Source, name: string): string | undefined {
  const raw = source[name];
  if (raw === undefined) return undefined;
  const trimmed = raw.trim();
  return trimmed === "" ? undefined : trimmed;
}

/**
 * A URL setting: https (http only on loopback), no query or fragment. `origin` settings must be an origin alone (no
 * path). Returns the normalised value (no trailing slash) or pushes a problem.
 */
function url(name: string, raw: string, kind: "origin" | "base", problems: string[], example: string): string | null {
  let parsed: URL;
  try {
    parsed = new URL(raw);
  } catch {
    problems.push(`${name} is "${raw}", which is not a URL. Set it to something like ${example}.`);
    return null;
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    problems.push(`${name} is "${raw}"; it must start with https:// (or http:// for a local stack), like ${example}.`);
    return null;
  }
  if (parsed.username || parsed.password || parsed.search || parsed.hash) {
    problems.push(`${name} is "${raw}"; it must not carry credentials, a query or a #fragment. Set it to something like ${example}.`);
    return null;
  }
  if (kind === "origin" && parsed.pathname !== "/") {
    problems.push(`${name} is "${raw}"; it must be an origin alone (scheme://host[:port]) without the path "${parsed.pathname}", like ${example}.`);
    return null;
  }
  if (!isSafeAddress(raw)) {
    problems.push(`${name} is "${raw}"; it must use https:// (plain http is only for localhost, 127.0.0.1 and [::1]).`);
    return null;
  }
  return kind === "origin" ? parsed.origin : `${parsed.origin}${parsed.pathname}`.replace(/\/+$/, "");
}

function origins(name: string, raw: string | undefined, problems: string[]): string[] {
  if (!raw) return [];
  const out: string[] = [];
  for (const entry of raw.split(",").map(part => part.trim()).filter(Boolean)) {
    try {
      const parsed = new URL(entry);
      if ((parsed.protocol === "http:" || parsed.protocol === "https:") && parsed.pathname === "/" && !parsed.search && !parsed.hash) out.push(parsed.origin);
      else problems.push(`${name} has "${entry}"; each entry must be an origin (scheme://host[:port]), separated by commas.`);
    } catch {
      problems.push(`${name} has "${entry}", which is not an origin; each entry must look like https://example.com.`);
    }
  }
  return out;
}

/** Reads and checks every setting at once. Throws EnvError listing every problem (never a secret's value). */
export function readEnv(source: Source = process.env): ServerEnv {
  const problems: string[] = [];
  const production = source.NODE_ENV === "production";

  const appId = value(source, "APP_ID") ?? appConfig.appId;
  if (!APP_ID_PATTERN.test(appId)) {
    problems.push(`APP_ID is "${appId}"; an app_id is 2 to 40 characters of a-z, 0-9, "-" and "_" (the one Silicon Apps gave this app).`);
  }

  const appSecret = value(source, "APP_SECRET");
  if (!appSecret) {
    problems.push(`APP_SECRET is not set. It is the app secret of "${appId}" (sa_app_…), shown once when the app was created in Silicon Apps; set it on the server only.`);
  } else if (!appSecret.startsWith("sa_app_")) {
    problems.push(`APP_SECRET does not look like a Silicon Accounts app secret: those start with "sa_app_". Copy the secret of "${appId}" exactly.`);
  }

  for (const [old, now, what] of RENAMED) {
    if (value(source, old) && !value(source, now) && !problems.some(problem => problem.includes(` is now ${now}.`))) {
      problems.push(`${old} is now ${now}. Set ${now} to ${what}, and remove ${old}.`);
    }
  }
  const address = (name: string, kind: "origin" | "base", standard: string) => url(name, value(source, name) ?? standard, kind, problems, standard);
  const accountsBackendUrl = address("SILICON_ACCOUNTS_BACKEND_URL", "base", ACCOUNTS_BACKEND);
  const extendBackendUrl = address("SILICON_EXTEND_BACKEND_URL", "base", EXTEND_BACKEND);
  const publicUrl = address("SILICON_EXTEND_URL", "origin", EXTEND_WEBSITE);
  const appsUrl = address("SILICON_APPS_URL", "origin", APPS_WEBSITE);

  const sessionSecret = value(source, "SESSION_SECRET");
  if (!sessionSecret) {
    problems.push("SESSION_SECRET is not set. It seals the session cookies: at least 32 random bytes, for example the output of: openssl rand -base64 48");
  } else {
    const bytes = Buffer.byteLength(sessionSecret, "utf8");
    if (bytes < 32) problems.push(`SESSION_SECRET is ${bytes} bytes; it must be at least 32. Generate one with: openssl rand -base64 48`);
  }

  const extraImgOrigins = origins("EXTRA_IMG_ORIGINS", value(source, "EXTRA_IMG_ORIGINS"), problems);
  const extraOrigins = origins("EXTRA_ORIGINS", value(source, "EXTRA_ORIGINS"), problems);

  if (problems.length || !appSecret || !accountsBackendUrl || !extendBackendUrl || !appsUrl || !sessionSecret || !publicUrl) {
    throw new EnvError(problems.length ? problems : ["The environment could not be read."]);
  }
  return { appId, appSecret, accountsBackendUrl, extendBackendUrl, appsUrl, sessionSecret, publicUrl, extraImgOrigins, extraOrigins, production };
}

const KEYS = ["NODE_ENV", "APP_ID", "APP_SECRET", "SESSION_SECRET", "SILICON_ACCOUNTS_BACKEND_URL", "SILICON_EXTEND_BACKEND_URL", "SILICON_EXTEND_URL", "SILICON_APPS_URL", ...RENAMED.map(([old]) => old), "EXTRA_IMG_ORIGINS", "EXTRA_ORIGINS"];
let cached: { fingerprint: string; env: ServerEnv } | null = null;

/** The checked settings (cached until the environment changes). Throws EnvError like readEnv. */
export function serverEnv(): ServerEnv {
  const fingerprint = KEYS.map(key => process.env[key] ?? "").join("\u0000");
  if (cached?.fingerprint === fingerprint) return cached.env;
  const env = readEnv(process.env);
  cached = { fingerprint, env };
  return env;
}

/** The redirect URI registered for this app at Silicon Accounts: exactly {SILICON_EXTEND_URL}/auth/callback. */
export const callbackUrl = (env: ServerEnv = serverEnv()) => `${env.publicUrl}/auth/callback`;

/** Cookies are Secure and `__Host-` prefixed when this site is served over https. */
export const secureCookies = (env: ServerEnv = serverEnv()) => env.publicUrl.startsWith("https://");

/** HTTP Basic credentials of this app (the code exchange, refresh, revoke). */
export function basicAuth(env: ServerEnv = serverEnv()): string {
  return `Basic ${Buffer.from(`${env.appId}:${env.appSecret}`, "utf8").toString("base64")}`;
}

/** Origins allowed to send state-changing requests: this site, EXTRA_ORIGINS, and its loopback twin in development. */
export function allowedOrigins(env: ServerEnv = serverEnv()): Set<string> {
  const out = new Set<string>([env.publicUrl, ...env.extraOrigins]);
  if (!env.production) {
    const own = new URL(env.publicUrl);
    if (LOOPBACK.has(own.hostname)) for (const host of ["localhost", "127.0.0.1"]) out.add(`${own.protocol}//${host}${own.port ? `:${own.port}` : ""}`);
  }
  return out;
}
