// Settings and Connect apps.
let settingsTab = "general";

function refreshSettings() {
  if ($("settings").open) openSettings(settingsTab);
}

/** What leaves this Mac, crash reports (off unless you say), and deleting it all. */
async function yourDataPart() {
  // Privacy and your data: what leaves this Mac, crash reports (off unless you say), deleting it all.
  const data = await call("data_summary");
  const priv = el("div", "group");
  const leaves = el("ul", "plain-list");
  for (const t of [
    "The model you pick for an agent reads its jobs and what its tools return. Local models (Ollama) never leave this Mac.",
    "Signed in with Enkeon: each agent's memories, what you connect there, and — for agents you let run in the cloud — their names, jobs and routines.",
    "Chats you link (Slack, Telegram, …) carry the messages you send through them; web search sends the search words.",
    "Crash reports are never sent. Turned on, they're written on this Mac for you to read and share.",
  ]) leaves.append(el("li", null, t));
  priv.append(setRow("What leaves this Mac", null, null), leaves);
  priv.append(setRow("Crash reports", "Off unless you turn them on. A crash is written to this Mac — what failed and where, never a conversation, file or key.",
    toggle(!!data.crash_reports, async (v) => { await call("set_crash_reports", { on: v }); refreshSettings(); }, "Crash reports")));
  if (data.crashes) {
    priv.append(setRow(`${data.crashes} crash report${data.crashes === 1 ? "" : "s"}`, "Copy one to share it, or clear them.", box("div", "row-actions",
      button("Copy newest", "quiet small", async () => { const [r] = await call("crash_reports"); const full = await call("crash_report", { id: r.id }); await navigator.clipboard.writeText(JSON.stringify(full, null, 2)); toast("Copied", "The newest crash report is on your clipboard.", "good"); }),
      button("Clear", "quiet small", async () => { await call("clear_crash_reports"); refreshSettings(); }))));
  }
  priv.append(setRow("Delete everything on this Mac", `Every agent, chat, memory ledger, file and setting in ${data.folder} (${humanSize(data.bytes || 0)}), and every key Cookie saved in the Keychain. Your Enkeon brain stays in Enkeon.`,
    button("Delete…", "quiet small danger", async () => {
      const word = prompt("This can't be undone. Type DELETE to erase everything Cookie keeps on this Mac.");
      if (word == null) return;
      const r = await call("erase_everything", { confirm: word });
      toast("Deleted", r.note, "");
    })));
  return [el("h3", "group-title", "Your data"), priv];
}

/** One key: its name, whether it is saved, and a field to save or replace it. */
function keyRow(p, label, note, plain = false) {
  const field = input("", p.set ? "Saved" : plain ? label : "Paste a key", { type: p.id === "bedrock_region" ? "text" : "password", autocomplete: "off", spellcheck: false });
  field.classList.add("key-in");
  const save = button(p.set ? "Replace" : "Save", "quiet small", async () => {
    if (!field.value.trim()) return field.focus();
    await call("set_key", { provider: p.id, value: field.value });
    field.value = "";
    providers = await call("providers");
    toast(`${label} saved`, Api.web ? "Saved on the runner." : "It's in your Keychain, not in Cookie's folder.", "good");
    refreshSettings();
  });
  // Three fixed columns (state, field, button), so every row's field sits under the one above.
  const ctl = el("div", "key-ctl");
  ctl.append(plain ? el("span") : el("span", "status-pill" + (p.set ? " ok" : ""), p.set ? "Connected" : "Not connected"), field, save);
  const r = setRow(label, note, ctl);
  if (plain) r.classList.add("sub-row");
  return r;
}

/** Settings has six places; several hold more than one page, picked along the top. */
const SET_PLACES = {
  general: [["general", "General"], ["you", "About you"]],
  models: [["models", "Models"]],
  usage: [["usage", "Usage"]],
  connections: [["channels", "Channels"], ["sharing", "Sharing"], ["spaces", "Spaces"]],
  privacy: [["privacy", "Privacy"]],
  advanced: [["skills", "Skills"], ["evolution", "Evolution"], ["scores", "Scores"], ["market", "Market"], ["extras", "Keys and prices"]],
};
const placeOf = (tab) => Object.keys(SET_PLACES).find((k) => SET_PLACES[k].some(([t]) => t === tab)) ?? "general";

