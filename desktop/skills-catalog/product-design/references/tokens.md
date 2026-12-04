# Tokens: how to make a theme that is this person's, not shadcn's

Goal: one theme file holds every colour, font, radius, shadow and timing. Feature code uses only role names (`bg-primary`, `text-muted-foreground`), never raw palette classes. Then the look can change in one place, and the default indigo/zinc look cannot leak in.

## 1. Colour plan first
Pick one before choosing any hex:
- **Restrained**: tinted neutrals + one accent. Good for dense work tools. Risk: it becomes "grey screen with a blue button". Make the accent a real, specific colour and give the app one signature move.
- **Committed**: one strong colour covers 30–60% of the surface (a full header band, a coloured side rail, a coloured page section).
- **Full palette**: 3–4 named colours, each with a job (kids, food, events).
- **Drenched**: the page IS the colour (a poster-like landing page, an event).

Starting proportion if unsure: dominant ~60%, support ~30%, accent ~10%.

Colours come from, in order: their logo or brand → their pictures → the subject's real materials (a bakery: crust brown is spent; try flour-sack blue, jam red, oven-tile green) → the mood words. Never from "what looks techy".

## 2. Build scales from 3 inputs
Inputs: **base hue** (neutrals lean to it), **accent hue** (actions, focus), **contrast** (normal or high). Work in OKLCH: L = lightness 0–1, C = chroma (colourfulness), H = hue angle.

Make a 12-step scale per hue. Keep H fixed, step L evenly, and lower C near the very light and very dark ends (colours wash out or turn muddy there otherwise).

Step roles (light theme):
| Step | Role | Typical L |
|---|---|---|
| 1 | page ground | 0.985 |
| 2 | subtle ground (sidebar, stripes) | 0.97 |
| 3 | component bg | 0.94 |
| 4 | component hover | 0.92 |
| 5 | component pressed / selected | 0.89 |
| 6 | subtle border, dividers | 0.86 |
| 7 | border (decorative) | 0.80 |
| 8 | input edge, strong border, focus | 0.62 |
| 9 | solid fill (the brand colour itself) | 0.55–0.65 |
| 10 | solid hover | step 9 − 0.05 |
| 11 | low-contrast text | 0.45–0.50 |
| 12 | high-contrast text | 0.20–0.25 |

Neutral scale: same L values, C 0.005–0.02, H = base hue. Pure grey (C = 0) looks like the stock theme.

**Contrast by distance.** If every hue uses the same L curve, contrast depends only on how many steps apart two colours are. With the L values above, step 11 and 12 text pass 4.5:1 on steps 1–3, and step 8 passes 3:1 on steps 1–2 (about 3.5:1). Steps 6–7 do not reach 3:1: use them only for dividers and decorative borders, never for input edges. Still compute the final pairs once.

**Text on solid fills.** Check step 9 with white text and with step-12-dark text. Use whichever passes 4.5:1. If the brand colour is too light for white text (yellow, light green, sky blue), keep it for big fields and highlights, and use a darker step (10–11) for buttons.

**High contrast option**: text one step darker, borders one step darker, step 11 text moved to step 12.

## 3. Check contrast (don't guess)
- Body text, placeholders, small labels: ≥ 4.5:1.
- Large text (≥ 24px, or ≥ 18.7px bold): ≥ 3:1.
- Input borders, icons, focus rings, chart marks: ≥ 3:1 against what is next to them.
- Check both themes and every state (hover, selected, error).
- Text over a photo: add a scrim (a dark or light layer) until it passes.

Quick script in the project (Node, no packages): convert both colours to relative luminance and compute (L1 + 0.05) / (L2 + 0.05). Or use the `culori` package, or `@axe-core/playwright` for the whole page.

## 4. Dark theme: design it, don't invert it
- Use it when the scene needs it, or offer both with "system" as default.
- Ground L 0.16–0.20, tinted to base hue (C 0.01–0.02). Raised surfaces get **lighter**: +0.03 to +0.04 L per level (page 0.17 → card 0.20 → popover 0.24).
- Shadows barely show on dark; use lighter surfaces and borders for depth.
- Body text L 0.92–0.95, not pure white. Secondary text L 0.70–0.75.
- Lower chroma of big colour fields by about 20%; keep the accent ≥ 3:1 on the dark ground.
- Add `color-scheme: dark` on `html` in dark mode, so form controls and scrollbars follow.

## 5. Type
**Pairing**: at most 2 families (+ mono only if there is code or data IDs). If two, make them clearly different: serif display + sans text, or condensed display + humanist text. Never two similar sans faces.

