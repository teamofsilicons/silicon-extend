/**
 * This site's public addresses for metadata and the public files (robots.txt, the sitemap, llms.txt, the social image),
 * and the other sites its pages link to. They never throw: a server without its environment still answers its public
 * files (the boot check and proxy.ts report the missing settings).
 */
import { ACCOUNTS_WEBSITE, APPS_WEBSITE, EXTEND_BACKEND, EXTEND_WEBSITE } from "../endpoints";
import { appConfig } from "../app.config";
import { accountsSite } from "./accounts";
import { serverEnv, type ServerEnv } from "./env";

function settings(): ServerEnv | null {
  try {
    return serverEnv();
  } catch {
    return null;
  }
}

export const publicOrigin = (): string => settings()?.publicUrl ?? EXTEND_WEBSITE;

/** Extend's backend, for the pages that explain its API. */
export const backendOrigin = (): string => settings()?.extendBackendUrl ?? EXTEND_BACKEND;

/** The app's page in the Silicon Apps store. */
export const storeUrl = (): string => `${settings()?.appsUrl ?? APPS_WEBSITE}/apps/${appConfig.appId}`;

/** Silicon Accounts' website (where a Carbon manages their account). */
export async function accountsOrigin(): Promise<string> {
  const env = settings();
  return env ? (await accountsSite(env)) ?? env.accountsBackendUrl : ACCOUNTS_WEBSITE;
}
