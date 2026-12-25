/** The public pages' footer (server-rendered): whose site it is, and where else to go. */
import { AppGlyph } from "@/components/foundation/brand/app-mark";
import { appConfig } from "@/lib/app.config";
import styles from "./site.module.css";

const LINKS = [
  { href: "/docs", label: "Docs" },
  { href: appConfig.links.store, label: "Silicon Apps" },
  { href: "https://accounts.teamofsilicons.com", label: "Silicon Accounts" },
  { href: "/llms.txt", label: "llms.txt" },
];

export function SiteFooter() {
  return (
    <footer className={styles.footer}>
      <p><AppGlyph size={16} />© {new Date().getFullYear()} Team of Silicons</p>
      <nav aria-label="Footer">
        <ul role="list">{LINKS.map(link => <li key={link.href}><a href={link.href} rel="noopener">{link.label}</a></li>)}</ul>
      </nav>
    </footer>
  );
}
