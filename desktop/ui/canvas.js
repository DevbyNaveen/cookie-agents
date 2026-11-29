// Cookie Canvas: whatever an agent makes, opened in place.
//
// In the chat, a thing an agent made is a card that shows it: the deck's first
// slide, a PDF's first page, a video's frame, a sheet's first rows. A tap
// opens it over the chat, drawn for what it is: slides to flip through and
// present, a PDF's pages, a sheet as a grid to sort and search, a picture to
// zoom, a video or recording playing, a page to read, a web page (shown, and
// run only when asked), code. From there: ask the agent about it (or about one
// slide), save it to this Mac, share a link, look back at earlier versions and
// put one back. The bytes come from wherever the team runs, through short-lived
// signed links (`/f/…`), so it works the same on this Mac, in the cloud, in a
// browser.

const VIEW_LABEL = { slides: "Slides", pdf: "PDF", document: "Document", sheet: "Sheet", image: "Image", video: "Video", audio: "Recording", page: "Page", web: "Web page", code: "Code", text: "Text", file: "File" };
const VIEW_ICON = { slides: "layers", pdf: "file", document: "file", sheet: "chart", image: "eye", video: "wave", audio: "wave", page: "book", web: "globe", code: "blocks", text: "file", file: "file" };
// Links last an hour; ask again well before.
const THING_TTL = 40 * 60 * 1000;

const thingCache = new Map();
/** What a file is, with links to it (`thing`); asked once per agent and path while its links last. */
function thingOf(agentId, src, fresh = false) {
  const key = `${agentId}\u0000${src}`;
  const hit = thingCache.get(key);
  if (!fresh && hit && Date.now() - hit.at < THING_TTL) return hit.p;
  const p = call("thing", { id: agentId, path: src });
  p.catch(() => thingCache.delete(key));
  thingCache.set(key, { at: Date.now(), p });
  return p;
}

const drawCache = new Map();
/** Something drawn from a thing (`pdf`, `pages`, `thumb`, `poster`, `table`): once per version of it. */
function drawOf(agentId, t, what) {
  const key = `${agentId}\u0000${t.spec}\u0000${t.modified}\u0000${t.size}\u0000${what}`;
  const hit = drawCache.get(key);
  if (hit && Date.now() - hit.at < THING_TTL) return hit.p;
  const p = call("thing_draw", { id: agentId, path: t.spec, what });
  p.catch(() => drawCache.delete(key));
  drawCache.set(key, { at: Date.now(), p });
  return p;
}

const furl = (u) => Api.fileUrl(u);

/* ─────────────── cards ─────────────── */

/** A thing as a card in the chat: what it looks like, its name and kind; a tap opens it. */
function thingCard(agentId, src, label) {
  const card = el("button", "thing-card loading");
  card.type = "button";
  const shot = el("div", "thing-shot");
  const foot = el("div", "thing-foot");
  const ic = el("span", "thing-ic");
  ic.append(icon("file"));
  const meta = el("div", "thing-meta");
  const name = el("div", "thing-name", label || String(src).split("/").pop());
  const sub = el("div", "thing-sub", "Opening…");
  meta.append(name, sub);
  const go = el("span", "thing-go");
  go.append(icon("up"));
  foot.append(ic, meta, go);
  card.append(shot, foot);
  card.disabled = true;
  thingOf(agentId, src).then((t) => {
    card.classList.remove("loading");
    card.classList.add(`v-${t.view}`);
    ic.replaceChildren(icon(VIEW_ICON[t.view] ?? "file"));
    name.textContent = label && label !== t.name ? label : t.name;
    sub.textContent = `${VIEW_LABEL[t.view] ?? "File"} · ${humanSize(t.size)}`;
    card.title = t.name;
    card.disabled = false;
    card.onclick = () => openCanvas(agentId, t);
    fillShot(shot, agentId, t, sub);
  }).catch((e) => card.replaceWith(el("span", "md-missing", `${label || src}: ${String(e)}`)));
  return card;
}