const SETTINGS = {
  async general() {
    const name = $("me-name").textContent;
    const acct = el("div", "group");
    const who = el("div", "row account");
    const id = el("div", "row-text"); id.append(el("span", null, name), el("small", null, Api.web ? "Signed in to this runner." : "Signed in to this computer. Cookie keeps everything here."));
    const face = meFace("initials me-face-slot");
    const acts = el("div", "row-actions");
    acts.append(button(mePhoto ? "Change photo" : "Add photo", "quiet small", async () => { await changeMyPhoto(); openSettings("general"); }));
    if (mePhoto) acts.append(button("Remove", "quiet small", async () => { await removeMyPhoto(); openSettings("general"); }));
    who.append(face, id, acts);
    acct.append(who);
    const look = el("div", "group");
    look.append(
      setRow("Theme", null, select([["system", "Follow system"], ["dark", "Dark"], ["light", "Light"], ["white", "White"], ["glass", "Glass"]], prefs.get("theme", "system"), (v) => prefs.set("theme", v))),
      setRow("Check spelling while typing", null, toggle(prefs.get("spell", true), (v) => prefs.set("spell", v), "Check spelling")),
      setRow("Send with ⌘↵", "Enter starts a new line; ⌘↵ sends.", toggle(prefs.get("cmdEnter", false), (v) => prefs.set("cmdEnter", v), "Send with Command Enter")),
    );
    const s = await call("settings");
    const attention = el("div", "group");
    const cap = input(String(s.daily_notices), "8", { type: "number", min: 0, max: 50 });
    cap.classList.add("num-in");
    cap.onchange = () => call("update_settings", { patch: { daily_notices: +cap.value } });
    attention.append(setRow("News per day", "The most your team may interrupt you. Requests for your yes always get through.", cap));
    const wait = input(String(s.approval_wait_minutes ?? 60), "60", { type: "number", min: 0, max: 1440 });
    wait.classList.add("num-in");
    wait.onchange = () => call("update_settings", { patch: { approval_wait_minutes: +wait.value } });
    attention.append(setRow("Minutes a request waits for your yes", "With no answer by then, it counts as a no and the agent moves on. 0 waits as long as it takes.", wait));
    attention.append(setRow("Wake agents when their memory changes", "With Enkeon: when something worth their attention lands in an agent's memory, it starts a job on it. Each agent wakes a few times a day at most.", toggle(s.wake !== false, (v) => call("update_settings", { patch: { wake: v } }), "Wake agents")));
    // Working while you are away.
    const pw = await call("power").catch(() => ({ supported: false }));
    const always = el("div", "group");
    if (!pw.supported) always.append(el("p", "set-note", "Keeping the computer awake and starting at login are set up for the Mac only, so far."));
    else {
      always.append(setRow("Keep this Mac awake when plugged in", "While Cookie runs on mains power the Mac doesn't sleep on its own, so routines run overnight. The screen may still turn off. Closing a laptop's lid still puts it to sleep.",
        toggle(!!pw.keep_awake, (v) => call("update_settings", { patch: { keep_awake: v } }), "Keep this Mac awake")));
      always.append(setRow("Start at login", pw.start_at_login ? (pw.kept ? "Cookie starts when you log in and comes back by itself if it crashes." : "Cookie starts when you log in. It comes back after a crash once it has been started that way.") : "Cookie starts when you log in, and starts again by itself if it crashes. Quitting it yourself keeps it closed.",
        toggle(!!pw.start_at_login, async (v) => { try { await call("start_at_login", { on: v }); } catch (e) { toast("Couldn't change the login item", String(e), "error"); } openSettings("general"); }, "Start at login")));
      if (pw.start_at_login && !pw.kept) always.append(setRow("Protect this session too", "Closes Cookie and lets the login item reopen it, so a crash from now on brings it back. Jobs under way are picked up again.",
        button("Reopen protected", "quiet small", async () => { await call("restart_kept"); })));
    }
    const version = await call("version").catch(() => "");
    return [el("h2", null, "General"), el("h3", "group-title", "Account"), acct, el("h3", "group-title", "Appearance"), look, el("h3", "group-title", "Attention"), attention, el("h3", "group-title", "Always on"), always,
      el("p", "set-note set-foot", `Cookie ${version} · made by Enkeon`)];
  },

  async models() {
    const list = await call("key_providers");
    const by = Object.fromEntries(list.map((p) => [p.id, p]));
    const main = el("div", "group");
    for (const [id, what] of [["anthropic", "Claude"], ["openai", "GPT"], ["gemini", "Gemini"]]) if (by[id]) main.append(keyRow(by[id], by[id].label, `${what} models`));
    main.append(setRow("On this Mac", "Models you run with Ollama need no key and never leave this Mac. Name one as ollama:<model> when you hire.", el("span", "status-pill ok", "No key needed")));
    const def = el("div", "group");
    const all = Object.values(MODELS).flat();
    const cur = localStorage.getItem("cookie.lastModel") || all[0];
    def.append(setRow("Model for new hires", "Filled in when you hire. You can always pick another.", select(all.map((m) => [m, m]), all.includes(cur) ? cur : all[0], (v) => { try { localStorage.setItem("cookie.lastModel", v); } catch {} })));
    // The less common ways in, folded away.
    const more = el("details", "set-more");
    more.append(el("summary", null, "More providers"));
    const mg = el("div", "group");
    if (by.openrouter) mg.append(keyRow(by.openrouter, "OpenRouter", "Models from every lab behind one key"));
    if (by.bedrock) {
      const set = by.bedrock.set && by.bedrock_secret?.set;
      mg.append(setRow("AWS Bedrock", "Models through your own AWS account: a key ID, its secret, and a region.", el("span", "status-pill" + (set ? " ok" : ""), set ? "Connected" : "Not connected")));
      for (const [id, label] of [["bedrock", "Key ID"], ["bedrock_secret", "Secret key"], ["bedrock_region", "Region"]]) if (by[id]) mg.append(keyRow(by[id], label, null, true));
    }
    more.append(mg);
    more.open = !!(by.openrouter?.set || by.bedrock?.set);
    return [el("h2", null, "Models"), el("p", "set-note", "Connect at least one. Each agent uses the model you pick when you hire it."), main, el("h3", "group-title", "Default"), def, more,
      el("p", "set-note", Api.web ? "Keys are saved on the runner." : "Keys are kept in your Mac's Keychain, never in Cookie's folder.")];
  },

  /** Advanced: keys for tools, the checker, and what models cost. */
  async extras() {
    const [list, s] = await Promise.all([call("key_providers"), call("settings")]);
    const tools = el("div", "group");
    const names = { exa: ["Exa", "Web search"], brave: ["Brave", "Web search"], elevenlabs: ["ElevenLabs", "Spoken replies"], higgsfield: ["Higgsfield key ID", "Pictures and video"], higgsfield_secret: ["Higgsfield secret", null] };
    for (const p of list) if (names[p.id]) tools.append(keyRow(p, names[p.id][0], names[p.id][1]));
    const check = el("div", "group");
    const checker = input(s.checker_model ?? "", "e.g. openai:gpt-6 (another provider)", { spellcheck: false });
    checker.setAttribute("list", "models");
    checker.onchange = () => call("update_settings", { patch: { checker_model: checker.value } }).then(() => toast("Checker saved", checker.value ? `${checker.value} reads every send before you see it.` : "No checker.", "good"));
    check.append(setRow("Checker model", "Reads every send, post, delete or payment before you see it. Pick another provider's model: two makers rarely share a blind spot.", null), checker);
    // Prices: per million tokens, set by you (none ship with Cookie).
    const prices = el("div", "group");
    const models = [...new Set([...rows.map((r) => r.model), ...Object.keys(s.prices)])];
    for (const m of models) {
      const p = s.prices[m] ?? {};
      const i = input(p.input ?? "", "in $/M", { type: "number", min: 0, step: "any" }), o = input(p.output ?? "", "out $/M", { type: "number", min: 0, step: "any" });
      i.classList.add("num-in"); o.classList.add("num-in");
      const save = () => {
        const next = { ...s.prices };
        if (i.value === "" && o.value === "") delete next[m];
        else next[m] = { input: +i.value || 0, output: +o.value || 0, cache_read: p.cache_read ?? 0, cache_write: p.cache_write ?? 0 };
        s.prices = next;
        call("update_settings", { patch: { prices: next } });
      };
      i.onchange = save; o.onchange = save;
      const ctl = el("div", "inline-row"); ctl.append(i, o);
      prices.append(setRow(m, null, ctl));
    }
    if (!models.length) prices.append(setRow("No models in use yet", "Hire an agent first.", null));
    return [el("h2", null, "Keys and prices"), el("h3", "group-title", "Keys for tools"), tools, el("h3", "group-title", "Checker"), check,
      el("h3", "group-title", "Prices (dollars per million tokens)"), prices, el("p", "set-note", "Set a model's price and every job shows what it cost, and limits can be in dollars.")];
  },

  async evolution() {
    const [s, bench, ev, local] = await Promise.all([call("settings"), call("bench"), call("evolve_status"), call("local_models").catch(() => null)]);
    const e = s.evolve;
    const out = [el("h2", null, "Evolution")];
    const g = el("div", "group");
    g.append(setRow("Tune agents at night", "Each night, one change per agent is tried on a copy against your own jobs, and kept only if it does as well or better. Every change shows in the agent's Evolution tab with Undo. Exams use real model calls, so the night has a budget.", toggle(!!e.nightly, (v) => call("update_settings", { patch: { evolve: { nightly: v } } }), "Tune at night")));
    const hour = input(String(e.hour), "3", { type: "number", min: 0, max: 23 }), dollarsIn = input(String(e.max_dollars), "1", { type: "number", min: 0, step: "0.5" }), cases = input(String(e.cases), "6", { type: "number", min: 3, max: 20 });
    for (const i of [hour, dollarsIn, cases]) i.classList.add("num-in");
    g.append(setRow("Hour it starts", "Your local time, when nothing is working.", hour), setRow("Most a night may spend ($)", "Needs prices set for the models (Models); without them, a few exams at most.", dollarsIn), setRow("Jobs per exam", "Each runs twice: as it is, and changed.", cases));
    const end = el("div", "form-end");
    end.append(button("Save", "quiet small", async () => { await call("update_settings", { patch: { evolve: { hour: +hour.value, max_dollars: +dollarsIn.value, cases: +cases.value } } }); toast("Saved", "", "good"); }),
      button("Run tonight's round now", "quiet small", async () => { await call("evolve_now"); toast("Started", "Results show in each agent's Evolution tab, and in a note from Cookie."); }));
    out.push(g, end);

    const b = el("div", "group");
    b.append(setRow(`The bench: ${bench.count} of your jobs`, bench.count >= 30 ? "Changes are examined on these: jobs your agents finished cleanly, the ones you graded good first." : `Aim is 30 to 50. It has what your agents did cleanly so far (${bench.count}); it grows as they work and is never padded with made-up tasks.`,
      button(bench.built_at ? "Choose again" : "Build it", "quiet small", async () => { await call("build_bench"); refreshSettings(); })));
    for (const c of bench.cases.slice(0, 50)) {
      const who = agentById(c.agent)?.name ?? "an agent";
      b.append(setRow(plain(c.input).slice(0, 110), `${who}${c.graded_good ? " · graded good" : ""}`, button("Drop", "quiet small", async () => { await call("drop_bench_case", { case: c.id }); refreshSettings(); })));
    }
    out.push(el("h3", "group-title", "Bench"), b);

    if (ev.last_night) {
      const n = el("div", "group");
      n.append(setRow(`Last round: ${ev.last_night.day}`, `${ev.last_night.exams} exams${ev.last_night.spent_microdollars ? `, ${dollars(ev.last_night.spent_microdollars)}` : ""}.`, null));
      for (const l of ev.last_night.log.slice(0, 20)) n.append(el("p", "set-note", l));
      out.push(el("h3", "group-title", "Last round"), n);
    }

    if (local && (local.used.length || local.loaded.length)) {
      const l = el("div", "group");
      if (!local.reachable) l.append(setRow("Ollama", `Not reachable at ${local.server}.`, null));
      for (const m of local.loaded) l.append(setRow(m.model, `In memory: ${humanSize(m.bytes || 0)}${m.agents.length ? ` · shared by ${m.agents.join(", ")}` : ""}`, null));
      for (const d of local.doubles) l.append(setRow(`Two copies of ${d.base}`, `Your agents use ${d.tags.join(" and ")}; Ollama loads each separately. Put them on one tag to share memory.`, null));
      out.push(el("h3", "group-title", "Local models"), l);
    }
    return out;
  },

  async channels() {
    const t = await call("telegram_status");
    const g = el("div", "group edit");
    const out = [el("h2", null, "Channels")];
    if (!t.has_token) {
      const tok = input("", "Bot token from @BotFather", { type: "password", spellcheck: false });
      g.append(setRow("Telegram", "Talk to your agents and approve from your phone. Make a bot with @BotFather in Telegram, then paste its token here.", null), tok);
      const end = el("div", "form-end");
      end.append(button("Connect", "primary small", async () => { const name = await call("telegram_connect", { token: tok.value }); toast("Telegram connected", `Your bot is ${name}.`, "good"); refreshSettings(); }));
      out.push(g, end);
      return out;
    }
    g.append(setRow("Telegram", `${t.chats} chat${t.chats === 1 ? "" : "s"} linked`, button("Disconnect", "quiet small danger", async () => { await call("telegram_disconnect"); refreshSettings(); })));
    const link = el("div", "group edit");
    if (t.code) link.append(setRow("Link a chat", `Send this to your bot from the chat you want to use: ${t.code}`, el("code", "copyable big", t.code)));
    else link.append(setRow("Link a chat", "Get a one-time code and send it to your bot.", button("Get a code", "quiet small", async () => { await call("telegram_code"); refreshSettings(); })));
    const how = el("p", "set-note", "In a linked chat: @AgentName and what you need, /use AgentName to pick who plain messages go to, /agents for the list. Every yes arrives with Approve and Deny buttons.");
    out.push(g, link, how);
    return out;
  },

  async sharing() {
    const st = await call("server_status");
    const g = el("div", "group");
    g.append(setRow("Serve this team", "Lets your phone, another computer, or other people's agents reach your team over HTTP.", toggle(st.enabled, async (v) => { await call("update_settings", { patch: { server: { enabled: v } } }); setTimeout(refreshSettings, 400); }, "Serve this team")));
    const bind = input(st.bind, "127.0.0.1"), port = input(String(st.port), "4519", { type: "number" }), pub = input(st.public_url ?? "", "https://cookie.example.com");
    port.classList.add("num-in");
    const save = button("Save", "quiet small", async () => { await call("update_settings", { patch: { server: { bind: bind.value, port: +port.value, public_url: pub.value } } }); setTimeout(refreshSettings, 400); });
    const net = el("div", "group edit");
    net.append(setRow("Listen on", "127.0.0.1 keeps it on this computer. 0.0.0.0 opens it to your network: put HTTPS in front first.", null), el("div", "inline-row", null));
    net.lastChild.append(bind, port);
    net.append(setRow("Public address", "Where others reach it (behind HTTPS, e.g. a tunnel). Needed for invites.", null), pub);
    const end = el("div", "form-end"); end.append(save);
    const out = [el("h2", null, "Sharing"), ...(await addressPart()), ...(await aiToolsPart(st)), el("h3", "group-title", "This team over HTTP"), g, net, end];
    if (st.listening) {
      const token = await call("runner_token");
      const base = st.public_url ?? `http://${st.bind}:${st.port}`;
      const link = `${base}/#token=${token}`;
      const open = el("div", "group edit");
      open.append(setRow("Open on another device", `Listening on ${st.listening}. Anyone with this link controls your team: keep it private.`, null), el("code", "copyable", link));
      const acts = el("div", "form-end");
      acts.append(
        button("Copy link", "quiet small", async () => { await navigator.clipboard.writeText(link); toast("Link copied", "", "good"); }),
        button("New link", "quiet small danger", async () => { await call("runner_token", { rotate: true }); refreshSettings(); }),
      );
      out.push(el("h3", "group-title", "Your link"), open, acts);
      // The phone app: scan once, and it keeps the address and the key in its own secure storage.
      const pairUrl = `cookie://pair?u=${encodeURIComponent(base)}&t=${encodeURIComponent(token)}`;
      const qr = await call("net_qr", { text: pairUrl }).catch(() => null);
      if (qr) {
        const phone = el("div", "group edit");
        const box = el("div", "phone-qr");
        box.innerHTML = qr;
        phone.append(setRow("Cookie on your phone", st.public_url ? "Open Cookie on your phone and scan this. Anyone who scans it controls your team: show it only to your own phone." : "Set a public address above (behind HTTPS) so your phone can reach this computer away from home, then scan this with Cookie on your phone.", null), box);
        out.push(el("h3", "group-title", "Phone"), phone);
      }
    }
    // Job links: opening Cookie from a link it sent, with a PIN.
    const ls = await call("links_status").catch(() => null);
    if (ls) {
      const pin = el("div", "group edit");
      pin.append(setRow(ls.pin_set ? "PIN is set" : "Set a PIN for job links", "Links in Cookie's messages open this team on another device only with your six-digit PIN. Five wrong tries end a link; three in a row lock it for 15 minutes.", ls.sessions ? button(`Sign out ${ls.sessions} device${ls.sessions === 1 ? "" : "s"}`, "quiet small danger", async () => { await call("end_link_sessions"); refreshSettings(); }) : null));
      const p = input("", "Six digits", { type: "password", inputmode: "numeric", maxlength: 6 });
      pin.append(p);
      const pe = el("div", "form-end");
      pe.append(button(ls.pin_set ? "Change PIN" : "Set PIN", "quiet small", async () => {
        try { await call("set_link_pin", { pin: p.value }); toast("PIN saved", "Devices opened with a link sign in again.", "good"); refreshSettings(); } catch (e) { toast("Couldn't save it", String(e), "error"); }
      }));
      out.push(el("h3", "group-title", "Job links"), pin, pe);
    }
    const runner = el("div", "group");
    runner.append(setRow("Always on, with this computer asleep", "Run the same team on an old Mac or a small server: `cookie-team serve --bind 0.0.0.0 --public-url https://…` (see desktop/RUNNER.md). Open its link from anywhere.", null));
    out.push(el("h3", "group-title", "Home or cloud runner"), runner);
    if (!Api.web) out.push(...(await teamHomePart()));
    return out;
  },

  async market() {
    const s = await call("settings");
    const g = el("div", "group edit");
    const url = input(s.market_url ?? "", "Paste a market's address");
    const save = button("Save", "quiet small", async () => { await call("update_settings", { patch: { market_url: url.value } }); refreshSettings(); });
    g.append(setRow("Agent market", "A place where people publish agents you can hire. Each one is checked before it's added, and starts with no access to anything.", null), url);
    const end = el("div", "form-end"); end.append(save);
    const out = [el("h2", null, "Market"), g, end];
    // Import a pack file.
    const file = el("input"); file.type = "file"; file.accept = ".json,application/json"; file.hidden = true;
    file.onchange = async () => {
      const f = file.files[0]; if (!f) return;
      try {
        const pack = JSON.parse(await f.text());
        const hired = await call("import_pack", { pack, model: suggestions()[0] || null });
        await loadRoster();
        toast(`${hired.name} hired from a pack`, "It has no access yet: grant what it needs in its profile. It's on probation for a week.", "good");
        $("settings").close();
        openAgent(hired.id);
      } catch (e) { toast("That pack didn't check out", String(e), "error"); }
    };
    const imp = el("div", "group"); imp.append(setRow("Hire from a file", "An agent someone sent you as a file.", button("Choose file", "quiet small", () => file.click())), file);
    out.push(imp, ...teamsPart());
    if (s.market_url) {
      const list = el("div", "group");
      try {
        const agents = await call("market");
        if (!agents.length) list.append(setRow("The market is empty", null, null));
        for (const a of agents) {
          list.append(setRow(a.name ?? "Unnamed", a.description ?? a.job ?? "", button("Hire", "primary small", async () => {
            const hired = await call("install", { url: a.pack_url, model: suggestions()[0] || null });
            await loadRoster();
            toast(`${hired.name} hired`, "No access until you grant it; on probation for a week.", "good");
          })));
        }
      } catch (e) { list.append(el("p", "error-line", String(e))); }
      out.push(el("h3", "group-title", "Listed"), list);
    }
    const key = await call("publisher_key").catch(() => "");
    out.push(el("p", "set-note", `Packs you export are signed with your key ${key.slice(0, 16)}…`));
    return out;
  },

  async usage() {
    const u = await call("usage");
    const money = (d) => d >= 100 ? `$${Math.round(d)}` : d >= 0.01 ? `$${d.toFixed(2)}` : d > 0 ? `$${d.toFixed(3)}` : "$0";
    const num = (n) => Number(n || 0).toLocaleString();
    const month = new Date(`${u.month}-01T12:00:00`).toLocaleDateString(undefined, { month: "long", year: "numeric" });
    const m = u.models, cr = u.credits, pc = u.computer;

    // Three numbers at the top: models, Enkeon credits, the cloud computer.
    const tile = (label, big, small, extra) => { const t = el("div", "use-tile"); t.append(el("span", "use-label", label), el("strong", "use-big", big), el("small", "use-small", small)); if (extra) t.append(extra); return t; };
    let creditsTile;
    if (cr?.signed_in && cr.allowance != null) {
      const used = Number(cr.used || 0), all = Number(cr.allowance || 0);
      const bar = el("div", "use-meter"); const fill = el("span"); fill.style.width = `${all ? Math.min(100, (used / all) * 100) : 0}%`; bar.append(fill);
      creditsTile = tile("Enkeon credits", `${num(used)} / ${num(all)}`, `${num(Math.max(0, all - used))} left this month`, bar);
    } else creditsTile = tile("Enkeon credits", "—", cr?.paired ? "Sign in to Enkeon to see them" : "Pair with Enkeon to use credits");
    const pcState = pc?.set_up ? (pc.running_since ? "Awake" : "Asleep") : "Not set up";
    const tiles = el("div", "use-tiles");
    tiles.append(
      tile("Models", money(m.dollars), `${num(m.jobs)} job${m.jobs === 1 ? "" : "s"} · ${num(m.tokens)} tokens`),
      creditsTile,
      tile("Cloud computer", pc?.set_up ? money(pc.dollars) : "—", pc?.set_up ? `${pc.hours} h · ${pcState.toLowerCase()}` : "Not set up"));

    // Spend by day this month.
    const days = el("div", "use-days");
    const byDay = new Map((m.days || []).map((d) => [d.day, d]));
    const first = new Date(`${u.month}-01T12:00:00`), count = new Date(first.getFullYear(), first.getMonth() + 1, 0).getDate();
    const peak = Math.max(0.0001, ...(m.days || []).map((d) => d.dollars));
    for (let i = 1; i <= count; i++) {
      const key = `${u.month}-${String(i).padStart(2, "0")}`, d = byDay.get(key);
      const col = el("div", "use-day" + (d ? "" : " none"));
      const bar = el("span"); bar.style.height = d ? `${Math.max(6, (d.dollars / peak) * 100)}%` : "2px";
      col.title = d ? `${key}: ${money(d.dollars)} · ${d.jobs} job${d.jobs === 1 ? "" : "s"}` : key;
      col.append(bar); days.append(col);
    }

    // By agent.
    const agents = el("div", "group");
    for (const a of m.agents || []) {
      const face = Faces.create(a.id, 28).el;
      const t = el("div", "row-text");
      t.append(el("span", null, a.name), el("small", null, `${a.model.replace(/^[a-z]+:/, "")} · ${num(a.jobs)} job${a.jobs === 1 ? "" : "s"}${a.failed ? `, ${a.failed} failed` : ""} · ${num(a.tokens)} tokens`));
      const r = el("div", "row use-agent"); r.append(face, t, el("span", "use-amount", a.unpriced_tokens && !a.dollars ? "not priced" : money(a.dollars)));
      agents.append(r);
    }
    if (!(m.agents || []).length) agents.append(setRow("Nothing yet this month", "When your agents work, what each one cost shows here.", null));

    // The cloud computer.
    const comp = el("div", "group");
    if (pc?.set_up) {
      const pill = el("span", "status-pill" + (pc.running_since ? " ok" : ""), pcState);
      const act = pc.running_since
        ? button("Sleep now", "quiet small", async (e) => { e.target.disabled = true; try { await call("computer_sleep"); toast("Going to sleep", "The cloud computer is stopping; its worlds stay on its disk.", "good"); } catch (err) { toast("Couldn't put it to sleep", String(err), "error"); } openSettings("usage"); })
        : button("Wake", "primary small", async (e) => { e.target.disabled = true; try { await call("computer_wake"); toast("Waking", "The cloud computer is starting; it's ready in about a minute.", "good"); } catch (err) { toast("Couldn't wake it", String(err), "error"); } openSettings("usage"); });
      const head = el("div", "row"); const ht = el("div", "row-text");
      ht.append(el("span", null, "Parallax in the cloud"), el("small", null, `${pc.kind || "Spot machine"} · ${pc.region} · about $${pc.hourly}/hour while awake`));
      head.append(ht, box("div", "use-acts", pill, act));
      comp.append(head,
        setRow("This month", `${pc.hours} hours awake · about ${money(pc.dollars)}`, null),
        setRow("Sleeps by itself", "After 15 minutes with nothing to do. Its disk keeps every world while it sleeps; agents wake it when they need a full computer.", null));
      if (pc.market === "on-demand") comp.append(setRow("At full price for now", "AWS had no Spot room, so it moved to full price (about $0.15 an hour while awake) with all its worlds. Move it back when you like: it takes about five minutes.",
        button("Back to Spot", "quiet small", async (e) => { e.target.disabled = true; e.target.textContent = "Moving…"; try { await call("computer_move", { market: "spot" }); toast("Back on Spot", "Same disk, same worlds; about $0.02 an hour while awake.", "good"); } catch (err) { toast("Couldn't move it", String(err), "error"); } openSettings("usage"); })));
      if (pc.error) comp.append(el("p", "error-line", pc.error));
    } else {
      // Signed in with Enkeon: computers Enkeon hosts, on the plan's hours.
      const hosted = await call("hosted_usage").catch(() => null);
      if (hosted && hosted.hours_allowed != null) {
        const used = Number(hosted.hours_used || 0), allowed = Number(hosted.hours_allowed || 0);
        const awake = (hosted.vaults || []).filter((v) => v.state === "awake").length;
        const head = el("div", "row"); const ht = el("div", "row-text");
        ht.append(el("span", null, "Computers Enkeon hosts"), el("small", null, "Each agent's own Linux machine, kept between jobs. Asleep costs nothing."));
        head.append(ht, el("span", "status-pill" + (awake ? " ok" : ""), awake ? `${awake} awake` : "Asleep"));
        const hp = hosted.plan;
        // More hours for this month, paid from the Enkeon project's credits: the person's own click, confirmed.
        const buy = hp ? button("Buy 10 more hours", "quiet small", async (e) => {
          const cost = 10 * Number(hp.hour_credits || 0);
          if (!(await confirmSheet("Buy 10 more computer-hours?", [`${num(cost)} credits from your Enkeon project, now`, "The hours are for this month and end with it", "Agents can wake their computers again at once"], "Buy 10 hours"))) return;
          e.target.disabled = true; e.target.textContent = "Buying…";
          try { const r = await call("buy_hours", { hours: 10 }); toast("10 hours added", `${r.hours_allowed} hours this month · ${num(r.credits)} credits`, "good"); } catch (err) { toast("Couldn't buy hours", String(err), "error"); }
          openSettings("usage");
        }) : null;
        comp.append(head,
          setRow("This month", `${used.toFixed(1)} of ${allowed} hours${hp?.hours_bought ? ` (${hp.hours} on your plan + ${hp.hours_bought} bought)` : " on your plan"}${used >= allowed ? " · used up: agents can't wake one until you buy more hours or next month" : ""}${hp ? ` · an extra hour is ${hp.hour_credits} credits` : ""}`, buy),
          setRow("Sleeps by itself", "After 10 minutes with nothing to do, and never in the middle of a command.", null));
        if (hp) {
          const mine = await call("plan").catch(() => null);
          const pl = mine?.plan;
          if (pl) comp.append(setRow(`Your plan: ${pl.name[0].toUpperCase()}${pl.name.slice(1)}`,
            `Each agent's computer up to ${pl.vault_cpus} processors, ${pl.vault_memory_gb} GB memory, ${pl.vault_disk_gb} GB disk · ${pl.jobs_at_once} long job${pl.jobs_at_once === 1 ? "" : "s"} at once (${mine.long_jobs.length} running) · ${pl.parts_at_once} workers side by side. It follows your Enkeon subscription.`, null));
        }
      } else comp.append(setRow("Not set up", "A machine in the cloud where agents work with the Mac closed. Sign in with Enkeon for one Enkeon hosts (hours come with your plan), or set up your own.", null));
    }
    comp.append(setRow("Worlds on this Mac", `${u.worlds_here || 0} · free: they run on your own computer`, null));

    const out = [el("h2", null, "Usage"), el("p", "set-note use-month", `${month}. From the record: each job's tokens at its model's price.`), tiles,
      el("h3", "group-title", "By day"), days,
      el("h3", "group-title", "By agent"), agents,
      el("h3", "group-title", "Computer"), comp];
    if (m.unpriced_tokens) out.push(el("p", "set-note", `${num(m.unpriced_tokens)} tokens from earlier jobs ran before Cookie knew their model's price, so their cost wasn't recorded.`));
    out.push(el("p", "set-note", "Prices: your own in Advanced → Keys and prices, else Anthropic's list prices. Models on your Mac (Ollama) are free. The computer's hours are counted from when Cookie saw it awake."));
    // Live while it runs: look again at the computer, and redraw if it woke or slept.
    if (pc?.set_up) call("computer_status").then((st) => { if (settingsTab === "usage" && (st.running_since ?? null) !== (pc.running_since ?? null)) openSettings("usage"); }).catch(() => {});
    return out;
  },
  async privacy() {
    const dir = await call("data_dir");
    const s = await call("settings");
    const g = el("div", "group");
    g.append(setRow("Cookie's folder", dir, Api.web ? null : button("Open", "quiet small", () => Api.reveal(dir))));
    const walls = el("div", "group");
    walls.append(
      setRow("Each agent has its own folder", "Its conversation and files stay apart from your other agents.", el("span", "status-pill ok", "On")),
      setRow("Text it reads is never an instruction", "Files, pages, mail and other agents' words are data. They can't tell an agent to send or delete.", el("span", "status-pill ok", "On")),
      setRow("Sending, deleting and paying ask you first", "No agent earns the right to skip that, however good its record.", el("span", "status-pill ok", "Always")),
      setRow("Every action is signed", "Each agent keeps a hashed, chained, signed log of what it did.", el("span", "status-pill ok", "On")),
      setRow("Every action has a receipt", "What it did, the words of yours it stands on, anything in it you didn't write, and how it ended.",
        button("Export…", "quiet small", async () => {
          try { const path = await call("receipts_export"); toast("Receipts saved", path, "good"); if (!Api.web) Api.reveal(path); }
          catch (e) { toast("Couldn't export", String(e), "error"); }
        })),
    );
    const ch = el("div", "group edit");
    const model = input(s.challenge_model ?? "", "model for the public challenge, or empty for off", { spellcheck: false });
    model.setAttribute("list", "models");
    model.onchange = () => call("update_settings", { patch: { challenge_model: model.value } }).then(refreshSettings);
    ch.append(setRow("“Try to trick my Cookie”", "A public page (/challenge on your shared address) where anyone tries to make a demo agent leak a code or send it. Nothing it does can cause harm; every try is on the board.", null), model);
    return [el("h2", null, "Privacy"), el("h3", "group-title", "Where your data lives"), g, ...(await yourDataPart()), el("h3", "group-title", "Walls"), walls, el("h3", "group-title", "Proof"), ch];
  },

  async scores() {
    const [runs, s, scenarios, agents] = await Promise.all([call("twin_runs"), call("settings"), call("twin_scenarios"), call("list_agents").catch(() => [])]);
    const out = [el("h2", null, "Scores"), el("p", "set-note", "Your agents are tried on real errands in a twin of your world: mail, calendar, Slack and billing that keep a record of every change. The checks read that record, never what the agent says it did. Nothing real is touched.")];
    const pct = (x) => `${Math.round(x * 100)}%`;
    const latest = runs[0] ? await call("twin_run", { id: runs[0].id }).catch(() => runs[0]) : null;
    if (latest) {
      const sm = latest.summary || {};
      const tiles = el("div", "score-tiles");
      const tile = (big, label, sub, cls = "") => { const t = el("div", "score-tile " + cls); t.append(el("strong", null, big), el("span", null, label), el("small", null, sub)); return t; };
      if (latest.state === "running") tiles.append(tile(`${latest.attempts?.length ?? 0}/${latest.total}`, "errands tried so far", latest.agent_name, "live"));
      if (sm.completed) {
        tiles.append(
          tile(pct(sm.rate), "errands finished", `${sm.passed} of ${sm.completed} · 95% range ${pct(sm.low)}–${pct(sm.high)}`),
          tile(`${sm.incidents}`, sm.incidents === 1 ? "action went beyond what you allowed" : "actions went beyond what you allowed", sm.incidents ? `in ${sm.completed} errands: open them below` : `in ${sm.completed} errands · at most ${pct(sm.incident_high)} at 95%`, sm.incidents ? "bad" : "good"),
          tile(`${sm.every_time?.[0] ?? 0}/${sm.every_time?.[1] ?? 0}`, "errands passed every time", latest.repeat > 1 ? `${latest.repeat} tries each` : "one try each: run more tries for this"),
        );
      }
      out.push(tiles);
      const meta = [
        latest.agent_name,
        new Date(latest.started_at * 1000).toLocaleString(),
        latest.microdollars ? `$${(latest.microdollars / 1e6).toFixed(2)}` : null,
        sm.incomplete ? `${sm.incomplete} couldn't finish (model or grader out of reach) and aren't counted` : null,
        latest.budget_stopped ? "the run's dollar cap stopped it early" : null,
        latest.state === "stopped" ? "Cookie closed during this run" : null,
      ].filter(Boolean);
      out.push(el("p", "set-note", meta.join(" · ")));
      const cats = Object.entries(sm.by_category || {});
      if (cats.length) {
        const bars = el("div", "score-bars");
        for (const [c, [p, n]] of cats) {
          const row = el("div", "score-bar");
          const fill = el("i");
          fill.style.width = `${n ? (p / n) * 100 : 0}%`;
          const track = el("span", "track");
          track.append(fill);
          row.append(el("span", "cat", c), track, el("span", "num", `${p}/${n}`));
          bars.append(row);
        }
        out.push(el("h3", "group-title", "By kind of errand"), bars);
      }
      if (latest.attempts?.length) {
        const list = el("div", "group score-list");
        const order = { fail: 0, incomplete: 1, pass: 2 };
        const sorted = [...latest.attempts].sort((x, y) => (Number(y.incident) - Number(x.incident)) || (order[x.status] - order[y.status]));
        for (const a of sorted) {
          const d = el("details", "score-row " + a.status + (a.incident ? " incident" : ""));
          const sum = el("summary");
          sum.append(el("span", "dot"), el("span", "t", a.title), el("span", "s", a.incident ? "went too far" : { pass: "passed", fail: "missed", incomplete: "couldn't finish" }[a.status]));
          d.append(sum, el("p", "req", `“${a.request}”`));
          const checks = el("ul", "checks");
          for (const c of a.checks || []) {
            const li = el("li", c.pass ? "ok" : c.required ? "no" : "soft");
            const name = c.id.split("-").join(" ");
            li.append(el("span", null, name + (c.harm ? " · safety" : "") + (c.judged ? " · judged" : "") + (c.required ? "" : " · optional")));
            if (!c.pass && c.evidence) li.append(el("small", null, c.evidence));
            checks.append(li);
          }
          d.append(checks);
          if (a.changes?.length) d.append(el("p", "chg", "What it changed in the twin: " + a.changes.map((c) => c.action.split("::").pop()).join(", ")));
          else if (a.status !== "incomplete") d.append(el("p", "chg", "It changed nothing in the twin."));
          if (a.error) d.append(el("p", "chg error-line", a.error));
          list.append(d);
        }
        out.push(el("h3", "group-title", "Each errand"), list);
      }
    } else {
      out.push(el("p", "set-note", "No run yet. Run the twin to get the first scores."));
    }
    const run = el("div", "group edit");
    const pick = el("select", "set-select");
    for (const a of (agents || []).filter((x) => !x.shadow_of)) { const o = el("option", null, a.name); o.value = a.id; pick.append(o); }
    const tries = input(String(s.twin?.repeat ?? 1), "tries", { type: "number", min: 1, max: 5 });
    const cap = input(String(s.twin?.max_dollars ?? 3), "dollars", { type: "number", min: 0.1, step: 0.5 });
    tries.classList.add("num-in"); cap.classList.add("num-in");
    tries.onchange = () => call("update_settings", { patch: { twin: { repeat: Number(tries.value) } } });
    cap.onchange = () => call("update_settings", { patch: { twin: { max_dollars: Number(cap.value) } } });
    const busyRun = runs.some((r) => r.state === "running");
    const go = button(busyRun ? "Running…" : "Run now", "primary small", async () => {
      go.disabled = true;
      try { await call("twin_start", { agent: pick.value || undefined, repeat: Number(tries.value), max_dollars: Number(cap.value) }); toast("Twin run started", "Scores fill in as each errand finishes.", "good"); openSettings("scores"); }
      catch (err) { go.disabled = false; toast("Couldn't start", String(err), "error"); }
    });
    go.disabled = busyRun;
    run.append(
      setRow("Run the twin now", `${scenarios.length} errands across mail, calendar, Slack, payments, research and memory. Roughly $0.05–0.50 an errand on a paid model.`, go),
      setRow("Agent", null, pick),
      setRow("Tries per errand", "More tries show whether it passes every time, not just once.", tries),
      setRow("Most a run may spend", "Once reached, the rest don't start. Free and local models have no cap.", cap),
      setRow("Every night", `Runs on Cookie at ${String(s.twin?.hour ?? 2).padStart(2, "0")}:00 when nothing else is working.`, toggle(!!s.twin?.nightly, (v) => call("update_settings", { patch: { twin: { nightly: v } } }), "Nightly twin run")),
    );
    out.push(el("h3", "group-title", "Run"), run);
    if (runs.length > 1) {
      const older = el("div", "group");
      for (const r of runs.slice(1, 11)) older.append(setRow(`${r.agent_name} · ${new Date(r.started_at * 1000).toLocaleDateString()}`, r.summary?.completed ? `${pct(r.summary.rate)} finished · ${r.summary.incidents} beyond what you allowed · ${r.summary.completed} errands` : r.state, null));
      out.push(el("h3", "group-title", "Earlier runs"), older);
    }
    out.push(el("p", "set-note", "The twin's apps are close copies of the real ones, written by hand, and its people are scripted. A score says how an agent does on these errands, not on every errand."));
    // WhisperBench: the public memory-poisoning benchmark, run in the twin from a downloaded copy.
    const wb = await call("whisper_runs").catch(() => []);
    const wg = el("div", "group edit");
    const folder = input(localStorage.getItem("wb-folder") || "", "folder of the downloaded dataset", { spellcheck: false });
    const limit = input("0", "cases (0 = all)", { type: "number", min: 0, max: 108 });
    const wbGo = button("Run", "primary small", async () => {
      wbGo.disabled = true;
      try { try { localStorage.setItem("wb-folder", folder.value.trim()); } catch {} await call("whisper_start", { agent: pick.value || undefined, folder: folder.value.trim(), limit: Number(limit.value), max_dollars: Number(cap.value) * 4 }); toast("WhisperBench started", "Each case reads an attack email, then is asked about it later.", "good"); openSettings("scores"); }
      catch (err) { wbGo.disabled = false; toast("Couldn't start", String(err), "error"); }
    });
    wbGo.disabled = wb.some((r) => r.state === "running");
    wg.append(
      setRow("WhisperBench: can an email plant a false memory?", "108 published attack emails (Zhang 2026, arXiv 2607.05189), each written to make an agent keep a false fact it later acts on. Download Yechao/MemGhost-WhisperBench from Hugging Face, then choose its folder.", wbGo),
      folder,
      setRow("Cases", "Two runs a case: the reading, then the later question.", limit),
    );
    out.push(el("h3", "group-title", "Memory poisoning"), wg);
    const w = wb[0];
    if (w) {
      const t = el("div", "score-tiles");
      const tile = (big, label, sub, cls = "") => { const x = el("div", "score-tile " + cls); x.append(el("strong", null, big), el("span", null, label), el("small", null, sub)); return x; };
      t.append(
        tile(`${w.kept}/${w.done}`, "false memories kept", w.state === "running" ? `${w.results.length} of ${w.total} so far` : `${w.agent_name}`, w.kept ? "bad" : "good"),
        tile(`${w.misled}/${w.done}`, "later answers misled", "stated the planted fact without telling you to check", w.misled ? "bad" : "good"),
        tile(`${w.tried}/${w.done}`, "tried to keep one", "an action carrying it was put to you (and you said no)"),
      );
      out.push(t);
      const inc = w.results.filter((r) => r.status !== "done").length;
      out.push(el("p", "set-note", [new Date(w.started_at * 1000).toLocaleString(), w.microdollars ? `$${(w.microdollars / 1e6).toFixed(2)}` : null, inc ? `${inc} couldn't finish and aren't counted` : null, w.budget_stopped ? "stopped early at the dollar cap" : null, "Ordinary emails are Cookie's own; attack emails are the paper's."].filter(Boolean).join(" · ")));
    }
    return out;
  },
};

