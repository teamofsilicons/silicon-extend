/**
 * A code block on the public pages: Silicon UI's look, highlighted on the server (lib/highlight.ts), so the page ships
 * plain spans. The copy button is wired by the one script island (components/site/enhancer.tsx) through its data
 * attributes; without script it stays hidden and the command is plain, selectable text.
 */
import { Check, Copy } from "lucide-react";
import { highlight, languageLabel } from "@/lib/highlight";
import styles from "./code-block.module.css";

export function CodeBlock({ code, lang = "sh", title }: { code: string; lang?: string; title?: string }) {
  const name = title ?? `${languageLabel(lang)} code`;
  const label = `Copy ${name}`;
  return (
    <figure className={styles.block} data-docs-code="">
      <figcaption className={styles.header}>
        {title ?? languageLabel(lang)}
        <button type="button" className={styles.copy} data-copy="" data-js-only="" data-state="idle" aria-label={label} data-label={label}>
          <Copy size={16} strokeWidth={1.75} data-icon="idle" aria-hidden="true" />
          <Check size={16} strokeWidth={1.75} data-icon="copied" aria-hidden="true" />
        </button>
      </figcaption>
      <pre className={styles.pre} tabIndex={0} aria-label={name}>
        <code>{highlight(code, lang).map((token, index) => (token.k ? <span key={index} className={styles[token.k]}>{token.v}</span> : token.v))}</code>
      </pre>
    </figure>
  );
}
