# Allo, cut for this site

Allo (SIL OFL 1.1, `OFL.txt`) comes from Silicon Accounts' `web/assets/fonts/allo/AlloVariable.woff2` (493 KB). These two
files are cut from it with fontTools (`instantiateVariableFont`, then `subset`):

- `allo-latin-v1.woff2` (83 KB), loaded by `app/layout.tsx`. Latin and Latin Extended-A, punctuation and arrows; weights
  400 to 600; the optical size axis kept; roundness fixed at 20, the value `--font-roundness` has in Silicon UI. Features:
  kern, liga, calt, ccmp, tnum.
- `allo-og.ttf` (24 KB), read by `app/og.png/route.tsx`, because next/og needs TrueType. Printable ASCII and `· ' …` at
  weight 600 and optical size 32.

Letters outside those ranges fall back to the system's own face. Give a new cut a new file name.
