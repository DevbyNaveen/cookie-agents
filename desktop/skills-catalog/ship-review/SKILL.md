---
name: ship-review
description: "Final check before saying done: look, behaviour, product completeness, accessibility and speed, then an honest short report."
version: 1.0.0
author: Enkeon
license: Apache-2.0
metadata:
  cookie:
    tags: [review, qa, checklist, accessibility, performance, launch, done]
    category: software
    related_skills: [product-design]
---

# Ship review: check it like the person will, then say plainly how it is

Load this before you tell the person an app, site or big feature is done. Each check is **pass** or **fail**, with what you saw as proof (a screenshot, a command's output, a file and line). "Should work" is not a pass. Fix every fail you can, then re-check the things the fix touched.

Safety: test on the app's own test data (another $DATA_DIR). Payments only in test mode. Never send real emails or messages, pay, or delete the person's real data while checking; ask first if a check would need that.

## 1. Look (from screenshots, both sizes)
Take parallax_vault_page pictures of every screen: device "desktop" and device "phone", plus `dark: true` if there is a dark theme.
- [ ] In 5 seconds: what it is, who it's for, what to do next.
- [ ] Cover the name: could an unrelated product use this screen unchanged? Fail if yes.
- [ ] Matches the Design brief in AGENTS.md (colours, type, radius, signature move).
- [ ] One filled main button per view; it is the most visible control.
- [ ] None of the tells (product-design references/tells.md): gradient text, small caps label over headings, purple gradients, glow, icon-card grids, cards in cards, emoji icons, fake proof.
- [ ] Text: body ≥ 16px, nothing under 13px, lines ≤ 75 characters, nothing cut off or overlapping.
- [ ] Spacing on the 4px scale; groups tighter than gaps between them.
- [ ] Phone: no sideways scroll (the page tool reports "too wide"), gutters ≥ 16px, tap targets ≥ 44px, a real phone layout.
- [ ] No broken images, no stray scrollbars, no layout jump while loading.

## 2. Behaviour (use it like a person)
- [ ] Every feature asked for, done end to end with `expect` after each step.
- [ ] Empty: blank required fields are refused with a clear message next to the field.
- [ ] Wrong: bad email, letters in a number, a date in the past, a 300-character name, emoji.
- [ ] Twice: double-click save makes one record, not two.
- [ ] Reload mid-flow: data is still there; filters and tabs survive (they live in the URL).
- [ ] Back button does what a person expects.
- [ ] Signed out: owner-only pages and API calls are refused. Another user's item gives "not found".
- [ ] No errors in the console or failed requests in the page tool's report.
- [ ] Server error and offline: a friendly message with a retry, typed input kept.

## 3. Product completeness
- [ ] First run: a new person reaches their first real result in 3 steps or fewer.
- [ ] Every list has loading, empty (what goes here + one action), error and full states.
- [ ] Unknown address shows a helpful 404 page; a crash shows an error page with a way back.
- [ ] Each page has a real `<title>`, meta description, favicon set and theme colour. Public pages also have Open Graph tags with a 1200×630 image, `robots.txt` and `sitemap.xml`; app and sign-in pages are `noindex`.
- [ ] If it stores personal data: privacy and terms pages exist as clear placeholders marked "[Owner: fill this in]" that say what the app really collects. Not legal advice. Account delete and data export exist.
- [ ] Settings exist if there are accounts (name, email, password, sign out).
- [ ] No made-up content: no invented reviews, customers, numbers, prices, addresses or opening hours. Unknown facts are marked for the owner.
- [ ] Sample content is marked as sample once. No lorem ipsum, no "John Doe".
- [ ] Handed over clean: none of your test entries, users or bookings left in the real data.
- [ ] README has the build and start commands; `check.sh` passes from a clean state.

## 4. Accessibility
- [ ] Keyboard only: Tab through each main flow. Every control reachable, in a sensible order, with a visible focus ring. Esc closes dialogs; focus returns to the trigger.
- [ ] Contrast computed: text ≥ 4.5:1, large text, icons, input borders and focus rings ≥ 3:1. Both themes.
- [ ] Every input has a visible label; errors are tied to their fields; icon-only buttons have `aria-label`.
- [ ] One `<h1>` per page, headings in order, `lang` set, real `<button>` and `<a>`.
- [ ] axe (`@axe-core/playwright`, in the project's tests): zero serious or critical issues on each main page.
- [ ] Reduced motion respected; colour is never the only signal.

## 5. Speed
- [ ] Images sized (width and height), WebP or AVIF, lazy below the first screen, main image prioritised.
- [ ] At most 2 font families, only the weights used, woff2, `font-display: swap`.
- [ ] First-page JavaScript ≤ about 170 KB compressed (check the build output); heavy pages loaded lazily; icons imported one by one.
- [ ] Actions answer within about 400ms or show a skeleton or spinner.

## 6. Fix, then report
Fix all fails in one batch, check again (at most 2 rounds), commit. Then write to the person in a few plain lines, no jargon:

1. What it does now, in their words.
2. How you checked it ("I used every part on a computer and a phone screen, tried wrong and empty entries, and tabbed through with the keyboard").
3. What they must do, if anything: fill in the privacy page, add their real photos, opening hours or prices, save a key for payments or email.
4. What doesn't work or wasn't checked, plainly. Never claim a check you didn't run.

Example:
> Your booking page is ready. Customers pick a service, a day and a time, and you see each booking in your list.
> I tried it on a computer and a phone, with empty and wrong entries, a double click, and a reload.
> Still to do on your side: add your real prices and photos, and fill in the privacy page where it says "[Owner: fill this in]".
> Not done yet: email reminders. They need an email account, and I'll set them up when you're ready.

## References (skill_view ship-review with file_path)
- references/checklists.md: each check in detail, with how to test it and what counts as a pass.
