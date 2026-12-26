/** The public pages' footer (server-rendered): whose site it is, and where else to go. */
import { AppGlyph } from "@/components/foundation/brand/app-mark";
import { appConfig } from "@/lib/app.config";
import { accountsOrigin, storeUrl } from "@/lib/server/site";
import styles from "./site.module.css";

export async function SiteFooter() {
  const links = [
    { href: appConfig.links.docs, label: "Docs" },
    { href: storeUrl(), label: "Silicon Apps" },
    { href: await accountsOrigin(), label: "Silicon Accounts" },
    { href: "/llms.txt", label: "llms.txt" },
  ];
  return (
    <footer className={styles.footer}>
      <p><AppGlyph size={16} />© {new Date().getFullYear()} Team of Silicons</p>
      <nav aria-label="Footer">
        <ul role="list">{links.map(link => <li key={link.href}><a href={link.href} rel="noopener">{link.label}</a></li>)}</ul>
      </nav>
    </footer>
  );
}
