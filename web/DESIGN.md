# The Silicon Extend website's design

Extend looks like Silicon Accounts: the same components, colours, type, shapes and signed-in frame. All of that comes
from one package, [`@teamofsilicons/silicon-ui`](https://www.npmjs.com/package/@teamofsilicons/silicon-ui). This page
says what the site adds and the rules for new screens.

## Where things come from

| What | Where |
| --- | --- |
| Colours, type roles, spacing, radii, motion | Silicon UI's tokens (`@teamofsilicons/silicon-ui/styles.css`) |
| What Accounts changes on top, page measures, the device washes | `styles/tokens.css` |
| Page defaults, focus, the skip link | `styles/base.css` |
| The face: Allo, cut to what the site uses | `assets/fonts/allo/` (its README has the recipe) |
| Page, Section, Box, Rows, Row, LinkRow, Tile | `components/foundation/layout/` |
| The signed-in frame: sidebar, account menu, ⌘K, phone menu | `components/foundation/shell/` |

## Rules

- **Tokens only.** Never write a colour, size or duration a token already names. The site is light only.
- **One face, two weights.** Allo 400 and 500 through the type roles (`--h1`, `--h2`, `--small`), one `h1` per page.
- **Ink acts, blue marks.** The one main action of a page is the filled ink button; blue is for links, the current thing
  and the coloured words of the landing story. Red is only for what removes or fails.
- **Colour lives in the device washes**: one gradient per kind of device (`--wash-computer|phone|tablet|tv`).
- **Boxes are borders, not shadows.** Only floating layers (menus, dialogs, toasts) cast one. Never a box in a box: use
  `Rows` inside a `Box`.
- **Shapes** use the radius tokens. Browsers with `corner-shape` draw them as squircles by themselves; there is no script.
- **Destructive actions** are held, never clicked (`Hold`). They never sit as a page's main button.
- **After an action** say what happened in a toast; keep errors where they happened (`ErrorAlert`) with a way to go on.
- **Motion** comes from Silicon UI and stops under reduced motion. The landing page's scroll colour is CSS only.
- **Everyone can use it**: WCAG 2.2 AA, a visible keyboard position on every control, nothing told by colour alone,
  names that match the visible words. `e2e/a11y.spec.ts` checks it.
- **Words**: Carbons and Silicons, sentence case, short and exact. Buttons say what happens.

## Speed

- Public pages (landing, docs, downloads, sign-in, errors) load no motion library and no query client: use `ButtonLink`,
  never `Button`, there.
- Before using another Silicon UI component on every signed-in page, look at what it imports. `PageBar` and `Breadcrumb`
  bring a dropdown menu library of about 30 KB, so `Page` draws its own bar.
- A list keeps its rows while it refreshes; loading states hold the final layout's shape so nothing jumps.

## Checklist for a new screen

- [ ] An empty state, a loading state, an error state.
- [ ] Keyboard all the way, visible focus, reduced motion.
- [ ] 1440 and 390 wide, with nothing scrolling sideways.
- [ ] `pnpm typecheck && pnpm lint && pnpm test && pnpm build`.