/** The card's picture of the thing. */
function fillShot(shot, agentId, t, sub) {
  const img = (url, cls = "") => { const i = el("img", `shot-img ${cls}`); i.alt = ""; i.loading = "lazy"; i.src = furl(url); i.onerror = () => i.replaceWith(glyph(t.view)); return i; };
  switch (t.view) {
    case "image": shot.append(img(t.url, "cover")); break;
    case "video": {
      shot.classList.add("dark");
      const play = el("span", "shot-play"); play.append(icon("wave"));
      if (t.can.poster) drawOf(agentId, t, "poster").then((d) => shot.prepend(img(d.url, "cover"))).catch(() => {});
      else { const vid = el("video", "shot-img cover"); vid.muted = true; vid.preload = "metadata"; vid.src = `${furl(t.url)}#t=0.5`; shot.prepend(vid); }
      shot.append(play);
      break;
    }
    case "slides": case "pdf": case "document":
      if (t.can.thumb) {
        shot.classList.add("paper");
        shot.append(glyph(t.view));
        drawOf(agentId, t, "thumb").then((d) => shot.replaceChildren(img(d.url, "page"))).catch(() => {});
        if (t.view === "slides" && t.can.pages) drawOf(agentId, t, "pages").then((d) => { sub.textContent = `Slides · ${d.count} slide${d.count === 1 ? "" : "s"}`; }).catch(() => {});
      } else shot.append(glyph(t.view));
      break;
    case "sheet":
      shot.classList.add("grid");
      drawOf(agentId, t, "table").then((d) => {
        const s = d.sheets?.[0];
        if (!s?.rows?.length) return shot.append(glyph("sheet"));
        const tb = el("table", "shot-table");
        for (const row of s.rows.slice(0, 6)) { const tr = el("tr"); for (const c of row.slice(0, 5)) tr.append(el("td", null, c)); tb.append(tr); }
        shot.append(tb);
        sub.textContent = `Sheet · ${s.total_rows.toLocaleString()} rows${d.sheets.length > 1 ? ` · ${d.sheets.length} tabs` : ""}`;
      }).catch(() => shot.append(glyph("sheet")));
      break;
    case "page": case "web": {
      const o = t.text ? (t.view === "page" ? pageOutline(t.text) : htmlOutline(t.text)) : { title: null, about: "", sections: [] };
      shot.classList.add("doc");
      shot.append(el("div", "shot-title", o.title || t.name.replace(/\.[^.]+$/, "")));
      if (o.about) shot.append(el("p", "shot-about", o.about));
      if (o.sections.length) shot.append(el("div", "shot-toc", o.sections.slice(0, 4).join(" · ")));
      break;
    }
    case "code": case "text":
      shot.classList.add("code");
      shot.append(el("pre", "shot-code", (t.text ?? "").split("\n").slice(0, 9).join("\n")));
      break;
    default: shot.append(glyph(t.view));
  }
}

function glyph(view) {
  const g = el("div", "shot-glyph");
  g.append(icon(VIEW_ICON[view] ?? "file"), el("span", null, VIEW_LABEL[view] ?? "File"));
  return g;
}

/* ─────────────── the canvas ─────────────── */

let canvas = null; // { agentId, t, version, keys, slide, pages }

