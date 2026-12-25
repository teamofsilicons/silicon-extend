/**
 * The public pages' header (server-rendered), as on Silicon Accounts: the wordmark, a grey group of links in the middle,
 * and the account at the end. Under 52rem the links move into a menu (a native popover, no script).
 */
import { Menu } from "lucide-react";
import { ButtonLink } from "@teamofsilicons/silicon-ui/button-link";
import { BRAND_NAME, Wordmark } from "@/components/foundation/brand/app-mark";
import { appConfig } from "@/lib/app.config";
import styles from "./site.module.css";

const LINKS = [
  { href: "/#for-carbons", label: "For Carbons" },
  { href: "/#for-silicons", label: "For Silicons" },
  { href: "/docs", label: "Docs" },
];

export function SiteHeader({ path, signedIn }: { path: string; signedIn: boolean }) {
  const links = LINKS.map(link => <li key={link.href}><a href={link.href} aria-current={path === link.href ? "page" : undefined}>{link.label}</a></li>);
  return (
    <header className={styles.header}>
      <a className="skip-link" href="#main">Skip to content</a>
      <a href="/" className={styles.brand} aria-label={`${BRAND_NAME}, home`}><Wordmark /></a>
      <nav aria-label="Site" className={styles.links}><ul role="list">{links}</ul></nav>
      <div className={styles.account}>
        <ButtonLink href={signedIn ? appConfig.home : "/auth/sign-in"} size="sm">{signedIn ? `Open ${appConfig.name}` : "Sign in"}</ButtonLink>
        <button type="button" className={styles.menuButton} popoverTarget="site-menu" aria-label="Menu"><Menu size={18} strokeWidth={2} aria-hidden="true" /></button>
      </div>
      <nav id="site-menu" popover="auto" aria-label="Menu" className={styles.menu}><ul role="list">{links}</ul></nav>
    </header>
  );
}
