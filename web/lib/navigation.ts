/**
 * Where the workspace's sections are, from lib/app.config.ts `nav`: which one an address belongs to, and which way a
 * page transition goes between two of them (forward down the sidebar, back up it, a fade inside one section).
 */
import { appConfig, type NavItem } from "./app.config";
import type { AccountKind } from "./format";

/** The sections an account sees: "Your Silicons" is a Carbon's page. */
export const navFor = (kind: AccountKind): NavItem[] => appConfig.nav.filter(item => kind === "carbon" || item.href !== "/silicons");

const indexOf = (pathname: string) => appConfig.nav.findIndex(item => pathname === item.href || pathname.startsWith(`${item.href}/`));

/** The section an address belongs to. */
export const navItemFor = (pathname: string): NavItem | undefined => appConfig.nav[indexOf(pathname)];

/** The view-transition type for moving between two addresses. */
export function navigationType(from: string, to: string): "nav-forward" | "nav-back" | "nav-fade" {
  const a = indexOf(from);
  const b = indexOf(to);
  if (a < 0 || b < 0 || a === b) return "nav-fade";
  return b > a ? "nav-forward" : "nav-back";
}
