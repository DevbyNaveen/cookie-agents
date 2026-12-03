//! Enkeon Build's connectors (2026-12-04): services Cookie may use while it makes a person's apps.
//!
//! - **An app the person signed in to through Enkeon** (Gmail, Slack…). Enkeon's gateway holds the
//!   account and sends this host the address of its tools; the address is a credential, so it is kept
//!   with the keys and never shown.
//! - **A tool server of their own**: `https` only, on the open internet, with an optional token. Never a
//!   command: nothing of a person's runs on this host.
//!
//! Every call to one asks the person first, whatever the server says about its tools. A server of their
//! own whose tools change is left out until they look again.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::Json;
use cookie_harness::{McpServer, Tool};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::build::{Answer, Refused};
use crate::{util, Team};

const MOST: usize = 20;
const ADD_WAIT: Duration = Duration::from_secs(30);
/// How long to wait for one when a job starts; a slow one is left out of that job.
const JOB_WAIT: Duration = Duration::from_secs(8);
const FRESH_FOR: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Connection {
    id: String,
    name: String,
    /// The app at Enkeon (`gmail`); empty for a server of their own.
    app: String,
    /// The server's name on the internet, for the screen. The address itself is with the keys.
    host: String,
    tools: Vec<String>,
    pin: Option<String>,
    on: bool,
    added: u64,
}

/// What is kept with the keys.
#[derive(Serialize, Deserialize)]
struct Address {
    url: String,
    token: Option<String>,
}

type Cached = (Instant, Vec<Arc<dyn Tool>>);
fn cache() -> &'static Mutex<HashMap<String, Cached>> {
    static C: OnceLock<Mutex<HashMap<String, Cached>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// One change to a list at a time.
fn one() -> std::sync::MutexGuard<'static, ()> {
    static L: Mutex<()> = Mutex::new(());
    L.lock().unwrap_or_else(|e| e.into_inner())
}

fn prefix_of(name: &str) -> String {
    let p: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let p = p.trim_matches('_').chars().take(20).collect::<String>();
    if p.is_empty() { "server".into() } else { p }
}

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            !(a.is_private() || a.is_loopback() || a.is_link_local() || a.is_unspecified() || a.is_broadcast() || a.is_multicast() || a.is_documentation()
                || o[0] == 0
                || o[0] >= 240
                || (o[0] == 100 && (o[1] & 0xc0) == 64)
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 198 && (o[1] & 0xfe) == 18))
        }
        IpAddr::V6(a) => match a.to_ipv4_mapped() {
            Some(v4) => public(IpAddr::V4(v4)),
            // Only the global range, without the parts of it that carry an IPv4 address inside.
            None => (a.segments()[0] & 0xe000) == 0x2000 && a.segments()[0] != 0x2002 && !(a.segments()[0] == 0x2001 && a.segments()[1] == 0),
        },
    }
}

/// An address on the open internet, over https. Looked up, so a name can't point inside.
async fn checked(url: &str) -> Result<url::Url, String> {
    let u = url::Url::parse(url.trim()).map_err(|_| "That isn't a web address.".to_string())?;
    if u.scheme() != "https" || !u.username().is_empty() || u.password().is_some() {
        return Err("Use an address that starts with https://, without a name or password in it.".into());
    }
    let port = u.port_or_known_default().unwrap_or(443);
    let refuse = || "That address isn't on the open internet.".to_string();
    match u.host().ok_or("That isn't a web address.")? {
        url::Host::Ipv4(a) if !public(IpAddr::V4(a)) => return Err(refuse()),
        url::Host::Ipv6(a) if !public(IpAddr::V6(a)) => return Err(refuse()),
        url::Host::Domain(d) => {
            let mut found = tokio::net::lookup_host((d, port)).await.map_err(|_| "That address couldn't be found.".to_string())?.peekable();
            if found.peek().is_none() || found.any(|a| !public(a.ip())) {
                return Err(refuse());
            }
        }
        _ => {}
    }
    Ok(u)
}

impl Connection {
    fn server(&self, a: &Address) -> McpServer {
        let mut s = McpServer::http(&a.url).timeout(Duration::from_secs(60));
        if let Some(t) = &a.token {
            s = s.header("Authorization", &format!("Bearer {t}"));
        }
        // An app's own tool names already begin with the app's name.
        if self.app.is_empty() {
            s = s.prefix(&prefix_of(&self.name));
            if let Some(p) = &self.pin {
                s = s.pin(p);
            }
        }
        s
    }

