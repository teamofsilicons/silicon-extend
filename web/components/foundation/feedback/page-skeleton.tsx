/** Loading, drawn where the real thing will be: boxed rows, or a whole page. Announced once as "Loading". */
import styles from "./page-skeleton.module.css";

export function RowsSkeleton({ rows = 3 }: { rows?: number }) {
  return (
    <div className={styles.rows} role="status" aria-label="Loading">
      {Array.from({ length: rows }, (_, index) => (
        <div key={index} className={styles.row} aria-hidden="true">
          <span className={styles.lead} />
          <span className={styles.lines}><span /><span /></span>
        </div>
      ))}
    </div>
  );
}

export function PageSkeleton() {
  return (
    <>
      <div className={styles.bar}><span className={styles.title} /></div>
      <div className={styles.page}><RowsSkeleton rows={5} /></div>
    </>
  );
}
