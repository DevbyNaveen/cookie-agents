// Cookie's eyes on an app: opens a page in the vault's own browser, does a few steps the way a
// person would, and says what happened: what the page shows, what went wrong, and a picture.
// Run as `node eyes.mjs request.json`; answers with one line of JSON.
import { readFile, rename, stat } from 'node:fs/promises';
import { chromium } from 'playwright';

const req = JSON.parse(await readFile(process.argv[2], 'utf8'));
// What is found so far is always answered: past this, no new step begins.
const LIMIT = 28000;
const began = Date.now();
const STATE = '/opt/cookie-eyes/state.json';
const problems = [];
const problem = (kind, text) => {
  const line = `${kind}: ${String(text).replace(/\s+/g, ' ').slice(0, 400)}`;
  if (problems.length < 40 && !problems.includes(line)) problems.push(line);
};
const answer = (o) => process.stdout.write(JSON.stringify(o) + '\n');

let browser;
try {
  browser = await chromium.launch({ args: ['--no-sandbox'] });
  const phone = req.device === 'phone';
  const kept = !req.fresh && (await stat(STATE).then(() => true, () => false));
  const settings = {
    viewport: phone ? { width: 390, height: 844 } : { width: 1280, height: 800 },
    isMobile: phone, hasTouch: phone, colorScheme: req.dark ? 'dark' : 'light',
    ignoreHTTPSErrors: true,
  };
  // Saved sign-ins that can't be read are left out, not a reason to fail.
  const context = await browser.newContext({ ...settings, ...(kept ? { storageState: STATE } : {}) }).catch(() => browser.newContext(settings));
  // This browser is for the app in this machine: a page never leaves it, whatever it links to.
  // What a page loads (fonts, scripts, an API) may come from elsewhere.
  const here = (u) => { try { const { protocol, hostname: h } = new URL(u); return protocol === 'about:' || protocol === 'data:' || protocol === 'blob:' || h === 'localhost' || h.endsWith('.localhost') || h === '127.0.0.1' || h === '[::1]' || h === '0.0.0.0'; } catch { return false; } };
  await context.route('**/*', (route) => {
    const r = route.request();
    if (r.isNavigationRequest() && !here(r.url())) { problem('stopped', `the page tried to go to ${r.url()}, outside this machine`); return route.abort(); }
    return route.continue();
  });
  let page = await context.newPage();
  let open = 0, last = Date.now();
  const watch = (page) => {
  page.setDefaultTimeout(6000);
  for (const [ev, n] of [['request', 1], ['requestfinished', -1], ['requestfailed', -1]]) page.on(ev, () => { open = Math.max(0, open + n); last = Date.now(); });
  page.on('console', (m) => { if (['error', 'warning'].includes(m.type())) problem(`console ${m.type()}`, m.text()); });
  page.on('pageerror', (e) => problem('script error', e.message));
  page.on('requestfailed', (r) => { const why = r.failure()?.errorText ?? ''; if (why !== 'net::ERR_ABORTED') problem('request failed', `${r.method()} ${r.url()} ${why}`); });
  page.on('response', (r) => { if (r.status() >= 400) problem(`answered ${r.status()}`, `${r.request().method()} ${r.url()}`); });
  // A page's own "are you sure?" is answered yes, and said.
  page.on('dialog', (d) => { problem(`dialog ${d.type()}`, d.message()); d.accept().catch(() => {}); });
  };
  watch(page);
  // A link that opens a new tab: the steps go on there.
  context.on('page', (p) => { if (p !== page) { watch(p); page = p; } });

  const find = (s) => {
    // Only what can be seen: a hidden copy (a closed menu, a phone layout) is never what is meant.
    const seen = (l) => l.filter({ visible: true });
    if (s.css) return seen(page.locator(s.css));
    if (s.role) return seen(page.getByRole(s.role, s.name ? { name: s.name } : {}));
    if (s.label) return seen(page.getByLabel(s.label));
    if (s.placeholder) return seen(page.getByPlaceholder(s.placeholder));
    if (s.text) return seen(page.getByText(s.text));
    throw new Error('say what with: css, role and name, label, placeholder or text');
  };
  const settle = async () => {
    await page.waitForLoadState('load', { timeout: 8000 }).catch(() => {});
    // Until nothing has been asked for or answered for a moment: what a click started counts too.
    const until = Date.now() + 3000;
    await page.waitForTimeout(150);
    while (Date.now() < until && (open > 0 || Date.now() - last < 350)) await page.waitForTimeout(50);
  };
  const DO = {
    open: async (s) => { await page.goto(s.url, { waitUntil: 'domcontentloaded', timeout: 15000 }); await settle(); },
    click: async (s) => { await find(s).first().click(); await settle(); },
    fill: async (s) => { await find(s).first().fill(String(s.value ?? '')); },
    check: async (s) => { await find(s).first().setChecked(s.value !== false); },
    select: async (s) => { await find(s).first().selectOption(String(s.value ?? '')); },
    press: async (s) => { if (s.css || s.role || s.label || s.placeholder || s.text) await find(s).first().press(s.key); else await page.keyboard.press(s.key); await settle(); },
    reload: async () => { await page.reload(); await settle(); },
    back: async () => { await page.goBack(); await settle(); },
    wait: async (s) => { if (s.text) await find({ text: s.text }).first().waitFor(); else await page.waitForTimeout(Math.min(Number(s.ms) || 500, 8000)); },
    expect: async (s) => { await find(s).first().waitFor({ state: 'visible' }); },
    expect_gone: async (s) => { const until = Date.now() + 6000; while (await find(s).count() > 0) { if (Date.now() > until) throw new Error('it is still there'); await page.waitForTimeout(100); }; },
  };

  const steps = [...(req.url ? [{ do: 'open', url: req.url }] : []), ...(req.steps ?? [])].slice(0, 30);
  const done = [];
  let failed = null;
  for (const [i, s] of steps.entries()) {
    const what = `${i + 1}. ${s.do} ${JSON.stringify({ ...s, do: undefined, value: s.value === undefined ? undefined : '…' })}`.slice(0, 200);
    if (Date.now() - began > LIMIT) { failed = `${what}: not reached, the steps took too long (${LIMIT / 1000} seconds)`; done.push(`${what}: NOT REACHED`); break; }
    try {
      if (!Object.hasOwn(DO, s.do)) throw new Error(`there is no step "${s.do}"`);
      let clock;
      const late = new Promise((_, no) => { clock = setTimeout(() => no(new Error('took too long')), Math.max(1000, LIMIT - (Date.now() - began))); });
      const step = DO[s.do](s);
      step.catch(() => {});
      try { await Promise.race([step, late]); } finally { clearTimeout(clock); }
      done.push(`${what}: ok`);
    } catch (e) {
      failed = `${what}: ${String(e.message).split('\n')[0].slice(0, 300)}`;
      done.push(`${what}: FAILED`);
      break;
    }
  }

  const seen = await page.evaluate(() => {
    const on = (e) => { const r = e.getBoundingClientRect(), s = getComputedStyle(e); return r.width > 0 && r.height > 0 && s.visibility !== 'hidden'; };
    const name = (e) => (e.getAttribute('aria-label') || e.labels?.[0]?.innerText || e.innerText || e.placeholder || (['password', 'hidden'].includes(e.type) ? '' : e.value) || e.name || '').trim().replace(/\s+/g, ' ').slice(0, 80);
    const kind = (e) => { const t = e.tagName.toLowerCase(); return t === 'a' ? 'link' : t === 'input' ? `field ${e.type}` : t === 'textarea' ? 'field' : t === 'select' ? 'choice' : 'button'; };
    const els = [...document.querySelectorAll('a[href],button,input:not([type=hidden]),select,textarea,[role=button]')].filter(on).slice(0, 80);
    const wide = document.documentElement.scrollWidth > document.documentElement.clientWidth + 1;
    return { title: document.title, text: (document.body?.innerText ?? '').replace(/\n{3,}/g, '\n\n').slice(0, 5000), elements: els.map((e) => `${kind(e)} "${name(e)}"`), wide };
  }).catch((e) => ({ title: '', text: '', elements: [], wide: false, unreadable: e.message }));
  if (seen.wide) problem('layout', 'the page is wider than the screen, so it scrolls sideways');
  if (seen.unreadable) problem('unreadable', seen.unreadable);
  else if (!seen.text.trim() && !seen.elements.length) problem('blank', 'the page shows nothing');
  const shot = req.picture === false ? null : (await page.screenshot({ type: 'jpeg', quality: 55, timeout: 8000 }).catch(() => null))?.toString('base64') ?? null;
  // Looked at fresh, the saved sign-ins are left as they are.
  if (!req.fresh) await context.storageState({ path: `${STATE}.new`, indexedDB: true }).then(() => rename(`${STATE}.new`, STATE)).catch(() => {});
  answer({ ok: failed === null, url: page.url(), title: seen.title, steps: done, failed, problems, elements: seen.elements, text: seen.text, shot });
} catch (e) {
  answer({ ok: false, failed: String(e.message).split('\n')[0].slice(0, 400), problems, steps: [] });
} finally {
  await Promise.race([browser?.close().catch(() => {}), new Promise((ok) => setTimeout(ok, 2000).unref())]);
}
// Nothing left over may hold the next look up. The answer is written whole first.
process.stdout.write('', () => process.exit(0));