**Pick by character** (all free on Google Fonts / Fontsource, OFL licence; rotate, don't reuse the same pick for every person):
- Warm, readable: Source Serif 4, Literata, Alegreya, Figtree, Atkinson Hyperlegible, Nunito Sans
- Crisp, modern: Hanken Grotesk, Schibsted Grotesk, Onest, Manrope, Albert Sans, Familjen Grotesk, Public Sans
- Character display: Unbounded, Gloock, Young Serif, Bagel Fat One, Darker Grotesque, Big Shoulders Display, Petrona
- Condensed for numbers and timetables: Barlow Semi Condensed, Big Shoulders Text
- Rounded, friendly: Baloo 2, Fredoka (check they fit; both are popular)
- Editorial serif: Spectral, Libre Caslon Text, EB Garamond

Avoid as automatic picks: Inter, Roboto, Arial, Geist, Space Grotesk, Plus Jakarta Sans, DM Sans, Outfit, Poppins, Montserrat, Fraunces, Playfair Display, Bricolage Grotesque. Fine when the brand uses them or the person asks.

Match the logo: geometric logo → geometric sans; script logo → keep the script for the logo only, pair a calm sans.

**Scale** (px). Use 4–6 sizes:
- Work app (ratio ~1.2): 13 / 14 / 16 / 20 / 24 / 32
- Marketing (ratio ~1.33): 16 / 18 / 24 / 32 / 44 / 60
- Reading: 17 or 18 body, headings 22 / 28 / 36
- Phone: shrink only the top two sizes (e.g. 60 → 40, 44 → 32).

Line height: body 1.5–1.7 (more for wider lines and light-on-dark), headings 1.05–1.2, huge display 0.95–1.1. Letter spacing: display −0.01 to −0.03em (never below −0.04em), body 0, rare all-caps labels +0.06em.

Weights: 2 or 3 in total (e.g. 400 / 600). Avoid thin and light weights at small sizes.

**Loading**: Fontsource packages (`@fontsource-variable/<name>`) or self-hosted woff2. Only the weights used. `font-display: swap`. Preload the one body file.

## 6. Spacing, radius, shadow
- Spacing: Tailwind's 4px steps only: 1, 2, 3, 4, 6, 8, 12, 16, 24 (4–96px). Groups use 2–3 (8–12px), sections 12–16 (48–64px).
- Radius: pick a personality, then a scale. Sharp/editorial: 0–4px. Neutral: 6–10px. Soft/friendly: 12–20px. Example scale: sm 4, md 8, lg 12, xl 16; pills only for tags and avatars. Inner radius = outer radius − padding.
- Shadow: one light source from above. Two layers, both tinted to the base hue:
  - low: `0 1px 2px oklch(0.25 0.02 H / 0.08), 0 2px 6px oklch(0.25 0.02 H / 0.06)`
  - high (popovers, sheets): `0 2px 4px oklch(0.25 0.02 H / 0.08), 0 12px 32px oklch(0.25 0.02 H / 0.12)`
  Never a coloured glow. If you choose borders for depth, drop shadows on cards.

## 7. Motion tokens
`--ease-out: cubic-bezier(0.16, 1, 0.3, 1)`, `--ease-in-out: cubic-bezier(0.77, 0, 0.175, 1)`, `--dur-1: 120ms` (press, hover), `--dur-2: 200ms` (small state), `--dur-3: 320ms` (overlays). Exits about 75% of enters.

## 8. Wiring it into shadcn (Tailwind v4)
shadcn reads CSS variables. Every surface has a pair: `--background/--foreground`, `--card/--card-foreground`, `--popover/--popover-foreground`, `--primary/--primary-foreground`, `--secondary/…`, `--muted/…`, `--accent/…`, `--destructive`, `--border`, `--input`, `--ring`, `--chart-1…5`, `--sidebar-*`, and `--radius`.

Map scale steps to them:
- background = neutral 1, foreground = neutral 12
- card = neutral 1 or white; popover = neutral 1
- muted = neutral 3, muted-foreground = neutral 11
- secondary = neutral 3, secondary-foreground = neutral 12
- accent (hover backgrounds in menus) = brand 3 or neutral 4
- primary = brand 9 (or 10 if 9 fails with its text), primary-foreground = white or neutral 12
- border = neutral 6 or 7, input = neutral 8 (input edges need 3:1), ring = brand 8
- destructive = a red at step 9 that passes with white text

Add your own: `--font-display`, `--font-text`, shadows, durations. Map new colours in `@theme inline` (e.g. `--color-success: var(--success)`) so `bg-success` works.

### Worked example: a bike repair shop booking app ("Use" screen, daytime, workshop)
Inputs: base hue 230 (workshop blue-grey), accent hue 55 (safety orange used only for "today" and the main action), contrast normal. Radius 6 (crisp, tool-like). Faces: Barlow Semi Condensed 600 for times and headings, Public Sans for text.

```css
@import "tailwindcss";
@import "@fontsource/barlow-semi-condensed/600.css";
@import "@fontsource-variable/public-sans";

:root {
  --radius: 0.375rem;
  --background: oklch(0.985 0.004 230);
  --foreground: oklch(0.22 0.02 230);
  --card: oklch(1 0 0);
  --card-foreground: oklch(0.22 0.02 230);
  --popover: oklch(1 0 0);
  --popover-foreground: oklch(0.22 0.02 230);
  --primary: oklch(0.52 0.16 45);
  --primary-foreground: oklch(1 0 0);
  --secondary: oklch(0.94 0.008 230);
  --secondary-foreground: oklch(0.22 0.02 230);
  --muted: oklch(0.95 0.006 230);
  --muted-foreground: oklch(0.47 0.02 230);
  --accent: oklch(0.94 0.03 55);
  --accent-foreground: oklch(0.30 0.08 45);
  --destructive: oklch(0.55 0.20 27);
  --border: oklch(0.88 0.01 230);
  --input: oklch(0.62 0.015 230);
  --ring: oklch(0.62 0.15 50);
  --font-display: "Barlow Semi Condensed", sans-serif;
  --font-text: "Public Sans Variable", sans-serif;
  --shadow-low: 0 1px 2px oklch(0.25 0.02 230 / 0.08), 0 2px 6px oklch(0.25 0.02 230 / 0.06);
  --shadow-high: 0 2px 4px oklch(0.25 0.02 230 / 0.08), 0 12px 32px oklch(0.25 0.02 230 / 0.12);
  --ease-out: cubic-bezier(0.16, 1, 0.3, 1);
}

.dark {
  --background: oklch(0.18 0.015 230);
  --foreground: oklch(0.93 0.008 230);
  --card: oklch(0.21 0.015 230);
  --card-foreground: oklch(0.93 0.008 230);
  --popover: oklch(0.24 0.016 230);
  --popover-foreground: oklch(0.93 0.008 230);
  --primary: oklch(0.70 0.15 52);
  --primary-foreground: oklch(0.18 0.03 45);
  --secondary: oklch(0.25 0.015 230);
  --secondary-foreground: oklch(0.93 0.008 230);
  --muted: oklch(0.24 0.012 230);
  --muted-foreground: oklch(0.72 0.015 230);
  --accent: oklch(0.28 0.04 55);
  --accent-foreground: oklch(0.90 0.06 60);
  --destructive: oklch(0.65 0.19 27);
  --border: oklch(0.30 0.015 230);
  --input: oklch(0.52 0.018 230);
  --ring: oklch(0.72 0.14 52);
}

@theme inline {
  --color-background: var(--background);
  --color-foreground: var(--foreground);
  --color-primary: var(--primary);
  --color-primary-foreground: var(--primary-foreground);
  /* …one line per variable… */
  --font-display: var(--font-display);
  --font-sans: var(--font-text);
}
```
Checked: primary with white text is about 5.9:1; muted-foreground on background about 6.5:1; input edge on background about 3.5:1 (light) and 3.4:1 (dark); dark primary with its text about 6.7:1.

### Worked example: a children's reading log ("Use", family, afternoon)
Committed colour plan: grass green field (H 145) owns the top band; four sticker colours at matched L 0.72 C 0.15 (H 25, 85, 230, 310) for book shelves; ink dark plum `oklch(0.28 0.06 320)`. Radius 16, outlines 2px ink. Faces: Baloo 2 for headings, Atkinson Hyperlegible 18px text. Targets 56px.

### Worked example: a cafe landing page ("Sell", warm, lively)
Committed: tomato field `oklch(0.62 0.19 30)` on hero band and footer, white ground elsewhere, leaf green support `oklch(0.55 0.12 150)`, mustard highlight `oklch(0.84 0.15 85)` for price tags only. Radius 2. Display: Gloock; text: Figtree 17px. White text on tomato at L 0.62 is only about 4:1: fine for large text, too low for body text. Darken the band to L 0.55 (about 5.3:1) if it carries small text.

## 9. Re-skin shadcn so it doesn't look stock
- Button: choose height (40 desktop, 44 phone), weight (500–600), radius from the scale, press `scale(0.97)`. One filled variant per view.
- Input: height 40–44, 16px text, border from `--input` (≥ 3:1), focus ring 2px `--ring` with 2px offset.
- Card: use only for separate objects; otherwise remove the wrapper.
- Badge: not a pill by reflex; match the radius scale.
- Tabs, Dialog, Sheet: radius from the scale; sheet from the bottom on phone.
- Icons: lucide is shadcn's default. For a different feel use Phosphor or Tabler, one stroke width.
- Remove `shadow-sm` + `border` together on cards; pick one.
