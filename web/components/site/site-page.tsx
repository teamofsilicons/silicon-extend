/** A public page of words: the header, one h1 over a readable column (with the docs' own links beside it), the footer. */
import type { ReactNode } from "react";
import { getSession } from "@/lib/server/rsc";
import { Enhancer } from "./enhancer";
import { SiteFooter } from "./site-footer";
import { SiteHeader } from "./site-header";
import styles from "./site-page.module.css";

const DOCS = [
  { href: "/docs", label: "Start here" },
  { href: "/docs/devices", label: "Devices" },
  { href: "/docs/how-it-works", label: "How it works" },
  { href: "/docs/cli", label: "CLI reference" },
  { href: "/docs/interfaces", label: "Interface API" },
];

export async function SitePage({ path, title, description, children }: { path: string; title: string; description?: string; children: ReactNode }) {
  const docs = path.startsWith("/docs");
  return (
    <>
      <SiteHeader path={docs ? "/docs" : path} signedIn={(await getSession()) !== null} />
      <main id="main" tabIndex={-1} className={styles.page} data-docs={docs ? "" : undefined}>
        {docs ? (
          <nav aria-label="Documentation" className={styles.nav}>
            <ul role="list">{DOCS.map(({ href, label }) => <li key={href}><a href={href} aria-current={href === path ? "page" : undefined}>{label}</a></li>)}</ul>
          </nav>
        ) : null}
        <article className={styles.article}>
          <h1>{title}</h1>
          {description ? <p className={styles.lede}>{description}</p> : null}
          {children}
        </article>
      </main>
      <SiteFooter />
      <Enhancer />
    </>
  );
}