    fn view(&self) -> Value {
        json!({"id": self.id, "name": self.name, "app": self.app, "host": self.host, "tools": self.tools, "on": self.on, "added": self.added * 1_000})
    }
}

impl Team {
    fn connections_path(&self) -> PathBuf {
        self.paths.root.join("build-connections.json")
    }

    fn connections(&self) -> Vec<Connection> {
        util::read_json(&self.connections_path())
    }

    fn connection_address(&self, id: &str) -> Option<Address> {
        self.keys.get(&format!("build-conn:{id}")).and_then(|t| serde_json::from_str(&t).ok())
    }

    async fn look(c: &Connection, a: &Address) -> Result<cookie_harness::McpTools, String> {
        tokio::time::timeout(ADD_WAIT, c.server(a).connect())
            .await
            .map_err(|_| "It didn't answer within 30 seconds.".to_string())?
            .map_err(|e| format!("Couldn't connect: {}", util::clip(&crate::privacy::scrub(&e.to_string()).replace(&a.url, &c.host), 300)))
    }

    async fn add_connection(&self, name: &str, app: &str, url: &str, token: Option<&str>) -> Result<Value, String> {
        let name: String = name.trim().chars().filter(|c| !c.is_control()).take(40).collect();
        if name.is_empty() {
            return Err("Give it a name.".into());
        }
        if app.len() > 64 || !app.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-')) {
            return Err("That isn't an app.".into());
        }
        let u = checked(url).await?;
        let token = token.map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
        if token.as_ref().is_some_and(|t| t.len() > 8_000 || t.chars().any(char::is_control)) {
            return Err("That token can't be used.".into());
        }
        let mut c = Connection { id: format!("c-{}", util::random_hex(12)), name, app: app.into(), host: u.host_str().unwrap_or("").into(), on: true, added: util::now(), ..Default::default() };
        let a = Address { url: u.to_string(), token };
        let clash = |l: &[Connection]| c.app.is_empty() && l.iter().any(|x| x.app.is_empty() && prefix_of(&x.name) == prefix_of(&c.name));
        if clash(&self.connections()) {
            return Err(format!("You already have one called {}.", c.name));
        }
        let found = Self::look(&c, &a).await?;
        if found.tools.is_empty() {
            return Err("It has no tools Cookie can use.".into());
        }
        c.pin = Some(found.hash);
        c.tools = found.tools.iter().map(|t| t.spec().name.clone()).collect();
        let _one = one();
        let mut list = self.connections();
        // The same app signed in to again takes the place of the one before.
        let old: Vec<String> = list.iter().filter(|x| !c.app.is_empty() && x.app == c.app).map(|x| x.id.clone()).collect();
        list.retain(|x| !old.contains(&x.id));
        if list.len() >= MOST {
            return Err(format!("You can have {MOST} connectors. Remove one you don't use."));
        }
        if clash(&list) {
            return Err(format!("You already have one called {}.", c.name));
        }
        self.keys.set(&format!("build-conn:{}", c.id), &serde_json::to_string(&a).map_err(|e| e.to_string())?)?;
        list.push(c.clone());
        util::write_json(&self.connections_path(), &list)?;
        for id in old {
            let _ = self.keys.remove(&format!("build-conn:{id}"));
            cache().lock().unwrap().remove(&id);
        }
        cache().lock().unwrap().insert(c.id.clone(), (Instant::now(), found.tools));
        Ok(c.view())
    }

    /// The tools of every connector that is on, for a builder's job.
    pub(crate) async fn connection_tools(&self) -> Vec<Arc<dyn Tool>> {
        let mut out: Vec<Arc<dyn Tool>> = Vec::new();
        for c in self.connections().into_iter().filter(|c| c.on) {
            let fresh = cache().lock().unwrap().get(&c.id).filter(|(at, _)| at.elapsed() < FRESH_FOR).map(|(_, t)| t.clone());
            let tools = match fresh {
                Some(t) => t,
                None => {
                    let Some(a) = self.connection_address(&c.id) else { continue };
                    // Looked up again: a name may have moved since it was added.
                    if checked(&a.url).await.is_err() {
                        tracing::warn!(connector = %c.name, "its address is no longer on the open internet; left out of this job");
                        continue;
                    }
                    match tokio::time::timeout(JOB_WAIT, c.server(&a).connect()).await {
                        Ok(Ok(found)) => {
                            cache().lock().unwrap().insert(c.id.clone(), (Instant::now(), found.tools.clone()));
                            found.tools
                        }
                        _ => {
                            tracing::warn!(connector = %c.name, "slow, down or changed; left out of this job");
                            continue;
                        }
                    }
                }
            };
            // One name once: the first connector that has it keeps it.
            for t in tools {
                if !out.iter().any(|x| x.spec().name == t.spec().name) {
                    out.push(t);
                }
            }
        }
        out
    }
}

