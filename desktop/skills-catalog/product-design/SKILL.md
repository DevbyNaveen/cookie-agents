---
name: product-design
description: "Design apps and sites to the person's own taste: short intake, a written brief, real tokens, then look, check and fix."
version: 1.0.0
author: Enkeon
license: Apache-2.0
metadata:
  cookie:
    tags: [design, ui, taste, theme, tailwind, shadcn, anti-ai-slop, frontend]
    category: software
    related_skills: [ship-review]
---

# Product design: build to this person's taste

AI-made screens look alike because every open choice falls to the same default. The cure: decide each choice from this person's world, write the choices down, then check the screenshots. Any rule below may be broken when the person asks for it.

## 1. Know what kind of screen it is
- **Use** (app, dashboard, tool, admin): clear, calm, dense enough. Personality comes from type, colour, density and one signature move. Controls stay standard.
- **Sell** (landing, pricing, waitlist): the first screen says what it is, shows the real thing working and has one clear action.
- **Read** (docs, blog, help): calm column, 60–75 characters a line, 16–18px text.
- **Show** (portfolio, event, game, gallery): boldness allowed. Spend it on one thing.

If the project already has a look (AGENTS.md design brief, logo, earlier screens), extend it. Don't reinvent it.

## 2. Learn their taste
1. **Look first.** project_recall (if you have it) for a saved style. Read their words for nouns of their world (salon, bakery, climbing gym), who uses it, where, and mood words.
2. **Pictures in /root/uploads/.** Read each one as a design system, not as content: 5–6 colours with roles and rough share of area, type feel (serif, rounded, condensed, hand-made), shapes (round or sharp), density, texture, era. A UI screenshot: measure radius, base font size, spacing, border vs shadow. A logo: copy it into the project (`public/`), never redraw or recolour it, and take the brand colours from it. A reference site: take its principles (density, radius, type kind, colour plan), never its layout and branding.
3. **Ask only if you still lack direction**: one form, at most 3 questions, choices not essays. Skip it when they gave a style, a reference or pictures. Say what you inferred in one line instead.

```form
Who uses it most?: choice(Me at a desk, Customers on their phone, A team at work, Kids or families)
How should it feel?*: choice(Calm and clear, Warm and friendly, Bold and lively, Premium and quiet)
Anything to match?: text
submit: Start building
```
Never ask for colours as codes or fonts by name. If they don't answer, go on and state your guess.

## 3. Write the brief before code
Put a ~150-word **Design brief** in AGENTS.md:
```
KIND: Use · SCENE: salon owner on a phone between clients, bright room
IDEA: the paper appointment book on the front desk
REFUSES: white SaaS dashboard, blue buttons, card grid
COLOUR: base hue 250, accent hue 95 (marker yellow), contrast normal
  ground #FAFBFD ink #1F2733 ink-2 #5B6472 primary #2F4F8F accent #E9C531
TYPE: Atkinson Hyperlegible 16/20/28/36, weights 400/600
SHAPE: radius 6/10, 1px rules not cards, shadow only on popovers
SPACING: 4px base, groups 8–12, sections 48
SIGNATURE: today's column highlighted like a marker stroke
MOTION: 150ms feedback only
```
Then the test: **would a similar prompt from someone else land on this same brief?** If yes, change the generic part (usually colour, type or layout) and write why. Save the chosen style with project_remember so the next app starts from it.

## 4. Hard rules
- **Theme from 3 inputs**: base hue, accent hue, contrast. Make 12-step scales in OKLCH and map them to every shadcn variable for light and dark (references/tokens.md). Neutrals tinted 0.005–0.02 chroma toward the base hue. Never ship shadcn's grey default primary.
- **Light or dark** comes from the scene (night use, dim room), never the category.
- **Contrast**: body text ≥ 4.5:1; large text, icons, input borders and focus rings ≥ 3:1. Compute it; don't guess.
- **Type**: at most 2 families. Body 16px (17–18 for reading), nothing under 13px, inputs 16px. 4–6 sizes, each step ≥ 1.2×. Line height 1.5–1.7 body, 1.05–1.2 headings. Lines 45–75 characters. `text-wrap: balance` on headings.
- **Spacing**: 4px scale only (4 8 12 16 24 32 48 64 96). Space inside a group about half the space between groups. More space above a heading than below.
- **Radius**: a scale with meaning (e.g. 4 inputs, 8 buttons and cards, 16 sheets). Inner radius = outer minus padding.
- **Depth**: one language, borders or shadows. Shadows: 2 layers, offset down, tinted to the ground hue.
- **Motion**: 100–150ms feedback, 150–300ms state, 300–400ms overlays. Ease-out `cubic-bezier(0.16,1,0.3,1)`. Animate only transform and opacity. Honour reduced motion. At most one designed moment.
- **States**: every control has hover, focus-visible, active, disabled, loading. Every data view has loading, empty, error, full, and too-long.
- **Copy**: their words, sentence case, buttons say verb + thing ("Book a visit"). No buzzwords. No made-up reviews, logos, counts or prices.
- **Targets** 44px on phone. No sideways scroll at 320px.
- **Tokens only**: feature code uses `bg-primary` and similar, never raw `bg-indigo-500`.

## 5. The tells to kill (full list: references/tells.md)
- Purple-to-blue gradients, neon on black, cream + serif + rust → colours from their world, flat and committed.
- Gradient text or one coloured word in a headline → one colour, let words work.
- Tiny all-caps label above every heading, "New" pill over the hero → delete.
- Identical icon-in-a-square feature cards, bento by reflex → show the feature in use, shape by content.
- Cards inside cards, coloured left border on cards → space, rules, a tint.
- Fade-up on every section, hover-lift on every card → one moment, feedback only.
- Emoji as icons → one icon set, one stroke width.
- Inter / Roboto / Space Grotesk by reflex → a face picked for this subject.
- Stock shadcn look (zinc, rounded-md, shadow-sm) → re-skin tokens and shapes.
- "Trusted by" logos, 5-star rows, "10,000+ users" → only real proof, or no section.
- Everything centred → one strong left edge.

## 6. Build, look, fix
1. Tokens and fonts first (one theme file), then the layout shell, then screens with real-looking content in their language. Mark sample data once.
2. Make the one memorable thing; keep the rest quiet.
3. Screenshot with parallax_vault_page: device "desktop" (1280 wide) and "phone" (390), plus `dark: true` if there is a dark theme.
4. Run the checks: the 5-second test (what it is, for whom, what to do), "cover the name: could any product use this?", the tells, the hard rules.
5. Fix all you found in one batch, look again. **At most 2 rounds**; then say plainly what is still open.
6. Before saying done, load the `ship-review` skill.

## References (skill_view product-design with file_path)
- references/tells.md: 44 tells, each with its fix.
- references/tokens.md: building a full theme, worked examples, shadcn re-skin.
- references/directions.md: 7 starting directions with values; reading style from pictures and sites.
- references/craft.md: components, layout, motion, images, copy, states, phone, accessibility, polish.