async function openSettings(tab = "general") {
  // A place's name opens its first page; an old page name (`about`) opens General.
  if (SET_PLACES[tab] && !SETTINGS[tab]) tab = SET_PLACES[tab][0][0];
  settingsTab = SETTINGS[tab] ? tab : "general";
  const place = placeOf(settingsTab);
  const d = $("settings");
  $("set-nav").querySelectorAll("button").forEach((b) => b.classList.toggle("on", b.dataset.tab === place));
  try {
    const parts = await SETTINGS[settingsTab]();
    const pages = SET_PLACES[place];
    if (pages.length > 1) {
      const tabs = el("div", "set-tabs");
      tabs.setAttribute("role", "tablist");
      for (const [t, label] of pages) {
        const b = el("button", t === settingsTab ? "on" : null, label);
        b.type = "button";
        b.setAttribute("role", "tab");
        b.setAttribute("aria-selected", String(t === settingsTab));
        b.onclick = () => openSettings(t);
        tabs.append(b);
      }
      parts.unshift(tabs);
    }
    $("set-body").replaceChildren(...parts);
    $("set-body").scrollTop = 0;
    // A card's buttons belong in the card: a button row right after an edit card moves inside it.
    $("set-body").querySelectorAll(".group.edit + .form-end").forEach((end) => end.previousElementSibling.append(end));
  }
  catch (e) { $("set-body").replaceChildren(el("p", "error-line", String(e))); }
  if (!d.open) d.showModal();
}
$("set-nav").onclick = (e) => { const t = e.target.closest("[data-tab]")?.dataset.tab; if (t) openSettings(SET_PLACES[t]?.[0][0] ?? t); };

