/** The boot check: every setting read at once, one exact sentence per problem, never a secret's value. */
import assert from "node:assert/strict";
import { test } from "node:test";
import { allowedOrigins, callbackUrl, EnvError, readEnv, secureCookies } from "../lib/server/env";
import { TEST_ENV } from "./env";

const read = (overrides: Record<string, string | undefined>) => {
  const source: Record<string, string | undefined> = { ...TEST_ENV, ...overrides };
  for (const [key, value] of Object.entries(overrides)) if (value === undefined) delete source[key];
  return readEnv(source);
};

const problemsOf = (overrides: Record<string, string | undefined>): string[] => {
  try {
    read(overrides);
  } catch (error) {
    assert.ok(error instanceof EnvError, `expected an EnvError, got ${error}`);
    return error.problems;
  }
  assert.fail("expected the environment to be refused");
};

test("a complete environment is read and normalised", () => {
  const env = read({ SILICON_ACCOUNTS_BACKEND_URL: "http://localhost:9589/", SILICON_EXTEND_BACKEND_URL: "http://127.0.0.1:4261/base/", SILICON_APPS_URL: "https://apps.example.org/" });
  assert.equal(env.appId, "webkit");
  assert.equal(env.accountsBackendUrl, "http://localhost:9589");
  assert.equal(env.extendBackendUrl, "http://127.0.0.1:4261/base");
  assert.equal(env.appsUrl, "https://apps.example.org");
  assert.equal(env.publicUrl, "http://127.0.0.1:4260");
  assert.equal(callbackUrl(env), "http://127.0.0.1:4260/auth/callback");
  assert.equal(secureCookies(env), false);
});

test("APP_ID defaults to lib/app.config.ts, and every address to lib/endpoints.ts", () => {
  const env = read({ APP_ID: undefined, SILICON_ACCOUNTS_BACKEND_URL: undefined, SILICON_EXTEND_BACKEND_URL: undefined, SILICON_EXTEND_URL: undefined });
  assert.equal(env.appId, "extend");
  assert.equal(env.accountsBackendUrl, "https://backend.accounts.teamofsilicons.com");
  assert.equal(env.extendBackendUrl, "https://backend.extend.teamofsilicons.com");
  assert.equal(env.publicUrl, "https://extend.teamofsilicons.com");
  assert.equal(env.appsUrl, "https://apps.teamofsilicons.com");
  assert.equal(callbackUrl(env), "https://extend.teamofsilicons.com/auth/callback");
});

test("every missing setting is named at once, with what to set", () => {
  const problems = problemsOf({ APP_SECRET: undefined, SESSION_SECRET: undefined });
  assert.equal(problems.length, 2);
  assert.match(problems[0]!, /^APP_SECRET is not set\. It is the app secret of "webkit" \(sa_app_…\)/);
  assert.match(problems[1]!, /^SESSION_SECRET is not set\. .*openssl rand -base64 48$/);
  const error = (() => { try { read({ APP_SECRET: undefined }); } catch (failure) { return failure as EnvError; } })()!;
  assert.match(error.message, /^Extend cannot start: one setting is missing or wrong\.\n {2}- APP_SECRET is not set\./);
});

test("an address set only under its old name stops the server and says the new one", () => {
  const none = { SILICON_ACCOUNTS_BACKEND_URL: undefined, SILICON_EXTEND_BACKEND_URL: undefined, SILICON_EXTEND_URL: undefined };
  assert.deepEqual(problemsOf({ ...none, ACCOUNTS_URL: "https://accounts.example.org", ACCOUNTS_API_URL: "https://accounts.example.org", APP_API_URL: "https://api.example.org", PUBLIC_URL: "https://extend.example.org" }), [
    "APP_API_URL is now SILICON_EXTEND_BACKEND_URL. Set SILICON_EXTEND_BACKEND_URL to the address of Extend's backend, and remove APP_API_URL.",
    "ACCOUNTS_API_URL is now SILICON_ACCOUNTS_BACKEND_URL. Set SILICON_ACCOUNTS_BACKEND_URL to the address of the Silicon Accounts backend, and remove ACCOUNTS_API_URL.",
    "PUBLIC_URL is now SILICON_EXTEND_URL. Set SILICON_EXTEND_URL to this site's own origin, and remove PUBLIC_URL.",
  ]);
  assert.equal(problemsOf({ ...none, ACCOUNTS_URL: "https://accounts.example.org" }).length, 1);
  assert.equal(read({ ACCOUNTS_URL: "https://accounts.example.org" }).accountsBackendUrl, "http://127.0.0.1:9589", "the new name decides");
});

