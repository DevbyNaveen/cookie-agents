# Quality

Tests in layers, a `check.sh` that proves the build, performance targets, logging, and error pages. The aim: the person can trust what they can't inspect.

## 1. Test layers

| Layer | Tool | Covers | How many |
|---|---|---|---|
| Unit | Vitest | Pure logic: prices, permissions, date maths, parsers, formatters, cursor encoding | Many, each under ~10 ms |
| API | Vitest + `app.request()` on a temp database | Every endpoint: happy path, 400 with field details, 401, other user 404, wrong role 403, 409 conflict, 429 where limited; reply parsed with the shared output schema | 4–8 per endpoint |
| Migration | Vitest | Empty → latest; `previous.db` fixture → latest; `PRAGMA foreign_key_check` empty | 2 |
| End to end | Playwright, Chromium, plus one phone-sized project | The 3–8 journeys that matter: sign up → first real result; sign in and out; password reset through the email outbox; checkout in test mode if there are payments; export; account deletion | 3–8 |
| Accessibility | `@axe-core/playwright` inside the E2E tests | Each main page and each open dialog: zero serious or critical problems | One per page |

Rules:
- Each test file makes its own database (a temp directory, or `:memory:`), runs the migrations, and builds data with factories. Tests don't depend on running in a certain order.
- No `sleep`. Playwright waits on its own. Use `await expect(locator).toBeVisible()`.
- Find elements by role and label (`getByRole("button", { name: "Save" })`, `getByLabel("Email")`). That also proves the page is accessible.
- Time is passed in (`now: () => number`), so expiry and scheduling can be tested without waiting.
- Email: the log adapter's outbox. A test reads the link from it and follows it.
- Every bug you fix gets a test that failed before the fix.
- Don't chase a coverage percentage. Do cover every rule and every endpoint's access paths.
- Before writing a Playwright test for a page you haven't seen, open it first. Read what is really on screen, then write the steps. Guessed selectors give tests that are flaky or pass for the wrong reason.

Access-matrix test shape:

```ts
describe("GET /api/projects/:id", () => {
  it("401 without a session", async () => expect((await get(`/api/projects/${p.id}`)).status).toBe(401));
  it("404 for another user", async () => expect((await get(`/api/projects/${p.id}`, bob)).status).toBe(404));
  it("200 for the owner", async () => {
    const r = await get(`/api/projects/${p.id}`, alice);
    expect(r.status).toBe(200);
    Project.parse(await r.json());
  });
});
```

Accessibility scan shape:

```ts
const { violations } = await new AxeBuilder({ page })
  .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]).analyze();
expect(violations.filter(v => v.impact === "serious" || v.impact === "critical")).toEqual([]);
```

Automated scans catch only part of the problems. Also go through each main journey with the keyboard alone.

## 2. `check.sh` template

```bash
#!/usr/bin/env bash
# Installs, checks, tests and builds without asking anything. Fails on the first problem.
set -euo pipefail
cd "$(dirname "$0")"
export CI=1 NODE_ENV=test

node -e 'const [a,b]=process.versions.node.split(".").map(Number); if (a<22||(a===22&&b<16)) { console.error("Node >= 22.16 needed"); process.exit(1) }'

npm ci --no-audit --no-fund
npx tsc --noEmit
npx eslint . --max-warnings=0
npx vitest run
npm run build
node scripts/size-check.mjs

TMP_DATA="$(mktemp -d)"
trap 'rm -r -- "$TMP_DATA"' EXIT
npx playwright install chromium >/dev/null
DATA_DIR="$TMP_DATA" npx playwright test

npm audit --omit=dev --audit-level=high
if git grep -nE '(sk|rk)_(live|test)_[0-9A-Za-z]{16,}|whsec_[0-9A-Za-z]{16,}|PRIVATE KEY' -- ':!*.md'; then
  echo "Possible secret in the repository"; exit 1
fi
if grep -rEl '(sk|rk)_(live|test)_|whsec_' dist/ 2>/dev/null; then
  echo "Possible secret in the build"; exit 1
fi
echo "check.sh: all passed"
```

- If `playwright install` needs system libraries the machine lacks, install them once with the package manager (a long job). Don't drop the E2E step.
- `scripts/size-check.mjs` reads `dist/web/assets/*.js`, gzips each file, and fails if the entry chunk plus the chunks it loads at once go over the budget (§3). It prints each size.
- tsconfig: `strict`, `noUncheckedIndexedAccess`, `noImplicitOverride`, `verbatimModuleSyntax`, `noFallthroughCasesInSwitch`.
- ESLint:
  - typescript-eslint with its type-checked recommended rules
  - `react-hooks`
  - `jsx-a11y`
  - `@typescript-eslint/no-floating-promises` as an error
  - `no-explicit-any` as an error in new code
- `package.json` scripts: `dev`, `build`, `start`, `test`, `seed`, `check` → `./check.sh`. README lists `build` and `start`.

