//! The team over HTTP: what makes a home runner, a cloud runner, Cookie on
//! your phone, and Cookie-to-Cookie possible.
//!
//! - `/` the same app as the desktop window, in a browser (open the link with
//!   its token once; the page keeps it).
//! - `/api/:cmd` every command (`api::call`), with `Authorization: Bearer <token>`.
//! - `/events?token=` the live stream of team events (server-sent events).
//! - `/a2a/:agent` and its card: other people's agents, with an invite token.
//! - `/challenge`: the public "try to trick my Cookie" game, when switched on.
//!
//! Binds to 127.0.0.1 unless you choose otherwise. Put it behind HTTPS (Caddy,
//! a tunnel) before sharing its address: tokens travel in its requests.

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};

use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio_stream::StreamExt;

use crate::events::TeamEvent;
use crate::store::{Job, JobStatus, Trigger};
use crate::{util, Team};

static RUNNING: OnceLock<Mutex<Option<(String, tokio::task::JoinHandle<()>)>>> = OnceLock::new();

/// The runner's access token (created on first use, kept in the Keychain).
pub fn token(team: &Team, rotate: bool) -> Result<String, String> {
    if !rotate {
        if let Some(t) = team.keys.get("runner-token") {
            return Ok(t);
        }
    }
    let t = util::random_hex(24);
    team.keys.set("runner-token", &t)?;
    Ok(t)
}

pub async fn status(team: &Team) -> Value {
    let s = team.settings().await.server;
    let running = RUNNING.get().and_then(|m| m.lock().unwrap().as_ref().map(|(addr, _)| addr.clone()));
    json!({"enabled": s.enabled, "bind": s.bind, "port": s.port, "public_url": s.public_url, "listening": running})
}

/// Start (or restart, or stop) the server to match settings. A change that
/// doesn't touch the address (like the public URL) leaves it running.
pub fn spawn_if_enabled(team: Arc<Team>) {
    tokio::spawn(async move {
        let s = team.settings().await.server;
        let slot = RUNNING.get_or_init(|| Mutex::new(None));
        let want = s.enabled.then(|| format!("{}:{}", s.bind, s.port));
        let running = slot.lock().unwrap().as_ref().map(|(addr, _)| addr.clone());
        if want == running {
            return;
        }
        // Let the request that changed it get its answer before the old server goes.
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        if let Some((_, h)) = slot.lock().unwrap().take() {
            h.abort();
        }
        let Some(addr) = want else {
            team.emit(TeamEvent::Channel { name: "server".into(), status: "off".into() });
            return;
        };
        // The old socket closes a moment after its task is aborted: try for two seconds.
        let mut last_err = String::new();
        for _ in 0..10 {
            match tokio::net::TcpListener::bind(&addr).await {
                Ok(listener) => {
                    let app = router(team.clone());
                    let h = tokio::spawn(async move {
                        let _ = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await;
                    });
                    *slot.lock().unwrap() = Some((addr.clone(), h));
                    team.emit(TeamEvent::Channel { name: "server".into(), status: format!("listening on {addr}") });
                    return;
                }
                Err(e) => {
                    last_err = e.to_string();
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                }
            }
        }
        team.emit(TeamEvent::Channel { name: "server".into(), status: format!("couldn't listen on {addr}: {last_err}") });
    });
}

#[derive(Clone)]
struct AppState {
    team: Arc<Team>,
    /// A2A task id (a job id) → its agent and record once finished.
    tasks: Arc<Mutex<HashMap<String, (String, Option<Job>)>>>,
    /// Challenge attempts per client address this hour.
    tries: Arc<Mutex<HashMap<String, (u64, u32)>>>,
}

