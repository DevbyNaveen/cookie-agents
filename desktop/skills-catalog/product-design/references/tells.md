# Tells: what makes a screen look AI-made, and what to do instead

A tell is a default nobody chose. Each one is fine **only** when the person's brief asks for it (their brand is purple, they want a neon night club page). Otherwise, find it and fix it.

How to use this list: after each screenshot, walk through it group by group. Write down each tell you see, fix them in one batch, look again.

Quick search in the code (each hit is a likely tell):
- `from-purple`, `from-indigo`, `via-purple`, `to-blue` in gradient classes
- `bg-clip-text text-transparent` (gradient text)
- `uppercase tracking-widest` or `tracking-[0.2em]` on small text above a heading
- `animate-pulse` on a dot, `animate-bounce`
- `shadow-[0_0_` (glow), `border-l-4` on cards
- `transition-all`
- `lorem`, `John Doe`, `Jane Doe`, `Acme`, `example@email.com`
- "Trusted by", "★★★★★", "10,000+"
- streamline, empower, supercharge, seamless, unlock, elevate, effortless, next-gen, cutting-edge, world-class
- more than about 8 em dashes (—) in the page's copy

---

## Colour

**1. Purple or violet to blue gradients; indigo on every button.**
This comes from old Tailwind defaults and one famous gradient. Fix: take the hue from the subject (a florist: peony and leaf; a garage: oil blue and safety yellow) or from their logo. Use flat colour fields, not washes.

**2. Near-black page with one neon, orange, amber or acid-green accent, glowing edges.**
Fix: dark only when the scene is dark (night use, a dim bar). If dark, use 2–3 working colours and no glow.

**3. Cream or beige page + big serif + terracotta, rust or forest green accent.**
This is the most common "warm and tasteful" default. Treat it as already used. Fix: pure white, a deep real colour, or the strongest colour from the subject's world (book cloth, thread, fruit, enamel paint).

**4. Pale blue-grey or off-white page with a timid blue or teal.**
Fix: choose a colour plan on purpose (see tokens.md: restrained, committed, full palette, drenched) and commit to it.

**5. Gradient text on a headline or a big number.**
Fix: one solid colour. Emphasis comes from weight and size.

**6. Coloured glow shadows, soft halo or spotlight behind the hero, blurred "aurora" blobs.**
Fix: neutral offset shadows, or none. Use real images.

**7. Grey text on a coloured background.**
It looks dirty and often fails contrast. Fix: a darker or lighter shade of the background's own hue, or white.

**8. "Almost black" (#0B0B0B, #111) by reflex.**
Fix: decide. True black, or a dark tinted toward your base hue. Both are fine when chosen.

## Type

**9. Inter, Roboto, Geist, Space Grotesk, Plus Jakarta Sans, DM Sans, Outfit, Poppins, Montserrat as the automatic pick.**
Fix: pick a face for this subject (see tokens.md). A workhorse sans is fine for a dense work tool, but then the personality must come from colour, layout and the signature move. Don't just swap to the model's next favourite.

**10. Big italic serif hero (Fraunces, Playfair, Instrument Serif in italic).**
Fix: a roman (upright) setting, or a display face with real character that fits the subject.

**11. One word in the headline in another colour, italic or gradient.**
Fix: the whole headline in one colour. Let the words carry the meaning.

**12. Small tracked ALL-CAPS label (eyebrow) above every heading; a pill badge like "New: v2 is here" over the hero.**
Fix: delete them. A good heading needs no label above it.

**13. Monospace for small labels and meta, to look "technical".**
Fix: mono only for code, IDs, measurements.

**14. Flat hierarchy (all sizes close together) or a giant full-sentence H1.**
Fix: 4–6 sizes with steps of at least 1.2×. Display sizes only for short headlines (under about 8 words).

**15. "A · B · C" dot-separated meta lines; "WORD — fragment" labels; "→" on every link and button.**
Fix: plain structure. Arrows only for real "go to" links.

## Layout

**16. The stock hero: centred pill badge, gradient headline, subhead, two buttons (filled + ghost), product picture in a glowing frame.**
Fix: open with the actual thing. A booking app opens on the booking form. A shop opens on the products. A tool opens working, with example data.

**17. A grid of identical cards, each with an icon in a rounded tinted square above a heading and two lines.**
Fix: show each feature in use (a real screenshot, a short demo, a sentence with a picture). Vary the form by what the content needs. If an icon is needed, put it inline with the text.

**18. Bento grid by reflex.**
Fix: layout from content priority. Uneven spans only when the content really differs in size.

**19. 01 / 02 / 03 numbers on sections or features.**
Fix: numbers only for a real sequence (step 1, step 2).

**20. Cards inside cards; cards used to wrap whole page sections.**
Fix: space, alignment and thin rules. Cards are for separate, comparable things (products, people, files).

**21. Hairline border + wide soft shadow on every card; one radius on everything.**
Fix: one depth language (borders or shadows), and a radius scale with meaning.

**22. Thick coloured left border on cards, callouts or alerts.**
Fix: a light tint of the background, an icon, or a stronger heading.

**23. Decorative grid lines, dot patterns or stripes behind sections.**
Fix: plain ground, or a texture that really belongs to the subject's world (a ledger's ruled lines in a bookkeeping app).

