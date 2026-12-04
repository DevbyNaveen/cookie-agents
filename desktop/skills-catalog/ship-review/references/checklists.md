# Ship review: detailed checklists

Every item is pass or fail. Write the proof next to it: what the screenshot showed, the command and its output, or file:line. A check you could not run is "not checked", never "pass". Mark each fail with a priority:
- **P0** must fix: broken feature, data loss, someone else's data visible, contrast fail, text cut off or overflowing, made-up claims, test data left behind.
- **P1** fix now: AI-look tells, missing states, weak phone layout, keyboard traps.
- **P2** fix if time: spacing rhythm, type polish, small copy.
- **P3** mention: nice to have.

Safety while testing: use a separate $DATA_DIR for test data, Stripe test mode for payments, the app's dev outbox (or log) for email. Never send a real message, take a real payment or delete the person's real data to prove a check; ask them first if a check would need it.

---

## A. Look (screenshots)

How: parallax_vault_page on every screen with device "desktop" (1280 wide) and device "phone" (390 wide). Add `dark: true` when there is a dark theme. Also take each screen in its empty state, its loading state (slow it down or catch it), and with a lot of data.

First impression
- [ ] 5-second test: the first screen says what it is, who it's for, and what to do. All above the fold on desktop.
- [ ] Specificity: cover the name and logo. Could an unrelated product use this screen unchanged? Fail if yes.
- [ ] Matches the Design brief in AGENTS.md: the colours, faces, radius, density and signature move are visible.
- [ ] Exactly one primary (filled) action per view; it is the most visible control.
- [ ] One memorable thing; only one thing is loud.
- [ ] Squint test: blurred, you can still see main → secondary → groups.

Tells (each fails unless the brief asked for it; full list in product-design references/tells.md)
- [ ] No gradient text, no single coloured or italic word in a headline.
- [ ] No small all-caps label or pill badge above headings.
- [ ] No purple/blue gradients, neon on black, cream + serif + rust, glow, halo or blob backgrounds.
- [ ] No grid of identical icon-in-a-square cards as page structure; no cards inside cards; no thick coloured left borders.
- [ ] No 01/02/03 unless it is a real sequence; no "A · B · C" meta lines; no arrow on every link.
- [ ] No fake logos, testimonials, ratings, user counts or stats.
- [ ] No emoji as icons; one icon set and stroke width.
- [ ] No buzzwords; buttons say verb + thing.
- [ ] Not everything centred.
- [ ] Not the stock shadcn look (grey primary, zinc greys, default radius and shadow).

Type
- [ ] Body ≥ 16px; nothing under 13px; inputs ≥ 16px.
- [ ] Prose lines ≤ 75 characters.
- [ ] Body line height 1.4–1.7; headings 1.05–1.25.
- [ ] Heading sizes clearly different (steps ≥ 1.2×); at most 2 families (+ mono for code).
- [ ] No one-word last line on headings; nothing clipped at 390.

Colour
- [ ] Contrast computed (not eyeballed): text ≥ 4.5:1, large text and UI edges ≥ 3:1, in both themes and in hover/selected/error states.
- [ ] No grey text on coloured backgrounds; text on photos has a scrim.
- [ ] Status shown with icon or words as well as colour.
- [ ] Dark theme (if any) is designed: raised surfaces lighter, body text not pure white, accent still ≥ 3:1.

Spacing and layout
- [ ] Values on the 4px scale; inside groups tighter than between groups.
- [ ] More space above headings than below.
- [ ] Columns end at similar depth; no empty half next to a short column.
- [ ] One depth language (borders or shadows) and a consistent radius scale.

Phone
- [ ] No sideways scroll at 390, and none at 320 (shrink the window or check `scrollWidth`); the page tool's "too wide" warning is absent.
- [ ] Side gutter ≥ 16px; tap targets ≥ 44×44 with space between.
- [ ] A real phone composition (title → main thing → controls), not a squeezed desktop.
- [ ] Main action reachable with a thumb; bottom bars clear the home indicator.
- [ ] Hero not taller than about 80% of the screen; the next part peeks in.

Details
- [ ] Selection colour, focus ring, scrollbar and caret use the palette.
- [ ] Tabular numbers in tables, prices and timers; curly quotes, real ellipsis and dashes.
- [ ] Images have set sizes (no jump), none broken, all with alt text.
- [ ] Motion: at most one designed moment; UI motion ≤ 400ms; nothing hidden until scroll.