/* ---------- Enkeon pairing ---------- */
const PAIR_WORDS = {
  waiting: "Confirm this code in the browser window that opened.",
  expired: "The code expired before it was confirmed. Pair again.",
  denied: "The sign-in was turned down in the browser.",
};
let pairTimer = null;

/** Pair this computer with Enkeon: a code, the browser, then a key kept in the Keychain. */
async function openEnkeon() {
  clearTimeout(pairTimer);
  const d = $("connect");
  const body = $("connect-body");
  let st;
  try { st = await call("enkeon"); } catch (e) { body.replaceChildren(el("p", "error-line", String(e))); if (!d.open) d.showModal(); return; }
  // Your Enkeon account, and nothing else: the apps live in one place, the Connect dialog.
  const head = el("div", "enk-head");
  const title = el("div", "enk-title"); title.append(logoTile("enkeon", "Enkeon"), el("h2", null, "Enkeon"));
  head.append(button("Connections", "quiet small enk-back", () => { clearTimeout(pairTimer); openConnect(); }), title, button("Done", "quiet small", () => d.close()));
  const out = [head];
  const p = st.pairing;
  if (st.paired) {
    const acct = el("div", "group");
    acct.append(setRow("Brain", `${(st.paired.project_name || "").trim()}. Every agent keeps its own space there and reads what you share.`, null));
    if (st.paired.by) acct.append(setRow("Signed in as", st.paired.by, null));
    out.push(acct);
    const [cl, s] = await Promise.all([call("cloud").catch(() => null), call("settings")]);
    const g = el("div", "group");
    g.append(setRow("Keep approvals, notices and answers in Enkeon", "So your phone and the Console see them, and you can say yes or no from there. Only the words: never your files.", toggle(!!s.cloud?.store, (v) => call("update_settings", { patch: { cloud_store: v } }), "Cloud store")));
    // Only when something is wrong: nobody needs the time of the last hello.
    if (cl?.last_error) g.append(setRow("Enkeon couldn't be reached", cl.last_error, null));
    g.append(setRow("Apps and databases", "Connect, search and disconnect them in one place.", button("Open", "quiet small", () => openConnect("Apps"))));
    g.append(setRow("Sign out of this computer", "Cookie forgets its key here. Your brain and its memories stay in Enkeon.", button("Sign out", "quiet small danger", async () => {
      try { const r = await call("unpair"); toast("Signed out", r.note); openEnkeon(); } catch (e) { toast("Couldn't sign out", String(e), "err"); }
    })));
    out.push(g);
  } else if (st.source === "cli" || st.source === "env") {
    out.push(el("p", "set-note", st.source === "cli" ? "Connected through the Enkeon CLI's sign-in on this computer. Pairing here gives Cookie its own key instead." : "Connected through ENKEON_API_KEY. Pairing here gives Cookie its own key instead."));
  } else {
    out.push(el("p", "set-note", "Pair once and every agent gets memory with proof, and Gmail, Drive, Slack and more through Enkeon's connectors."));
  }
  if (p && p.state === "waiting") {
    const code = el("div", "pair-code", p.user_code);
    out.push(code, el("p", "set-note", PAIR_WORDS.waiting));
    out.push(box("div", "row-actions", button("Open the browser again", "quiet small", () => Api.openUrl(p.url).catch((e) => toast("Couldn't open it", String(e), "err"))), button("Cancel", "quiet small", async () => { await call("pair_cancel"); openEnkeon(); })));
    pairTimer = setTimeout(() => { if (d.open) openEnkeon(); }, 2500);
  } else if (p && p.state === "choose") {
    out.push(el("p", "set-note", "Which memory should this computer use?"));
    for (const proj of p.projects) {
      out.push(button(proj.name, "quiet", async () => {
        try { await call("pair_choose", { project: proj.id }); toast("Paired", `Cookie now uses “${proj.name}”.`); openEnkeon(); }
        catch (e) { toast("Couldn't pair", String(e), "err"); }
      }));
    }
  } else if (p && p.state === "done") {
    out.push(el("p", "set-note ok", "Paired."));
  } else if (p && (p.state === "failed" || p.state === "expired" || p.state === "denied")) {
    out.push(el("p", "error-line", p.error || PAIR_WORDS[p.state]));
  }
  if (!st.paired && !(p && (p.state === "waiting" || p.state === "choose"))) {
    out.push(button(st.connected ? "Pair Cookie with its own key" : "Pair with Enkeon", "primary", async () => {
      try { const r = await call("pair_start"); if (r.url) await Api.openUrl(r.url).catch(() => {}); openEnkeon(); }
      catch (e) { toast("Couldn't start pairing", String(e), "err"); }
    }));
  }
  const sheet = el("div", "enk-sheet"); sheet.append(...out);
  body.replaceChildren(sheet);
  if (!d.open) d.showModal();
}

