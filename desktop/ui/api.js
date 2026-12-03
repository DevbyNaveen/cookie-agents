// One way to talk to the team, wherever this page runs: inside the desktop
// app (Tauri) or in a browser opened from a runner's link (HTTP + events).
const Api = (() => {
  const tauri = window.__TAURI__;
  let token = null;
  if (!tauri) {
    const m = location.hash.match(/token=([0-9a-f]+)/);
    if (m) {
      token = m[1];
      try { localStorage.setItem("cookie.runnerToken", token); } catch {}
      history.replaceState(null, "", location.pathname + location.search);
    } else {
      try { token = localStorage.getItem("cookie.runnerToken"); } catch {}
    }
  }

  async function call(cmd, args = {}) {
    if (tauri) return tauri.core.invoke("call", { cmd, args });
    const r = await fetch(`/api/${cmd}`, {
      method: "POST",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${token ?? ""}` },
      body: JSON.stringify(args),
    });
    const body = await r.json().catch(() => ({ error: `The runner answered ${r.status}.` }));
    if (!r.ok || "error" in body) throw body.error ?? `The runner answered ${r.status}.`;
    return body.ok;
  }

  function listen(fn) {
    if (tauri) return tauri.event.listen("team", (e) => (e.payload?.kind === "reset" ? location.reload() : fn(e.payload)));
    // The number of the last event seen: after a lost connection, what came since is sent first.
    let es, last = "", heard = Date.now();
    const open = () => {
      heard = Date.now();
      es = new EventSource(`/events?token=${encodeURIComponent(token ?? "")}${last ? `&after_seq=${last}` : ""}`);
      es.onmessage = (m) => { heard = Date.now(); last = m.lastEventId || last; try { fn(JSON.parse(m.data)); } catch {} };
      es.addEventListener("here", (m) => { heard = Date.now(); last = m.lastEventId || last; });
      es.addEventListener("beat", () => { heard = Date.now(); });
      // Too long ago to replay: start from what is true now.
      es.addEventListener("reset", () => location.reload());
      es.onerror = () => { es.close(); setTimeout(open, 3000); };
    };
    open();
    // A phone that slept, a network that changed: the line can die without a word.
    const again = () => { es.close(); open(); };
    setInterval(() => { if (Date.now() - heard > 45000) again(); }, 5000);
    addEventListener("online", again);
    document.addEventListener("visibilitychange", () => { if (!document.hidden && Date.now() - heard > 25000) again(); });
  }

  async function reveal(path) {
    if (!tauri) throw "Folders open only on the runner's own computer.";
    return tauri.core.invoke("reveal", { path });
  }

  /** A file an agent showed: in its own app, or (`reveal`) in Finder. Only on the runner's own computer. */
  async function openFile(agent, path, reveal = false) {
    if (!tauri) throw "Files open only on the runner's own computer.";
    return tauri.core.invoke("open_file", { agent, path, reveal });
  }

  // Where the team runs, when it isn't this Mac: file links are on its address.
  let remoteBase = null;
  const ready = tauri ? tauri.core.invoke("call", { cmd: "remote_status" }).then((r) => { remoteBase = r?.remote?.url ?? null; }).catch(() => {}) : Promise.resolve();

  /** A file link (`/f/…`) as this page can load it: the cloud team's address, this Mac's own
   *  file address (`cookiefile:`), or (in a browser) the runner that served the page. */
  function fileUrl(rel) {
    if (!rel || !rel.startsWith("/f/")) return rel;
    if (!tauri) return rel;
    if (remoteBase) return remoteBase + rel;
    return "cookiefile://localhost" + rel;
  }

  /** Save a file an agent made into Downloads/Cookie on this Mac; its path there. */
  async function saveFile(link, name) {
    if (!tauri) throw "Saving to a Mac works in the app.";
    return tauri.core.invoke("save_file", { link, name });
  }

  /** Open what Cookie saved, in its own app (or, `reveal`, in Finder). */
  async function openSaved(path, reveal = false) {
    if (!tauri) throw "Opening files works in the app.";
    return tauri.core.invoke("open_saved", { path, reveal });
  }

  /** The count on the app's icon (the dock on a Mac); nothing in a browser. */
  async function setBadge(count) {
    if (tauri) return tauri.core.invoke("set_badge", { count });
  }

  /** An https page in the person's browser (the Enkeon Console, to pair). */
  async function openUrl(url) {
    if (!/^https:\/\//.test(url)) throw "Cookie opens only https pages.";
    if (tauri) return tauri.core.invoke("open_url", { url });
    window.open(url, "_blank", "noopener");
  }

  /** One agent in a window of its own. */
  async function openWindow(agent, title) {
    if (tauri) return tauri.core.invoke("open_window", { agent, title });
    const w = window.open(`${location.pathname}?agent=${encodeURIComponent(agent)}`, `cookie-${agent}`, "width=760,height=720");
    if (!w) throw "The browser blocked the new window.";
  }

  /** The Mac's own folder chooser; null when cancelled or in a browser. */
  async function pickFolder() {
    if (!tauri) return null;
    return tauri.core.invoke("pick_folder");
  }

  /** The Mac's own file chooser, filtered to one kind (images, documents, media, archives) or any; [] when cancelled. */
  async function pickFiles(kind) {
    if (!tauri) return null;
    return tauri.core.invoke("pick_files", { kind: kind || null });
  }

  /** A job link Cookie sent (`/j/<token>` → `#link=`): asks for the PIN, then signs this browser in. */
  const pendingLink = !tauri ? location.hash.match(/link=([0-9a-f]+)/)?.[1] ?? null : null;
  async function openLink(pin) {
    const r = await fetch("/link/open", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ link: pendingLink, pin }) });
    const body = await r.json().catch(() => ({ error: `The runner answered ${r.status}.` }));
    if (!r.ok || "error" in body) throw body.error ?? `The runner answered ${r.status}.`;
    token = body.ok.session;
    try { localStorage.setItem("cookie.runnerToken", token); } catch {}
    history.replaceState(null, "", location.pathname + location.search);
    return body.ok;
  }

  return { call, listen, reveal, openFile, setBadge, openUrl, openWindow, pickFolder, pickFiles, openLink, pendingLink, fileUrl, saveFile, openSaved, ready, web: !tauri, signedIn: () => !!tauri || !!token };
})();
