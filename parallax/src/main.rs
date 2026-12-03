//! `parallax`: the computer built for agents, from the command line.
//!
//!   parallax mcp                       MCP on stdio (Claude Code, Codex, Claude Desktop)
//!   parallax serve [--port 4610]       the host: MCP over HTTP, links, preview and live addresses
//!   parallax link <folder> <host> [--name n]   keep a folder linked to a host's world
//!   parallax waiting                   what waits at the wall
//!   parallax approve <id> | refuse <id>
//!   parallax worlds | status | setup | token
//!   parallax guest                     the agent inside a vault (Linux)

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use parallax::cloud::billing::Billing;
use parallax::link::{Host, Manifest};
use parallax::Parallax;
use serde_json::{json, Value};

#[derive(Clone)]
struct App {
    px: Arc<Parallax>,
    host: Arc<Host>,
    billing: Arc<Billing>,
    token: String,
    /// `PARALLAX_GATEWAY_SECRET`: set on a host that takes Enkeon's hosted computers.
    gateway_secret: Option<String>,
    /// Each hosted owner's allowance this month, as the gateway last said it.
    allowances: Arc<std::sync::Mutex<std::collections::HashMap<String, u64>>>,
}

/// A vault nobody has used for this long goes to sleep (and off the meter).
const VAULT_IDLE_SECS: u64 = 10 * 60;

/// Tools that wake nothing and change nothing: they run even when the month's hours are spent.
const FREE_TOOLS: [&str; 7] = ["parallax_actions", "parallax_worlds", "parallax_vaults", "parallax_vault_sleep", "parallax_vault_discard", "parallax_timeline", "parallax_waiting"];

fn gateway_caller(app: &App, headers: &HeaderMap, method: &str, path: &str, body: &[u8]) -> Option<Result<parallax::cloud::gateway::Caller, String>> {
    let header = |h: &str| headers.get(h).and_then(|v| v.to_str().ok()).map(str::to_string);
    parallax::cloud::gateway::verify(app.gateway_secret.as_deref(), header, method, path, body, parallax::util::now())
}

/// Seconds a hosted owner's computers ran this month.
fn used_this_month(app: &App, owner: &str) -> u64 {
    app.billing.seconds(owner, &parallax::cloud::billing::month_of(parallax::util::now()))
}

