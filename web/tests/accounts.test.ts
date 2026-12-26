/** Where Silicon Accounts' pages are: known for the default backend, asked of any other one. */
import assert from "node:assert/strict";
import { afterEach, beforeEach, test } from "node:test";
import { accountsPages, AccountsUnavailable, accountsSite, forgetAccountsPages } from "../lib/server/accounts";
import { serverEnv } from "../lib/server/env";
import { applyTestEnv, DISCOVERY, json, mockFetch } from "./env";

let restore: () => void = () => undefined;
beforeEach(() => applyTestEnv());
afterEach(() => restore());

test("the default backend is not asked: its website is known", async () => {
  applyTestEnv({ SILICON_ACCOUNTS_BACKEND_URL: undefined });
  const mock = mockFetch(() => json(500, {}));
  restore = mock.restore;
  assert.deepEqual(await accountsPages(serverEnv()), { authorize: "https://accounts.teamofsilicons.com/authorize", site: "https://accounts.teamofsilicons.com" });
  assert.equal(mock.calls.length, 0);
});

test("another backend is asked once, whoever asks and however many at a time", async () => {
  const mock = mockFetch(() => json(200, { ...DISCOVERY, authorization_endpoint: "https://accounts.example.org/sign/in" }));
  restore = mock.restore;
  const answers = await Promise.all([accountsPages(), accountsPages(), accountsSite()]);
  assert.deepEqual(answers[0], { authorize: "https://accounts.example.org/sign/in", site: "https://accounts.example.org" });
  assert.equal(answers[2], "https://accounts.example.org");
  await accountsPages();
  assert.deepEqual(mock.calls.map(call => call.url), ["http://127.0.0.1:9589/.well-known/openid-configuration"]);
});

test("a backend that cannot answer is not asked again at once, and never answers for another one", async () => {
  const mock = mockFetch(url => (url.startsWith("http://127.0.0.1:9589") ? json(503, {}) : json(200, DISCOVERY)));
  restore = mock.restore;
  await assert.rejects(accountsPages(), AccountsUnavailable);
  assert.equal(await accountsSite(), null);
  assert.equal(mock.calls.length, 1);
  applyTestEnv({ SILICON_ACCOUNTS_BACKEND_URL: "http://127.0.0.1:9600" });
  assert.equal(await accountsSite(), "http://localhost:9590");
  forgetAccountsPages();
});