test("malformed values are refused with the reason, and secrets are never echoed", () => {
  const secret = "not-a-secret-value-123";
  const problems = problemsOf({ APP_SECRET: secret, SESSION_SECRET: "too short", APP_ID: "Web Kit!" });
  assert.ok(problems.some(problem => problem.startsWith('APP_ID is "Web Kit!"; an app_id is 2 to 40 characters')));
  assert.ok(problems.includes('APP_SECRET does not look like a Silicon Accounts app secret: those start with "sa_app_". Copy the secret of "Web Kit!" exactly.'));
  assert.ok(problems.includes("SESSION_SECRET is 9 bytes; it must be at least 32. Generate one with: openssl rand -base64 48"));
  assert.ok(!problems.join(" ").includes(secret), "the secret's value never appears");
  assert.ok(!problems.join(" ").includes("too short"), "the session secret's value never appears");
});

test("addresses must be origins where an origin is meant", () => {
  assert.deepEqual(problemsOf({ SILICON_ACCOUNTS_BACKEND_URL: "backend.accounts.example.org" }), ['SILICON_ACCOUNTS_BACKEND_URL is "backend.accounts.example.org", which is not a URL. Set it to something like https://backend.accounts.teamofsilicons.com.']);
  assert.deepEqual(problemsOf({ SILICON_EXTEND_URL: "https://example.test/app" }), ['SILICON_EXTEND_URL is "https://example.test/app"; it must be an origin alone (scheme://host[:port]) without the path "/app", like https://extend.teamofsilicons.com.']);
  assert.deepEqual(problemsOf({ SILICON_ACCOUNTS_BACKEND_URL: "ftp://accounts.example" }), ['SILICON_ACCOUNTS_BACKEND_URL is "ftp://accounts.example"; it must start with https:// (or http:// for a local stack), like https://backend.accounts.teamofsilicons.com.']);
  assert.deepEqual(problemsOf({ SILICON_EXTEND_BACKEND_URL: "https://user:pw@api.example" }), ['SILICON_EXTEND_BACKEND_URL is "https://user:pw@api.example"; it must not carry credentials, a query or a #fragment. Set it to something like https://backend.extend.teamofsilicons.com.']);
  assert.deepEqual(problemsOf({ EXTRA_IMG_ORIGINS: "http://127.0.0.1:9594, nope" }), ['EXTRA_IMG_ORIGINS has "nope", which is not an origin; each entry must look like https://example.com.']);
});

test("every address needs https outside loopback, in development too", () => {
  for (const NODE_ENV of ["production", "development"]) for (const name of ["SILICON_EXTEND_URL", "SILICON_EXTEND_BACKEND_URL", "SILICON_ACCOUNTS_BACKEND_URL", "SILICON_APPS_URL"]) {
    assert.deepEqual(problemsOf({ NODE_ENV, [name]: "http://remind.example" }), [`${name} is "http://remind.example"; it must use https:// (plain http is only for localhost, 127.0.0.1 and [::1]).`]);
  }
  const env = read({ NODE_ENV: "production", SILICON_EXTEND_URL: "https://remind.teamofsilicons.com" });
  assert.equal(secureCookies(env), true);
  assert.equal(env.production, true);
  // A local production run (next start on a loopback address) is fine.
  assert.equal(read({ NODE_ENV: "production" }).publicUrl, "http://127.0.0.1:4260");
});

test("the same-origin guard accepts this site, EXTRA_ORIGINS and, in development, its loopback twin", () => {
  const dev = allowedOrigins(read({ EXTRA_ORIGINS: "https://webkit.example" }));
  assert.ok(dev.has("http://127.0.0.1:4260"));
  assert.ok(dev.has("http://localhost:4260"));
  assert.ok(dev.has("https://webkit.example"));
  assert.ok(!dev.has("http://localhost:4261"));
  const production = allowedOrigins(read({ NODE_ENV: "production", SILICON_EXTEND_URL: "https://webkit.example" }));
  assert.deepEqual([...production], ["https://webkit.example"]);
});
