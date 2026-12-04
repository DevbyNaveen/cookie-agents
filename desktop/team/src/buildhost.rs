//! Enkeon Build for many people on one host (2026-12-03).
//!
//! Enkeon's gateway has checked who a person is and what their plan allows; it signs each request
//! with a secret only it and this host hold, as it does for hosted computers. Each person has a team
//! of their own here, in a folder of their own; nothing is shared between two. No code of theirs
//! runs on this host: their agents have only machines on the computer host, reached with a signature
//! for that person alone.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use serde_json::json;
use tower::ServiceExt;

use crate::Team;

const BODY_MOST: usize = 256 * 1024;
const TEAMS_MOST: usize = 500;

#[derive(Clone)]
struct Host {
    dir: PathBuf,
    secret: String,
    teams: Arc<tokio::sync::Mutex<HashMap<String, Arc<Team>>>>,
}

impl Host {
    async fn team(&self, owner: &str, hours: u64) -> Result<Arc<Team>, String> {
        let mut teams = self.teams.lock().await;
        if let Some(t) = teams.get(owner) {
            t.owner_hours.store(hours, std::sync::atomic::Ordering::Relaxed);
            return Ok(t.clone());
        }
        if teams.len() >= TEAMS_MOST {
            return Err("This host is full right now. Try again in a little while.".into());
        }
        // `owner` is `enk-` and 24 hex (checked with the signature): a plain folder name.
        let team = Team::open(self.dir.join(owner))?;
        let _ = team.owner.set(owner.to_string());
        team.owner_hours.store(hours, std::sync::atomic::Ordering::Relaxed);
        let _ = std::fs::write(self.dir.join(owner).join("hours"), hours.to_string());
        let cents = std::fs::read_to_string(self.dir.join(owner).join("cents")).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
        team.owner_cents.store(cents, std::sync::atomic::Ordering::Relaxed);
        team.start();
        teams.insert(owner.to_string(), team.clone());
        Ok(team)
    }
}

/// The cents in an allowance, when it was signed for this owner.
fn allowed(secret: &str, owner: &str, text: &str) -> Option<u64> {
    let (cents, sig) = text.split_once('.')?;
    let cents: u64 = cents.parse().ok()?;
    let right = parallax::cloud::gateway::sign(secret, 0, owner, cents, "ALLOW", "/build", b"");
    (right.len() == sig.len() && right.bytes().zip(sig.bytes()).fold(0, |n, (a, b)| n | (a ^ b)) == 0).then_some(cents)
}

async fn serve_one(State(host): State<Host>, req: Request) -> Response {
    let refused = |code: StatusCode, why: &str| (code, Json(json!({"error": why}))).into_response();
    let (mut parts, body) = req.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, BODY_MOST).await else {
        return refused(StatusCode::PAYLOAD_TOO_LARGE, "That is too large.");
    };
    let path = parts.uri.path_and_query().map(|p| p.as_str().to_string()).unwrap_or_else(|| "/".into());
    let header = |h: &str| parts.headers.get(h).and_then(|v| v.to_str().ok()).map(str::to_string);
    let now = crate::util::now();
    let caller = match parallax::cloud::gateway::verify(Some(&host.secret), header, parts.method.as_str(), &path, &bytes, now) {
        Some(Ok(c)) => c,
        Some(Err(e)) => return refused(StatusCode::UNAUTHORIZED, &e),
        None => return refused(StatusCode::UNAUTHORIZED, "Only Enkeon's gateway may call this."),
    };
    let team = match host.team(&caller.owner, caller.hours).await {
        Ok(t) => t,
        Err(e) => return refused(StatusCode::SERVICE_UNAVAILABLE, &e),
    };
    // What their plan includes, as the gateway signed it for this person.
    if let Some(cents) = header("x-enkeon-allow").and_then(|a| allowed(&host.secret, &caller.owner, &a)) {
        team.owner_cents.store(cents, std::sync::atomic::Ordering::Relaxed);
        let _ = std::fs::write(host.dir.join(&caller.owner).join("cents"), cents.to_string());
    }
    if let Some(m) = header("x-enkeon-memory") {
        team.keep_memory_proof(&m);
    }
    let Some(Ok(uri)) = path.strip_prefix("/build").map(str::parse::<Uri>) else {
        return refused(StatusCode::NOT_FOUND, "Nothing here.");
    };
    parts.uri = uri;
    match crate::build::router(team).oneshot(Request::from_parts(parts, Body::from(bytes))).await {
        Ok(r) => r,
        Err(never) => match never {},
    }
}

/// Serve until stopped. `COOKIE_BUILD_SECRET` signs the gateway's calls; `COOKIE_PARALLAX_URL` and
/// `COOKIE_PARALLAX_SECRET` reach the computer host.
pub async fn serve(dir: PathBuf, bind: &str, port: u16) -> Result<(), String> {
    let need = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).ok_or(format!("Set {k}."));
    let secret = need("COOKIE_BUILD_SECRET")?;
    if secret.len() < 32 || need("COOKIE_PARALLAX_SECRET")?.len() < 32 {
        return Err("The secrets are at least 32 characters.".into());
    }
    need("COOKIE_PARALLAX_URL")?;
    need("COOKIE_BUILD_MODEL")?;
    need("COOKIE_BUILD_MONTH_DOLLARS")?;
    if parallax::sizes::vault_available().is_ok() {
        return Err("Don't run this on the computer host itself: people's machines belong on another one.".into());
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let host = Host { dir: dir.clone(), secret, teams: Default::default() };
    // Everyone's work that was cut off by the last stop picks up again.
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let owner = e.file_name().to_string_lossy().to_string();
        if parallax::cloud::gateway::valid_owner(&owner) {
            let hours = std::fs::read_to_string(e.path().join("hours")).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(5);
            if let Err(e) = host.team(&owner, hours).await {
                eprintln!("cookie: {owner}: {e}");
            }
        }
    }
    let app = Router::new().fallback(serve_one).with_state(host);
    let listener = tokio::net::TcpListener::bind((bind, port)).await.map_err(|e| e.to_string())?;
    axum::serve(listener, app).await.map_err(|e| e.to_string())
}

/// One call to the computer host as one person, signed the way its gateway signs.
pub(crate) async fn signed(http: &reqwest::Client, owner: &str, hours: u64, method: &str, path: &str, body: Vec<u8>) -> Result<reqwest::Response, String> {
    let get = |k: &str| std::env::var(k).unwrap_or_default().trim().to_string();
    let (url, secret) = (get("COOKIE_PARALLAX_URL"), get("COOKIE_PARALLAX_SECRET"));
    // A signature is good once, and two equal calls in one second would be the same one.
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = crate::util::now();
    let ts = LAST.fetch_update(std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst, |l| Some(now.max(l.saturating_add(1)).min(now + 200))).map(|l| now.max(l.saturating_add(1)).min(now + 200)).unwrap_or(now);
    let sig = parallax::cloud::gateway::sign(&secret, ts, owner, hours, method, path, &body);
    let url = format!("{}{path}", url.trim_end_matches('/'));
    let req = if method == "GET" { http.get(url) } else { http.post(url).header("content-type", "application/json").body(body) };
    req.header("x-px-owner", owner)
        .header("x-px-hours", hours.to_string())
        .header("x-px-ts", ts.to_string())
        .header("x-px-sig", sig)
        .send()
        .await
        .map_err(|e| format!("Couldn't reach the computer host: {}", e.without_url()))
}
