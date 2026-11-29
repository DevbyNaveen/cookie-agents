//! Cookie for the desktop: a thin window over the team (`cookie-team`).
//!
//! Every feature lives in the core and answers through one command, `call`,
//! the same API a home runner serves over HTTP. Team events reach the window
//! as `team` events and, when the window is hidden, as notifications. Closing
//! the window keeps the team working (routines, Telegram, other people's
//! agents); quit from the tray or the menu to stop it.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

use cookie_team::{Team, TeamEvent};
use serde_json::Value;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{Emitter, Manager, RunEvent, State, WindowEvent};
use tauri_plugin_notification::NotificationExt;

/// The team this window shows: the one on this Mac, or one that lives elsewhere (in the cloud,
/// beside its Parallax worlds) that this app is signed in to (`cookie_team::remote`).
struct Where {
    dir: std::path::PathBuf,
    remote: Option<(cookie_team::remote::Remote, String)>,
}

#[tauri::command]
async fn call(cmd: String, args: Option<Value>, team: State<'_, Arc<Team>>, place: State<'_, Where>) -> Result<Value, String> {
    let args = args.unwrap_or(Value::Null);
    // Which team the window talks to is this app's own business.
    match cmd.as_str() {
        "remote_status" => {
            return Ok(serde_json::json!({
                "remote": place.remote.as_ref().map(|(r, _)| serde_json::json!({"url": r.url, "hand": r.hand})),
            }))
        }
        "remote_attach" => {
            let v = cookie_team::remote::attach(&place.dir, args["url"].as_str().unwrap_or(""), args["token"].as_str().unwrap_or(""), args["hand"].as_bool().unwrap_or(true)).await?;
            return Ok(serde_json::json!({"attached": v, "restart": true}));
        }
        "remote_detach" => {
            cookie_team::remote::detach(&place.dir)?;
            return Ok(serde_json::json!({"detached": true, "restart": true}));
        }
        _ => {}
    }
    match &place.remote {
        Some((r, token)) => cookie_team::remote::call(r, token, &cmd, args).await,
        None => cookie_team::api::call(&team, &cmd, args).await,
    }
}

/// Show one of Cookie's own folders in Finder (or the system file manager).
#[tauri::command]
fn reveal(path: String, team: State<'_, Arc<Team>>) -> Result<(), String> {
    let p = std::path::PathBuf::from(&path);
    if !team.paths.owns(&p) {
        return Err("Cookie only opens its own folders.".into());
    }
    std::fs::create_dir_all(&p).map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    let opener = "open";
    #[cfg(target_os = "windows")]
    let opener = "explorer";
    #[cfg(all(unix, not(target_os = "macos")))]
    let opener = "xdg-open";
    std::process::Command::new(opener).arg(&p).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// A file an agent showed in its chat, in its own app or in Finder. Only from where the agent
/// may read (`chat_file_path`), and opening only documents and media, never something that runs.
#[tauri::command]
fn open_file(agent: String, path: String, reveal: bool, team: State<'_, Arc<Team>>) -> Result<(), String> {
    let real = team.chat_file_path(&agent, &path)?;
    if !reveal && !cookie_team::chatfiles::openable(&real) {
        return Err("Cookie doesn't open that kind of file from a chat. Show it in Finder instead.".into());
    }
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        if reveal {
            c.arg("-R");
        }
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("explorer");
        if reveal {
            c.arg("/select,");
        }
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let real = if reveal { real.parent().map(|p| p.to_path_buf()).unwrap_or(real) } else { real };
    cmd.arg(&real).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Where a file saved to this Mac goes: `~/Downloads/Cookie/<name>`, never over another file.
fn saved_path(name: &str) -> Result<std::path::PathBuf, String> {
    let home = std::env::var("HOME").map_err(|_| "No home folder.")?;
    let dir = std::path::Path::new(&home).join("Downloads").join("Cookie");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = std::path::Path::new(name).file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty() && !n.starts_with('.')).unwrap_or_else(|| "file".into());
    let first = dir.join(&name);
    if !first.exists() {
        return Ok(first);
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.clone(), String::new()),
    };
    (2..1000).map(|i| dir.join(format!("{stem} ({i}){ext}"))).find(|p| !p.exists()).ok_or_else(|| "Too many copies with that name.".into())
}