## 3. Performance budgets

| What | Target |
|---|---|
| Largest Contentful Paint (p75, phone) | ≤ 2.5 s |
| Interaction to Next Paint | ≤ 200 ms |
| Cumulative Layout Shift | ≤ 0.1 |
| JS needed for the first route, gzipped | ≤ 170 KB |
| API p95 on normal endpoints | < 200 ms |
| Any single SQL query on a hot path | < 20 ms |

How to stay inside them:
- Split code by route: `React.lazy` for heavy pages (charts, editors, maps).
- Import icons one at a time (`import { Plus } from "lucide-react"` is fine; a barrel that pulls in the whole set is not). Load third-party widgets only when used.
- No N+1 queries. One query with a JOIN or `IN (…)` instead of a query per row. Use `Promise.all` for independent outside calls.
- Images: resized webp, `width` and `height` set (prevents layout shift), `loading="lazy"` below the fold, `fetchpriority="high"` on the main image.
- Fonts: self-hosted woff2, `font-display: swap`, preload the main one.
- React:
  - Compute values while rendering instead of copying them into state with effects.
  - Don't define components inside other components.
  - Use `startTransition` for heavy updates.
- Loading skeletons match the final layout, so nothing jumps.
- Measure: Lighthouse on the phone setting for public pages when it's available. Targets: ≥ 90 performance, 100 accessibility, 100 best practices, ≥ 90 SEO. If you couldn't measure, say so. Don't claim a score.

## 4. Accessibility (WCAG 2.2 AA)

- shadcn/Radix parts already handle roles and focus for dialogs, menus, popovers and tabs. Don't rebuild them by hand.
- Every input has a visible label. Errors are linked with `aria-describedby` and announced.
- `<button>` for actions, `<a href>` for navigation. One `<h1>` per page. Headings in order. `lang` set on `<html>`.
- Focus is visible everywhere. There's a "skip to content" link. On a route change, the page title updates and focus moves to the main heading.
- Contrast at least 4.5:1 for text and 3:1 for UI parts.
- Click targets at least 24×24 px.
- Focus is never hidden under a sticky header or a toast.
- Anything you can drag can also be done without dragging.
- Sign-in allows paste and password managers, with no puzzles.
- Don't make people type the same thing twice in one flow.
- Help sits in the same place on every page.
- Respect `prefers-reduced-motion`.

## 5. Logging and health

- JSON lines to stdout, with pino or a small wrapper. Fields: `time, level, msg, requestId, userId?, method, route, status, ms`.
- One access line per request. Errors include the stack. Redact secrets (security.md §9). Remove CR/LF from anything a user typed before logging it.
- Log these security events at `info` or `warn`:
  - sign-in, success and failure (without the password)
  - sign-up
  - password reset requested and done
  - email changed
  - role changed
  - access denied
  - rate limit hit
  - webhook signature failed
  - account deleted
  - export made
- Never log session ids, tokens, full card data or whole request bodies.
- `GET /api/health` → `{ ok: true, version: "<git short sha>", db: "ok" }`. It runs `SELECT 1`. Show the version in settings or the footer too, for support.
- Client errors: `window.onerror`, `unhandledrejection` and each React error boundary POST to `/api/client-errors`. That route is rate-limited and capped at 8 KB, and only logs. No third-party error tracker unless the person asks.
- Logs on the machine can be read, so personal data stays out of them as much as possible.

## 6. Error pages and states

- **Unknown client route:** a 404 page that says the page doesn't exist and links home, plus one useful next step. Unknown `/api/*`: JSON 404.
- **Crash in the UI:** an error boundary per route shows "Something went wrong", a "Try again" button that resets the boundary, a link home, and the requestId if there is one.
- **The front end can't load at all:** the server sends a small static `500.html` with the product name and "Try again in a minute" (no scripts needed).
- **Network failure:** keep what the user typed. Offer a retry. Long forms keep a draft in `localStorage` and restore it.
- **Changes:** the button is disabled with a spinner while the request is pending, which blocks double submits. On failure, undo the optimistic change and say what went wrong in plain words.
- **Server down:** a banner ("Can't reach the server, retrying…"), not a blank screen.
- **401 mid-session:** go to sign-in with `?next=` and return to the same place afterwards.
- See each of these at least once in the browser (break the network in Playwright with `page.route`, or stop the dev server) before saying they work.

## 7. Last pass before handing over

- [ ] `check.sh` green from a clean clone. Show the last lines of its output.
- [ ] Each journey done by hand in the browser on desktop and phone size: no console errors, no CSP errors.
- [ ] Every list seen loading, empty, with an error and full.
- [ ] Keyboard only, through each main journey.
- [ ] `/api/health` ok. Logs readable JSON with request ids.
- [ ] Live database counts show no test rows.
- [ ] A restore test was run.
- [ ] The person is told, in plain words: what works, what isn't set up (and which secret or step would turn it on), and what wasn't checked.