---

## B. Behaviour

How: parallax_vault_page `steps` with an `expect` after every action, on desktop and phone. Use `fresh: true` to test as a new visitor.

Main flows
- [ ] Every feature the person asked for, end to end, after your last change.
- [ ] The first-run path: a new visitor reaches the first real result.
- [ ] Sign-up, sign-in, sign-out, password reset (if accounts exist); the reset link arrives in the dev outbox and works once.

Bad input (each should be refused kindly, next to the field, with typed text kept)
- [ ] Empty required fields.
- [ ] Wrong format: bad email, letters in a number field, a date in the past where not allowed, negative quantities.
- [ ] Too long: a 300-character name, a huge paste, a big file (the server refuses it with a clear message).
- [ ] Odd text: emoji, accents (Rīga, Müller), right-to-left text, `<script>` typed in a name (shown as text, never run).

Repeats and timing
- [ ] Double-click on save, book or pay creates one record.
- [ ] Reload in the middle of a flow: saved data stays, unsaved long forms are not lost silently.
- [ ] Back button goes back one step; filters, tabs, search and page number come back (they live in the URL).
- [ ] Two tabs editing the same thing: no crash; the last save wins or a clear message shows.

Access
- [ ] Signed out: owner-only pages redirect to sign-in; owner-only API calls return 401.
- [ ] Another user's item by ID returns "not found" (404), not their data.
- [ ] Wrong password several times gets slowed down.

Failure
- [ ] Stop the server or block the API: the app shows a friendly message with retry, not a blank screen.
- [ ] A forced server error shows no stack trace, SQL or file paths to the visitor.
- [ ] Console: no errors or warnings; no failed requests (the page tool lists them).

---

## C. Product completeness

- [ ] **Home or landing** says what it is and who it's for; sign-up/sign-in easy to find.
- [ ] **Onboarding**: first useful result in ≤ 3 steps; no fake data; an empty start explains the one first action.
- [ ] **States** for every list and page: loading (skeleton shaped like the result), empty (what goes here + one action), error (what happened + retry), full, and very long content.
- [ ] **404 page** for unknown addresses with a way home; **error page** for crashes; API 404s return JSON.
- [ ] **Title and meta**: every page has its own `<title>` ("Bookings · Studio Lina", never "Vite + React") and meta description.
- [ ] **Favicon set**: `favicon.ico` 32×32, `icon.svg`, `apple-touch-icon.png` 180×180, `icon-192.png` and `icon-512.png` (one maskable) in `site.webmanifest`; `theme-color` meta. Check the browser tab in the screenshot.
- [ ] **Sharing (public pages)**: `og:title`, `og:description`, `og:image` (1200×630 PNG or JPG), `og:url`, `twitter:card` set to `summary_large_image`; canonical link. Good default meta in `index.html`, because many link previews don't run JavaScript.
- [ ] **Search engines (public pages)**: `robots.txt` with a sitemap line; `sitemap.xml` of public pages; app and sign-in pages `noindex`.
- [ ] **Legal placeholders** when personal data is stored: `/privacy` and `/terms` pages marked "[Owner: fill this in]", listing what the app really collects and which services it uses (payments, email, hosting). An imprint page for an EU business. A cookie notice only if there are non-essential cookies (a sign-in cookie is essential). Say clearly it is not legal advice.
- [ ] **Account**: settings for name, email, password, sign out. Account delete (re-enter password, removes their rows and uploads) and data export (JSON, plus CSV for tables) when personal data is stored.
- [ ] **Emails** (if any): verification, password reset, receipts; each with a plain-text version. When email isn't set up, the app says so instead of pretending.
- [ ] **Help**: a way to reach the owner (email link or form).
- [ ] **Owner view** when the app has users or orders: the owner can see and manage them without touching the database.
- [ ] **No tracking by default**: no third-party scripts or analytics cookies unless the person asked.
- [ ] **No made-up content**: no invented reviews, customers, numbers, prices, addresses, phone numbers, opening hours or team members. Unknown facts appear as clear placeholders for the owner and are listed in your report.
- [ ] **Sample data** marked as sample once; no lorem ipsum, John Doe, Acme, example@email.com.
- [ ] **Clean hand-over**: none of your test users, bookings, orders or uploads in the real data folder.
- [ ] **Run and build**: README has one build and one start command; `check.sh` passes from a clean state; the version is committed in git.
- [ ] **Dates and money** shown with `Intl` in the visitor's locale and time zone; stored in UTC and in whole cents.

