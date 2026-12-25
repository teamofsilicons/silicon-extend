import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

test("every token the site's styles use exists", () => {
  const cssIn = (dir: string) => readdirSync(dir, { recursive: true }).map(String).filter(name => name.endsWith(".css")).map(name => readFileSync(path.join(dir, name), "utf8")).join("\n");
  const own = ["styles", "components", "app"].map(cssIn).join("\n");
  const defined = new Set([...(own + cssIn("node_modules/@teamofsilicons/silicon-ui")).matchAll(/(--[\w-]+)\s*:/g)].map(match => match[1]));
  defined.add("--font-allo"); // next/font, in app/layout.tsx
  const missing = [...own.matchAll(/var\((--[\w-]+)\)/g)].map(match => match[1]).filter(name => !defined.has(name));
  assert.deepEqual([...new Set(missing)], []);
});
