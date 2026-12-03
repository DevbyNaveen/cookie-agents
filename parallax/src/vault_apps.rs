//! Apps in a vault, each at a web address of its own.
//!
//! - **Preview**: the app as it is being built. Its link holds a ticket good for ten minutes; opening
//!   it gives that browser a cookie for that one app. Nobody else gets in.
//! - **Live**: a copy made at publishing, with its own data folder, open to everyone. Building goes on
//!   without touching it. Publishing again or rolling back switches once the new copy answers.
//! - **Apart**: every app, preview or live, of every person has its own host name, so one app's pages,
//!   cookies and storage are out of reach of another's. Names carry a hash of their owner: two people
//!   may both have an app called "shop".
//! - **Kept**: how to start an app is written on the host. When its vault wakes fresh, the first visit
//!   starts it again.
//!
//! Requests reach the app through the guest agent's tunnel (vsock), so an app needs no network and
//! listens only on localhost inside its own machine.

use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, HeaderValue, Request, Response, StatusCode};
use ring::hmac;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::util;
use crate::vaults::{raw, sh_quote, with_env, UP};

const TICKET_SECS: u64 = 600;
const COOKIE_SECS: u64 = 12 * 3_600;
const COOKIE: &str = "__Host-px-preview";
const RELEASES_KEPT: usize = 5;
const APPS_MOST: usize = 30;
/// What the app's processes and their environment are kept under, in the vault.
#[cfg(not(test))]
const BASE: &str = "/root/.cookie/apps";
#[cfg(test)]
const BASE: &str = "/tmp/cookie-apps-test";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Release {
    pub n: u64,
    pub at: u64,
    pub command: String,
    pub port: u16,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VaultApp {
    pub app: String,
    pub owner: String,
    pub vault: String,
    pub folder: String,
    pub command: String,
    pub port: u16,
    /// Its part of the host name.
    pub label: String,
    /// Signs this app's tickets and cookies.
    pub secret: String,
    pub releases: Vec<Release>,
    pub live: Option<u64>,
    /// Taken down by whoever runs the host.
    pub blocked: bool,
}

fn slug(name: &str) -> Result<String, String> {
    let mut out = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.chars().take(24).collect::<String>().trim_matches('-').to_string();
    if out.is_empty() {
        Err("Give the app a name, like \"shop\".".into())
    } else {
        Ok(out)
    }
}

/// An app's own part of a host name: its name and a hash of whose it is.
fn label(owner: &str, vault: &str, app: &str) -> Result<String, String> {
    let h: String = Sha256::digest(format!("{owner}\n{vault}\n{app}").as_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect();
    Ok(format!("{}-{h}", slug(app)?))
}

/// Which app a host name asks for, and whether its live copy: `a-<label>` or `s-<label>`.
pub fn route_of(route: &str) -> Option<(String, bool)> {
    let (live, l) = match (route.strip_prefix("a-"), route.strip_prefix("s-")) {
        (Some(l), _) => (false, l),
        (_, Some(l)) => (true, l),
        _ => return None,
    };
    let ok = l.len() <= 40 && l.rsplit_once('-').is_some_and(|(_, h)| h.len() == 12 && h.bytes().all(|b| b.is_ascii_hexdigit())) && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    ok.then(|| (l.to_string(), live))
}

fn file(home: &Path, label: &str) -> PathBuf {
    home.join("apps").join(format!("{label}.json"))
}

pub fn get(home: &Path, label: &str) -> Option<VaultApp> {
    let a: VaultApp = util::read_json(&file(home, label));
    (!a.label.is_empty()).then_some(a)
}

fn save(home: &Path, a: &VaultApp) -> Result<(), String> {
    std::fs::create_dir_all(home.join("apps")).map_err(|e| e.to_string())?;
    util::write_json(&file(home, &a.label), a)
}

fn mine(home: &Path, owner: &str, vault: &str, app: &str) -> Result<VaultApp, String> {
    get(home, &label(owner, vault, app)?).ok_or_else(|| format!("There is no app called {app} in this vault. Start it first."))
}

/// Every app of one vault.
pub fn of_vault(home: &Path, owner: &str, vault: &str) -> Vec<VaultApp> {
    let all = std::fs::read_dir(home.join("apps")).into_iter().flatten().flatten();
    all.map(|e| util::read_json::<VaultApp>(&e.path())).filter(|a| a.owner == owner && a.vault == vault && !a.label.is_empty()).collect()
}

/// Gone with its vault.
pub fn forget_vault(home: &Path, owner: &str, vault: &str) {
    for a in of_vault(home, owner, vault) {
        let _ = std::fs::remove_file(file(home, &a.label));
    }
}

/* ---------- tickets ---------- */

fn mark(secret: &str, what: &str, until: u64) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let tag = hmac::sign(&key, format!("{what}\n{until}").as_bytes());
    format!("{until}.{}", tag.as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>())
}

fn good(secret: &str, what: &str, shown: &str, now: u64) -> bool {
    let Some((until, tag)) = shown.split_once('.') else { return false };
    let Ok(until) = until.parse::<u64>() else { return false };
    let raw: Option<Vec<u8>> = (0..tag.len() / 2).map(|i| tag.get(i * 2..i * 2 + 2).and_then(|h| u8::from_str_radix(h, 16).ok())).collect();
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    now <= until && tag.len() == 64 && raw.is_some_and(|r| hmac::verify(&key, format!("{what}\n{until}").as_bytes(), &r).is_ok())
}

fn serve_port() -> u16 {
    std::env::var("PARALLAX_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(4610)
}

/// The preview's link, good for ten minutes.
pub fn link(a: &VaultApp) -> String {
    format!("{}/__px/open?t={}", crate::preview::address(&format!("a-{}", a.label), serve_port()), mark(&a.secret, "ticket", util::now() + TICKET_SECS))
}

pub fn live_address(a: &VaultApp) -> Option<String> {
    a.live.map(|_| crate::preview::address(&format!("s-{}", a.label), serve_port()))
}

fn about(a: &VaultApp) -> Value {
    json!({"app": a.app, "vault": a.vault, "folder": a.folder, "command": a.command, "port": a.port, "link": link(a), "link_good_for": "10 minutes; ask for a new one any time", "live": live_address(a), "live_release": a.live, "releases": a.releases.iter().map(|r| json!({"n": r.n, "at": r.at})).collect::<Vec<_>>()})
}

/* ---------- starting and stopping, in the vault ---------- */

/// The script that (re)starts one copy of an app and waits until its port answers.
fn start_script(key: &str, folder: &str, command: &str, port: u16, data: &str, wait: u64) -> String {
    let run = format!(
        "echo $$ > {BASE}/{key}.pid; [ -f {BASE}/{key}.env ] && . {BASE}/{key}.env; export PORT={port} HOST=127.0.0.1 DATA_DIR={d}; mkdir -p \"$DATA_DIR\"; cd {f} || exit 1; {command}",
        d = sh_quote(data),
        f = sh_quote(folder),
    );
    format!(
        "{UP} {} mkdir -p {BASE} && chmod 700 {BASE} && : > {BASE}/{key}.log && setsid -f sh -c {} > {BASE}/{key}.log 2>&1 </dev/null; \
         i=0; while [ $i -lt {} ]; do (exec 3<>/dev/tcp/127.0.0.1/{port}) 2>/dev/null && {{ echo ANSWERS; exit 0; }}; sleep 0.5; i=$((i+1)); \
         [ $i -gt 4 ] && ! up \"$(cat {BASE}/{key}.pid 2>/dev/null)\" && break; done; tail -c 3000 {BASE}/{key}.log; exit 7",
        stop_script(key),
        sh_quote(&run),
        wait * 2,
    )
}

/// Ends a copy and everything it started.
fn stop_script(key: &str) -> String {
    format!("p=$(cat {BASE}/{key}.pid 2>/dev/null); if up \"$p\"; then kill -TERM -$p 2>/dev/null; i=0; while up \"$p\" && [ $i -lt 20 ]; do sleep 0.1; i=$((i+1)); done; kill -KILL -$p 2>/dev/null; fi; rm -f {BASE}/{key}.pid;")
}

async fn bash(home: &Path, a: &VaultApp, script: &str, timeout: u64) -> Result<(i32, String), String> {
    // /dev/tcp is bash's.
    raw(home, &a.owner, &a.vault, &format!("exec bash -c {}", sh_quote(script)), timeout).await
}

async fn run(home: &Path, a: &VaultApp, live: bool) -> Result<(), String> {
    let (key, folder, command, port, data) = match (live, a.live.and_then(|n| a.releases.iter().find(|r| r.n == n))) {
        (true, Some(r)) => (format!("{}.live", a.label), format!("{BASE}/{}/{}", a.label, r.n), r.command.clone(), r.port, format!("{BASE}/{}/data", a.label)),
        (true, None) => return Err("It isn't live.".into()),
        (false, _) => (format!("{}.dev", a.label), a.folder.clone(), a.command.clone(), a.port, format!("{BASE}/{}/dev-data", a.label)),
    };
    let (code, out) = bash(home, a, &start_script(&key, &folder, &command, port, &data, 25), 40).await?;
    if code == 0 {
        return Ok(());
    }
    Err(format!("The app didn't answer on port {port}. The end of what it said:\n{}", util::clip(out.trim(), 3_000)))
}

async fn keep_env(home: &Path, a: &VaultApp, key: &str, env: &Value) -> Result<(), String> {
    // `with_env` checks the names; the values stay in a file only root in this machine reads, so a
    // restart has them.
    if env.as_object().is_some_and(|m| !m.is_empty()) {
        with_env(home, &a.owner, &a.vault, env, "true").await.map(drop)?;
        let lines: String = env.as_object().into_iter().flatten().filter_map(|(k, v)| v.as_str().map(|v| format!("export {k}={}\n", sh_quote(v)))).collect();
        let path = format!("{BASE}/{key}.env");
        raw(home, &a.owner, &a.vault, &format!("umask 077; mkdir -p {BASE}; : > {path}"), 10).await?;
        crate::vault_files::store(home, &a.owner, &a.vault, &path, lines.as_bytes(), None).await?;
    }
    Ok(())
}

/// `parallax_vault_app`: start, stop, look at or link an app being built.
pub async fn app(home: &Path, owner: &str, vault: &str, args: &Value) -> Result<Value, String> {
    let name = args["app"].as_str().unwrap_or("app");
    match args["do"].as_str().unwrap_or("status") {
        "start" => {
            let l = label(owner, vault, name)?;
            let mut a = get(home, &l).unwrap_or_default();
            if a.label.is_empty() {
                if of_vault(home, owner, vault).len() >= APPS_MOST {
                    return Err(format!("A vault holds at most {APPS_MOST} apps."));
                }
                a = VaultApp { app: name.to_string(), owner: owner.into(), vault: vault.into(), label: l, secret: util::random_hex(32), ..Default::default() };
            }
            a.folder = crate::vault_files::path_of(args["folder"].as_str().or(Some(a.folder.as_str()).filter(|f| !f.is_empty())).ok_or("Needs `folder`.")?)?;
            a.command = args["command"].as_str().or(Some(a.command.as_str()).filter(|c| !c.is_empty())).ok_or("Needs `command`, which must listen on $PORT.")?.to_string();
            a.port = args["port"].as_u64().map(|p| p as u16).or(Some(a.port).filter(|p| *p > 0)).unwrap_or(3000);
            if !(1024..30_000).contains(&a.port) {
                return Err("`port` is between 1024 and 29999.".into());
            }
            keep_env(home, &a, &format!("{}.dev", a.label), &args["env"]).await?;
            run(home, &a, false).await?;
            save(home, &a)?;
            Ok(about(&a))
        }
        "stop" => {
            let a = mine(home, owner, vault, name)?;
            bash(home, &a, &format!("{UP} {}", stop_script(&format!("{}.dev", a.label))), 15).await?;
            Ok(json!({"app": a.app, "stopped": true}))
        }
        "link" => Ok(about(&mine(home, owner, vault, name)?)),
        "log" => {
            let a = mine(home, owner, vault, name)?;
            let which = if args["live"] == true { "live" } else { "dev" };
            let (_, out) = raw(home, owner, vault, &format!("tail -c 8000 {BASE}/{}.{which}.log", a.label), 15).await?;
            Ok(json!({"app": a.app, "log": out}))
        }
        "status" => Ok(json!({"apps": of_vault(home, owner, vault).iter().map(about).collect::<Vec<_>>()})),
        other => Err(format!("`do` is start, stop, link, log or status, not {other}.")),
    }
}

/// `parallax_vault_publish`: put an app's copy live, take it down, or go back one. Reaches everyone: asks first.
pub async fn publish(home: &Path, owner: &str, vault: &str, args: &Value) -> Result<Value, String> {
    let mut a = mine(home, owner, vault, args["app"].as_str().unwrap_or("app"))?;
    if a.blocked {
        return Err("This app was taken down by the people who run this host.".into());
    }
    match args["do"].as_str().unwrap_or("publish") {
        "publish" => {
            let n = a.releases.iter().map(|r| r.n).max().unwrap_or(0) + 1;
            let command = args["command"].as_str().unwrap_or(&a.command).to_string();
            let to = format!("{BASE}/{}/{n}", a.label);
            let (code, out) = raw(home, owner, vault, &format!("mkdir -p {BASE}/{l} && rm -rf {to} && cp -a {f} {to}", l = a.label, f = sh_quote(&a.folder)), 45).await?;
            if code != 0 {
                return Err(format!("Couldn't copy the app: {}", util::clip(out.trim(), 500)));
            }
            keep_env(home, &a, &format!("{}.live", a.label), &args["env"]).await?;
            // Tried beside the running copy first, on a port of its own.
            let port = 30_000 + (u16::from_str_radix(&a.label[a.label.len() - 4..], 16).unwrap_or(0) % 10_000) * 2 + (n % 2) as u16;
            switch(home, &mut a, Release { n, at: util::now(), command, port }).await?;
            let keep: Vec<u64> = a.releases.iter().rev().take(RELEASES_KEPT).map(|r| r.n).collect();
            for old in a.releases.iter().filter(|r| !keep.contains(&r.n)) {
                let _ = raw(home, owner, vault, &format!("rm -rf {BASE}/{}/{}", a.label, old.n), 20).await;
            }
            a.releases.retain(|r| keep.contains(&r.n));
            save(home, &a)?;
            Ok(about(&a))
        }
        "rollback" => {
            let live = a.live.ok_or("Nothing is live.")?;
            let mut to = a.releases.iter().filter(|r| r.n < live).max_by_key(|r| r.n).cloned().ok_or("There is no release before this one.")?;
            let now = a.releases.iter().find(|r| r.n == live).map_or(0, |r| r.port);
            to.port = if now % 2 == 0 { now + 1 } else { now - 1 };
            switch(home, &mut a, to).await?;
            Ok(about(&a))
        }
        "unpublish" => {
            bash(home, &a, &format!("{UP} {}", stop_script(&format!("{}.live", a.label))), 15).await?;
            a.live = None;
            save(home, &a)?;
            Ok(json!({"app": a.app, "live": false}))
        }
        other => Err(format!("`do` is publish, rollback or unpublish, not {other}.")),
    }
}

/// Start a release beside the live one; only when it answers does the address move to it.
async fn switch(home: &Path, a: &mut VaultApp, r: Release) -> Result<(), String> {
    let (trial, live) = (format!("{}.trial", a.label), format!("{}.live", a.label));
    let dir = format!("{BASE}/{}/{}", a.label, r.n);
    let data = format!("{BASE}/{}/data", a.label);
    let env = format!("[ -f {BASE}/{live}.env ] && cp -p {BASE}/{live}.env {BASE}/{trial}.env; ");
    let (code, out) = bash(home, a, &format!("{env}{}", start_script(&trial, &dir, &r.command, r.port, &data, 25)), 40).await?;
    if code != 0 {
        let _ = bash(home, a, &format!("{UP} {}", stop_script(&trial)), 15).await;
        return Err(format!("The new copy didn't answer, so what is live stays as it was. The end of what it said:\n{}", util::clip(out.trim(), 3_000)));
    }
    let moved = format!("{UP} {} mv {BASE}/{trial}.pid {BASE}/{live}.pid; mv {BASE}/{trial}.log {BASE}/{live}.log; rm -f {BASE}/{trial}.env", stop_script(&live));
    bash(home, a, &moved, 15).await?;
    a.live = Some(r.n);
    a.releases.retain(|x| x.n != r.n);
    a.releases.push(r);
    a.releases.sort_by_key(|x| x.n);
    save(home, a)
}

/* ---------- requests from a browser ---------- */

fn page(status: StatusCode, title: &str, text: &str, again: bool) -> Response<Body> {
    let refresh = if again { "<meta http-equiv=refresh content=3>" } else { "" };
    let html = format!("<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width'>{refresh}<title>{title}</title><style>body{{font:16px/1.5 system-ui;display:grid;place-items:center;min-height:90vh;margin:0 20px;text-align:center;color-scheme:light dark}}</style><main><h1 style='font-size:22px'>{title}</h1><p>{text}</p></main>");
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-robots-tag", "noindex")
        .body(Body::from(html))
        .unwrap_or_default()
}

fn cookie_of(req: &Request<Body>) -> Option<String> {
    req.headers().get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('=').map(str::to_string))
}

/// One request for an app's address. `may_wake` says whether its owner has hours left to wake a machine.
pub async fn serve(home: &Path, label: &str, live: bool, req: Request<Body>, may_wake: impl Fn(&str) -> bool) -> Response<Body> {
    let Some(a) = get(home, label).filter(|a| !a.blocked && (!live || a.live.is_some())) else {
        return page(StatusCode::NOT_FOUND, "Nothing here", "There is no app at this address.", false);
    };
    if !live {
        if req.uri().path() == "/__px/open" {
            let t = req.uri().query().into_iter().flat_map(|q| q.split('&')).find_map(|p| p.strip_prefix("t=")).unwrap_or("");
            if !good(&a.secret, "ticket", t, util::now()) {
                return page(StatusCode::FORBIDDEN, "This link has ended", "Open the preview again from where you are building the app.", false);
            }
            let c = mark(&a.secret, "cookie", util::now() + COOKIE_SECS);
            return Response::builder()
                .status(StatusCode::SEE_OTHER)
                .header(header::LOCATION, "/")
                .header(header::CACHE_CONTROL, "no-store")
                .header("referrer-policy", "no-referrer")
                .header(header::SET_COOKIE, format!("{COOKIE}={c}; Path=/; Max-Age={COOKIE_SECS}; HttpOnly; Secure; SameSite=None; Partitioned"))
                .body(Body::empty())
                .unwrap_or_default();
        }
        if !cookie_of(&req).is_some_and(|c| good(&a.secret, "cookie", &c, util::now())) {
            return page(StatusCode::FORBIDDEN, "A private preview", "Open it from where you are building the app.", false);
        }
    }
    if !live && req.uri().path() == "/__px/pick.js" {
        return Response::builder().header(header::CONTENT_TYPE, "text/javascript").header(header::CACHE_CONTROL, "no-store").header("x-content-type-options", "nosniff").body(Body::from(include_str!("pick.js"))).unwrap_or_default();
    }
    if !crate::vaults::is_awake(&a.owner, &a.vault).await && !may_wake(&a.owner) {
        return page(StatusCode::SERVICE_UNAVAILABLE, "This app is resting", "Its owner has used this month's computer time.", false);
    }
    let port = match a.live.filter(|_| live).and_then(|n| a.releases.iter().find(|r| r.n == n)) {
        Some(r) => r.port,
        None => a.port,
    };
    let stream = match tokio::time::timeout(Duration::from_secs(25), crate::vaults::tunnel(home, &a.owner, &a.vault, port)).await {
        Ok(Ok(s)) => s,
        _ => {
            revive(home, &a, live);
            return page(StatusCode::SERVICE_UNAVAILABLE, "Starting the app", "One moment. This page loads by itself.", true);
        }
    };
    match pass(stream, req, port, live).await {
        Ok(r) => r,
        Err(_) => page(StatusCode::BAD_GATEWAY, "The app didn't answer", "It may have stopped in the middle of this. Try again in a moment.", false),
    }
}

/// Start an app that isn't answering, once at a time, and not again at once when it won't start.
fn revive(home: &Path, a: &VaultApp, live: bool) {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static TRIED: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    {
        let mut tried = TRIED.get_or_init(Default::default).lock().unwrap();
        let k = format!("{}{live}", a.label);
        let now = util::now();
        if tried.get(&k).is_some_and(|t| now.saturating_sub(*t) < 30) {
            return;
        }
        tried.insert(k, now);
    }
    let (home, a) = (home.to_path_buf(), a.clone());
    tokio::spawn(async move {
        if let Err(e) = run(&home, &a, live).await {
            eprintln!("parallax: app {} didn't start again: {}", a.label, util::clip(&e, 200));
        }
    });
}

/// Headers about one connection, never passed on.
const HOP: [&str; 7] = ["connection", "keep-alive", "proxy-connection", "te", "trailer", "transfer-encoding", "upgrade"];

/// Pass one request through the tunnel and its answer back, streaming; WebSockets too.
async fn pass(stream: tokio::net::UnixStream, mut req: Request<Body>, port: u16, live: bool) -> Result<Response<Body>, String> {
    let head = req.method() == axum::http::Method::HEAD;
    let upgrade = req.headers().get(header::UPGRADE).cloned().filter(|u| u.as_bytes().eq_ignore_ascii_case(b"websocket"));
    let from_browser = upgrade.is_some().then(|| hyper::upgrade::on(&mut req));
    let host = req.headers().get(header::HOST).cloned();
    for h in HOP {
        req.headers_mut().remove(h);
    }
    // The app never sees the cookie that opens its preview, nor what only the gateway may say.
    let cookies: Vec<String> = req.headers().get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).map(str::trim).filter(|c| !c.is_empty() && !c.starts_with(COOKIE)).map(str::to_string).collect();
    req.headers_mut().remove(header::COOKIE);
    if let Ok(v) = HeaderValue::from_str(&cookies.join("; ")) {
        if !cookies.is_empty() {
            req.headers_mut().insert(header::COOKIE, v);
        }
    }
    let gateway: Vec<_> = req.headers().keys().filter(|k| k.as_str().starts_with("x-px-")).cloned().collect();
    for k in gateway {
        req.headers_mut().remove(k);
    }
    if let Ok(v) = HeaderValue::from_str(&format!("localhost:{port}")) {
        req.headers_mut().insert(header::HOST, v);
    }
    if let Some(h) = host {
        req.headers_mut().insert("x-forwarded-host", h);
    }
    req.headers_mut().insert("x-forwarded-proto", HeaderValue::from_static(if crate::preview::domain().is_some() { "https" } else { "http" }));
    if let Some(u) = upgrade {
        req.headers_mut().insert(header::UPGRADE, u);
        req.headers_mut().insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
    }
    if !live {
        // Plain, so the pointing script can be added to a page.
        req.headers_mut().remove(header::ACCEPT_ENCODING);
    }
    *req.uri_mut() = req.uri().path_and_query().map(|p| p.as_str()).unwrap_or("/").parse().map_err(|_| "address")?;
    *req.version_mut() = axum::http::Version::HTTP_11;

    let (mut send, conn) = hyper::client::conn::http1::handshake::<_, Body>(hyper_util::rt::TokioIo::new(stream)).await.map_err(|e| e.to_string())?;
    tokio::spawn(conn.with_upgrades());
    let mut resp = tokio::time::timeout(Duration::from_secs(55), send.send_request(req)).await.map_err(|_| "time")?.map_err(|e| e.to_string())?;
    if resp.status() == StatusCode::SWITCHING_PROTOCOLS {
        if let Some(browser) = from_browser {
            let app = hyper::upgrade::on(&mut resp);
            tokio::spawn(async move {
                if let (Ok(b), Ok(a)) = (browser.await, app.await) {
                    let (mut b, mut a) = (hyper_util::rt::TokioIo::new(b), hyper_util::rt::TokioIo::new(a));
                    let _ = tokio::io::copy_bidirectional(&mut b, &mut a).await;
                }
            });
        }
        return Ok(resp.map(|_| Body::empty()));
    }
    let mut resp = resp.map(Body::new);
    for h in HOP {
        resp.headers_mut().remove(h);
    }
    // A cookie stays on this app's own address, whatever the app asks for, and can't stand in for ours.
    let set: Vec<String> = resp
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter(|c| !c.trim_start().starts_with(COOKIE))
        .map(|c| c.split(';').filter(|p| !p.trim().to_ascii_lowercase().starts_with("domain=")).collect::<Vec<_>>().join(";"))
        .collect();
    resp.headers_mut().remove(header::SET_COOKIE);
    for c in set {
        if let Ok(v) = HeaderValue::from_str(&c) {
            resp.headers_mut().append(header::SET_COOKIE, v);
        }
    }
    if !live {
        // Shown inside the builder; never indexed, never kept by a cache.
        resp.headers_mut().remove("x-frame-options");
        resp.headers_mut().insert("x-robots-tag", HeaderValue::from_static("noindex"));
        resp.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        resp.headers_mut().insert("referrer-policy", HeaderValue::from_static("no-referrer"));
        // Only the builder may show it inside its own page (the sites in `PARALLAX_BUILD_ORIGINS`).
        if let Some(v) = std::env::var("PARALLAX_BUILD_ORIGINS").ok().and_then(|o| HeaderValue::from_str(&format!("frame-ancestors 'self' {}", o.trim())).ok()) {
            resp.headers_mut().append("content-security-policy", v);
        }
        let html = resp.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|t| t.starts_with("text/html"));
        if html && !resp.headers().contains_key(header::CONTENT_ENCODING) && resp.status() == StatusCode::OK && !head {
            use futures::StreamExt;
            resp.headers_mut().remove(header::CONTENT_LENGTH);
            let more = futures::stream::once(async { Ok(axum::body::Bytes::from_static(b"<script src=\"/__px/pick.js\"></script>")) });
            resp = resp.map(|b| Body::from_stream(b.into_data_stream().chain(more)));
        }
    }
    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_persons_app_has_an_address_of_its_own() {
        let (a, b) = (label("ann", "v", "My Shop!").unwrap(), label("ben", "v", "My Shop!").unwrap());
        assert!(a.starts_with("my-shop-") && a != b);
        assert_eq!(route_of(&format!("a-{a}")), Some((a.clone(), false)));
        assert_eq!(route_of(&format!("s-{a}")), Some((a, true)));
        for no in ["w-18f2ab", "a-../x", "s-shop", "live-shop", "a-shop-0123456789AB"] {
            assert_eq!(route_of(no), None, "{no}");
        }
        assert!(label("a", "v", "!!").is_err());
    }

    #[test]
    fn a_ticket_opens_one_app_for_a_while_and_is_no_cookie() {
        let t = mark("s1", "ticket", 1_000);
        assert!(good("s1", "ticket", &t, 999) && !good("s1", "ticket", &t, 1_001));
        assert!(!good("s2", "ticket", &t, 999) && !good("s1", "cookie", &t, 999));
        assert!(!good("s1", "ticket", &t.replacen("1000", "9999", 1), 999) && !good("s1", "ticket", "1000.zz", 999) && !good("s1", "ticket", "", 0));
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn an_app_starts_again_and_a_broken_release_never_replaces_a_good_one() {
        let home = tempfile::tempdir().unwrap();
        let site = tempfile::tempdir().unwrap();
        std::fs::write(site.path().join("index.html"), "one").unwrap();
        let o = crate::vaults::TEST_SHELL;
        let cmd = "exec python3 -m http.server $PORT --bind 127.0.0.1";
        let v = app(home.path(), o, "v", &json!({"do": "start", "app": "t1", "folder": site.path(), "command": cmd, "port": 18_431})).await.unwrap();
        assert!(v["link"].as_str().unwrap().contains("/__px/open?t="));
        let v = publish(home.path(), o, "v", &json!({"app": "t1"})).await.unwrap();
        assert_eq!(v["live_release"], 1);
        let e = publish(home.path(), o, "v", &json!({"app": "t1", "command": "exit 3"})).await.unwrap_err();
        assert!(e.contains("stays as it was"));
        assert_eq!(mine(home.path(), o, "v", "t1").unwrap().live, Some(1));
        publish(home.path(), o, "v", &json!({"app": "t1", "do": "unpublish"})).await.unwrap();
        app(home.path(), o, "v", &json!({"do": "stop", "app": "t1"})).await.unwrap();
    }
}
