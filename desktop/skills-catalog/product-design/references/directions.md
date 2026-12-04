# Directions: where a look comes from

A direction is a way of thinking with example values. It is not a template. **Never reuse one as-is.** Each person gets a look made from their own world: their words, their pictures, their brand, their subject. Use the seven below to calibrate (what "committed" looks like) and as a starting point to move away from.

## How to find a direction for this person
1. **Name the subject's world.** Nouns (bike shop, choir, dental clinic), who uses it, where, in what light, how often.
2. **Ask: what would this be if it were printed or made by hand before the web?** A menu card, a ticket, a seed packet, a ledger, a tide table, a gym chalkboard, a pharmacy label, a school report. Borrow its proportions, colours, lettering and rules for the frame and **one** signature move. Never dress the controls as a costume: buttons, inputs and menus stay normal.
3. **Name the rut.** What page does this category always get? (Fitness app: black + neon green. Bakery: cream + brown serif. SaaS: white + blue + card grid.) That is the default to avoid. Its predictable opposite is a rut too.
4. **List 5–7 real things the audience knows by heart** from that world (signs, packaging, uniforms, notation, tools, places). Pick colours and type from those.
5. **Map their mood words onto axes:**
   - calm ↔ lively: saturation, contrast, how much motion, spacing
   - warm ↔ cool: hue family, neutral tint
   - soft ↔ sharp: radius, stroke weight, rounded vs square letter ends
   - classic ↔ new: serif or old-style vs grotesk or geometric; amount of ornament
   - playful ↔ serious: number of colours, illustration, size contrast, tone of copy
   - premium ↔ everyday: white space and restraint vs friendly mid weights and density
   - precise ↔ hand-made: grid strictness, texture, drawn elements
6. **Write the brief** (SKILL.md §3) and run the test: would a similar prompt from someone else land here? If yes, change the generic axis.
7. **Remember it.** Save the chosen style with project_remember. When a new person's brief lands on the same direction as a recent app, move it further toward their world.

## Reading style from pictures (/root/uploads/)
For each picture, write a short "design read" before using it:
- **Palette**: 5–6 colours, each with a role guess (ground, ink, primary, support, accent) and rough share of area. Merge near-duplicates. Rank by area and by how vivid they are.
- **Adjust for screens**: colours from photos are usually too dull for buttons (raise chroma a step) and too strong for page grounds (lower chroma near the light end). Then build scales (tokens.md) and check contrast.
- **Type feel**: serif or sans, condensed or wide, rounded or sharp, hand-lettered, heavy or light.
- **Shapes**: round or square corners, thick or thin lines, outlines or fills.
- **Density**: airy or packed.
- **Texture**: clean, grainy, paper, metal.
- **Era**: 70s print, 90s web, modern Swiss, folk.
- **Mood**: 3 words.

Kinds of pictures:
- **Logo**: copy the file into the project (`public/logo.svg` or `.png`) and use it as is. Never redraw, recolour or stretch it. Brand colours come from it. Match the text face to its letter shapes. If it is a low-quality picture, use it and tell the person a sharper file (SVG) would look better.
- **Photos of their place or product**: use them in the app (resized, with alt text) and take the palette from them. Real photos of the real thing beat any stock image.
- **Screenshot of an app or site they like**: measure it. Radius, base font size, spacing rhythm, borders vs shadows, number of colours, density. Put these numbers in the brief as "like X in: …; unlike X in: …".
- **Mood board / inspiration**: take the palette, type feel and shape language. Don't copy any one picture's layout.

## Reading a reference site or app ("make it like Airbnb")
Take principles, not pixels: density, radius scale, kind of type pairing, colour plan, depth language, how much motion, tone of copy. Never copy their logo, brand colours as a whole, fonts that need a licence, or their exact layout. Write in the brief what you take and what you leave.

---

## The seven starting directions

### A. Front desk ledger
For: calm, precise, everyday "Use" apps (bookings, clinics, small shops).
Idea: a well-kept paper appointment book: ruled columns, quiet ink, one marker colour for today.
- Ground `oklch(0.985 0.003 250)`. Keep chroma ≤ 0.005 so it never reads as cream.
- Ink `oklch(0.24 0.02 255)` #1F2733; ink-2 `oklch(0.48 0.02 255)`; rules `oklch(0.90 0.01 255)`.
- Marker `oklch(0.80 0.16 95)` #E9C531: highlight fill behind today and the selection only.
- Primary action `oklch(0.42 0.12 255)` #2F4F8F.
- Type: Atkinson Hyperlegible or Source Sans 3 at 16px; headings same family 600 at 28/36; times in tabular figures.
- Shape: radius 6/10; 1px rules instead of cards; shadows only on popovers.
- Signature: day columns with ruled hours; today's column marked like a highlighter stroke.