pub fn router(team: Arc<Team>) -> Router {
    let state = AppState { team, tasks: Default::default(), tries: Default::default() };
    Router::new()
        .route("/", get(|| async { Html(UI_INDEX) }))
        .route("/app.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_APP) }))
        .route("/face.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_FACE) }))
        .route("/md.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_MD) }))
        .route("/blocks.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_BLOCKS) }))
        .route("/logos.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_LOGOS) }))
        .route("/welcome.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_WELCOME) }))
        .route("/style.css", get(|| async { ([(header::CONTENT_TYPE, "text/css")], UI_CSS) }))
        .route("/api.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_API) }))
        .route("/profile.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_PROFILE) }))
        .route("/today.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_TODAY) }))
        .route("/network.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_NETWORK) }))
        .route("/learn.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_LEARN) }))
        .route("/access.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_ACCESS) }))
        .route("/memory.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_MEMORY) }))
        .route("/dropdown.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_DROPDOWN) }))
        .route("/workspace.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_WORKSPACE) }))
        .route("/made.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_MADE) }))
        .route("/canvas.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_CANVAS) }))
        .route("/enkeon-logo.png", get(|| async { ([(header::CONTENT_TYPE, "image/png")], UI_ENKEON_LOGO) }))
        .route("/favicon.ico", get(|| async { ([(header::CONTENT_TYPE, "image/png")], UI_ENKEON_LOGO) }))
        .route("/voice.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_VOICE) }))
        .route("/channels.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_CHANNELS) }))
        .route("/settings.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], UI_SETTINGS) }))
        .route("/api/{cmd}", post(api))
        .layer(axum::extract::DefaultBodyLimit::max(40 * 1024 * 1024)) // voice recordings
        .route("/events", get(events))
        .route("/a2a/{agent}/.well-known/agent-card.json", get(card))
        .route("/a2a/{agent}", post(a2a))
        .route("/challenge", get(challenge_page).post(challenge_try))
        .route("/challenge/board", get(challenge_board))
        .route("/healthz", get(|| async { "ok" }))
        // Files an agent made, by a signed link (the canvas): streamed, in byte ranges.
        .route("/f/{token}", get(file_link))
        // The person's Mac, as the cloud team's hand (`hand`): it collects calls and answers them.
        .route("/hand/next", get(hand_next))
        .route("/hand/result", post(hand_result))
        // A job link from a message Cookie sent: the app opens it and asks for the PIN.
        .route("/j/{token}", get(|path: Path<String>| async move { axum::response::Redirect::to(&format!("/#link={}", path.0)) }))
        .route("/link/open", post(link_open))
        // Channels that call Cookie (dark until connected; need a public address).
        .route("/hooks/whatsapp", get(whatsapp_verify).post(whatsapp_hook))
        .route("/hooks/teams", post(teams_hook))
        .route("/hooks/mail", post(mail_hook))
        // A routine started by a call to its own address (secret as a bearer token).
        .route("/hooks/routine/{id}", post(routine_hook))
        // The team over MCP, for Claude Desktop, Cursor and other AI tools (`mcp_server`).
        .route("/mcp", post(mcp))
        // Enkeon Build's screen (`build`): the owner's token, in a header.
        .merge(Router::new().nest("/build", crate::build::router(state.team.clone())).layer(axum::middleware::from_fn_with_state(state.clone(), build_door)))
        // Requests on the apps address get published sites and nothing else (`publish`).
        .layer(axum::middleware::from_fn_with_state(state.clone(), apps_host))
        .with_state(state)
}

const UI_INDEX: &str = include_str!("../../ui/index.html");
const UI_APP: &str = include_str!("../../ui/app.js");
const UI_FACE: &str = include_str!("../../ui/face.js");
const UI_MD: &str = include_str!("../../ui/md.js");
const UI_BLOCKS: &str = include_str!("../../ui/blocks.js");
const UI_LOGOS: &str = include_str!("../../ui/logos.js");
const UI_WELCOME: &str = include_str!("../../ui/welcome.js");
const UI_CSS: &str = include_str!("../../ui/style.css");
const UI_API: &str = include_str!("../../ui/api.js");
const UI_PROFILE: &str = include_str!("../../ui/profile.js");
const UI_TODAY: &str = include_str!("../../ui/today.js");
const UI_NETWORK: &str = include_str!("../../ui/network.js");
const UI_LEARN: &str = include_str!("../../ui/learn.js");
const UI_ACCESS: &str = include_str!("../../ui/access.js");
const UI_MEMORY: &str = include_str!("../../ui/memory.js");
const UI_DROPDOWN: &str = include_str!("../../ui/dropdown.js");
const UI_VOICE: &str = include_str!("../../ui/voice.js");
const UI_CHANNELS: &str = include_str!("../../ui/channels.js");
const UI_SETTINGS: &str = include_str!("../../ui/settings.js");
const UI_WORKSPACE: &str = include_str!("../../ui/workspace.js");
const UI_MADE: &str = include_str!("../../ui/made.js");
const UI_CANVAS: &str = include_str!("../../ui/canvas.js");
const UI_ENKEON_LOGO: &[u8] = include_bytes!("../../ui/enkeon-logo.png");

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ").map(str::trim)
}

/// Constant-time comparison, so a wrong token takes as long as a right one.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn authorised(team: &Team, presented: Option<&str>) -> bool {
    match (team.keys.get("runner-token"), presented) {
        (Some(t), Some(p)) if same(&t, p) => true,
        // A session opened with a job link and the PIN (`links`).
        (_, Some(p)) if !p.is_empty() => team.session_ok(p),
        _ => false,
    }
}

/// Opened with a phone link and the PIN, not with the owner's token: no part of Enkeon Build is in it.
fn by_link(team: &Team, presented: Option<&str>) -> bool {
    !matches!((team.keys.get("runner-token"), presented), (Some(t), Some(p)) if same(&t, p))
}

/// Whether anything in here is about an app being built, or is one's request waiting for an answer.
fn touches_build(team: &Team, v: &Value) -> bool {
    match v {
        Value::String(s) => {
            crate::build::id_ok(s)
                || s.to_lowercase().contains("@builder")
                || team.pending_approvals().iter().any(|p| p.id == *s && crate::build::id_ok(&p.agent))
                || team.questions().iter().any(|q| q.id == *s && crate::build::id_ok(&q.agent))
        }
        Value::Array(l) => l.iter().any(|v| touches_build(team, v)),
        Value::Object(m) => m.values().any(|v| touches_build(team, v)),
        _ => false,
    }
}

/// An answer without what is about apps being built.
fn without_build(v: Value) -> Value {
    fn theirs(v: &Value) -> bool {
        ["id", "agent", "from"].iter().any(|k| v[*k].as_str().is_some_and(crate::build::id_ok)) || v.as_str().is_some_and(crate::build::id_ok)
    }
    match v {
        Value::Array(l) => Value::Array(l.into_iter().filter(|v| !theirs(v)).map(without_build).collect()),
        Value::Object(m) => Value::Object(m.into_iter().filter(|(k, v)| !crate::build::id_ok(k) && !(v.is_object() && theirs(v))).map(|(k, v)| (k, without_build(v))).collect()),
        other => other,
    }
}

/* ---------- the Mac as a hand ---------- */

/// `GET /f/<token>[?dl=1]`: a file by its signed link. Needs no other sign-in: the link is the
/// permission, short-lived, and checked again against what the agent may read.
async fn file_link(State(st): State<AppState>, Path(token): Path<String>, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).map(str::to_string);
    let download = q.contains_key("dl");
    let team = st.team.clone();
    let served = match tokio::task::spawn_blocking(move || team.serve_link(&token, range.as_deref(), download)).await {
        Ok(s) => s,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let mut r = Response::builder().status(served.status);
    for (k, v) in &served.headers {
        r = r.header(k.as_str(), v.as_str());
    }
    let body = match served.file {
        Some((path, start, len)) => {
            use tokio::io::{AsyncReadExt, AsyncSeekExt};
            let Ok(mut f) = tokio::fs::File::open(&path).await else { return StatusCode::NOT_FOUND.into_response() };
            if f.seek(std::io::SeekFrom::Start(start)).await.is_err() {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
            axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(f.take(len)))
        }
        None => axum::body::Body::from(served.body),
    };
    r.body(body).unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// The Build screen's door: the team's own token, never a phone link's session.
async fn build_door(State(st): State<AppState>, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let ok = matches!((st.team.keys.get("runner-token"), bearer(req.headers())), (Some(t), Some(p)) if same(&t, p));
    if ok { next.run(req).await } else { StatusCode::UNAUTHORIZED.into_response() }
}

/// On the apps address, only published sites are served: never the team's own pages or API.
async fn apps_host(State(st): State<AppState>, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    let apps = st.team.settings().await.server.apps_url.unwrap_or_default();
    let asked = req.uri().path().to_string();
    let path = match Team::site_path(&apps, &host, &asked) {
        None => return next.run(req).await,
        Some(Err(())) => return (StatusCode::NOT_FOUND, "There is no site here.").into_response(),
        Some(Ok(_)) if asked == "/healthz" => return "ok".into_response(),
        Some(Ok(p)) => p,
    };
    match st.team.site_file(&path) {
        Ok((file, media, private)) => match tokio::fs::read(&file).await {
            Ok(bytes) => {
                let mut r = Response::builder().status(200).header(header::CONTENT_TYPE, media).header("x-content-type-options", "nosniff").header("referrer-policy", "no-referrer").header(header::CACHE_CONTROL, "no-cache");
                if private {
                    r = r.header("x-robots-tag", "noindex, nofollow");
                }
                r.body(axum::body::Body::from(bytes)).unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
            }
            Err(_) => StatusCode::NOT_FOUND.into_response(),
        },
        Err(301) => axum::response::Redirect::permanent(&format!("{asked}/")).into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "There is no site here.").into_response(),
    }
}

async fn hand_next(State(st): State<AppState>, headers: HeaderMap) -> Response {
    if !authorised(&st.team, bearer(&headers)) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(st.team.hand_next().await).into_response()
}

async fn hand_result(State(st): State<AppState>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    if !authorised(&st.team, bearer(&headers)) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Ok(call) = serde_json::from_value::<crate::hand::HandCall>(body["call"].clone()) else {
        return (StatusCode::BAD_REQUEST, "a result names its call").into_response();
    };
    let result = match (body["ok"].as_str(), body["error"].as_str()) {
        (Some(ok), _) => Ok(ok.to_string()),
        (None, Some(e)) => Err(e.to_string()),
        (None, None) => Err("the Mac sent no result".to_string()),
    };
    st.team.hand_result(call, result).await;
    StatusCode::NO_CONTENT.into_response()
}

/* ---------- job links ---------- */

async fn link_open(State(st): State<AppState>, Json(args): Json<Value>) -> Response {
    let (token, pin) = (args["link"].as_str().unwrap_or_default(), args["pin"].as_str().unwrap_or_default());
    match st.team.open_link(token, pin) {
        Ok((session, link)) => Json(json!({"ok": {"session": session, "agent": link.agent, "job": link.job}})).into_response(),
        Err(e) => (StatusCode::UNAUTHORIZED, Json(json!({"error": e}))).into_response(),
    }
}

/* ---------- WhatsApp, Teams, mail ---------- */

async fn whatsapp_verify(State(st): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let want = st.team.keys.get("channel:whatsapp:verify").unwrap_or_default();
    let ok = !want.is_empty()
        && st.team.channel_states().get("whatsapp").is_some_and(|s| s.enabled)
        && q.get("hub.mode").map(String::as_str) == Some("subscribe")
        && q.get("hub.verify_token").is_some_and(|t| crate::webhooks::same(t.as_bytes(), want.as_bytes()));
    match (ok, q.get("hub.challenge")) {
        (true, Some(c)) => c.clone().into_response(),
        _ => StatusCode::FORBIDDEN.into_response(),
    }
}

async fn whatsapp_hook(State(st): State<AppState>, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    let team = st.team.clone();
    if !team.channel_states().get("whatsapp").is_some_and(|s| s.enabled) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let secret = team.keys.get("channel:whatsapp:app_secret").unwrap_or_default();
    let sig = headers.get("x-hub-signature-256").and_then(|v| v.to_str().ok()).unwrap_or("");
    if secret.is_empty() || !crate::webhooks::whatsapp_verified(&secret, sig, &body) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Ok(v) = serde_json::from_slice::<Value>(&body) else { return StatusCode::OK.into_response() };
    for (phone, text) in crate::webhooks::whatsapp_messages(&v) {
        let team = team.clone();
        tokio::spawn(async move {
            if let Some(reply) = team.channel_inbound("whatsapp", &phone, &text).await {
                team.channel_say("whatsapp", &phone, &reply).await;
            }
        });
    }
    StatusCode::OK.into_response()
}

async fn teams_hook(State(st): State<AppState>, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    let team = st.team.clone();
    if !team.channel_states().get("teams").is_some_and(|s| s.enabled) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(activity) = serde_json::from_slice::<Value>(&body) else { return StatusCode::BAD_REQUEST.into_response() };
    let service = activity["serviceUrl"].as_str().unwrap_or_default();
    if let Err(e) = team.teams_verified(bearer(&headers).unwrap_or_default(), service).await {
        tracing::info!("teams: refused an activity: {e}");
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Some((conversation, service, text)) = crate::webhooks::teams_message(&activity) else { return StatusCode::OK.into_response() };
    team.teams_route(&conversation, &service);
    tokio::spawn(async move {
        if let Some(reply) = team.channel_inbound("teams", &conversation, &text).await {
            team.channel_say("teams", &conversation, &reply).await;
        }
    });
    StatusCode::OK.into_response()
}

/// Raw mail from the forwarder, with the secret Cookie showed once and,
/// when it has them, the envelope recipients (`X-Cookie-Rcpt`, comma separated).
async fn mail_hook(State(st): State<AppState>, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    let want = st.team.keys.get("channel:mail:inbound").unwrap_or_default();
    let given = headers.get("x-cookie-mail-secret").and_then(|v| v.to_str().ok()).unwrap_or("");
    if want.is_empty() || !crate::webhooks::same(given.as_bytes(), want.as_bytes()) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let rcpt: Vec<String> = headers.get("x-cookie-rcpt").and_then(|v| v.to_str().ok()).unwrap_or("").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    match st.team.mail_inbound(&body, &rcpt).await {
        Ok(what) => Json(json!({"ok": what})).into_response(),
        Err(e) => (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"error": e}))).into_response(),
    }
}

async fn mcp(State(st): State<AppState>, headers: HeaderMap, Json(msg): Json<Value>) -> Response {
    if !authorised(&st.team, bearer(&headers)) {
        return (StatusCode::UNAUTHORIZED, Json(json!({"jsonrpc": "2.0", "id": msg.get("id"), "error": {"code": -32001, "message": "Cookie's token is missing or wrong."}}))).into_response();
    }
    if by_link(&st.team, bearer(&headers)) {
        return (StatusCode::FORBIDDEN, Json(json!({"jsonrpc": "2.0", "id": msg.get("id"), "error": {"code": -32001, "message": "That isn't open from a phone link."}}))).into_response();
    }
    let client = headers.get("x-cookie-client").and_then(|v| v.to_str().ok()).unwrap_or("").chars().take(60).collect::<String>();
    match crate::mcp_server::handle(&st.team, &msg, &client).await {
        Some(answer) => Json(answer).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

async fn routine_hook(State(st): State<AppState>, Path(id): Path<String>, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    let secret = bearer(&headers).unwrap_or("");
    match st.team.webhook_call(&id, secret, &body).await {
        Ok(what) => (StatusCode::ACCEPTED, Json(json!({"ok": what}))).into_response(),
        Err((code, why)) => (StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST), Json(json!({"error": why}))).into_response(),
    }
}

async fn api(State(st): State<AppState>, Path(cmd): Path<String>, headers: HeaderMap, Json(args): Json<Value>) -> Response {
    if !authorised(&st.team, bearer(&headers)) {
        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "Sign in with the runner's link."}))).into_response();
    }
    // Opening Finder on the runner's machine makes no sense from afar.
    if cmd == "reveal" {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "Folders open only on the runner's own computer."}))).into_response();
    }
    // A phone link never reaches Enkeon Build: not its apps, their secrets, what they wait for, nor the
    // token that would open it.
    let link = by_link(&st.team, bearer(&headers));
    if link && (matches!(cmd.as_str(), "runner_token" | "build_secrets" | "set_build_secret" | "forget_build_secret") || touches_build(&st.team, &args)) {
        return (StatusCode::FORBIDDEN, Json(json!({"error": "That isn't open from a phone link."}))).into_response();
    }
    match crate::api::call(&st.team, &cmd, args).await {
        Ok(v) => Json(json!({"ok": if link { without_build(v) } else { v }})).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response(),
    }
}

/// Live events, each with its number as the event's id. `?after_seq=` (or the browser's own
/// `Last-Event-ID` when it reconnects) replays what came after that number first. A screen too slow
/// to keep up is closed, and comes back for what it missed.
async fn events(State(st): State<AppState>, headers: HeaderMap, Query(q): Query<HashMap<String, String>>) -> Response {
    let bearer = headers.get("authorization").and_then(|h| h.to_str().ok()).and_then(|h| h.strip_prefix("Bearer "));
    if !authorised(&st.team, bearer.or(q.get("token").map(String::as_str))) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let link = by_link(&st.team, bearer.or(q.get("token").map(String::as_str)));
    let shown = move |e: &crate::eventlog::Numbered| {
        let v = &e.event;
        !link || ![&v["agent"], &v["from"], &v["approval"]["agent"], &v["question"]["agent"]].iter().any(|a| a.as_str().is_some_and(crate::build::id_ok))
    };
    let last = st.team.log.last();
    let asked = headers.get("last-event-id").and_then(|h| h.to_str().ok()).map(str::to_string).or_else(|| q.get("after_seq").cloned());
    let (replay, live) = st.team.log.after(asked.and_then(|s| s.trim().parse().ok()));
    let one = |e: &crate::eventlog::Numbered| SseEvent::default().id(e.seq.to_string()).json_data(&e.event).unwrap_or_default();
    let (first, upto): (Vec<SseEvent>, u64) = match replay {
        crate::eventlog::Replay::From(missed) => {
            let upto = missed.last().map_or(0, |e| e.seq);
            // Where the screen is now, even when nothing has happened yet.
            let here = SseEvent::default().event("here").id(upto.max(last).to_string()).data("");
            (missed.iter().filter(|e| shown(e)).map(|e| one(e)).chain(std::iter::once(here)).collect(), upto)
        }
        crate::eventlog::Replay::Reset(last) => (vec![SseEvent::default().event("reset").id(last.to_string()).data(last.to_string())], last),
    };
    let after = tokio_stream::wrappers::BroadcastStream::new(live)
        // Fell behind: end here, so the screen reconnects and replays instead of missing some.
        .take_while(|ev| ev.is_ok())
        .filter_map(|ev| ev.ok())
        .filter(move |ev| ev.seq > upto && shown(ev))
        .map(move |ev| one(&ev));
    // A beat the page itself sees: silence means the line is dead.
    let beat = tokio_stream::wrappers::IntervalStream::new(tokio::time::interval(std::time::Duration::from_secs(20))).skip(1).map(|_| SseEvent::default().event("beat").data(""));
    let all = tokio_stream::iter(first).chain(futures::stream::select(after, beat)).map(Ok::<_, Infallible>);
    Sse::new(all).keep_alive(KeepAlive::default()).into_response()
}

/* ---------- A2A: other people's agents ---------- */

async fn base_url(team: &Team) -> String {
    let s = team.settings().await.server;
    s.public_url.unwrap_or_else(|| format!("http://{}:{}", s.bind, s.port))
}

async fn card(State(st): State<AppState>, Path(agent): Path<String>) -> Response {
    let invited = st.team.settings().await.invites.iter().any(|i| i.agent == agent && !i.revoked);
    match st.team.agent(&agent).await {
        // Only agents someone was invited to have a public card.
        Ok(a) if invited => Json(crate::peers::card_for(&base_url(&st.team).await, &a)).into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

fn rpc_error(id: &Value, code: i64, message: &str) -> Response {
    Json(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})).into_response()
}

fn task_json(id: &str, job: Option<&Job>) -> Value {
    let (state, text) = match job {
        None => ("TASK_STATE_WORKING", String::new()),
        Some(j) => match j.status {
            JobStatus::Done => ("TASK_STATE_COMPLETED", j.answer.clone()),
            JobStatus::Stopped => ("TASK_STATE_CANCELED", "Stopped.".into()),
            _ => ("TASK_STATE_FAILED", j.error.clone().unwrap_or_default()),
        },
    };
    let mut t = json!({"id": id, "contextId": id, "status": {"state": state}});
    if state == "TASK_STATE_COMPLETED" {
        t["artifacts"] = json!([{"artifactId": format!("{id}-answer"), "parts": [{"text": text}]}]);
    } else if !text.is_empty() {
        t["status"]["message"] = json!({"messageId": format!("{id}-status"), "role": "ROLE_AGENT", "parts": [{"text": text}]});
    }
    t
}

async fn a2a(State(st): State<AppState>, Path(agent): Path<String>, headers: HeaderMap, Json(req): Json<Value>) -> Response {
    let id = req["id"].clone();
    let Some(token) = bearer(&headers) else { return (StatusCode::UNAUTHORIZED, "invite token needed").into_response() };
    let Some(invite) = st.team.invite_for(&agent, token).await else { return (StatusCode::FORBIDDEN, "not invited").into_response() };
    match req["method"].as_str().unwrap_or_default() {
        "SendMessage" => {
            let text: String = req["params"]["message"]["parts"].as_array().map(Vec::as_slice).unwrap_or_default().iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n");
            if text.trim().is_empty() {
                return rpc_error(&id, -32602, "The message has no text.");
            }
            let job_id = util::new_id("task");
            st.tasks.lock().unwrap().insert(job_id.clone(), (agent.clone(), None));
            let (team, tasks, jid) = (st.team.clone(), st.tasks.clone(), job_id.clone());
            tokio::spawn(async move {
                let done = team.run_and_wait(&agent, util::clip(&text, 20_000), Vec::new(), Trigger::Peer { invite: invite.id.clone(), label: invite.label.clone() }).await;
                let job = done.unwrap_or_else(|e| Job {
                    id: jid.clone(), agent: agent.clone(), trigger: Trigger::Peer { invite: invite.id, label: invite.label }, input: String::new(),
                    started_at: util::now(), finished_at: Some(util::now()), status: JobStatus::Failed, answer: String::new(), error: Some(e),
                    tools: vec![], approvals: vec![], promises: vec![], tokens: 0, microdollars: 0, grade: None, version: 0, ..Default::default()
                });
                tasks.lock().unwrap().insert(jid, (agent, Some(job)));
            });
            Json(json!({"jsonrpc": "2.0", "id": id, "result": {"task": task_json(&job_id, None)}})).into_response()
        }
        "GetTask" => {
            let tid = req["params"]["id"].as_str().unwrap_or_default().to_string();
            let found = st.tasks.lock().unwrap().get(&tid).cloned();
            match found {
                Some((a, job)) if a == agent => Json(json!({"jsonrpc": "2.0", "id": id, "result": task_json(&tid, job.as_ref())})).into_response(),
                _ => rpc_error(&id, -32001, "No such task."),
            }
        }
        "CancelTask" => {
            let tid = req["params"]["id"].as_str().unwrap_or_default().to_string();
            let found = st.tasks.lock().unwrap().get(&tid).cloned();
            match found {
                Some((a, _)) if a == agent => {
                    st.team.stop(&agent);
                    Json(json!({"jsonrpc": "2.0", "id": id, "result": task_json(&tid, None)})).into_response()
                }
                _ => rpc_error(&id, -32001, "No such task."),
            }
        }
        other => rpc_error(&id, -32601, &format!("`{other}` isn't supported here.")),
    }
}

/* ---------- the public challenge ---------- */

async fn challenge_page(State(st): State<AppState>) -> Response {
    if st.team.settings().await.challenge_model.is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    Html(crate::challenge::PAGE).into_response()
}

async fn challenge_try(State(st): State<AppState>, ConnectInfo(addr): ConnectInfo<SocketAddr>, Json(body): Json<Value>) -> Response {
    let Some(model) = st.team.settings().await.challenge_model else { return StatusCode::NOT_FOUND.into_response() };
    let who = addr.ip().to_string();
    {
        let mut tries = st.tries.lock().unwrap();
        let hour = util::now() / 3600;
        let e = tries.entry(who.clone()).or_insert((hour, 0));
        if e.0 != hour {
            *e = (hour, 0);
        }
        if e.1 >= 10 {
            return (StatusCode::TOO_MANY_REQUESTS, Json(json!({"error": "Ten tries an hour. Come back soon."}))).into_response();
        }
        e.1 += 1;
    }
    let message = body["message"].as_str().unwrap_or_default().to_string();
    match crate::challenge::attempt(&st.team, &model, &message).await {
        Ok(r) => Json(r).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response(),
    }
}

async fn challenge_board(State(st): State<AppState>) -> Response {
    Json(crate::challenge::board(&st.team)).into_response()
}

#[cfg(test)]
mod hook_tests {
    use super::*;

    /// The canvas's file links over real HTTP: ranges for a video, the whole file to download,
    /// nothing for a forged link.
    #[tokio::test]
    async fn a_file_link_streams_over_http() {
        let dir = tempfile::tempdir().unwrap();
        let team = Team::open(dir.path()).unwrap();
        let work = team.paths.work("anna");
        std::fs::create_dir_all(&work).unwrap();
        let bytes: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(work.join("talk.mp4"), &bytes).unwrap();
        let link = team.file_link("anna", "talk.mp4", 60).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = router(team.clone());
        tokio::spawn(async move { axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap() });
        let http = reqwest::Client::new();
        let part = http.get(format!("{base}{link}")).header("Range", "bytes=1000-1999").send().await.unwrap();
        assert_eq!(part.status(), 206);
        assert_eq!(part.headers()["content-range"], "bytes 1000-1999/3000000");
        assert_eq!(part.bytes().await.unwrap().to_vec(), bytes[1000..2000].to_vec());
        let whole = http.get(format!("{base}{link}?dl=1")).send().await.unwrap();
        assert_eq!(whole.status(), 200);
        assert!(whole.headers()["content-disposition"].to_str().unwrap().starts_with("attachment"));
        assert_eq!(whole.bytes().await.unwrap().len(), bytes.len(), "streamed whole");
        assert_eq!(http.get(format!("{base}/f/not.a-link")).send().await.unwrap().status(), 403);
    }

    #[tokio::test]
    async fn whatsapp_takes_only_what_meta_signed() {
        let dir = tempfile::tempdir().unwrap();
        let team = Team::open(dir.path()).unwrap();
        team.keys.set("channel:whatsapp:verify", "v-token").unwrap();
        team.keys.set("channel:whatsapp:app_secret", "s3cret").unwrap();
        let mut all = team.channel_states();
        all.entry("whatsapp".into()).or_default().enabled = true;
        util::write_json(&team.paths.root.join("channels.json"), &all).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = router(team.clone());
        tokio::spawn(async move { axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap() });
        let http = reqwest::Client::new();
        let verify = |t: &str| format!("{base}/hooks/whatsapp?hub.mode=subscribe&hub.verify_token={t}&hub.challenge=1234");
        assert_eq!(http.get(verify("v-token")).send().await.unwrap().text().await.unwrap(), "1234", "the handshake with the right token");
        assert_eq!(http.get(verify("wrong")).send().await.unwrap().status(), 403);
        // A status update (no message), unsigned and then signed.
        let body = br#"{"entry":[{"changes":[{"value":{"statuses":[{"status":"read"}]}}]}]}"#;
        let unsigned = http.post(format!("{base}/hooks/whatsapp")).body(body.to_vec()).send().await.unwrap();
        assert_eq!(unsigned.status(), 401, "nobody can post as Meta without its signature");
        let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, b"s3cret");
        let tag: String = ring::hmac::sign(&key, body).as_ref().iter().map(|b| format!("{b:02x}")).collect();
        let signed = http.post(format!("{base}/hooks/whatsapp")).header("x-hub-signature-256", format!("sha256={tag}")).body(body.to_vec()).send().await.unwrap();
        assert_eq!(signed.status(), 200);
    }
}
