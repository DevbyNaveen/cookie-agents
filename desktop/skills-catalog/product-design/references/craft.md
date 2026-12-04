# Craft: the details that make it feel built, not assembled

## 1. Layout
- **Squint test**: blur your eyes at the screenshot. You should see one main thing, one or two secondary things, then groups. If everything is equal, fix hierarchy before anything else.
- **One strong left edge.** Centre only short, single things (a sign-in card, an empty state).
- **Group by space first**, then by a shared background, then by a thin rule. A box (card) is the last choice.
- **Widths**: prose 60–75 characters (`max-w-prose` or `max-w-[65ch]`); app content up to about 1200–1440px; side gutter 16px on phone (24 common), more on wide screens.
- **Grids from content**, e.g. `grid-cols-[minmax(0,1fr)_320px]` for main + side panel. Not equal columns by habit.
- **Columns end together.** No empty half next to a short column. No holes in the first screen.
- **First screen**: on a "Use" screen, the tool itself, working, under a modest title. On a "Sell" page, the offer, the real action in working form, and one proof only this product has.
- `min-w-0` on flex and grid children that hold text, so long words don't burst the layout.
- Use `gap`, not margins on children.
- Watch CSS fights: a section class and an element style both setting padding can cancel each other. Check the computed spacing in the screenshot, not just the code.

## 2. Hierarchy
- One filled (primary) button per view. Others outline or ghost; minor actions as text links. A delete button is not filled red unless it is the confirm step.
- Make labels and meta smaller and softer (ink-2) instead of making values huge.
- Drop labels when the format says it ("12 left" beats "Stock: 12"; an email needs no "Email:" label in a list).
- Use weight and colour before size.
- More than 4 equal choices at one decision point is too many: recommend one.

## 3. Components (shadcn)
- **Buttons**: height 40 (desktop), 44 (phone); horizontal padding about 2× vertical; label = verb + thing ("Save changes", "Book a visit", "Send invoice"). Icon left for actions, right only for "go to" or "open". Loading keeps the label and adds a spinner, width stable.
- **Inputs**: label above, always visible (placeholder is only an example, ending with "…"). Helper text below. Error text replaces helper, with icon and red border. Correct `type`, `autocomplete`, `inputmode`. Spellcheck off for emails and codes. Paste allowed everywhere.
- **Forms**: Enter submits a one-field form; Ctrl/Cmd+Enter in text areas. Errors next to the field; on submit, focus the first error. Keep what was typed after an error. Warn before leaving with unsaved changes. Trim spaces.
- **Cards**: only for separate, comparable things. Never wrap a whole section in one.
- **Tables**: text left, numbers right, tabular numbers, sticky header, row hover, rows 44–52px (36 compact), empty state inside the table. On phone: scroll inside the table, or turn rows into stacked items.
- **Dialogs**: only when the task must interrupt. Prefer inline, a sheet or a popover. Confirm buttons repeat the action ("Delete 3 photos"), never "Yes" or "OK". Prefer undo over confirm for small things.
- **Toasts**: short past tense ("Invoice sent"), with Undo when possible. Errors don't vanish by themselves.
- **Navigation**: at most 7 top items; the current place is obvious. On phone apps, a bottom bar for 3–5 main places.
- **Menus**: "…" after items that need more input ("Rename…").
- **Tooltips**: short delay before the first one; next ones open at once.

## 4. Motion
**Should it move at all?** By how often it happens:
- Hundreds of times a day (shortcuts, typing, list keys): no animation.
- Tens of times (hover, tabs): very short or none.
- Now and then (dialogs, sheets, toasts): normal animation.
- Rare (first run, success moment): a small delight is allowed.

Numbers:
- Press: `active:scale-[0.97]`, 120–160ms ease-out.
- Hover colour: 120–150ms.
- Dropdowns, popovers: 150–250ms. Dialogs, sheets: 200–400ms. Exits faster than entries (e.g. 250 in, 200 out).
- Enter from close by: scale 0.95–0.98 and/or 4–8px move, with opacity. Never from scale 0.
- Open from where the trigger is (`transform-origin`; Radix gives a variable for it). Close back there.
- Lists: stagger 30–60ms per item, total under 400ms, only for real lists, never blocking clicks.
- Only `transform` and `opacity` (and careful `filter`). Never `width`, `height`, `top`, `left`, `margin`. Never `transition-all`.
- Hover effects inside `@media (hover: hover) and (pointer: fine)` so phones don't get stuck hover states.
- Reduced motion: drop movement, keep short fades and colour changes that show state.
- No bounce. No parallax by default. Anything moving by itself for more than 5 seconds needs a pause.

## 5. Images and icons
- Their real photos first (ask for them). One strong image beats five average ones.
- Placeholder images: generated to match the palette, and say they are placeholders.
- Every image: `width` and `height` (or `aspect-ratio`) so nothing jumps; `loading="lazy"` below the first screen; `fetchpriority="high"` on the main first-screen image; WebP or AVIF; `srcset` and `sizes` for big ones.
- Alt text says what the picture tells; decorative images get `alt=""`.
- Never a broken image. Never others' logos you have no right to.
- Icons: one set, one stroke (1.5 or 2), sizes 16/20/24, centred to the text's capital height. Icon-only buttons need `aria-label`. Import each icon by name (no whole-library imports).
- Charts: colour follows the thing, not its rank; at most 8 series (group the rest as "Other"); one hue light → dark for amounts; two hues with grey middle for above/below; no double axes; label lines directly.