/* ---------- routes ---------- */

fn all(team: &Team) -> Json<Value> {
    Json(json!({"connections": team.connections().iter().map(Connection::view).collect::<Vec<_>>()}))
}

pub(crate) async fn list(State(team): State<Arc<Team>>) -> Answer {
    Ok(all(&team))
}

#[derive(Deserialize)]
pub(crate) struct Add {
    name: String,
    url: String,
    #[serde(default)]
    app: String,
    #[serde(default)]
    token: Option<String>,
}

pub(crate) async fn add(State(team): State<Arc<Team>>, Json(a): Json<Add>) -> Answer {
    Ok(Json(json!({"connection": team.add_connection(&a.name, &a.app, &a.url, a.token.as_deref()).await?})))
}

#[derive(Deserialize)]
pub(crate) struct Set {
    on: bool,
}

fn no_such() -> Refused {
    Refused::from("That connector isn't here.".to_string())
}

pub(crate) async fn set(State(team): State<Arc<Team>>, Path(id): Path<String>, Json(s): Json<Set>) -> Answer {
    let _one = one();
    let mut list = team.connections();
    list.iter_mut().find(|c| c.id == id).ok_or_else(no_such)?.on = s.on;
    util::write_json(&team.connections_path(), &list)?;
    Ok(all(&team))
}

/// By its id, or by its app as `app-<slug>` (the gateway knows only the app).
pub(crate) async fn remove(State(team): State<Arc<Team>>, Path(id): Path<String>) -> Answer {
    let _one = one();
    let mut list = team.connections();
    let mine = |c: &Connection| c.id == id || (!c.app.is_empty() && id.strip_prefix("app-") == Some(c.app.as_str()));
    let gone: Vec<String> = list.iter().filter(|c| mine(c)).map(|c| c.id.clone()).collect();
    list.retain(|c| !mine(c));
    util::write_json(&team.connections_path(), &list)?;
    for g in gone {
        let _ = team.keys.remove(&format!("build-conn:{g}"));
        cache().lock().unwrap().remove(&g);
    }
    Ok(all(&team))
}

/// Its tools may have changed: look again, and keep what it offers now.
pub(crate) async fn check(State(team): State<Arc<Team>>, Path(id): Path<String>) -> Answer {
    let mut c = team.connections().into_iter().find(|c| c.id == id).ok_or_else(no_such)?;
    let a = team.connection_address(&id).ok_or_else(no_such)?;
    checked(&a.url).await?;
    c.pin = None;
    let found = Team::look(&c, &a).await?;
    let _one = one();
    let mut list = team.connections();
    let kept = list.iter_mut().find(|c| c.id == id).ok_or_else(no_such)?;
    kept.pin = Some(found.hash);
    kept.tools = found.tools.iter().map(|t| t.spec().name.clone()).collect();
    util::write_json(&team.connections_path(), &list)?;
    cache().lock().unwrap().insert(id, (Instant::now(), found.tools));
    Ok(all(&team))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_https_on_the_open_internet() {
        for no in ["http://1.1.1.1/mcp", "https://127.0.0.1/mcp", "https://10.0.0.1/", "https://169.254.169.254/", "https://[::1]/", "https://[::ffff:10.0.0.1]/", "https://localhost/", "https://a:b@1.1.1.1/", "npx server", "https://100.64.0.1/", "https://[fd00::1]/"] {
            assert!(checked(no).await.is_err(), "{no}");
        }
        assert!(checked("https://1.1.1.1/mcp").await.is_ok());
    }

    #[test]
    fn a_name_makes_a_safe_prefix() {
        assert_eq!(prefix_of("My Notion!"), "my_notion");
        assert_eq!(prefix_of("  "), "server");
    }

    #[test]
    fn the_address_is_never_shown() {
        let c = Connection { id: "c-1".into(), name: "Gmail".into(), host: "api.example".into(), ..Default::default() };
        let v = c.view().to_string();
        assert!(!v.contains("url") && !v.contains("token") && !v.contains("pin"));
    }
}