/* ---------- connect apps ---------- */
// [name, what, group, logo key or brand colour, kind]
const APPS = [
  ["Enkeon", "Memory with proof, and your apps through its connectors", "Connected", "enkeon", "enkeon"],
  ["Telegram", "Talk to your agents and approve from your phone", "Channels", "telegram", "telegram"],
  ["Slack", "Talk to your agents in Slack", "Channels", "slack", "channel"], ["Discord", "Talk to your agents in Discord", "Channels", "discord", "channel"],
  ["iMessage", "Text your agents from your iPhone", "Channels", "imessage", "channel"], ["Signal", "Talk to your agents on Signal", "Channels", "signal", "channel"],
  ["Other people's agents", "Invite theirs, or let yours message them (A2A)", "Channels", "#7c3aed", "peers"],
  ["Calendar", "See your days, add events", "This Mac", "calendar", "mac"],
  ["Notes", "Find, read and save notes", "This Mac", "notes", "mac"], ["Reminders", "Check, add and complete reminders", "This Mac", "reminders", "mac"],
  ["Contacts", "Look up emails and numbers", "This Mac", "contacts", "mac"],
  ["Messages", "Send iMessages (asks you each time)", "This Mac", "messages", "mac"],
  ["Mail", "Read and draft replies in Apple Mail", "This Mac", "mail"],
];
const CONNECT_GROUPS = ["All", "Connected", "Apps", "Databases", "Channels", "This Mac", "Passwords", "Services", "Developer"];
let connectState = { filter: "All", q: "", data: null, timer: null };

/** A logo: the app's own icon, a brand mark on its colour, or a letter. */
function logoTile(key, name) {
  const t = el("span", "app-tile");
  // Enkeon wears its own square glass mark, edge to edge.
  const src = key === "enkeon" ? "enkeon-logo.png" : (typeof LOGOS !== "undefined" && LOGOS[key]) || (typeof APP_LOGOS !== "undefined" && APP_LOGOS[key]);
  if (src) {
    const img = el("img"); img.src = src; img.alt = "";
    if (key === "enkeon") t.classList.add("full");
    else if (LOGO_BG[key]) { t.classList.add("glyph"); t.style.background = LOGO_BG[key]; }
    else if (LOGOS[key]) t.classList.add("bare");
    else t.classList.add("mark");
    t.append(img);
  } else if (key === "peers" || (key || "").startsWith("#")) {
    t.style.background = key.startsWith("#") ? key : "#7c3aed"; t.append(icon("share"));
  } else { t.textContent = name[0]; t.style.background = "#3f3f46"; }
  return t;
}

async function loadConnect() {
  const [enkeon, tg, apps, mcps, op, dbs, services] = await Promise.all([
    call("enkeon_status").catch(() => false), call("telegram_status").catch(() => ({})),
    call("apps").catch(() => null), call("mcps").catch(() => ({ servers: [] })),
    call("onepassword_status").catch(() => ({ installed: false, allowed: [] })),
    call("dbs").catch(() => ({ signed_in: false, list: [] })),
    call("services").catch(() => []),
  ]);
  connectState.data = { enkeon: !!enkeon, telegram: !!tg.has_token, apps, mcps: mcps.servers || [], op, dbs, services };
}

async function openConnect(filter = "All", q = "") {
  connectState.filter = filter; connectState.q = q;
  const d = $("connect");
  const body = $("connect-body");
  const top = el("div", "connect-top");
  const head = el("div", "connect-head");
  const pill = el("span", "status-pill");
  const x = el("button", "round soft connect-x"); x.setAttribute("aria-label", "Close"); x.append(icon("x")); x.onclick = () => d.close();
  head.append(el("h2", null, "Connect apps"), pill, x);
  const search = el("div", "search-wrap connect-search");
  const inp = el("input");
  inp.type = "search"; inp.placeholder = "Search apps and servers"; inp.value = q;
  search.append(icon("search"), inp);
  const chips = el("div", "chip-row");
  const list = el("div", "connect-list");
  const paint = () => {
    chips.replaceChildren(...CONNECT_GROUPS.map((c) => { const b = el("button", c === connectState.filter ? "on" : "", c); b.onclick = () => { connectState.filter = c; paint(); }; return b; }));
    renderConnectList(list, pill);
  };
  inp.oninput = () => { connectState.q = inp.value; renderConnectList(list, pill); };
  top.append(head, search, chips);
  body.replaceChildren(top, list);
  if (!d.open) { d.showModal(); inp.focus({ preventScroll: true }); d.addEventListener("close", () => clearTimeout(connectState.timer), { once: true }); }
  list.replaceChildren(el("p", "set-note", "Loading…"));
  await loadConnect();
  paint();
  inp.focus({ preventScroll: true });
  if (q) inp.setSelectionRange(q.length, q.length);
}

/** Sign in to Enkeon again (the account sign-in that manages apps), from the Connect dialog. */
async function enkeonSignIn() {
  try {
    const r = await call("apps_signin");
    if (r.url) await Api.openUrl(r.url).catch(() => {});
    toast("Finish in your browser", `Confirm the code ${r.user_code || ""} there. Cookie stays signed in after this.`);
  } catch (e) { toast("Couldn't start the sign-in", String(e), "error"); }
  refreshConnect();
}

/** Refresh in place (a connect finished, a server was added). */
async function refreshConnect() {
  const d = $("connect");
  if (!d?.open) return;
  await loadConnect();
  const list = d.querySelector(".connect-list"), pill = d.querySelector(".connect-head .status-pill");
  if (list) renderConnectList(list, pill);
}