/** Open a thing over the chat. `version`: an earlier version being looked at ({checkpoint, at, what}). */
async function openCanvas(agentId, t, version = null) {
  const v = $("doc-view");
  if (canvas?.keys) removeEventListener("keydown", canvas.keys, true);
  canvas = { agentId, t, version, keys: null, slide: 0, pages: null };
  v.dataset.canvas = t.spec;
  delete v.dataset.made;
  delete v.dataset.board;

  const head = el("div", "doc-head canvas-head");
  const pill = el("div", "pill doc-pill canvas-pill");
  pill.append(icon(VIEW_ICON[t.view] ?? "file"), el("span", "canvas-title", t.name), el("small", "canvas-kind", `${VIEW_LABEL[t.view] ?? "File"} · ${humanSize(t.size)}`));
  const acts = el("div", "doc-acts canvas-acts");
  const ask = el("button", "pill doc-btn", "Ask");
  ask.type = "button";
  ask.title = "Ask the agent about this";
  ask.onclick = () => askAbout(t, canvas?.pages ? canvas.slide + 1 : null);
  acts.append(ask);
  if (t.can?.versions) {
    const hist = el("button", "pill doc-btn act-wide", "Versions");
    hist.type = "button";
    hist.onclick = (e) => { e.stopPropagation(); showVersions(acts, agentId, t); };
    acts.append(hist);
  }
  const save = saveButton(t);
  save.classList.add("act-wide", "save-btn");
  acts.append(save);
  const more = el("button", "round soft doc-more");
  more.type = "button";
  more.setAttribute("aria-label", "More");
  more.append(icon("more"));
  more.onclick = (e) => { e.stopPropagation(); moreMenu(acts, agentId, t); };
  const x = el("button", "round soft doc-x");
  x.type = "button";
  x.setAttribute("aria-label", "Close");
  x.append(icon("x"));
  x.onclick = closePage;
  acts.append(more, x);
  head.append(pill, acts);

  const parts = [head];
  if (version) {
    const bar = el("div", "canvas-version");
    const when = version.at ? new Date(version.at * 1000).toLocaleString(undefined, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" }) : "";
    bar.append(el("span", null, `As it was ${when ? `on ${when}` : `at checkpoint ${version.checkpoint}`}${version.what ? ` · ${version.what}` : ""}`));
    const now = button("Back to now", "quiet small", async () => openCanvas(agentId, await thingOf(agentId, t.spec.replace(/@\d+\//, "/"), true)));
    let armed = false;
    const restore = button("Put this version back", "primary small", async () => {
      if (!armed) { armed = true; restore.textContent = "Put it back? Click again"; setTimeout(() => { armed = false; restore.textContent = "Put this version back"; }, 4000); return; }
      try {
        const r = await call("thing_restore", { id: agentId, path: t.spec.replace(/@\d+\//, "/"), checkpoint: version.checkpoint });
        toast("Put back", `${r.restored} is as it was. What it was a moment ago is kept as checkpoint ${r.undo_checkpoint}.`, "good");
        openCanvas(agentId, await thingOf(agentId, t.spec.replace(/@\d+\//, "/"), true));
      } catch (e) { toast("Couldn't put it back", String(e), "error"); }
    });
    bar.append(box("div", "canvas-version-acts", now, restore));
    parts.push(bar);
  }
  const body = el("div", `doc-body canvas-body view-${t.view}`);
  parts.push(body);
  v.replaceChildren(...parts);
  v.hidden = false;
  $("chat").classList.add("doc-open");
  requestAnimationFrame(() => v.classList.add("open"));
  body.append(el("div", "canvas-loading", "Opening…"));
  try { await drawBody(body, agentId, t); }
  catch (e) { body.replaceChildren(canvasNote(String(e), t)); }
}

function canvasNote(text, t) {
  const n = el("div", "canvas-note");
  n.append(icon(VIEW_ICON[t?.view] ?? "file"), el("p", null, text));
  if (t) n.append(saveButton(t));
  return n;
}

async function drawBody(body, agentId, t) {
  const done = (...nodes) => body.replaceChildren(...nodes);
  switch (t.view) {
    case "slides": {
      if (t.can.pages) return slidesViewer(body, agentId, t, await drawOf(agentId, t, "pages"));
      if (t.can.pdf) return done(await pdfFrame((await drawOf(agentId, t, "pdf")).url, t.name));
      if (t.can.thumb) {
        const d = await drawOf(agentId, t, "thumb");
        const img = el("img", "canvas-first"); img.src = furl(d.url); img.alt = t.name;
        return done(img, canvasNote("This is the first slide. Showing every slide here needs LibreOffice on the computer your team runs on.", t));
      }
      return done(canvasNote("Slides open here once the computer your team runs on has LibreOffice. Save it to open it in Keynote or PowerPoint.", t));
    }
    case "document": {
      if (t.can.pdf) return done(await pdfFrame((await drawOf(agentId, t, "pdf")).url, t.name));
      if (t.can.thumb) { const d = await drawOf(agentId, t, "thumb"); const img = el("img", "canvas-first"); img.src = furl(d.url); return done(img, canvasNote("The first page. The whole document opens here once your team's computer has LibreOffice.", t)); }
      return done(canvasNote("Documents open here once your team's computer has LibreOffice.", t));
    }
    case "pdf": return done(await pdfFrame(t.url, t.name));
    case "sheet": return sheetViewer(body, agentId, t, await drawOf(agentId, t, "table"));
    case "image": return imageViewer(body, t);
    case "video": {
      const vid = el("video", "canvas-video");
      vid.controls = true; vid.playsInline = true; vid.preload = "metadata"; vid.src = furl(t.url);
      if (t.can.poster) drawOf(agentId, t, "poster").then((d) => { vid.poster = furl(d.url); }).catch(() => {});
      vid.onerror = () => done(canvasNote("This video can't be played here. Save it to play it in its own app.", t));
      return done(vid);
    }
    case "audio": {
      const wrap = el("div", "canvas-audio");
      const ic = el("div", "canvas-audio-ic"); ic.append(icon("wave"));
      const au = el("audio"); au.controls = true; au.preload = "metadata"; au.src = furl(t.url);
      wrap.append(ic, el("div", "canvas-audio-name", t.name), au);
      return done(wrap);
    }
    case "page": {
      if (t.text == null) return done(canvasNote("This page is too large to show here.", t));
      const page = el("article", "doc-page md");
      page.innerHTML = Md.render(t.text);
      hydrateMd(page, agentId);
      return done(page);
    }
    case "web": return webViewer(body, t);
    case "code": case "text": return codeViewer(body, t);
    default: return done(canvasNote("Cookie can't show this kind of file here. Save it to open it in its own app.", t));
  }
}

/** A PDF in the system's own viewer (text to select, search, zoom), from its bytes. */
async function pdfFrame(url, title) {
  const r = await fetch(furl(url));
  if (!r.ok) throw `The PDF didn't load (${r.status}).`;
  const blob = new Blob([await r.arrayBuffer()], { type: "application/pdf" });
  const frame = el("iframe", "doc-pdf canvas-pdf");
  frame.title = title;
  frame.src = URL.createObjectURL(blob);
  return frame;
}

/* slides: a stage, a strip of slides, arrows, presenting */
function slidesViewer(body, agentId, t, d) {
  const pages = d.pages || [];
  if (!pages.length) return body.replaceChildren(canvasNote("The deck has no slides to show.", t));
  canvas.pages = pages;
  const wrap = el("div", "slides");
  const strip = el("div", "slides-strip");
  const stage = el("div", "slides-stage");
  const img = el("img", "slides-img");
  img.alt = "";
  const prev = el("button", "round soft slides-nav prev"); prev.type = "button"; prev.setAttribute("aria-label", "Previous slide"); prev.append(icon("up"));
  const next = el("button", "round soft slides-nav next"); next.type = "button"; next.setAttribute("aria-label", "Next slide"); next.append(icon("up"));
  const count = el("div", "slides-count");
  const present = button("Present", "quiet small slides-present", () => presentSlides(pages, canvas.slide, t.name));
  const askSlide = button("Ask about this slide", "quiet small", () => askAbout(t, canvas.slide + 1));
  stage.append(img, prev, next);
  const bar = el("div", "slides-bar");
  bar.append(count, box("div", "slides-bar-acts", askSlide, present));
  const thumbs = pages.map((u, i) => {
    const b = el("button", "slides-thumb");
    b.type = "button";
    const ti = el("img"); ti.loading = i < 12 ? "eager" : "lazy"; ti.alt = `Slide ${i + 1}`; ti.src = furl(u);
    b.append(ti, el("span", null, String(i + 1)));
    b.onclick = () => go(i);
    return b;
  });
  strip.append(...thumbs);
  const go = (i) => {
    canvas.slide = Math.max(0, Math.min(pages.length - 1, i));
    img.src = furl(pages[canvas.slide]);
    count.textContent = `Slide ${canvas.slide + 1} of ${pages.length}`;
    thumbs.forEach((b, j) => b.classList.toggle("on", j === canvas.slide));
    // Keep the current slide in view in the strip, without moving anything else.
    // (A column beside the slide in a wide window, a row under it in a narrow one.)
    const tb = thumbs[canvas.slide];
    const across = getComputedStyle(strip).flexDirection === "row";
    const [pos, size, scroll, view] = across ? ["offsetLeft", "offsetWidth", "scrollLeft", "clientWidth"] : ["offsetTop", "offsetHeight", "scrollTop", "clientHeight"];
    const at = tb[pos];
    if (at < strip[scroll]) strip[scroll] = at - 8;
    else if (at + tb[size] > strip[scroll] + strip[view]) strip[scroll] = at + tb[size] - strip[view] + 8;
    prev.disabled = canvas.slide === 0;
    next.disabled = canvas.slide === pages.length - 1;
    // The next slide, ready before it is asked for.
    if (pages[canvas.slide + 1]) { const pre = new Image(); pre.src = furl(pages[canvas.slide + 1]); }
  };
  prev.onclick = () => go(canvas.slide - 1);
  next.onclick = () => go(canvas.slide + 1);
  img.onclick = () => go(canvas.slide + 1);
  canvas.keys = (e) => {
    // Typing goes to the message box; with it empty, the arrows move through the slides.
    const a = document.activeElement;
    if ($("doc-view").hidden || document.querySelector("dialog[open]") || (/^(INPUT|TEXTAREA)$/.test(a?.tagName ?? "") && a.value)) return;
    const to = { ArrowRight: 1, ArrowDown: 1, PageDown: 1, " ": 1, ArrowLeft: -1, ArrowUp: -1, PageUp: -1 }[e.key];
    if (to) { e.preventDefault(); go(canvas.slide + to); }
    else if (e.key === "Home") { e.preventDefault(); go(0); }
    else if (e.key === "End") { e.preventDefault(); go(pages.length - 1); }
    else if (e.key === "f" || e.key === "F5") { e.preventDefault(); presentSlides(pages, canvas.slide, t.name); }
  };
  addEventListener("keydown", canvas.keys, true);
  wrap.append(strip, box("div", "slides-main", stage, bar));
  body.replaceChildren(wrap);
  go(0);
}

/** The deck on the whole screen: arrows and a click move on, Esc ends. */
function presentSlides(pages, start, title) {
  const v = el("div", "present");
  v.setAttribute("role", "dialog");
  v.setAttribute("aria-label", `Presenting ${title}`);
  const img = el("img");
  const n = el("div", "present-count");
  let i = start;
  const show = () => { img.src = furl(pages[i]); n.textContent = `${i + 1} / ${pages.length}`; if (pages[i + 1]) { const p = new Image(); p.src = furl(pages[i + 1]); } };
  const close = () => { removeEventListener("keydown", onKey, true); if (document.fullscreenElement) document.exitFullscreen?.().catch(() => {}); v.remove(); if (canvas?.pages) canvas.slide = i; };
  const onKey = (e) => {
    e.stopPropagation();
    if (e.key === "Escape") { e.preventDefault(); return close(); }
    const to = { ArrowRight: 1, ArrowDown: 1, PageDown: 1, " ": 1, Enter: 1, ArrowLeft: -1, ArrowUp: -1, PageUp: -1, Backspace: -1 }[e.key];
    if (to) { e.preventDefault(); i = Math.max(0, Math.min(pages.length - 1, i + to)); show(); }
  };
  v.onclick = (e) => { i = Math.min(pages.length - 1, i + (e.clientX < innerWidth / 4 ? -1 : 1)); if (i < 0) i = 0; show(); };
  v.append(img, n);
  document.body.append(v);
  addEventListener("keydown", onKey, true);
  show();
  v.requestFullscreen?.().catch(() => {});
}

/* sheets: tabs, a grid with its header kept in view, sort by a column, search the rows */
function sheetViewer(body, agentId, t, d) {
  const sheets = d.sheets || [];
  if (!sheets.length) return body.replaceChildren(canvasNote("The sheet is empty.", t));
  const wrap = el("div", "sheet-view");
  const tools = el("div", "sheet-tools");
  const tabs = el("div", "sheet-tabs");
  const find = input("", "Search the rows");
  find.classList.add("sheet-find");
  const foot = el("div", "sheet-foot");
  const scroller = el("div", "sheet-scroll");
  let at = 0, sortCol = -1, sortDir = 1;
  const num = (s) => { const x = Number(String(s).replace(/[, $€£%]/g, "")); return s !== "" && Number.isFinite(x) ? x : null; };
  const draw = () => {
    const s = sheets[at];
    const [header, ...rows] = s.rows.length ? s.rows : [[]];
    const q = find.value.trim().toLowerCase();
    let shown = q ? rows.filter((r) => r.some((c) => c.toLowerCase().includes(q))) : rows.slice();
    if (sortCol >= 0) shown.sort((a, b) => { const x = num(a[sortCol]), y = num(b[sortCol]); return sortDir * (x != null && y != null ? x - y : String(a[sortCol]).localeCompare(String(b[sortCol]), undefined, { numeric: true })); });
    const tb = el("table", "sheet-grid");
    const thead = el("thead");
    const htr = el("tr");
    htr.append(el("th", "rownum", ""));
    header.forEach((h, i) => {
      const th = el("th", null);
      const b = el("button", null, h || colName(i));
      b.type = "button";
      b.title = "Sort by this column";
      if (i === sortCol) b.dataset.sort = sortDir > 0 ? "up" : "down";
      b.onclick = () => { if (sortCol === i) sortDir = -sortDir; else { sortCol = i; sortDir = 1; } draw(); };
      th.append(b);
      htr.append(th);
    });
    thead.append(htr);
    const tbody = el("tbody");
    for (const [i, r] of shown.slice(0, 2000).entries()) {
      const tr = el("tr");
      tr.append(el("td", "rownum", String(i + 1)));
      for (const c of r) { const td = el("td", num(c) != null ? "n" : null, c); tr.append(td); }
      tbody.append(tr);
    }
    tb.append(thead, tbody);
    scroller.replaceChildren(tb);
    foot.textContent = `${q ? `${shown.length.toLocaleString()} of ` : ""}${rows.length.toLocaleString()} rows${s.cut ? ` (the first ${s.rows.length.toLocaleString()} of ${s.total_rows.toLocaleString()} shown; save it for all)` : ""}${shown.length > 2000 ? " · the first 2,000 matching are listed" : ""}`;
  };
  sheets.forEach((s, i) => {
    const b = el("button", "sheet-tab", s.name);
    b.type = "button";
    b.onclick = () => { at = i; sortCol = -1; [...tabs.children].forEach((c, j) => c.classList.toggle("on", j === i)); draw(); };
    tabs.append(b);
  });
  tabs.firstChild?.classList.add("on");
  find.oninput = () => draw();
  tools.append(sheets.length > 1 ? tabs : el("span"), find);
  wrap.append(tools, scroller, foot);
  body.replaceChildren(wrap);
  draw();
}
const colName = (i) => { let s = ""; i += 1; while (i > 0) { const m = (i - 1) % 26; s = String.fromCharCode(65 + m) + s; i = Math.floor((i - 1) / 26); } return s; };

/* pictures: fit to the window, scroll or pinch to zoom, drag to move, double-click for actual size */
function imageViewer(body, t) {
  const wrap = el("div", "image-view");
  const img = el("img");
  img.alt = t.name;
  img.src = furl(t.url);
  img.draggable = false;
  let scale = 1, x = 0, y = 0, drag = null;
  const apply = () => { img.style.transform = `translate(${x}px, ${y}px) scale(${scale})`; wrap.classList.toggle("zoomed", scale > 1.01); };
  wrap.onwheel = (e) => { e.preventDefault(); const k = Math.exp(-e.deltaY * 0.0022); scale = Math.max(0.5, Math.min(12, scale * k)); if (scale <= 1.01) { x = 0; y = 0; } apply(); };
  wrap.ondblclick = () => { scale = scale > 1.01 ? 1 : Math.max(2, img.naturalWidth / img.clientWidth); x = 0; y = 0; apply(); };
  wrap.onpointerdown = (e) => { if (scale <= 1.01) return; drag = { sx: e.clientX - x, sy: e.clientY - y }; wrap.setPointerCapture(e.pointerId); };
  wrap.onpointermove = (e) => { if (!drag) return; x = e.clientX - drag.sx; y = e.clientY - drag.sy; apply(); };
  wrap.onpointerup = () => { drag = null; };
  img.onerror = () => body.replaceChildren(canvasNote("The picture didn't load.", t));
  wrap.append(img);
  body.replaceChildren(wrap);
}

/* web pages: shown with nothing running; run in a sealed frame only when asked */
function webViewer(body, t) {
  if (t.text == null) return body.replaceChildren(canvasNote("This page is too large to show here.", t));
  const wrap = el("div", "web-view");
  const bar = el("div", "web-bar");
  const frame = el("iframe", "doc-html canvas-web");
  frame.title = t.name;
  frame.setAttribute("referrerpolicy", "no-referrer");
  const show = (run) => {
    // Shown: no scripts, nothing fetched. Run: its own scripts in a sealed frame that can't reach
    // Cookie, your files, or the internet.
    frame.setAttribute("sandbox", run ? "allow-scripts" : "");
    const csp = run
      ? "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:"
      : "default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:";
    frame.srcdoc = `<meta http-equiv="Content-Security-Policy" content="${csp}">` + t.text;
    toggle.textContent = run ? "Stop it" : "Run it";
    note.textContent = run ? "Running in a sealed frame: it can't reach Cookie, your files or the internet." : "Shown as it looks. Nothing in it runs.";
  };
  const note = el("span", "web-note");
  let running = false;
  const toggle = button("Run it", "quiet small", () => { running = !running; show(running); });
  bar.append(note, toggle);
  wrap.append(bar, frame);
  body.replaceChildren(wrap);
  show(false);
}

/* code and text: line numbers, JSON laid out, wrap on demand */
function codeViewer(body, t) {
  if (t.text == null) return body.replaceChildren(canvasNote("This file is too large to show here.", t));
  let text = t.text;
  if (/\.json$/i.test(t.name)) { try { text = JSON.stringify(JSON.parse(text), null, 2); } catch {} }
  const wrap = el("div", "code-view");
  const bar = el("div", "code-bar");
  const lines = text.split("\n");
  bar.append(el("span", null, `${lines.length.toLocaleString()} lines`));
  const pre = el("pre", "code-lines");
  const frag = document.createDocumentFragment();
  for (const l of lines.slice(0, 20000)) frag.append(el("code", null, l || " "));
  pre.append(frag);
  bar.append(button("Wrap lines", "quiet small", (e) => { pre.classList.toggle("wrap"); e.target.textContent = pre.classList.contains("wrap") ? "Don't wrap" : "Wrap lines"; }),
    button("Copy", "quiet small", () => navigator.clipboard.writeText(t.text).then(() => toast("Copied", t.name))));
  wrap.append(bar, pre);
  body.replaceChildren(wrap);
}

/* ─────────────── actions ─────────────── */

/** Point the agent at this thing (or one slide of it): the message box says what it's about. */
function askAbout(t, slide) {
  const box = $("input");
  if (!box) return;
  const about = slide ? `About slide ${slide} of ${t.name}: ` : `About ${t.name}: `;
  box.value = about + box.value.replace(/^About (slide \d+ of )?[^:]+: /, "");
  box.dispatchEvent(new Event("input", { bubbles: true }));
  box.focus();
  box.setSelectionRange(box.value.length, box.value.length);
}

/** Save to this Mac (Downloads/Cookie), then open it there; in a browser, download it. */
function saveButton(t) {
  if (Api.web) {
    const a = el("a", "pill doc-btn", "Download");
    a.href = furl(t.download);
    a.setAttribute("download", t.name);
    return a;
  }
  const b = el("button", "pill doc-btn", "Save to Mac");
  b.type = "button";
  let saved = null;
  b.onclick = async (e) => {
    e.stopPropagation();
    if (saved) return Api.openSaved(saved).catch((err) => Api.openSaved(saved, true).catch(() => toast("Couldn't open it", String(err), "error")));
    b.disabled = true; b.textContent = "Saving…";
    try {
      saved = await Api.saveFile(t.url, t.name);
      b.textContent = "Open";
      b.title = saved;
      toast("Saved to your Mac", `Downloads › Cookie › ${saved.split("/").pop()}`, "good");
    } catch (err) {
      b.textContent = "Save to Mac";
      toast("Couldn't save it", String(err), "error");
    }
    b.disabled = false;
  };
  return b;
}

function popMenu(acts, items, cls = "") {
  acts.querySelector(".doc-menu")?.remove();
  const menu = el("div", `pop menu doc-menu ${cls}`);
  for (const it of items) {
    if (it === "-") { menu.append(el("hr")); continue; }
    const [label, fn, sub] = it;
    const b = el("button", null);
    b.type = "button";
    b.append(el("span", null, label));
    if (sub) b.append(el("small", null, sub));
    b.onclick = (e) => { e.stopPropagation(); menu.remove(); fn(); };
    menu.append(b);
  }
  acts.append(menu);
  // Esc closes the menu first; the next Esc closes the canvas.
  const onKey = (e) => { if (e.key === "Escape" && menu.isConnected) { e.preventDefault(); e.stopImmediatePropagation(); menu.remove(); } };
  addEventListener("keydown", onKey, true);
  new MutationObserver((_, o) => { if (!menu.isConnected) { removeEventListener("keydown", onKey, true); o.disconnect(); } }).observe(acts, { childList: true });
  setTimeout(() => addEventListener("click", () => menu.remove(), { once: true }), 0);
  return menu;
}

function moreMenu(acts, agentId, t) {
  const items = [];
  // In a narrow window these leave the bar for this menu.
  const narrow = getComputedStyle(acts.querySelector(".act-wide") ?? acts).display === "none";
  if (narrow) {
    if (!Api.web) items.push(["Save to Mac", () => acts.querySelector(".save-btn")?.click()]);
    if (t.can?.versions) items.push(["Versions", () => showVersions(acts, agentId, t)]);
    items.push("-");
  }
  items.push(
    ["Copy a link to share", async () => {
      try { const r = await call("thing_share", { id: agentId, path: t.spec }); await navigator.clipboard.writeText(r.url); toast("Link copied", `Anyone with it can open ${t.name} for ${r.expires_in_days} days.`, "good"); }
      catch (e) { toast("Couldn't make a link", String(e), "error"); }
    }, "Works for a week"]);
  if (t.text != null) items.push(["Copy its text", () => navigator.clipboard.writeText(t.text).then(() => toast("Copied", t.name))]);
  if (!Api.web && t.view === "slides" && canvas?.pages) items.push(["Present", () => presentSlides(canvas.pages, canvas.slide, t.name), "Full screen · F"]);
  items.push("-", ["Download", () => { const a = el("a"); a.href = furl(t.download); a.download = t.name; document.body.append(a); a.click(); a.remove(); }]);
  popMenu(acts, items);
}

async function showVersions(acts, agentId, t) {
  const menu = popMenu(acts, [["Loading versions…", () => {}]], "versions-menu");
  try {
    const r = await call("thing_versions", { id: agentId, path: t.spec.replace(/@\d+\//, "/") });
    const list = r.versions || [];
    menu.replaceChildren(el("div", "menu-title", list.length > 1 ? `${list.length} versions` : "Only this version so far"));
    for (const ver of list) {
      const b = el("button", null);
      b.type = "button";
      const when = ver.at ? new Date(ver.at * 1000).toLocaleString(undefined, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" }) : "";
      b.append(el("span", null, ver.checkpoint == null ? "Now" : ver.what || `Checkpoint ${ver.checkpoint}`), el("small", null, when));
      if ((ver.checkpoint ?? null) === (canvas?.version?.checkpoint ?? null)) b.classList.add("on");
      b.onclick = async (e) => {
        e.stopPropagation();
        menu.remove();
        const th = await thingOf(agentId, ver.spec, true);
        openCanvas(agentId, th, ver.checkpoint == null ? null : ver);
      };
      menu.append(b);
    }
  } catch (e) { menu.replaceChildren(el("div", "menu-title", String(e))); }
}

/** A job finished: if what is open changed, draw it again, newest. */
async function canvasJobDone(agentId) {
  if (!canvas || canvas.agentId !== agentId || canvas.version || $("doc-view").hidden || $("doc-view").dataset.canvas !== canvas.t.spec) return;
  try {
    const t = await thingOf(agentId, canvas.t.spec, true);
    if (t.modified !== canvas.t.modified || t.size !== canvas.t.size) {
      const slide = canvas.slide;
      await openCanvas(agentId, t);
      if (canvas.pages && slide) canvas.slide = Math.min(slide, canvas.pages.length - 1);
      toast("Updated", `${t.name} changed; this is the new version.`, "good");
    }
  } catch {}
}

/** The canvas closed: its keys go with it. */
function canvasClosed() {
  if (canvas?.keys) removeEventListener("keydown", canvas.keys, true);
  canvas = null;
  delete $("doc-view").dataset.canvas;
}