fn rpc_error(status: StatusCode, id: Option<&Value>, message: String) -> Response {
    (status, Json(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": message}}))).into_response()
}

/// This machine's own token (made once, kept in the home, 0600): whoever holds it is the person.
fn own_token(px: &Parallax) -> Result<String, String> {
    let p = px.home.join("token");
    if let Ok(t) = std::fs::read_to_string(&p) {
        if t.trim().len() >= 32 {
            return Ok(t.trim().to_string());
        }
    }
    let t = format!("pxl_{}", parallax::util::random_hex(24));
    std::fs::write(&p, &t).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
    }
    Ok(t)
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Who is asking: `*` for this machine's person, an account id, or nobody.
fn who(app: &App, headers: &HeaderMap) -> Option<String> {
    let t = headers.get("authorization")?.to_str().ok()?.strip_prefix("Bearer ")?.trim();
    if same(t, &app.token) {
        return Some("*".into());
    }
    app.billing.account_for(t).map(|a| a.id)
}

fn denied() -> Response {
    (StatusCode::UNAUTHORIZED, Json(json!({"error": "Send the bearer token (`parallax token`, or your account's)."}))).into_response()
}

fn link_name(owner: &str, name: &str) -> String {
    if owner == "*" { name.to_string() } else { format!("{owner}-{name}") }
}

/// What an owner on Enkeon's hosted computers may call: their own machines, nothing else.
fn for_hosted(tool: &str) -> bool {
    tool.starts_with("parallax_vault") && !matches!(tool, "parallax_vaults_sleep_all" | "parallax_vaults_awake")
}

/// Whether a call starts or publishes an app, however deep the step is (a race, a branch, what comes next).
fn runs_an_app(v: &Value) -> bool {
    match v {
        Value::Object(m) => (m.get("engine").and_then(Value::as_str).is_some_and(|e| matches!(e, "app" | "hosting"))) || m.values().any(runs_an_app),
        Value::Array(l) => l.iter().any(runs_an_app),
        _ => false,
    }
}

async fn mcp(State(app): State<App>, headers: HeaderMap, body: Bytes) -> Response {
    // Enkeon's gateway, for a hosted owner: signed, and held to the plan's hours.
    if let Some(caller) = gateway_caller(&app, &headers, "POST", "/mcp", &body) {
        let caller = match caller {
            Ok(c) => c,
            Err(e) => return (StatusCode::UNAUTHORIZED, Json(json!({"error": e}))).into_response(),
        };
        let Ok(msg) = serde_json::from_slice::<Value>(&body) else {
            return rpc_error(StatusCode::BAD_REQUEST, None, "Not JSON-RPC.".into());
        };
        app.allowances.lock().unwrap().insert(caller.owner.clone(), caller.hours);
        let tool = msg.pointer("/params/name").and_then(Value::as_str).unwrap_or("");
        if msg["method"] == "tools/call" && !FREE_TOOLS.contains(&tool) && used_this_month(&app, &caller.owner) >= caller.hours * 3_600 {
            return rpc_error(StatusCode::PAYMENT_REQUIRED, msg.get("id"), format!("This month's {} computer-hours are used. More hours come with a bigger plan, or next month.", caller.hours));
        }
        // Other people's code runs in machines of its own here, never in worlds: a world is a caged
        // process on this host, right for one person's own computer.
        if msg["method"] == "tools/call" && !for_hosted(tool) {
            return rpc_error(StatusCode::FORBIDDEN, msg.get("id"), "On a hosted computer the work happens in your own machine: use the parallax_vault tools.".into());
        }
        let listing = msg["method"] == "tools/list";
        return match parallax::mcp::handle(&app.px, &msg, &caller.owner).await {
            Some(mut a) => {
                if listing {
                    if let Some(tools) = a.pointer_mut("/result/tools").and_then(Value::as_array_mut) {
                        tools.retain(|t| t["name"].as_str().is_some_and(for_hosted));
                    }
                }
                Json(a).into_response()
            }
            None => StatusCode::ACCEPTED.into_response(),
        };
    }
    let Ok(msg) = serde_json::from_slice::<Value>(&body) else {
        return rpc_error(StatusCode::BAD_REQUEST, None, "Not JSON-RPC.".into());
    };
    let Some(owner) = who(&app, &headers) else { return denied() };
    // An app runs as a process on this host with its network: the host's own person only, unless
    // whoever runs the host says its accounts may.
    if owner != "*" && std::env::var("PARALLAX_ACCOUNTS_RUN_APPS").as_deref() != Ok("1") && runs_an_app(&msg["params"]) {
        return rpc_error(StatusCode::FORBIDDEN, msg.get("id"), "Apps don't run in worlds on this host. Run it in your own machine with the parallax_vault tools.".into());
    }
    if owner != "*" && msg.pointer("/params/name").and_then(Value::as_str) == Some("parallax_open") {
        if let Some(acct) = headers.get("authorization").and_then(|h| h.to_str().ok()).and_then(|h| h.strip_prefix("Bearer ")).and_then(|t| app.billing.account_for(t)) {
            if let Err(e) = app.billing.may_run(&acct) {
                return (StatusCode::PAYMENT_REQUIRED, Json(json!({"jsonrpc": "2.0", "id": msg.get("id"), "error": {"code": -32000, "message": e}}))).into_response();
            }
        }
    }
    match parallax::mcp::handle(&app.px, &msg, &owner).await {
        Some(a) => Json(a).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

async fn link_push(State(app): State<App>, headers: HeaderMap, Path(name): Path<String>, Json(body): Json<Value>) -> Response {
    let Some(owner) = who(&app, &headers) else { return denied() };
    let m: Manifest = serde_json::from_value(body["manifest"].clone()).unwrap_or_default();
    answer(app.host.push(&app.px, &link_name(&owner, &name), &m).map(|v| {
        // The link's world belongs to whoever linked it.
        if let Some(w) = v["world"].as_str() {
            if let Ok(mut world) = app.px.worlds.get(w) {
                if world.owner == "link" {
                    world.owner = if owner == "*" { "local".into() } else { owner.clone() };
                    let _ = app.px.worlds.save(&world);
                }
            }
        }
        v
    }))
}

async fn link_put_block(State(app): State<App>, headers: HeaderMap, Path((name, sha)): Path<(String, String)>, body: Bytes) -> Response {
    let Some(owner) = who(&app, &headers) else { return denied() };
    answer(app.host.put_block(&app.px, &link_name(&owner, &name), &sha, &body))
}

async fn link_get_block(State(app): State<App>, headers: HeaderMap, Path((_name, sha)): Path<(String, String)>) -> Response {
    if who(&app, &headers).is_none() {
        return denied();
    }
    match app.host.get_block(&sha) {
        Ok(b) => b.into_response(),
        Err(e) => (StatusCode::NOT_FOUND, e).into_response(),
    }
}

async fn link_changes(State(app): State<App>, headers: HeaderMap, Path(name): Path<String>) -> Response {
    let Some(owner) = who(&app, &headers) else { return denied() };
    answer(app.host.changes(&app.px, &link_name(&owner, &name)))
}

async fn link_agreed(State(app): State<App>, headers: HeaderMap, Path(name): Path<String>, Json(body): Json<Value>) -> Response {
    let Some(owner) = who(&app, &headers) else { return denied() };
    let files: Manifest = serde_json::from_value(body["files"].clone()).unwrap_or_default();
    let removed: Vec<String> = serde_json::from_value(body["removed"].clone()).unwrap_or_default();
    answer(app.host.agreed(&link_name(&owner, &name), &files, &removed).map(|_| json!({"ok": true})))
}

/// `GET /usage`, for the gateway: a hosted owner's month so far.
async fn usage(State(app): State<App>, headers: HeaderMap) -> Response {
    let caller = match gateway_caller(&app, &headers, "GET", "/usage", b"") {
        Some(Ok(c)) => c,
        Some(Err(e)) => return (StatusCode::UNAUTHORIZED, Json(json!({"error": e}))).into_response(),
        None => return denied(),
    };
    let seconds = used_this_month(&app, &caller.owner);
    let vaults = parallax::vaults::list(&app.px.home, &caller.owner).await;
    Json(json!({
        "month": parallax::cloud::billing::month_of(parallax::util::now()),
        "hours_used": (seconds as f64 / 36.0).round() / 100.0,
        "hours_allowed": caller.hours,
        "vaults": vaults,
    }))
    .into_response()
}

async fn status(State(app): State<App>, headers: HeaderMap) -> Response {
    if who(&app, &headers).as_deref() != Some("*") {
        return denied();
    }
    Json(app.px.status()).into_response()
}

fn answer(r: Result<Value, String>) -> Response {
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response(),
    }
}

/// Anything else: a preview or live address, routed by its Host name.
async fn by_host(State(app): State<App>, req: axum::extract::Request) -> Response {
    let host = req.headers().get("host").and_then(|h| h.to_str().ok()).unwrap_or("").to_string();
    let Some(route) = parallax::preview::route_of(&host) else { return (StatusCode::NOT_FOUND, "Parallax").into_response() };
    // An app in someone's own machine, at its own address (`vault_apps`).
    if let Some((label, live)) = parallax::vault_apps::route_of(&route) {
        let may = app.clone();
        // A person the gateway hasn't named since this host started has at least the smallest plan's hours.
        return parallax::vault_apps::serve(&app.px.home, &label, live, req, move |owner| {
            !parallax::cloud::gateway::valid_owner(owner) || used_this_month(&may, owner) < may.allowances.lock().unwrap().get(owner).copied().unwrap_or(5) * 3_600
        })
        .await;
    }
    let method = req.method().to_string();
    let pq = req.uri().path_and_query().map(|p| p.as_str().to_string()).unwrap_or_else(|| "/".into());
    let headers: Vec<(String, String)> = req.headers().iter().map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string())).collect();
    let body = axum::body::to_bytes(req.into_body(), 32 * 1024 * 1024).await.map(|b| b.to_vec()).unwrap_or_default();
    match parallax::preview::forward(&route, &method, &pq, &headers, body).await {
        Ok((status, hs, bytes)) => {
            let mut r = Response::builder().status(status);
            for (k, v) in hs {
                r = r.header(k, v);
            }
            r.body(axum::body::Body::from(bytes)).unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response())
        }
        Err(e) => (StatusCode::BAD_GATEWAY, e).into_response(),
    }
}