---

## D. Accessibility (WCAG 2.2 AA)

Keyboard (do it, don't assume)
- [ ] Tab through each main flow from the top: every control reachable, order matches the screen.
- [ ] Focus ring always visible (≥ 2px, ≥ 3:1), never hidden under a sticky header or toast.
- [ ] Enter and Space work on buttons; Esc closes dialogs and menus; focus goes back to what opened them.
- [ ] Dialogs keep focus inside while open.
- [ ] On page change, focus moves to the new heading and the page title changes.
- [ ] Anything you can drag also works by click or keys.

Content
- [ ] Every input has a visible label tied to it; placeholders are only examples.
- [ ] Errors are linked to their field (`aria-describedby`) and announced (polite live region).
- [ ] Icon-only buttons have `aria-label`; images have alt text (decorative ones `alt=""`).
- [ ] One `<h1>`, headings in order, `<main>` and `<nav>` used, `lang` on `<html>`.
- [ ] Links are `<a href>`, actions are `<button>`; no clickable `div`s.
- [ ] Colour never the only signal.
- [ ] Sign-in allows paste and password managers; no puzzles.
- [ ] Text zoomed to 200% doesn't break or hide content.
- [ ] Reduced motion: movement off, state still clear.

Automated
- [ ] `@axe-core/playwright` in the project's tests, run by `check.sh`, on each main page with the tags `wcag2a`, `wcag2aa`, `wcag21a`, `wcag21aa`. Open menus and dialogs before scanning them. Pass = zero serious or critical issues.
- [ ] Remember axe finds only part of the problems; the keyboard pass above is still required.

---

## E. Speed

- [ ] **Images**: width and height set; WebP or AVIF; resized to the size shown (no 4000px photo in a 400px box); `loading="lazy"` below the first screen; `fetchpriority="high"` on the main first-screen image.
- [ ] **Fonts**: ≤ 2 families, only used weights, woff2, `font-display: swap`, the main file preloaded.
- [ ] **JavaScript**: first page ≤ about 170 KB compressed (read the sizes Vite prints after `npm run build`). Heavy pages (charts, editors, maps) loaded with `React.lazy`. Icons imported one by one, not the whole set.
- [ ] **No layout jump** as the page loads (watch the first screenshot; images and fonts have reserved space).
- [ ] **Response**: normal actions answer within about 400ms, or show a skeleton/spinner at once; long lists paginate or virtualise.
- [ ] **API**: no query inside a loop over rows (one query with a JOIN or `IN (…)`).
- [ ] **Targets** for public pages (measure with Lighthouse if it is installed): LCP ≤ 2.5 s, layout shift ≤ 0.1, interaction ≤ 200 ms.

---

## F. The report to the person

Write 3–6 short lines in plain words. No code words (say "the page", "your list", "sign-in", not "endpoint", "route", "schema").

1. **What it does**, in their words.
2. **How you checked**: computer and phone screens, wrong and empty entries, double clicks, reload, keyboard.
3. **What they need to do**: fill legal placeholders, add real photos, prices, hours, save a key for payments or email, choose a name or domain. Give the one-time setup link if there is one, and say it works once.
4. **What is not done or not checked**, plainly. If something failed and you couldn't fix it, say so and what you tried.

Never write "fully tested", "production-ready" or "everything works" unless every check above passed. Never claim a check you didn't run. If you stopped after 2 fix rounds, list what is still open.

Good:
> Your shop is ready: people can browse the cakes, add them to a basket and order for pickup.
> I tried it on a computer and a phone, with empty and wrong entries, a double click on "Order", and a reload.
> You need to add: your real cake photos and prices (I used marked samples), and the privacy page text where it says "[Owner: fill this in]".
> Not done: card payments. They need your Stripe key; tell me when you'd like them.

Bad:
> I've built a stunning, fully tested, production-ready shop with seamless checkout!
(Vague, salesy, and claims checks that may not have happened.)