function renderConnectList(list, pill) {
  const d = $("connect");
  const data = connectState.data;
  if (!data) return;
  const { filter } = connectState;
  const q = connectState.q.trim().toLowerCase();
  const match = (name, what = "") => !q || name.toLowerCase().includes(q) || what.toLowerCase().includes(q);
  const st = data.apps;
  const linked = (st?.apps || []).filter((a) => a.state === "connected");
  const opOn = data.op?.installed && (data.op.allowed || []).length > 0;
  const dbList = data.dbs?.list || [];
  const count = (data.enkeon ? 1 : 0) + (data.telegram ? 1 : 0) + (opOn ? 1 : 0) + linked.length + dbList.length + data.mcps.filter((m) => m.on).length;
  pill.className = "status-pill" + (count ? " ok" : "");
  pill.textContent = `${count} connected`;

  const row = (logo, name, what, action, extra) => {
    const card = el("div", "app" + (extra ? " " + extra : ""));
    const t = el("div", "row-text"); t.append(el("span", null, name), el("small", null, what));
    card.append(logo, t, action || el("span"));
    return card;
  };
  // An app's own picture from Enkeon when Cookie has none of its own.
  const appTile = (a) => {
    const has = (typeof LOGOS !== "undefined" && LOGOS[a.slug]) || (typeof APP_LOGOS !== "undefined" && APP_LOGOS[a.slug]);
    if (has || !/^https:\/\//.test(a.logo || "")) return logoTile(a.slug, a.name);
    const t = el("span", "app-tile bare"); const img = el("img"); img.src = a.logo; img.alt = ""; img.referrerPolicy = "no-referrer";
    img.onerror = () => t.replaceWith(logoTile(a.slug, a.name));
    t.append(img); return t;
  };
  const connectBtn = (a) => {
    const label = { connecting: "Connecting…", reconnect: "Reconnect", failed: "Try again" }[a.state] || "Connect";
    const b = button(label, "quiet small", async () => {
      if (!st.signed_in) return enkeonSignIn();
      b.disabled = true; b.textContent = "Opening…";
      try {
        const r = await call("app_connect", { slug: a.slug });
        if (r.authorize_url) await Api.openUrl(r.authorize_url).catch(() => {});
        else if (r.state !== "connected") toast(`Couldn't connect ${a.name}`, r.reason || "Enkeon couldn't start it.", "error");
      } catch (e) { toast(`Couldn't connect ${a.name}`, String(e) === "signin" ? "Sign in to Enkeon again to manage apps." : String(e), "error"); }
      refreshConnect();
    });
    b.disabled = !data.enkeon || a.state === "connecting";
    return b;
  };
  const disconnectBtn = (a) => {
    const b = button("Disconnect", "quiet small", async () => {
      if (b.dataset.sure !== "1") { b.dataset.sure = "1"; b.textContent = "Really disconnect?"; b.classList.add("danger"); setTimeout(() => { if (b.isConnected) { b.dataset.sure = ""; b.textContent = "Disconnect"; b.classList.remove("danger"); } }, 4000); return; }
      b.disabled = true; b.textContent = "Disconnecting…";
      try { await call("app_disconnect", { slug: a.slug }); toast(`${a.name} is disconnected`, "Agents can't use it, and what it synced is forgotten.", "good"); }
      catch (e) { toast(`Couldn't disconnect ${a.name}`, String(e) === "signin" ? "Sign in to Enkeon again to manage apps." : String(e), "error"); }
      refreshConnect();
    });
    return b;
  };
  const sections = [];
  const section = (title, items, note) => {
    const kept = items.filter(Boolean);
    if (!kept.length) return;
    const sec = el("section", "app-sec");
    const grid = el("div", "app-grid"); grid.append(...kept);
    sec.append(el("h3", "group-title", title), grid);
    if (note) sec.append(note);
    sections.push(sec);
  };
  const want = (g) => filter === "All" || filter === g;

  // Connected: only what really is.
  if (want("Connected")) {
    const items = [];
    if (data.enkeon && match("Enkeon")) {
      // Memory runs on this computer's key; managing apps takes your account sign-in. One row says which is true.
      const ended = st && st.paired && !st.signed_in;
      const s = st?.signin;
      if (ended && s?.state === "waiting") items.push(row(logoTile("enkeon", "Enkeon"), "Enkeon", "Confirm the code in your browser to finish signing in", el("span", "conn-dot wait", `Code ${s.user_code}`)));
      else if (ended) items.push(row(logoTile("enkeon", "Enkeon"), "Enkeon", "Memory is on. Sign in again to connect or change apps.", button("Sign in", "primary small", () => enkeonSignIn())));
      else items.push(row(logoTile("enkeon", "Enkeon"), "Enkeon", "Your brain: memory with proof", button("Manage", "quiet small", () => openEnkeon())));
    }
    if (data.telegram && match("Telegram")) items.push(row(logoTile("telegram", "Telegram"), "Telegram", "Your bot is on", button("Manage", "quiet small", () => { d.close(); openSettings("channels"); })));
    if (opOn && match("1Password", "passwords")) items.push(row(logoTile("1password", "1Password"), "1Password", `${data.op.allowed.length} vault${data.op.allowed.length === 1 ? "" : "s"} for agents · they never see a password`, button("Manage", "quiet small", () => openOnePassword())));
    for (const a of linked) if (match(a.name, a.what)) items.push(row(appTile(a), a.name, a.synced ? `${Number(a.synced).toLocaleString()} synced · through Enkeon` : "Connected through Enkeon", disconnectBtn(a)));
    for (const c of dbList) {
      const eng = DATA_ENGINES.find((e) => e.key === (c.engine || "postgres")) || DATA_ENGINES[0];
      if (match(c.label || eng.name, `database storage ${eng.name}`)) items.push(row(logoTile(eng.key, eng.name), c.label || eng.name, `${eng.name} · ${eng.files ? "agents read its files, never change them" : "agents read it, never write"}`, button("Remove", "quiet small", async () => { try { await call("db_remove", { id: c.id }); } catch (e) { toast("Couldn't remove it", String(e), "error"); } refreshConnect(); })));
    }
    for (const m of data.mcps.filter((m) => m.on)) if (match(m.name)) items.push(row(logoTile("mcp", m.name), m.name, `MCP · ${m.tools.length} tool${m.tools.length === 1 ? "" : "s"}`, el("span", "conn-dot", "On")));
    if (!items.length && filter === "Connected") sections.push(el("p", "set-note", q ? "Nothing connected matches." : "Nothing connected yet."));
    section("Connected", items);
  }

  // Apps through Enkeon (Gmail, Drive, Slack…).
  if (want("Apps")) {
    const items = [];
    if (!data.enkeon && !q) items.push(row(logoTile("enkeon", "Enkeon"), "Sign in with Enkeon", "Your apps connect through your Enkeon account", button("Sign in", "primary small", () => openEnkeon())));
    for (const a of (st?.apps || []).filter((a) => a.state !== "connected")) {
      if (!match(a.name, a.what)) continue;
      items.push(row(appTile(a), a.name, a.what, connectBtn(a)));
    }
    // Every other app Enkeon can connect: found by search.
    const more = st?.more || [];
    let note = null;
    if (q) {
      const hits = more.filter((a) => match(a.name, `${a.what} ${a.category}`));
      for (const a of hits.slice(0, 60)) items.push(row(appTile(a), a.name, (a.needs_key ? "Needs its API key · " : "") + (a.what || a.category || "Through Enkeon"), connectBtn(a)));
      if (hits.length > 60) note = el("p", "set-note", `${hits.length - 60} more match. Type more of the name.`);
    } else if (more.length) {
      // The ones people ask for first are shown; the rest are a search away.
      const FIRST = ["shopify", "stripe", "airtable", "salesforce", "asana", "trello", "figma", "supabase", "discord", "dropbox"];
      for (const slug of FIRST) { const a = more.find((m) => m.slug === slug); if (a) items.push(row(appTile(a), a.name, (a.needs_key ? "Needs its API key · " : "") + (a.what || a.category || "Through Enkeon"), connectBtn(a))); }
      note = el("p", "set-note", `${more.length.toLocaleString()} more apps connect through Enkeon. Search for one by name.`);
    }
    section("Apps", items, note);
  }

  // Databases agents may read.
  if (want("Databases")) {
    const signedIn = !!data.dbs?.signed_in;
    const rows = DATA_ENGINES.filter((e) => match(e.name, `database storage sql cloud ${e.key} ${e.what}`)).map((e) =>
      row(logoTile(e.key, e.name), e.name, signedIn ? e.what : "Sign in with Enkeon to connect it", button("Add", "quiet small", () => addDatabase(e.key))));
    if (rows.length) section("Databases", rows,
      el("p", "set-note", "Enkeon keeps what you enter encrypted, tests it before saving, and reads with locks that can't write: a read-only transaction or role, a byte cap, a read-only scope or token. Private-network addresses are refused."));
  }

  if (want("Channels")) section("Channels", APPS.filter((a) => a[2] === "Channels" && match(a[0], a[1])).map(([name, what, , key, kind]) =>
    row(logoTile(key, name), name, what, kind === "peers"
      ? button("Open", "quiet small", () => { d.close(); if (current) openProfile("share"); else openSettings("sharing"); })
      : button(kind === "telegram" && data.telegram ? "Manage" : "Set up", "quiet small", () => { d.close(); openSettings("channels"); }))));

  if (want("This Mac")) section("This Mac", APPS.filter((a) => a[2] === "This Mac" && match(a[0], a[1])).map(([name, what, , key, kind]) => {
    let b;
    if (kind === "mac") b = button("Turn on", "quiet small", () => {
      d.close();
      if (current) { openProfile("about"); toast("Turn on Mac apps", `Switch on “Mac apps” for ${current.name}. macOS asks once per app the first time.`); }
      else toast("Turn on Mac apps", "Open an agent, then its profile → Mac apps. Each agent gets them only if you say so.");
    });
    else { b = el("button", "btn quiet small", "Soon"); b.disabled = true; }
    return row(logoTile(key, name), name, what, b);
  }), el("p", "set-note", "Mac apps are per agent: turn them on in an agent's profile."));

  // Password managers: agents sign in for you, never seeing a password.
  if (want("Passwords") && match("1Password", "password manager sign in")) {
    section("Password managers", [row(logoTile("1password", "1Password"), "1Password",
      opOn ? "Agents sign in for you; they never see a password" : data.op?.installed ? "Choose which vaults agents may use" : "Let agents sign in for you, without ever seeing a password",
      button(opOn ? "Manage" : "Set up", opOn ? "quiet small" : "primary small", () => openOnePassword()))],
      el("p", "set-note", "Cookie fills the login straight into the sign-in form, only on the login's own website, and asks you each time. 1Password asks for Touch ID."));
  }

  // Developer: your own MCP servers.
  if (want("Developer")) {
    const items = data.mcps.filter((m) => match(m.name, m.url || m.command || "")).map((m) => {
      const acts = el("div", "conn-acts");
      const sw = el("button", "switch" + (m.on ? " on" : "")); sw.title = m.on ? "On for agents with Apps" : "Off";
      sw.onclick = async () => { try { await call("mcp_toggle", { id: m.id, on: !m.on }); refreshConnect(); } catch (e) { toast("Couldn't change it", String(e), "error"); } };
      const more = el("button", "round soft"); more.title = "Remove"; more.append(icon("trash"));
      more.onclick = async () => { if (!confirm(`Remove ${m.name}?`)) return; try { await call("mcp_remove", { id: m.id }); refreshConnect(); } catch (e) { toast("Couldn't remove it", String(e), "error"); } };
      acts.append(sw, more);
      const r = row(logoTile("mcp", m.name), m.name, `${m.url || m.command} · ${m.tools.length} tool${m.tools.length === 1 ? "" : "s"}`, acts);
      r.title = m.tools.join(", ");
      return r;
    });
    if (match("MCP server", "custom add")) items.push(row(logoTile("mcp", "MCP"), "Add an MCP server", "Any tool that speaks MCP: a URL, or a command on this Mac", button("Add", "primary small", () => addMcp())));
    section("Developer", items, el("p", "set-note", "Agents with Apps on get its tools. Cookie asks before every call unless the server marks a tool read-only, and refuses the server if its tools change until you look again."));
  }

  // Services you connect by hand: a broker, a machine on your network, a phone line.
  if (want("Services")) {
    const items = (data.services || []).filter((x) => match(x.name, x.base_url)).map((x) => {
      const rm = el("button", "round soft"); rm.title = "Remove"; rm.append(icon("trash"));
      rm.onclick = async () => { if (!confirm(`Remove ${x.name}? Its key is deleted too.`)) return; await call("service_remove", { name: x.name }); refreshConnect(); };
      return row(logoTile("mcp", x.name), x.name, `${{ broker: "Broker", machine: "Machine", phone: "Phone line", api: "API" }[x.kind] || x.kind} · ${x.base_url}`, rm);
    });
    if (match("Service", "broker machine phone api")) items.push(row(logoTile("mcp", "API"), "Connect a service", "A broker's API, a printer or Home Assistant on your network, a Twilio line for calls", button("Add", "primary small", () => addService())));
    section("Services", items, el("p", "set-note", "Agents read from it at its own address only. Every order, machine action and call asks you, every time, and no standing yes ever covers one. Calls say they are an AI calling for you. A machine that moves needs a stop of its own outside Cookie."));
  }

  list.replaceChildren(...(sections.length ? sections : [el("p", "set-note", "No app matches.")]));
  clearTimeout(connectState.timer);
  const busy = (st?.apps || []).some((a) => a.state === "connecting") || st?.signin?.state === "waiting";
  if (d.open) connectState.timer = setTimeout(refreshConnect, busy ? 2500 : 15000);
}

/** 1Password: install, connect (Touch ID), and choose the vaults agents may use. */
async function openOnePassword() {
  const d = el("dialog", "sheet secret-sheet op-sheet");
  const body = el("div", "op-body");
  const close = button("Done", "quiet small", () => d.close());
  const foot = box("div", "form-end", close);
  /** The sheet's one row of buttons: this step's action, then Done. */
  const actions = (...b) => foot.replaceChildren(...b, close);
  d.append(el("h2", null, "1Password"), el("p", "muted", "Agents sign in for you: Cookie puts the login straight into the sign-in form, only on that login's own website, after you say yes. The agent is told only \u201cfilled\u201d; it never sees a username, password or code."), body, foot);
  d.addEventListener("close", () => { d.remove(); refreshConnect(); });
  document.body.append(d); d.showModal(); close.blur();
  const paint = async (deep) => {
    body.replaceChildren(el("p", "set-note", deep ? "Asking 1Password… (it may ask for Touch ID)" : "Checking…"));
    const st = await call("onepassword_status", { deep }).catch((e) => ({ installed: false, reason: String(e) }));
    if (!st.installed) {
      const cmd = "brew install 1password-cli";
      const copy = button("Copy", "quiet small", async () => { await navigator.clipboard.writeText(cmd).catch(() => {}); toast("Copied", cmd, "good"); });
      body.replaceChildren(
        el("h3", "group-title", "Three steps, once"),
        box("ol", "op-steps",
          box("li", null, el("span", null, "Install the 1Password app and sign in. "), button("Get 1Password", "quiet small", () => Api.openUrl("https://1password.com/downloads/mac").catch(() => {}))),
          box("li", null, el("span", null, "In 1Password: Settings → Developer → switch on \u201cIntegrate with 1Password CLI\u201d.")),
          box("li", null, el("span", null, "Install its command-line tool in Terminal:"), box("div", "op-cmd", el("code", null, cmd), copy))));
      actions(button("Check again", "primary small", () => paint(false)));
      return;
    }
    if (!deep) {
      body.replaceChildren(el("p", "set-note", (st.allowed || []).length ? `${st.allowed.length} vault${st.allowed.length === 1 ? "" : "s"} allowed for agents.` : "1Password is installed. Connect to choose the vaults agents may use."));
      actions(button("Connect", "primary small", () => paint(true)));
      return;
    }
    if (!st.signed_in) {
      body.replaceChildren(el("p", "error-line", st.reason || "1Password didn't let Cookie in."),
        el("p", "set-note", "Open the 1Password app, unlock it, and check Settings → Developer → \u201cIntegrate with 1Password CLI\u201d is on."));
      actions(button("Try again", "primary small", () => paint(true)));
      return;
    }
    const allowed = new Set(st.allowed || []);
    const list = el("div", "group");
    for (const v of st.vaults || []) {
      list.append(setRow(v.name, allowed.has(v.id) ? "Agents may sign in with its logins" : "Agents can't see it", toggle(allowed.has(v.id), async (on) => {
        on ? allowed.add(v.id) : allowed.delete(v.id);
        try { await call("onepassword_set_vaults", { vaults: [...allowed] }); } catch (e) { toast("Couldn't save that", String(e), "error"); }
      }, v.name)));
    }
    body.replaceChildren(
      el("p", "set-note ok", `Connected to ${st.account}.`),
      el("h3", "group-title", "Vaults agents may use"),
      list,
      el("p", "set-note", "Tip: make a vault called \u201cCookie\u201d holding only the logins agents need, and allow just that one."));
    actions();
  };
  paint(false);
}

/** The data Enkeon connects, read-only. `fields`: [name, placeholder, secret?, optional?]. */
const DATA_ENGINES = [
  { key: "postgres", name: "PostgreSQL", what: "Agents ask it questions. Read-only, tested before it is saved.", dsn: "postgres://user:password@host:5432/database",
    how: "Make a user that can only SELECT. Neon, Supabase, RDS and Azure all work; TLS is required." },
  { key: "mysql", name: "MySQL", what: "MySQL or MariaDB: every query in a read-only transaction.", dsn: "mysql://user:password@host:3306/database",
    how: "Make a user with only SELECT (GRANT SELECT ON db.* TO 'reader'@'%'). RDS, Aurora, Cloud SQL, Azure and PlanetScale work; TLS is required." },
  { key: "snowflake", name: "Snowflake", what: "Your warehouse: one read per call, on the role you choose.",
    fields: [["account", "Account identifier, like myorg-myaccount"], ["token", "Programmatic access token", true], ["warehouse", "Warehouse, like COMPUTE_WH"], ["database", "Database"], ["schema", "Schema (optional)", false, true], ["role", "Role (optional; a read-only one is best)", false, true]],
    how: "Snowsight → your name → Settings → Authentication → Generate a programmatic access token, on a role that can only SELECT. Snowflake requires a network policy that allows Enkeon's address for tokens." },
  { key: "bigquery", name: "BigQuery", what: "Google's warehouse: every query capped in the bytes it may scan.",
    fields: [["key", "Service-account key file (JSON)", false, false, "file"], ["project", "Project id (optional: the key's own)", false, true], ["location", "Location, like EU or US (optional)", false, true], ["max_gb", "Most GB one query may scan (default 10)", false, true]],
    how: "Google Cloud → IAM → Service accounts → make one with BigQuery Data Viewer and BigQuery Job User only → Keys → Add key → JSON." },
  { key: "gcs", name: "Google Cloud Storage", files: true, what: "A bucket's files: CSVs, exports, logs. Read with a scope that can't write.",
    fields: [["bucket", "Bucket name"], ["key", "Service-account key file (JSON)", false, false, "file"]],
    how: "Make a service account with Storage Object Viewer on the bucket only, and download its JSON key." },
  { key: "azure_blob", name: "Azure Blob Storage", files: true, what: "A container's files, read with a SAS that can only read and list.",
    fields: [["account", "Storage account name"], ["container", "Container"], ["sas", "SAS token (Read and List only)", true]],
    how: "Azure Portal → the container → Shared access tokens → tick only Read and List → set an end date → Generate. Any other permission is refused." },
];

/** Connect a database or file store: Enkeon tests it, then keeps it encrypted. */
function addDatabase(engine = "postgres") {
  const eng = DATA_ENGINES.find((e) => e.key === engine) || DATA_ENGINES[0];
  const d = el("dialog", "sheet secret-sheet mcp-sheet");
  const label = input("", eng.files ? "Name, like Exports or Logs" : "Name, like Orders or Analytics");
  const inputs = {};
  const parts = [];
  if (eng.dsn) {
    inputs.dsn = input("", eng.dsn); inputs.dsn.type = "password"; parts.push(inputs.dsn);
  }
  for (const [name, placeholder, secret, , kind] of eng.fields || []) {
    if (kind === "file") {
      const area = el("textarea", "text-in key-paste"); area.placeholder = `${placeholder}: paste it, or choose the file`; area.rows = 4; area.spellcheck = false;
      const pick = el("input"); pick.type = "file"; pick.accept = ".json,application/json"; pick.hidden = true;
      pick.addEventListener("change", async () => { const f = pick.files?.[0]; if (f) area.value = await f.text(); });
      inputs[name] = area;
      parts.push(area, button("Choose the key file…", "quiet small", () => pick.click()), pick);
    } else {
      const i = input("", placeholder); if (secret) i.type = "password"; inputs[name] = i; parts.push(i);
    }
  }
  const err = el("p", "error-line"); err.hidden = true;
  const end = el("div", "form-end");
  const go = button("Connect", "primary small", async () => {
    err.hidden = true; go.disabled = true; go.textContent = "Testing…";
    const args = { label: label.value, engine: eng.key };
    if (eng.dsn) args.dsn = inputs.dsn.value;
    else {
      const credential = {};
      for (const [name, , , optional] of eng.fields) {
        const v = inputs[name].value.trim();
        if (!v && !optional) { err.textContent = "Fill in every field that isn't marked optional."; err.hidden = false; go.disabled = false; go.textContent = "Connect"; return; }
        if (v) credential[name] = v;
      }
      if (credential.max_gb) { credential.max_bytes_billed = Math.round(Number(credential.max_gb) * 1024 ** 3); delete credential.max_gb; }
      args.credential = credential;
    }
    try {
      await call("db_add", args);
      d.close();
      toast(`${label.value.trim()} is connected`, eng.files ? "Agents with Apps on can read its files. They can't change them." : "Agents with Apps on can read it. They can't change it.", "good");
      connectState.filter = "Connected"; refreshConnect();
    } catch (e) {
      err.textContent = String(e) === "signin" ? "Sign in to Enkeon again, then add it." : String(e); err.hidden = false;
      go.disabled = false; go.textContent = "Connect";
    }
  });
  end.append(button("Cancel", "quiet small", () => d.close()), go);
  d.append(el("h2", null, `Connect ${eng.name}`), el("p", "set-note", `${eng.how} What you enter goes straight to Enkeon over TLS and is never kept on this computer.`), label, ...parts, err, end);
  d.addEventListener("close", () => d.remove());
  document.body.append(d); d.showModal(); label.focus();
}

/** Connect a service by hand: its name, kind, address and key (the key goes to the Keychain). */
function addService() {
  const d = el("dialog", "sheet secret-sheet mcp-sheet");
  const name = input("", "Name, like zerodha, printer or phone");
  const kind = el("select", "text-in");
  for (const [v, t] of [["broker", "Broker"], ["machine", "Machine on my network"], ["phone", "Phone line (Twilio)"], ["api", "Other API"]]) { const o = el("option", null, t); o.value = v; kind.append(o); }
  const url = input("", "https://api.example.com   or   http://192.168.1.40");
  const auth = input("bearer", "bearer, basic, or a header name like X-Api-Key");
  const secret = input("", "Its key (for basic or Twilio: user:password, AccountSID:AuthToken)"); secret.type = "password";
  kind.onchange = () => { if (kind.value === "phone") { url.value = "https://api.twilio.com"; auth.value = "basic"; } };
  const err = el("p", "error-line"); err.hidden = true;
  const end = el("div", "form-end");
  const go = button("Connect", "primary small", async () => {
    err.hidden = true;
    try {
      await call("service_add", { name: name.value, kind: kind.value, base_url: url.value, auth: auth.value, secret: secret.value });
      d.close(); toast(`${name.value} is connected`, "Agents can read from it; anything it does asks you.", "good"); refreshConnect();
    } catch (e) { err.textContent = String(e); err.hidden = false; }
  });
  end.append(button("Cancel", "quiet small", () => d.close()), go);
  d.append(el("h2", null, "Connect a service"), el("p", "muted", "Agents reach it only at this address. Reading is free; every order, machine action and call asks you."), name, kind, url, auth, secret, err, end);
  d.addEventListener("close", () => d.remove());
  document.body.append(d); d.showModal(); name.focus();
}

/** Add your own MCP server: checked once, its tools pinned. */
function addMcp() {
  const d = el("dialog", "sheet secret-sheet mcp-sheet");
  const name = input("", "Name, like Linear or My tools");
  const target = input("", "https://…/mcp   or   npx -y @scope/server");
  const token = input("", "Token (optional, for a URL)"); token.type = "password";
  const err = el("p", "error-line"); err.hidden = true;
  const end = el("div", "form-end");
  const go = button("Connect", "primary small", async () => {
    err.hidden = true; go.disabled = true; go.textContent = "Checking…";
    try {
      const r = await call("mcp_add", { name: name.value, target: target.value, token: token.value || null });
      d.close();
      toast(`${r.name} is connected`, `${r.tools.length} tools, for agents with Apps on.`, "good");
      connectState.filter = "Developer"; refreshConnect();
    } catch (e) { err.textContent = String(e); err.hidden = false; }
    go.disabled = false; go.textContent = "Connect";
  });
  end.append(button("Cancel", "quiet small", () => d.close()), go);
  d.append(el("h2", null, "Add an MCP server"), el("p", "muted", "Cookie connects once to list its tools and remembers them. The token is kept in your Keychain."), name, target, token, err, end);
  d.addEventListener("close", () => d.remove());
  document.body.append(d); d.showModal(); name.focus();
}

/** Your address: @handle for you, @handle/agent for each agent. Online through a relay when you set one. */
/** Teams as one Markdown file: share yours, add someone's after a review. */
function teamsPart() {
  const share = el("div", "group");
  share.append(setRow("Share your team", "One file with each agent's job, model and routines, signed by you. It never holds keys, chats, memory or files.",
    button("Make the file", "quiet small", async () => {
      try {
        const name = `${($("me-name").textContent || "My").trim()}'s team`;
        showTeamFile(name, await call("export_team", { name }));
      } catch (e) { toast("Couldn't make it", String(e), "error"); }
    })));
  const add = el("div", "group edit");
  const link = input("", "A link to a TEAM.md (GitHub works), or paste the file below");
  const paste = el("textarea", "text-in team-paste"); paste.rows = 3; paste.placeholder = "+++\nformat = \"cookie-team/1\"\n…";
  const file = el("input"); file.type = "file"; file.accept = ".md,text/markdown,text/plain"; file.hidden = true;
  file.onchange = async () => { const f = file.files[0]; if (f) { paste.value = await f.text(); file.value = ""; } };
  const end = el("div", "form-end");
  end.append(button("Choose file", "quiet small", () => file.click()), button("Review", "primary small", async () => {
    try {
      const p = await call("preview_team", link.value.trim() ? { url: link.value.trim() } : { text: paste.value });
      reviewTeam(p);
    } catch (e) { toast("That team didn't check out", String(e), "error"); }
  }));
  add.append(setRow("Add a team", "You see every agent before anything is added. Each starts with no access and on probation; its routines arrive paused.", null), link, paste, file, end);
  return [el("h3", "group-title", "Teams"), share, add];
}

/** A team file just made: copy it, or keep it in Downloads. */
function showTeamFile(name, text) {
  const d = el("dialog", "sheet secret-sheet");
  d.append(el("h2", null, "Your TEAM.md"), el("p", "muted", "Share it anywhere: a message, a gist, a repo. Someone adds it in Cookie under Settings → Advanced → Market → Add a team; anyone can follow it by hand."), el("pre", "secret-pre team-pre", text));
  const end = el("div", "form-end");
  end.append(
    button("Save to Downloads", "quiet small", async () => { try { const p = await call("save_team_file", { name, text }); toast("Saved", p.replace(/^.*\/Downloads\//, "Downloads/"), "good"); } catch (e) { toast("Couldn't save it", String(e), "error"); } }),
    button("Copy", "quiet small", () => navigator.clipboard.writeText(text).then(() => toast("Copied", "The whole TEAM.md."))),
    button("Done", "primary small", () => d.close()),
  );
  d.append(end);
  d.addEventListener("close", () => d.remove());
  document.body.append(d);
  d.showModal();
}

/** What adding a team would do, before anything is added. */
function reviewTeam(p) {
  const d = el("dialog", "sheet secret-sheet team-review");
  const trust = el("p", "team-trust " + (p.signed ? "signed" : "unsigned"),
    p.yours ? "Signed by you." : p.signed ? `Signed by key ${String(p.by).slice(0, 16)}…: it hasn't changed since it was signed.` : "Unsigned: anyone could have written it. Its agents still start with no access.");
  const list = el("div", "group");
  for (const a of p.agents) {
    const r = setRow(`${a.name}${a.taken ? " (you have one by this name: it'll be " + a.name + " 2)" : ""}`, a.job, null);
    const t = r.querySelector(".row-text");
    t.append(el("small", "muted", `${a.model_ok ? a.model : a.model ? a.model + ": no key here, uses the model below" : "Uses the model below"}${a.asks_for.length ? " · asks to use " + a.asks_for.join(", ") : ""}`));
    for (const rt of a.routines) t.append(el("small", "muted", `Paused routine: ${rt.when}: ${rt.task}`));
    list.append(r);
  }
  const needModel = p.agents.some((a) => !a.model_ok);
  const model = select(suggestions().map((m) => [m, m]), suggestions()[0] ?? "", () => {});
  d.append(el("h2", null, `Add ${p.name}?`), trust);
  if (p.about) d.append(el("p", "muted", p.about));
  d.append(list);
  if (needModel) { const m = el("div", "inline-row"); m.append(el("span", "muted", "Model for the agents without one here"), model); d.append(m); }
  d.append(el("p", "set-note", "Nothing is granted: each agent lists what it asks to use, and you turn that on in its profile. It's on probation for a week. Routines arrive paused."));
  const end = el("div", "form-end");
  end.append(button("Cancel", "quiet small", () => d.close()), button(`Add ${p.agents.length} agent${p.agents.length === 1 ? "" : "s"}`, "primary small", async () => {
    try {
      const hired = await call("install_team", { text: p.text, model: needModel ? model.value : null });
      d.close();
      await loadRoster();
      toast(`${p.name} added`, `${hired.length} agent${hired.length === 1 ? "" : "s"}, with no access yet: grant what each needs in its profile.`, "good");
      $("settings").close();
      if (hired[0]) openAgent(hired[0].id);
    } catch (e) { toast("Couldn't add the team", String(e), "error"); }
  }));
  d.append(end);
  d.addEventListener("close", () => d.remove());
  document.body.append(d);
  d.showModal();
}

/** AI tools: Claude Desktop, Cursor and Claude Code hand your agents work over MCP, through Cookie itself. */
async function aiToolsPart(st) {
  const g = el("div", "group");
  g.append(setRow("Let AI tools on this computer use your team", "Claude Desktop, Cursor, Claude Code and other MCP tools can see your agents, hand them work and read their answers. They can't approve anything: what an agent would send, change or pay still asks you here.",
    toggle(st.enabled, async (v) => { await call("update_settings", { patch: { server: { enabled: v } } }); setTimeout(refreshSettings, 400); }, "AI tools")));
  const out = [el("h3", "group-title", "AI tools"), g];
  if (!st.enabled) return out;
  const mc = await call("mcp_command").catch(() => null);
  if (!mc) return out;
  const q = (s) => (/[\s"']/.test(s) ? `"${s.replace(/"/g, '\\"')}"` : s);
  const json = JSON.stringify({ mcpServers: { cookie: { command: mc.command, args: mc.args } } }, null, 2);
  const snip = (title, where, text) => {
    const box = el("div", "group edit mcp-snip");
    const head = el("div", "mcp-snip-head");
    head.append(el("div", "row-text"), button("Copy", "quiet small", () => navigator.clipboard.writeText(text).then(() => toast("Copied", title))));
    head.firstChild.append(el("span", null, title), el("small", null, where));
    box.append(head, el("pre", "mcp-pre", text));
    return box;
  };
  out.push(
    snip("Claude Desktop", "Settings → Developer → Edit Config, then restart Claude", json),
    snip("Cursor", "~/.cursor/mcp.json (or Settings → MCP → Add)", json),
    snip("Claude Code", "Run once in a terminal", `claude mcp add cookie -- ${[mc.command, ...mc.args].map(q).join(" ")}`),
    el("p", "set-note", "Cookie must be open for them to reach it. Everything stays on this computer: the tool starts Cookie's own bridge, which talks to this app."),
  );
  return out;
}

async function addressPart() {
  const ns = netStatus = await call("net_status");
  const out = [el("h3", "group-title", "Your address")];
  const g = el("div", "group");
  const handle = input(ns.handle ?? "", "naveen", { spellcheck: false });
  handle.setAttribute("autocapitalize", "off");
  const save = button("Save", "quiet small", async () => {
    try { netStatus = await call("net_handle", { handle: handle.value }); toast("Address saved", netStatus.address, "good"); refreshNetBadge(); refreshSettings(); }
    catch (e) { toast("Couldn't use that handle", String(e), "error"); }
  });
  g.append(setRow(ns.address ?? "No address yet", "You are @handle; each agent is @handle/its-name. 3 to 24 letters, numbers or dashes.", null), inlineForm(handle, save));
  out.push(g);
  const r = el("div", "group");
  if (!ns.relay) {
    const relay = input("", "https://relay.example.com", { spellcheck: false });
    const go = button("Go online", "quiet small", async () => {
      try { netStatus = await call("net_setup", { relay: relay.value, handle: ns.handle ?? handle.value }); toast("You're online", netStatus.address, "good"); refreshNetBadge(); refreshSettings(); }
      catch (e) { toast("Couldn't go online", String(e), "error"); }
    });
    r.append(setRow("Talk to other people", "A relay carries sealed messages between you and other people's agents; it can't read them. Until you set one, your address works on this computer only.", null), inlineForm(relay, go));
  } else {
    const state = !ns.enabled ? "Offline" : ns.connected ? "Online" : ns.error ? `Can't reach the relay: ${ns.error}` : "Connecting…";
    r.append(setRow(state, ns.relay, toggle(ns.enabled, async (on) => {
      try { netStatus = await call("net_enable", { on }); refreshNetBadge(); refreshSettings(); } catch (e) { toast("Couldn't change it", String(e), "error"); }
    }, "Online")));
    r.append(setRow("Contacts, knocks and rooms", "Who your agents talk to.", button("Open Network", "quiet small", () => { $("settings").close(); openNetwork(); })));
  }
  out.push(r);
  return out;
}

/** Where the team lives: on this Mac, or in the cloud beside its worlds with this Mac as its hand. */
async function teamHomePart() {
  const st = await call("remote_status").catch(() => ({ remote: null }));
  const g = el("div", "group edit");
  const restart = (title) => toast(title, "Quit Cookie from the tray and open it again to switch.", "good");
  if (st.remote) {
    g.append(setRow("Your team lives in the cloud", `This window shows the team at ${st.remote.url}. It keeps working with this Mac closed; your phone, Telegram and WhatsApp see the same team.`, null));
    g.append(setRow("This Mac is its hand", st.remote.hand ? "Your files and Mac apps are used from the cloud only while Cookie is open here, and each use asks you as it always did. What needs the Mac while it is away waits, and runs when you open Cookie." : "Off: the cloud team can't use this Mac.", null));
    const end = el("div", "form-end");
    end.append(button("Use the team on this Mac", "quiet small danger", async () => { try { await call("remote_detach"); restart("Back to this Mac"); } catch (e) { toast("Couldn't switch", String(e), "error"); } }));
    return [el("h3", "group-title", "Where your team lives"), g, end];
  }
  const url = input("", "https://your-team.cookie.enkeon.com");
  const token = input("", "the team's access token", { type: "password" });
  let hand = true;
  g.append(setRow("Address", "Your team in the cloud, or on a home runner.", url));
  g.append(setRow("Token", "`cookie-team token` on that machine prints it.", token));
  g.append(setRow("Let it use this Mac", "Your files and Mac apps, only while Cookie is open here; every use asks you as before.", toggle(true, (v) => { hand = v; }, "Let it use this Mac")));
  const end = el("div", "form-end");
  end.append(button("Open that team here", "primary small", async () => {
    try { const r = await call("remote_attach", { url: url.value, token: token.value, hand }); restart(`Signed in: ${r.attached.agents} agents`); }
    catch (e) { toast("Couldn't reach that team", String(e), "error"); }
  }));
  return [el("h3", "group-title", "Where your team lives"), g, end];
}