## 6. Words (microcopy)
- Their nouns, not tech words ("Notifications", not "Webhook settings").
- Sentence case everywhere: titles, buttons, labels.
- App headlines under about 8 words; a subhead adds one fact, never repeats the headline.
- The button and its result use the same verb: "Publish" → "Published".
- Errors: what happened + how to fix it. No sorry, no blame, no codes as the message. "Card declined. Try another card or call your bank."
- Empty states: say what will appear here + one button to start. Different words for: first use, no search results ("No matches for 'tulip'. Clear filters"), filtered out, no access, and failure.
- Loading names the real task ("Saving your booking…"). Never fake a progress bar.
- Dates and numbers in human form: "3 min ago", "Tue 4 Dec", money with `Intl.NumberFormat`. Store UTC, show local time.
- Real typography: curly quotes “ ” and ’, real ellipsis …, en dash for ranges (9–5), × for sizes, a no-break space between number and unit (`10&nbsp;kg`).
- Sample content from their world, marked as sample once. Never lorem ipsum, John Doe or Acme.
- No invented social proof: testimonials, ratings, user counts, press logos, prices. If they have real ones, use them.

## 7. States
- **Loading**: under 300ms show nothing (no flash). Longer: a skeleton shaped like the final layout, kept at least ~300ms. Spinners only on buttons and small actions.
- **Saving**: disable the button only once the request starts; spinner in the button; protect against double clicks.
- **Optimistic updates** for quick, undoable actions, with roll-back and a message if the server says no.
- **Design all of**: empty, one item, many items, 1000+ items, very long names (100+ characters), big numbers, emoji, missing images, offline, slow network, server error, no permission.
- Lists over a few hundred rows: paginate or virtualise.
- Filters, tabs, search and page number live in the URL, so Back and reload keep them.

## 8. Phone and responsive
- Design the phone layout as its own composition: title → the main thing → controls. Not the desktop squeezed.
- No sideways scroll at 320px wide. Test 390 and 1280 at least; check 768 when the layout changes there.
- Tap targets 44×44 at least; 8px between neighbours.
- Inputs 16px or larger (smaller text makes iPhones zoom in).
- Use `100dvh` or `svh`, not `100vh`. Respect notches: `padding-bottom: env(safe-area-inset-bottom)` on bottom bars.
- Main action within thumb reach (bottom area) on phone apps.
- Sheets from the bottom on phone instead of centred dialogs.
- Never disable zoom.
- `overscroll-behavior: contain` inside sheets and dialogs; `touch-action: manipulation` on controls.

## 9. Accessibility details (WCAG 2.2 AA)
- Real elements: `<button>` for actions, `<a href>` for going somewhere, `<label>` tied to each input, one `<h1>`, headings in order, `<nav>`, `<main>`, `lang` on `<html>`.
- shadcn/Radix already handles keyboard and roles for dialogs, menus, tabs. Don't rebuild them with `div`s.
- Visible focus on everything: `:focus-visible` ring 2px, ≥ 3:1 contrast, 2px offset. Never `outline: none` without a replacement.
- Focus never hidden under a sticky header or toast (`scroll-padding-top` the header's height).
- Dialogs: focus the first field on open, trap focus inside, return focus to the trigger on close. On route change, move focus to the new page's heading and update the page title.
- Colour is never the only signal: status has an icon or word too.
- Errors linked to fields with `aria-describedby`; toasts and inline messages in a polite live region.
- Every drag has a click way too. Popups on hover can be closed with Esc and stay while hovered.
- Sign-in allows paste and password managers; no puzzles.
- Text at 200% zoom and wider letter spacing must not break layout: no fixed-height text boxes.
- Skip link on long pages.

## 10. Polish (the browser's leftovers)
Put this in the global CSS, values from your tokens:
```css
::selection { background: oklch(from var(--primary) l c h / 0.22); color: inherit; }
html { caret-color: var(--primary); scrollbar-color: var(--border) transparent; scrollbar-width: thin; }
:focus-visible { outline: 2px solid var(--ring); outline-offset: 2px; }
a { text-underline-offset: 0.2em; text-decoration-thickness: 1px; }
h1, h2, h3 { text-wrap: balance; }
p { text-wrap: pretty; }
table, .num, time { font-variant-numeric: tabular-nums; }
img, video, svg { display: block; max-width: 100%; }
input, button, textarea, select { font: inherit; }
p, h1, h2, h3 { overflow-wrap: break-word; }
#root { isolation: isolate; }
```
And:
- **Favicon set**: `favicon.ico` (32×32), `icon.svg` (can switch colour in dark mode), `apple-touch-icon.png` (180×180), `icon-192.png` and `icon-512.png` in `site.webmanifest`. Made from their logo, or a simple mark in the brand colour.
- `<meta name="theme-color">` in the ground colour (one per theme with `media`).
- A real `<title>` per page: "Bookings · Studio Lina", not "Vite + React".
- `color-scheme: light dark` when both themes exist; explicit colours on native `<select>` so it isn't stuck in a mismatched theme.
- A designed tap highlight (`-webkit-tap-highlight-color` from the palette, or transparent with a pressed state).
- Hover, active and focus each have **more** contrast than the resting state.
- Child radius ≤ parent radius; nested corners look concentric.
- On a coloured background, tint borders, shadows and secondary text toward that colour.
- Check for stray scrollbars (a layout 1px too wide) and fix the cause.
- Optical nudges: an icon next to text may need 1px to look centred. Trust the screenshot.