**24. The same gap everywhere.**
Fix: tight inside groups, generous between groups.

**25. "Trusted by" logo strip; scrolling logo marquee.**
Fix: only real customers who said yes, shown still. No real ones means no strip.

**26. Testimonials with stock faces; "★★★★★ 4.9 from 10,000+ users".**
Fix: leave it out until there are real ones. Show the product's real result instead.

**27. Three pricing tiers with the middle one glowing "Most popular".**
Fix: pricing from the real business. No prices given means no pricing section; ask the person.

**28. Stat strip: "10x faster · 99.9% uptime · 24/7 support".**
Fix: only real numbers with a known source.

**29. FAQ accordion + gradient call-to-action banner + 4-column footer, every time.**
Fix: end with a real close that fits this page (opening hours and map for a shop, the sign-up form for a waitlist).

## Motion

**30. Every section fades and slides up on scroll; every card lifts on hover.**
Fix: one designed moment at most. Otherwise motion only answers what the person did.

**31. Bounce or elastic easing.**
Fix: smooth ease-out, `cubic-bezier(0.16,1,0.3,1)`.

**32. Pulsing dots, blinking cursors, typewriter headlines.**
Fix: still, labelled states. A "live" dot only when the data really is live.

**33. Content hidden until a scroll or script reveals it.**
Fix: everything visible by default. If the script fails, the page still reads.

## Pictures and icons

**34. Emoji as icons (🚀 ✨ ⚡); a sparkle icon meaning "AI".**
Fix: one icon set, one stroke width, sizes 16/20/24.

**35. Frosted glass panels everywhere.**
Fix: glass only where it does a job (over a photo), at most 1–2 places.

**36. Abstract 3D blobs, clip-art scenes built from SVG shapes, blob-shaped image masks.**
Fix: the person's own photos, or generated images matched to the palette and labelled as placeholders.

**37. A fake product screenshot or dashboard with nonsense numbers.**
Fix: the real app's UI with believable sample data, marked as sample.

## Words

**38. Buzzwords; aphorisms ("It's not X, it's Y."); "Fast. Simple. Secure."; em dashes in every paragraph; "Say goodbye to…"; "Meet [Product]".**
Fix: plain, specific sentences. Say what it does, for whom.

**39. "Get started" and "Learn more" twin buttons everywhere.**
Fix: one specific action per view: "Book a table", "See this week's menu".

**40. Lorem ipsum, John Doe, Acme Inc, example@email.com.**
Fix: believable content from their world (real-sounding dish names, local street names). Mark it as sample once.

## Craft

**41. Browser default selection colour, scrollbars, focus ring; plain numbers in tables.**
Fix: theme selection, caret, scrollbars, focus ring; tabular numbers (craft.md).

**42. The stock shadcn look unchanged: grey primary, zinc greys, rounded-md, shadow-sm, lucide icons.**
Fix: real chroma in primary, ring and accent; tinted neutrals; radius chosen on purpose; your fonts; one depth language (tokens.md).

**43. Light or dark picked by category ("it's a dev tool, so dark").**
Fix: pick from the scene: who uses it, where, in what light.

**44. Tiny body text, tight line height, very long lines, text touching the screen edge, one-word last lines in headings.**
Fix: body ≥ 16px, line height 1.5–1.7, 45–75 characters a line, side gutter ≥ 16px on phone, `text-wrap: balance` on headings and `text-wrap: pretty` on paragraphs.

---

## Also watch for
- Every gradient at 135°.
- Every button filled (primary). One filled button per view; the rest outline or text.
- A phone hero at full screen height (`h-screen`). Use about 70–80% so the next part peeks in.
- A subheading that repeats the heading; "Welcome to…" openers.
- A spinner where a skeleton of the real layout would do.
- Round, made-up numbers ("10,000+").
- Many sizes of the same weight next to each other with no clear lead.
