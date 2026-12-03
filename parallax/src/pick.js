// In a preview: the person points at a part of the page, and the builder that shows this preview is
// told which. Does nothing until asked, and only for the page it is shown in.
(() => {
  if (parent === window) return;
  let to = null, box = null;
  const path = (e) => {
    const out = [];
    for (let n = e; n && n.nodeType === 1 && out.length < 5 && n !== document.body; n = n.parentElement) {
      if (n.id && /^[\w-]{1,40}$/.test(n.id)) { out.unshift(`#${n.id}`); break; }
      const same = [...(n.parentElement?.children ?? [])].filter((x) => x.tagName === n.tagName);
      out.unshift(n.tagName.toLowerCase() + (same.length > 1 ? `:nth-of-type(${same.indexOf(n) + 1})` : ''));
    }
    return out.join(' > ').slice(0, 300);
  };
  const words = (e) => (e.matches('input,textarea,select') ? e.getAttribute('aria-label') || e.placeholder || e.name || '' : e.getAttribute('aria-label') || e.innerText || e.getAttribute('alt') || '').trim().replace(/\s+/g, ' ').slice(0, 120);
  const at = (ev) => { const e = document.elementFromPoint(ev.clientX, ev.clientY); return e && e !== box ? e : null; };
  const move = (ev) => { const e = at(ev); if (!e) return; const r = e.getBoundingClientRect(); Object.assign(box.style, { left: `${r.left}px`, top: `${r.top}px`, width: `${r.width}px`, height: `${r.height}px` }); };
  const halt = (ev) => { ev.preventDefault(); ev.stopImmediatePropagation(); };
  const click = (ev) => { halt(ev); const e = at(ev); if (e && to) parent.postMessage({ px: 'picked', at: path(e), kind: e.tagName.toLowerCase(), words: words(e), page: location.pathname.slice(0, 200) }, to); stop(); };
  const key = (ev) => { if (ev.key === 'Escape') { halt(ev); if (to) parent.postMessage({ px: 'stopped' }, to); stop(); } };
  const EVENTS = [['pointermove', move], ['click', click], ['keydown', key], ['pointerdown', halt], ['pointerup', halt], ['mousedown', halt], ['mouseup', halt]];
  function stop() { for (const [n, f] of EVENTS) removeEventListener(n, f, true); box?.remove(); box = null; to = null; }
  addEventListener('message', (ev) => {
    if (ev.source !== parent || !ev.data || ev.data.px !== 'pick') return;
    stop();
    if (!ev.data.on) return;
    to = ev.origin;
    box = document.createElement('div');
    box.style.cssText = 'position:fixed;z-index:2147483647;pointer-events:none;border:2px solid #3b82f6;background:rgba(59,130,246,.14);border-radius:4px;box-sizing:border-box';
    document.documentElement.append(box);
    for (const [n, f] of EVENTS) addEventListener(n, f, true);
  });
})();
