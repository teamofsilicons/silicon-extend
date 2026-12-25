/**
 * The app's mark (lib/app-logo.ts) in ink, alone or beside the name, as Silicon Accounts draws its own. Plain SVG,
 * server-rendered, shared by the public pages and the signed-in shell.
 */
import { appConfig } from "@/lib/app.config";
import { LOGO_MARK } from "@/lib/app-logo";
import styles from "./app-mark.module.css";

export function AppGlyph({ size = 18 }: { size?: number }) {
  return <svg viewBox={LOGO_MARK.viewBox} width={size} height={size} aria-hidden="true" focusable="false" dangerouslySetInnerHTML={{ __html: LOGO_MARK.body }} />;
}

/** The wordmark's words ("Silicon Extend"): a link that shows the wordmark is named with them first (WCAG 2.5.3). */
export const BRAND_NAME = appConfig.brandPrefix ? `${appConfig.brandPrefix} ${appConfig.name}` : appConfig.name;

export function Wordmark() {
  return <span className={styles.wordmark}><AppGlyph /><span className={styles.name}>{BRAND_NAME}</span></span>;
}