/// Save a file an agent made onto this Mac (Downloads/Cookie), from wherever the team runs.
#[tauri::command]
async fn save_file(link: String, name: String, team: State<'_, Arc<Team>>, place: State<'_, Where>) -> Result<String, String> {
    let rel = link.split('?').next().unwrap_or("").to_string();
    let token = rel.strip_prefix("/f/").ok_or("Not a file link.")?.to_string();
    let dest = saved_path(&name)?;
    match &place.remote {
        Some((r, _)) => {
            cookie_team::remote::save_link(r, &format!("{rel}?dl=1"), &dest).await?;
        }
        None => {
            let served = team.serve_link(&token, None, true);
            let Some((src, _, _)) = served.file else { return Err(String::from_utf8_lossy(&served.body).into_owned()) };
            std::fs::copy(&src, &dest).map_err(|e| e.to_string())?;
        }
    }
    Ok(dest.to_string_lossy().into_owned())
}

/// A file saved to this Mac by Cookie, opened in its own app or shown in Finder: only inside
/// Downloads/Cookie, and opening only documents and media.
#[tauri::command]
fn open_saved(path: String, reveal: bool) -> Result<(), String> {
    let home = std::env::var("HOME").map_err(|_| "No home folder.")?;
    let dir = std::path::Path::new(&home).join("Downloads").join("Cookie").canonicalize().map_err(|_| "Nothing saved yet.")?;
    let real = std::path::Path::new(&path).canonicalize().map_err(|_| "That file isn't there.")?;
    if !real.starts_with(&dir) {
        return Err("Cookie only opens what it saved.".into());
    }
    if !reveal && !cookie_team::chatfiles::openable(&real) {
        return Err("Cookie doesn't open that kind of file. Show it in Finder instead.".into());
    }
    let mut c = std::process::Command::new("open");
    if reveal {
        c.arg("-R");
    }
    c.arg(&real).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// The count on the app's icon: what waits for the person (approvals, questions, worlds). 0 clears it.
#[tauri::command]
fn set_badge(count: i64, app: tauri::AppHandle) -> Result<(), String> {
    let Some(w) = app.get_webview_window("main") else { return Ok(()) };
    w.set_badge_count((count > 0).then_some(count)).map_err(|e| e.to_string())
}

/// Open a web page in the person's browser: only https (pairing with Enkeon opens its Console).
#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    if !url.starts_with("https://") || url.chars().any(|c| c.is_control() || c == ' ') {
        return Err("Cookie opens only https pages.".into());
    }
    #[cfg(target_os = "macos")]
    let opener = "open";
    #[cfg(target_os = "windows")]
    let opener = "explorer";
    #[cfg(all(unix, not(target_os = "macos")))]
    let opener = "xdg-open";
    std::process::Command::new(opener).arg(&url).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// A second window on one agent, so two conversations can sit side by side.
#[tauri::command]
async fn open_window(app: tauri::AppHandle, agent: String, title: String) -> Result<(), String> {
    if !agent.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("Not an agent id.".into());
    }
    let label = format!("agent-{agent}");
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.unminimize();
        return w.set_focus().map_err(|e| e.to_string());
    }
    let url = tauri::WebviewUrl::App(format!("index.html?agent={agent}").into());
    let builder = tauri::WebviewWindowBuilder::new(&app, label, url)
        .title(title)
        .inner_size(760.0, 720.0)
        .min_inner_size(520.0, 420.0)
        .disable_drag_drop_handler()
        .transparent(true);
    #[cfg(target_os = "macos")]
    let builder = builder
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(tauri::LogicalPosition::new(20.0, 28.0));
    builder.build().map(|_| ()).map_err(|e| e.to_string())
}