### B. Market stall
For: lively, warm "Sell" pages and small shops (food, makers, local business).
Idea: a hand-painted signboard, a paper bag, prices in chalk.
- Ground pure white. Dominant field tomato `oklch(0.62 0.19 30)` #E2492F on the hero band and footer.
- Support leaf `oklch(0.55 0.12 150)` #2F8A57; ink `oklch(0.22 0.03 30)`; accent mustard `oklch(0.84 0.15 85)`.
- Type: a chunky display face with character (Gloock, Bagel Fat One); text Figtree or Onest 17px.
- Shape: radius 2 (a crisp sign); round stickers only for prices. Real product photos cut out on colour fields.
- Signature: prices set like chalk tags; opening hours as a big hand-set sign.

### C. Field notebook
For: study, habits, learning, outdoors.
Idea: a waterproof field guide: map greens, survey orange, numbered plates (only for real sequences).
- Ground `oklch(0.97 0.01 140)`; ink `oklch(0.25 0.03 160)`; moss primary `oklch(0.50 0.09 150)`.
- Survey orange `oklch(0.70 0.17 50)` for progress and streaks only.
- Contour-line texture at about 6% opacity, in the header only.
- Type: Literata or Source Serif 4 for reading; a humanist sans for controls; tabular numbers for data.
- Signature: progress drawn as contour rings filling in.

### D. Night timetable
For: dark because of the scene (late-night use, transit, music, bars, sleep).
Idea: a departure board at night. Dark, but not neon.
- Ground `oklch(0.18 0.02 260)` #141A26; each raised surface +0.04 L.
- Ink `oklch(0.93 0.01 90)`; secondary ink `oklch(0.70 0.02 260)`.
- Current row: a full-width lighter band `oklch(0.30 0.05 250)` plus a signal-blue tick `oklch(0.72 0.14 240)`. Deliberately not amber or neon: dark + one warm accent is a known tell.
- Type: a condensed grotesk for times (Barlow Semi Condensed, Big Shoulders Text), tabular; plain sans for text.
- Signature: the current item flips in with a short 150ms transform (a crossfade with reduced motion).

### E. Studio white
For: premium, restrained "Sell" pages (consultants, architects, clinics, studios).
Idea: a gallery wall label: lots of white, one large photograph, small precise captions.
- Ground #FFFFFF; ink a true `oklch(0.15 0 0)`.
- One deep brand colour (e.g. bottle green `oklch(0.35 0.07 160)`) used only for links and one band.
- Type: one family (Hanken Grotesk or Schibsted Grotesk) in 2 weights; big size contrast (16 → 56) instead of decoration.
- Shape: radius 0–2; no shadows; full-bleed images; text in columns 2–6 of a 12-column grid.
- Signature: captions under work images with real details (material, year, client). Real details only.

### F. Playroom
For: children, games, parties.
Idea: wooden toy blocks and a sticker sheet: many bright colours, thick outlines, round everything.
- 4–5 saturated colours at matched lightness (L ≈ 0.72, C ≈ 0.17, hues 25 / 85 / 150 / 230 / 310) on white.
- Ink dark plum `oklch(0.28 0.06 320)`.
- Type: a rounded display face (Baloo 2, Fredoka) + plain readable text at 18px.
- Shape: radius 16–24; 2–3px ink outlines. A hard offset shadow (`2px 3px 0` ink) is allowed here because the world is toys.
- Signature: big 56px tap targets; stickers that "stamp" on success.

### G. Workshop sheet
For: data-heavy work tools and reports.
Idea: a financial paper's graphics desk: white ground, black ink, fine rules, one strong data colour, findings as titles.
- Ground #FFF (dark: `oklch(0.17 0.01 250)`); ink near-black; rules `oklch(0.88 0 0)`.
- One data colour (ink blue `oklch(0.50 0.15 255)`) + one highlight (vermilion `oklch(0.62 0.20 35)`) for the single point that matters.
- Type: Public Sans or Source Sans 3; numbers tabular; titles 28–40px at 600.
- Shape: radius 4; no cards, panels split by rules; dense 8px rhythm.
- Signature: each chart's title states the finding ("Bookings up 18% since March"); lines labelled directly, not with a legend far away.

## Moving a direction toward the person
Every direction must move toward their world. Examples:
- A florist on "Market stall": tomato becomes peony pink `oklch(0.66 0.17 0)`, leaf stays, mustard becomes pollen yellow.
- A yoga studio on "Studio white": bottle green becomes the clay of their floor in the photo they sent; one face set lighter for calm.
- A night bakery delivery app on "Night timetable": the signal blue becomes the blue of their delivery bags; the condensed face sets the delivery times.

If two directions both fit, the form can offer them as a choice in plain words ("Calm like a paper diary" / "Bright like a market stall"), never by name.