async fn serve(px: Arc<Parallax>, port: u16) -> Result<(), String> {
    let gateway_secret = std::env::var("PARALLAX_GATEWAY_SECRET").ok().map(|s| s.trim().to_string()).filter(|s| s.len() >= 32);
    let app = App {
        host: Arc::new(Host::new(&px.home)),
        billing: Arc::new(Billing::new(&px.home)),
        token: own_token(&px)?,
        px: px.clone(),
        gateway_secret,
        allowances: Arc::default(),
    };
    let again = px.home.clone();
    tokio::spawn(async move { parallax::preview::restore(&again).await });
    // Every minute: idle worlds and vaults sleep; what is awake is metered.
    // Accounts are metered by world; Enkeon's hosted owners by computer (a
    // vault is the machine that costs; a world is files). An owner past the
    // month's hours has its vaults put to sleep as soon as no call is using them.
    let (p2, b2, a2) = (px.clone(), app.billing.clone(), app.allowances.clone());
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            p2.sleep_idle().await;
            parallax::vaults::sleep_quiet(&p2.home, VAULT_IDLE_SECS, None).await;
            for w in p2.worlds.list().into_iter().filter(|w| w.state == "awake" && !matches!(w.owner.as_str(), "local" | "link" | "mcp" | "") && !parallax::cloud::gateway::valid_owner(&w.owner)) {
                let _ = b2.add(&w.owner, &w.id, 60);
            }
            for (owner, name) in parallax::vaults::awake().await {
                if parallax::cloud::gateway::valid_owner(&owner) {
                    let _ = b2.add(&owner, &format!("vault:{name}"), 60);
                }
            }
            let month = parallax::cloud::billing::month_of(parallax::util::now());
            let over: Vec<String> = a2.lock().unwrap().iter().filter(|(o, h)| b2.seconds(o, &month) >= **h * 3_600).map(|(o, _)| o.clone()).collect();
            for owner in over {
                parallax::vaults::sleep_quiet(&p2.home, u64::MAX, Some(&owner)).await;
            }
        }
    });
    let router = Router::new()
        .route("/mcp", post(mcp))
        .route("/link/{name}/push", post(link_push))
        .route("/link/{name}/block/{sha}", get(link_get_block).put(link_put_block))
        .route("/link/{name}/changes", get(link_changes))
        .route("/link/{name}/agreed", post(link_agreed))
        .route("/status", get(status))
        .route("/usage", get(usage))
        .fallback(by_host)
        .layer(axum::extract::DefaultBodyLimit::max(32 * 1024 * 1024))
        .with_state(app);
    let bind = std::env::var("PARALLAX_BIND").unwrap_or_else(|_| "127.0.0.1".into());
    let listener = tokio::net::TcpListener::bind((bind.as_str(), port)).await.map_err(|e| e.to_string())?;
    eprintln!("parallax: serving on http://{bind}:{port} (MCP at /mcp; previews at http://<world>.localhost:{port})");
    std::env::set_var("PARALLAX_PORT", port.to_string());
    axum::serve(listener, router).await.map_err(|e| e.to_string())
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    if cmd == "guest" {
        if let Err(e) = parallax::sizes::guest_agent() {
            eprintln!("parallax guest: {e}");
            std::process::exit(1);
        }
        return;
    }
    let px = match Parallax::open(parallax::default_home()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("parallax: {e}");
            std::process::exit(1);
        }
    };
    let out: Result<Value, String> = match cmd {
        "mcp" => parallax::mcp::stdio(px).await.map(|_| Value::Null),
        "serve" => serve(px, flag(&args, "--port").and_then(|p| p.parse().ok()).unwrap_or(4610)).await.map(|_| Value::Null),
        "link" => match (args.get(1), args.get(2)) {
            (Some(folder), Some(host)) => {
                let token = std::env::var("PARALLAX_TOKEN").unwrap_or_default();
                let name = flag(&args, "--name").unwrap_or_else(|| std::path::Path::new(folder).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "folder".into()));
                let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect();
                parallax::link::run(std::path::Path::new(folder), host, &token, &name).await.map(|_| Value::Null)
            }
            _ => Err("parallax link <folder> <host> [--name n]   (PARALLAX_TOKEN holds the token)".into()),
        },
        "waiting" => Ok(json!(px.ledger.waiting())),
        "approve" | "refuse" => match args.get(1) {
            Some(id) => px.decide(id, cmd == "approve", "command line").await,
            None => Err(format!("parallax {cmd} <id>")),
        },
        "worlds" => Ok(json!(px.worlds.list())),
        "status" => Ok(px.status()),
        "setup" => Ok(parallax::mcp::setup(&std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| "parallax".into()))),
        "token" => own_token(&px).map(|t| json!({"token": t})),
        _ => {
            eprintln!("parallax mcp | serve [--port 4610] | link <folder> <host> [--name n] | waiting | approve <id> | refuse <id> | worlds | status | setup | token | guest");
            return;
        }
    };
    match out {
        Ok(Value::Null) => {}
        Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default()),
        Err(e) => {
            eprintln!("parallax: {e}");
            std::process::exit(1);
        }
    }
}
