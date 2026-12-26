/**
 * Silicon Accounts' own pages: where a Carbon signs in and manages their account. This site is only told where the
 * Accounts backend is (SILICON_ACCOUNTS_BACKEND_URL); the rest is read from that backend's
 * /.well-known/openid-configuration, so somebody who runs their own Accounts sets one address. For the default backend
 * the answer is known and nothing is asked.
 */
import { ACCOUNTS_BACKEND, ACCOUNTS_WEBSITE } from "../endpoints";
import { isSafeAddress, serverEnv, type ServerEnv } from "./env";

export interface AccountsPages {
  /** The hosted sign-in (the authorization endpoint). */
  authorize: string;
  /** The origin of the Accounts website. */
  site: string;
}

/** Accounts did not say where its pages are. */
export class AccountsUnavailable extends Error {}

/** How long an answer is used, and how long a failure is, so an Accounts that is down does not slow every page. */
const KEEP_MS = 60 * 60_000;
const RETRY_MS = 10_000;

type Known = { backend: string; until: number; pages: AccountsPages | null; error?: AccountsUnavailable };
let known: Known | null = null;
let asking: { backend: string; answer: Promise<AccountsPages> } | null = null;

async function ask(backend: string): Promise<AccountsPages> {
  const address = `${backend}/.well-known/openid-configuration`;
  let endpoint: unknown;
  try {
    const response = await fetch(address, { headers: { Accept: "application/json" }, cache: "no-store", redirect: "error", signal: AbortSignal.timeout(5_000) });
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    endpoint = ((await response.json()) as { authorization_endpoint?: unknown }).authorization_endpoint;
  } catch (error) {
    throw new AccountsUnavailable(`Silicon Accounts could not be asked for its sign-in page at ${address}: ${error instanceof Error ? error.message : String(error)}.`);
  }
  if (typeof endpoint !== "string" || !isSafeAddress(endpoint)) {
    throw new AccountsUnavailable(`${address} names no authorization_endpoint this site can use: it must be an https:// address (http:// only for localhost).`);
  }
  return { authorize: endpoint, site: new URL(endpoint).origin };
}

/** Where Accounts' pages are. Throws AccountsUnavailable when a backend other than the default one cannot say. */
export async function accountsPages(env: ServerEnv = serverEnv()): Promise<AccountsPages> {
  const backend = env.accountsBackendUrl;
  if (backend === ACCOUNTS_BACKEND) return { authorize: `${ACCOUNTS_WEBSITE}/authorize`, site: ACCOUNTS_WEBSITE };
  const last = known?.backend === backend ? known : null;
  if (last && last.until > Date.now()) {
    if (last.pages) return last.pages;
    throw last.error!;
  }
  if (asking?.backend !== backend) asking = { backend, answer: ask(backend) };
  const mine = asking;
  try {
    const pages = await mine.answer;
    known = { backend, until: Date.now() + KEEP_MS, pages };
    return pages;
  } catch (error) {
    // The last answer stays good while Accounts has a moment.
    known = { backend, until: Date.now() + RETRY_MS, pages: last?.pages ?? null, error: error as AccountsUnavailable };
    if (last?.pages) return last.pages;
    throw error;
  } finally {
    if (asking === mine) asking = null;
  }
}

/** The Accounts website's origin, or null while it cannot be asked. */
export async function accountsSite(env: ServerEnv = serverEnv()): Promise<string | null> {
  try {
    return (await accountsPages(env)).site;
  } catch (error) {
    if (!(error instanceof AccountsUnavailable)) throw error;
    console.warn(error.message);
    return null;
  }
}

/** Unit tests only: forgets what Accounts answered. */
export function forgetAccountsPages(): void {
  known = null;
  asking = null;
}
