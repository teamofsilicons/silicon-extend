/**
 * Every teamofsilicons.com address this website uses, in one place. Each is only a default: the server reads the
 * environment first (lib/server/env.ts), so one build serves any company's own addresses.
 *
 *   {app}.teamofsilicons.com           pages a Carbon opens
 *   backend.{app}.teamofsilicons.com   the app's server, which this site's own server calls
 */

/** Extend's backend (SILICON_EXTEND_BACKEND_URL). */
export const EXTEND_BACKEND = "https://backend.extend.teamofsilicons.com";
/** This website (SILICON_EXTEND_URL). */
export const EXTEND_WEBSITE = "https://extend.teamofsilicons.com";
/** The backend of Silicon Accounts (SILICON_ACCOUNTS_BACKEND_URL). */
export const ACCOUNTS_BACKEND = "https://backend.accounts.teamofsilicons.com";
/**
 * The website of Silicon Accounts and the issuer its tokens name. Known without asking for ACCOUNTS_BACKEND only; any
 * other Accounts says what its own are (lib/server/accounts.ts).
 */
export const ACCOUNTS_WEBSITE = "https://accounts.teamofsilicons.com";
/** The website of Silicon Apps, the store (SILICON_APPS_URL). */
export const APPS_WEBSITE = "https://apps.teamofsilicons.com";
/** Where Accounts' profile photos may load from. Accounts picks the address, so both of Iris' are allowed. */
export const IRIS_IMAGES = ["https://iris.teamofsilicons.com", "https://backend.iris.teamofsilicons.com"];
