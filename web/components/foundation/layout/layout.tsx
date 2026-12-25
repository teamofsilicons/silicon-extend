/**
 * Layout for every page, as Silicon Accounts lays its own out: a pinned title bar over a centred column of sections, each
 * a heading over one white box. A box holds rows (Rows + Row or LinkRow) or anything else (Box). Server-safe.
 */
import type { ReactNode } from "react";
import { ChevronRight } from "lucide-react";
import Link from "next/link";
import styles from "./layout.module.css";

export interface PageProps {
  title: ReactNode;
  /** The way back, on a page under a section. */
  parent?: { label: string; href: string };
  actions?: ReactNode;
  /** "wide" for grids of cards. */
  width?: "narrow" | "wide";
  children: ReactNode;
}

/**
 * A signed-in page: the shell gives the <main>, this the h1. The bar is Silicon UI's PageBar drawn in plain markup: its
 * breadcrumb brings a dropdown menu library (30 KB) to every page, for one link back.
 */
export function Page({ title, parent, actions, width, children }: PageProps) {
  return (
    <>
      <div className={styles.bar}>
        {parent ? <nav aria-label="Parent page"><Link href={parent.href} className={styles.parent}>{parent.label}</Link></nav> : null}
        <div className={styles.barRow}><h1 className={styles.pageTitle}>{title}</h1>{actions}</div>
      </div>
      <div className={styles.page} data-width={width}>{children}</div>
    </>
  );
}

export function Section({ title, description, actions, children }: { title: string; description?: ReactNode; actions?: ReactNode; children: ReactNode }) {
  return (
    <section className={styles.section}>
      <div className={styles.head}>
        <div className={styles.headText}>
          <h2 className={styles.title}>{title}</h2>
          {description ? <p className={styles.description}>{description}</p> : null}
        </div>
        {actions}
      </div>
      {children}
    </section>
  );
}

/** One padded white box. */
export function Box({ children }: { children: ReactNode }) {
  return <div className={`${styles.box} ${styles.padded}`}>{children}</div>;
}

/** One white box of divided rows. */
export function Rows({ children }: { children: ReactNode }) {
  return <ul role="list" className={styles.box}>{children}</ul>;
}

interface RowContent {
  /** A 28px picture or <Tile> at the start. */
  lead?: ReactNode;
  title: ReactNode;
  detail?: ReactNode;
  /** Longer words under both, such as a request's reason. */
  note?: ReactNode;
}

function RowText({ lead, title, detail, note }: RowContent) {
  return (
    <>
      {lead}
      <span className={styles.text}>
        <span className={styles.rowTitle}>{title}</span>
        {detail ? <span className={styles.detail}>{detail}</span> : null}
        {note ? <span className={styles.note}>{note}</span> : null}
      </span>
    </>
  );
}

/** A row with its actions at the end. */
export function Row({ children, ...content }: RowContent & { children?: ReactNode }) {
  return (
    <li className={styles.row}>
      <RowText {...content} />
      {children ? <div className={styles.end}>{children}</div> : null}
    </li>
  );
}

/** A row that is one link. */
export function LinkRow({ href, end, ...content }: RowContent & { href: string; end?: ReactNode }) {
  const inside = (
    <>
      <RowText {...content} />
      <span className={styles.end}>{end}<ChevronRight size={16} strokeWidth={2} className={styles.chevron} aria-hidden="true" /></span>
    </>
  );
  return (
    <li>
      {href.startsWith("/")
        ? <Link href={href} className={`${styles.row} ${styles.link}`}>{inside}</Link>
        : <a href={href} rel="noopener" className={`${styles.row} ${styles.link}`}>{inside}</a>}
    </li>
  );
}

/** A row's icon on its grey tile. */
export function Tile({ children }: { children: ReactNode }) {
  return <span className={styles.tile} aria-hidden="true">{children}</span>;
}