/// The Mac's own folder chooser, for Settings → Your files. None when cancelled.
#[tauri::command]
async fn pick_folder() -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let out = tauri::async_runtime::spawn_blocking(|| {
            std::process::Command::new("osascript")
                .args(["-e", "POSIX path of (choose folder with prompt \"Choose a folder your agents may see\")"])
                .output()
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Ok(None); // cancelled
        }
        let path = String::from_utf8_lossy(&out.stdout).trim().trim_end_matches('/').to_string();
        Ok((!path.is_empty()).then_some(path))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(None)
    }
}

/// Files to give an agent, chosen in macOS's own picker, of one kind or any.
#[tauri::command]
async fn pick_files(kind: Option<String>) -> Result<Vec<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let (prompt, types): (&str, &[&str]) = match kind.as_deref().unwrap_or("") {
            "images" => ("Choose photos or images", &["public.image"]),
            "documents" => ("Choose documents or PDFs", &[
                "com.adobe.pdf", "public.plain-text", "public.text", "public.rtf", "org.openxmlformats.wordprocessingml.document", "com.microsoft.word.doc",
                "com.apple.iwork.pages.sydney", "org.oasis-open.opendocument.text", "org.openxmlformats.spreadsheetml.sheet", "com.microsoft.excel.xls",
                "com.apple.iwork.numbers.sydney", "public.comma-separated-values-text", "public.json", "net.daringfireball.markdown",
            ]),
            "media" => ("Choose videos or audio", &["public.movie", "public.audio"]),
            "archives" => ("Choose ZIP files", &["public.zip-archive", "com.pkware.zip-archive"]),
            _ => ("Choose files", &[]),
        };
        let of_type = if types.is_empty() { String::new() } else { format!(" of type {{{}}}", types.iter().map(|t| format!("\"{t}\"")).collect::<Vec<_>>().join(", ")) };
        let script = format!(
            "set fs to choose file with prompt \"{prompt}\"{of_type} with multiple selections allowed\nset out to \"\"\nrepeat with f in fs\nset out to out & POSIX path of f & linefeed\nend repeat\nreturn out"
        );
        let out = tauri::async_runtime::spawn_blocking(move || std::process::Command::new("osascript").args(["-e", &script]).output())
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Ok(Vec::new()); // cancelled
        }
        Ok(String::from_utf8_lossy(&out.stdout).lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = kind;
        Ok(Vec::new())
    }
}

/// The Glass theme: the window itself turns to frosted glass (macOS vibrancy), so the
/// desktop shows through, blurred, wherever the page leaves it uncovered.
#[tauri::command]
fn set_glass(window: tauri::WebviewWindow, on: bool) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        use tauri::window::{Effect, EffectState, EffectsBuilder};
        let effects = on.then(|| EffectsBuilder::new().effect(Effect::UnderWindowBackground).state(EffectState::Active).build());
        window.set_effects(effects).map_err(|e| e.to_string())?;
        Ok(on)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, on);
        Ok(false)
    }
}

fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn main() {
    // `Cookie --mcp`: the running team over MCP for Claude Desktop and other AI tools, no window.
    if std::env::args().any(|a| a == "--mcp") {
        let dir = cookie_team::mcp_server::desktop_dir().unwrap_or_default();
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("runtime");
        if let Err(e) = rt.block_on(cookie_team::mcp_server::stdio_bridge(&dir)) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        // The Stop key, ⌃⌥⎋: every agent stops, whatever has focus.
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                        if let Some(team) = app.try_state::<std::sync::Arc<Team>>() {
                            team.stop_all();
                        }
                    }
                })
                .build(),
        )
        // Files from the team on this Mac, by their signed links (`cookiefile://localhost/f/<token>`):
        // streamed in byte ranges, like the cloud team's `/f/` links. A team elsewhere serves its own.
        .register_asynchronous_uri_scheme_protocol("cookiefile", |ctx, request, responder| {
            let team = ctx.app_handle().try_state::<Arc<Team>>().map(|t| t.inner().clone());
            std::thread::spawn(move || {
                let uri = request.uri();
                let token = uri.path().strip_prefix("/f/").unwrap_or("").to_string();
                let download = uri.query().is_some_and(|q| q.split('&').any(|p| p == "dl=1" || p == "dl"));
                let range = request.headers().get("range").and_then(|v| v.to_str().ok()).map(str::to_string);
                let (status, headers, body) = match team {
                    Some(t) => t.serve_link(&token, range.as_deref(), download).read(),
                    None => (503, vec![], b"Cookie is starting.".to_vec()),
                };
                let mut r = tauri::http::Response::builder().status(status).header("access-control-allow-origin", "*");
                for (k, v) in headers {
                    r = r.header(k, v);
                }
                responder.respond(r.body(body).unwrap_or_default());
            });
        })
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            let team = Team::open(&dir).map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
            app.manage(team.clone());
            let remote = cookie_team::remote::load(&dir);
            app.manage(Where { dir: dir.clone(), remote: remote.clone() });
            if let Some((r, token)) = remote {
                // A team that lives elsewhere: this window follows it, and (when the person allowed it)
                // this Mac is its hand. The local team is only the Mac's own tools, never started, so
                // no routine runs twice.
                let stop = tokio_util::sync::CancellationToken::new();
                let handle = app.handle().clone();
                let state = app.handle().clone();
                let (r2, t2, s2) = (r.clone(), token.clone(), stop.clone());
                tauri::async_runtime::spawn(async move {
                    cookie_team::remote::follow(r2, t2, s2, move |ev| { let _ = handle.emit("team", &ev); }, move |st| { let _ = state.emit("remote", st); }).await
                });
                if r.hand {
                    let (local, url) = (team.clone(), r.url.clone());
                    tauri::async_runtime::spawn(async move { cookie_team::hand::serve_as_hand(local, url, token, stop).await });
                }
            } else {
                // The team's background work (routines, Telegram, the server) needs the async runtime.
                let starter = team.clone();
                tauri::async_runtime::spawn(async move { starter.start() });
            }

            // Team events → the window, and notifications when it can't be seen.
            let handle = app.handle().clone();
            let mut rx = team.subscribe();
            tauri::async_runtime::spawn(async move {
                loop {
                    let ev = match rx.recv().await {
                        Ok(ev) => ev,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    };
                    let _ = handle.emit("team", &ev);
                    let visible = handle.get_webview_window("main").and_then(|w| w.is_visible().ok().zip(w.is_focused().ok())).is_some_and(|(v, f)| v && f);
                    let note = match &ev {
                        TeamEvent::Notice { title, body, .. } => Some((title.clone(), body.clone())),
                        TeamEvent::Asked { approval } => Some((format!("{} needs your yes", approval.agent_name), approval.preview.chars().take(180).collect())),
                        _ => None,
                    };
                    if let (Some((title, body)), false) = (note, visible) {
                        let _ = handle.notification().builder().title(title).body(body).show();
                    }
                }
            });

            {
                use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut};
                if let Err(e) = app.global_shortcut().register(Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Escape)) {
                    eprintln!("the Stop key (control-option-escape) couldn't be set: {e}");
                }
            }

            // The tray: Cookie keeps working with the window closed.
            let open = MenuItem::with_id(app, "open", "Open Cookie", true, None::<&str>)?;
            let stop = MenuItem::with_id(app, "stop", "Stop all agents  ⌃⌥⎋", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Cookie", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &stop, &quit])?;
            let mut tray = TrayIconBuilder::with_id("cookie").menu(&menu).tooltip("Cookie").on_menu_event(|app, e| match e.id().as_ref() {
                "open" => show_main(app),
                "stop" => {
                    if let Some(team) = app.try_state::<std::sync::Arc<Team>>() {
                        team.stop_all();
                    }
                }
                "quit" => app.exit(0),
                _ => {}
            });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // Hide the main window, don't quit: routines and approvals keep running.
            // Extra agent windows simply close.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![call, reveal, open_file, set_badge, open_window, open_url, set_glass, pick_folder, pick_files, save_file, open_saved])
        .build(tauri::generate_context!())
        .expect("Cookie could not start");
    app.run(|app, event| {
        if let RunEvent::Reopen { .. } = event {
            show_main(app);
        }
    });
}
