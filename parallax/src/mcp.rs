//! Parallax over MCP: any AI uses worlds and engines with the four verbs.
//!
//! Claude Code, Claude Desktop and Codex start `parallax mcp` (stdio);
//! ChatGPT and other remote clients use `parallax serve` (`POST /mcp`, a
//! bearer token). The tools are the worlds (open, fork, timeline, rewind,
//! diff, keep, discard), the four verbs (preview, do, undo, branch), scripts
//! and races. Saying yes at the wall is not a tool: an outside action waits
//! for the person, in Cookie or with `parallax approve`, never for a model.
//! The four verbs are announced as `experimental.parallax.verbs`.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::verbs::Step;
use crate::Parallax;

pub const PROTOCOL: &str = "2025-03-26";

fn tool(name: &str, description: &str, props: Value, required: &[&str]) -> Value {
    json!({"name": name, "description": description, "inputSchema": {"type": "object", "properties": props, "required": required}})
}

pub fn tools() -> Vec<Value> {
    let w = json!({"type": "string", "description": "the world's id"});
    let st = json!({"type": "string"});
    let step = json!({"engine": st, "action": st, "args": {"type": "object"}});
    let with = |mut base: Value, extra: Value| {
        if let (Some(a), Some(b)) = (base.as_object_mut(), extra.as_object()) {
            a.extend(b.clone());
        }
        base
    };
    vec![
        tool("parallax_actions", "Every engine and its actions, with what kind each is: read (changes nothing), local (changes the world, undoable), outside (waits for a person's yes).", json!({}), &[]),
        tool("parallax_worlds", "The worlds there are.", json!({}), &[]),
        tool("parallax_open", "Open a new world: empty, or an instant copy of a folder (`from`). Work there; `parallax_keep` writes it back.", json!({"name": st, "from": st}), &[]),
        tool("parallax_fork", "Copy a world as it is now, instantly.", json!({"world": w, "name": st}), &["world"]),
        tool("parallax_preview", "What an action would change, without changing anything.", with(json!({"world": w}), step.clone()), &["world", "engine", "action"]),
        tool("parallax_do", "Do an action in a world. Its answer says what changed and the change id to undo it. `then` names the step you expect next, so it can be done ahead.", with(json!({"world": w, "then": {"type": "object"}}), step.clone()), &["world", "engine", "action"]),
        tool("parallax_undo", "Undo a change (by the id parallax_do gave).", json!({"change": st}), &["change"]),
        tool("parallax_branch", "Fork the world and do the action in the fork; the world itself stays as it was.", with(json!({"world": w, "name": st}), step), &["world", "engine", "action"]),
        tool("parallax_script", "Run a Python script in the world that calls engines as functions (`from parallax import *`; e.g. sheet_set(path=…, cells={…})). Prints come back; the whole run is one undoable change.", json!({"world": w, "code": st}), &["world", "code"]),
        tool("parallax_race", "Race 2–8 attempts in forks; `test` (a shell command run in each fork) picks the winner, which is kept. Each attempt: {label, steps:[{engine,action,args}], script}.", json!({"world": w, "attempts": {"type": "array", "items": {"type": "object"}}, "test": st}), &["world", "attempts", "test"]),
        tool("parallax_timeline", "A world's story: every change, checkpoint, undo and rewind.", json!({"world": w}), &["world"]),
        tool("parallax_rewind", "Put a world back as a checkpoint had it (the present is kept as a checkpoint first).", json!({"world": w, "checkpoint": {"type": "integer"}}), &["world", "checkpoint"]),
        tool("parallax_diff", "What differs between two worlds, or between a world and one of its checkpoints.", json!({"world": w, "other": st, "checkpoint": {"type": "integer"}}), &["world"]),
        tool("parallax_keep", "Write a world made from a folder back to that folder (never over a file changed there since).", json!({"world": w}), &["world"]),
        tool("parallax_discard", "Throw a world away.", json!({"world": w}), &["world"]),
        tool("parallax_vaults", "Your vaults: whole Linux computers of your own, each with a hidden desktop. Awake, asleep (on disk, free) or off.", json!({}), &[]),
        tool("parallax_vault_open", "Open a vault by name: a new one boots in seconds with its own disk; an asleep one wakes exactly where it was. `network: true` when making one gives it the internet (and nothing else: not this host, not the private network); without it, it has no network. Chosen once, when it's made. A new one can be made at a size (`cpus`, `memory_gb`) the work needs.", json!({"name": st, "network": {"type": "boolean"}, "cpus": {"type": "integer", "description": "for a new vault; default 2"}, "memory_gb": {"type": "number", "description": "for a new vault; default 4"}}), &["name"]),
        tool("parallax_vault_run", "Run a shell command in a vault (its desktop is DISPLAY=:0). Returns the exit code and output.", json!({"name": st, "command": st, "timeout": {"type": "integer", "description": "seconds, default 60"}}), &["name", "command"]),
        tool("parallax_vault_read", "Read a text file in a vault, with line numbers (400 lines at a time), or list a folder. `path` is absolute, or from /root.", json!({"name": st, "path": st, "from_line": {"type": "integer", "description": "first line, default 1"}, "lines": {"type": "integer", "description": "how many, at most 400"}}), &["name", "path"]),
        tool("parallax_vault_write", "Write a whole text file in a vault, making its folders. To change part of a file, use parallax_vault_edit.", json!({"name": st, "path": st, "content": st}), &["name", "path", "content"]),
        tool("parallax_vault_edit", "Change part of a file in a vault by exact replacement: `old_text` is text now in the file (copied exactly, with enough lines around it to be found once), `new_text` replaces it. For several changes to one file give `edits`: they apply in order, all or none. `replace_all` changes every place. Nothing is written if something else changed the file meanwhile.", json!({"name": st, "path": st, "old_text": st, "new_text": st, "replace_all": {"type": "boolean"}, "edits": {"type": "array", "items": {"type": "object", "properties": {"old_text": st, "new_text": st, "replace_all": {"type": "boolean"}}, "required": ["old_text", "new_text"]}}}), &["name", "path"]),
        tool("parallax_vault_search", "Find lines in a vault's files by pattern (an extended regular expression), as path:line: text. `files` narrows by name (*.tsx). Leaves out node_modules, .git and build folders.", json!({"name": st, "pattern": st, "path": {"type": "string", "description": "folder or file, default /root"}, "files": st}), &["name", "pattern"]),
        tool("parallax_vault_files", "List the files under a folder in a vault, by name pattern (*.tsx) when given. Leaves out node_modules, .git and build folders.", json!({"name": st, "path": {"type": "string", "description": "default /root"}, "pattern": st}), &["name"]),
        tool("parallax_vault_term", "A terminal in a vault that stays open: its folder, variables and running programs are kept between calls. `command` runs something new and waits until it ends, goes quiet or `wait` passes; `input` types into what is running; `keys` presses keys ([\"C-c\"], [\"enter\"]); with none of them it shows what is new. Use it for dev servers, programs that ask questions, and work that builds on the step before. Sessions (default \"main\") are separate terminals.", json!({"name": st, "session": st, "command": st, "input": st, "keys": {"type": "array", "items": st}, "wait": {"type": "integer", "description": "seconds, default 20, at most 40"}, "reset": {"type": "boolean", "description": "end this session and start it anew"}}), &["name"]),
        tool("parallax_vault_page", "Open a page in the vault's own browser (an app on localhost there), use it as a person would, and see it: what it shows, its buttons and fields, every error (script, console, failed requests, a layout too wide), and a picture. `steps` run in order and stop at the first that fails: {do: open|click|fill|check|select|press|reload|back|wait|expect|expect_gone} with what to act on: role and name, label, placeholder, text or css; value, key, url, ms as the step needs. Sign-ins and saved data stay between calls unless `fresh`. The first use sets the browser up (a few minutes).", json!({"name": st, "url": {"type": "string", "description": "on localhost, e.g. http://localhost:3000/"}, "steps": {"type": "array", "items": {"type": "object", "properties": {"do": {"type": "string", "enum": ["open", "click", "fill", "check", "select", "press", "reload", "back", "wait", "expect", "expect_gone"]}, "role": {"type": "string", "description": "button, link, textbox, heading…"}, "name": {"type": "string", "description": "with role: its visible name"}, "label": st, "placeholder": st, "text": st, "css": st, "value": {"description": "for fill, select and check"}, "key": {"type": "string", "description": "for press, e.g. Enter"}, "url": st, "ms": {"type": "integer"}}, "required": ["do"]}}, "device": {"type": "string", "enum": ["desktop", "phone"]}, "dark": {"type": "boolean"}, "fresh": {"type": "boolean", "description": "start with no sign-ins or saved data"}}), &["name"]),
        tool("parallax_vault_launch", "Start an app on a vault's desktop and return at once: firefox (with network), libreoffice --calc / --writer, mousepad, zenity, or any command.", json!({"name": st, "app": st}), &["name", "app"]),
        tool("parallax_vault_look", "Read an app's window in a vault: its buttons, fields and text, each with a ref.", json!({"name": st, "app": st}), &["name"]),
        tool("parallax_vault_act", "Use an app in a vault: steps by ref or role and name (press, set, focus, menu, type, keys…), checked between steps; answers with what changed.", json!({"name": st, "app": st, "steps": {"type": "array", "items": {"type": "object"}}}), &["name", "steps"]),
        tool("parallax_vault_resize", "Make a vault bigger or smaller: processors, memory, and a larger disk (never smaller). It restarts at the new size; its disk and installed software stay. The answer says the most this host allows.", json!({"name": st, "cpus": {"type": "integer"}, "memory_gb": {"type": "number"}, "disk_gb": {"type": "integer"}}), &["name"]),
        tool("parallax_vault_job_start", "Start a long command in a vault and return at once (a build, a download, training, a server): it runs on for hours or days, its output goes to a log, and the vault stays awake while it runs. You are told when it ends.", json!({"name": st, "command": st, "label": {"type": "string", "description": "what it is, in a few words"}}), &["name", "command"]),
        tool("parallax_vault_job", "Check a job: running or done, its exit code, how long it has run, and the end of its log.", json!({"name": st, "job": st, "tail": {"type": "integer", "description": "log lines, default 40"}}), &["name", "job"]),
        tool("parallax_vault_job_stop", "Stop a job and everything it started.", json!({"name": st, "job": st}), &["name", "job"]),
        tool("parallax_vault_app", "An app in a vault, at a private web address: `do`: start (give `folder` and `command`, which must listen on $PORT on 127.0.0.1; keep data under $DATA_DIR), stop, link (a fresh link for the person), log, or status. It starts again by itself when its machine wakes.", json!({"name": st, "do": {"type": "string", "enum": ["start", "stop", "link", "log", "status"]}, "app": st, "folder": st, "command": st, "port": {"type": "integer"}, "live": {"type": "boolean"}}), &["name", "do"]),
        tool("parallax_vault_publish", "Put an app live for everyone at its own address, as a copy with data of its own; building on doesn't touch it. `command` starts the finished app (not a development server). `do`: publish, rollback or unpublish. The person is asked first.", json!({"name": st, "app": st, "do": {"type": "string", "enum": ["publish", "rollback", "unpublish"]}, "command": st}), &["name", "app"]),
        tool("parallax_vault_sleep", "Put a vault to sleep: it stops at once and its memory goes to disk in the background; it wakes exactly where it was.", json!({"name": st}), &["name"]),
        tool("parallax_vault_discard", "Throw a vault away for good: its disk, memory and state.", json!({"name": st}), &["name"]),
        tool("parallax_waiting", "Actions waiting at the wall for a person's yes.", json!({}), &[]),
    ]
}

fn step_of(a: &Value) -> Step {
    Step { engine: a["engine"].as_str().unwrap_or_default().into(), action: a["action"].as_str().unwrap_or_default().into(), args: a.get("args").cloned().filter(|v| v.is_object()).unwrap_or(json!({})) }
}

fn w(a: &Value) -> Result<&str, String> {
    a["world"].as_str().ok_or_else(|| "Needs `world`.".into())
}

/// Over HTTP each account sees only its own worlds; `*` (this machine's own
/// person, on stdio or with the host's own token) sees all.
fn mine(px: &Parallax, world: &str, owner: &str) -> Result<(), String> {
    if owner == "*" {
        return Ok(());
    }
    match px.worlds.get(world) {
        Ok(w) if w.owner == owner => Ok(()),
        _ => Err("No such world.".into()),
    }
}

/// One tool call, as text for the model.
pub async fn call(px: &Arc<Parallax>, name: &str, a: &Value, owner: &str) -> Result<Value, String> {
    if let Some(world) = a["world"].as_str() {
        mine(px, world, owner)?;
    }
    if let Some(other) = a["other"].as_str() {
        mine(px, other, owner)?;
    }
    if let Some(change) = a["change"].as_str() {
        mine(px, change.rsplit_once(':').map(|(w, _)| w).unwrap_or(""), owner)?;
    }
    let made_by = if owner == "*" { "local" } else { owner };
    match name {
        "parallax_actions" => Ok(json!(px.engines.actions())),
        "parallax_worlds" => Ok(json!(px.worlds.list().into_iter().filter(|w| owner == "*" || w.owner == owner).collect::<Vec<_>>())),
        "parallax_open" => {
            // A hosted account opens empty worlds (or linked ones): the host's own folders are not theirs.
            let from = a["from"].as_str().filter(|_| owner == "*").map(std::path::PathBuf::from);
            if a["from"].is_string() && owner != "*" {
                return Err("On a host, bring a folder with `parallax link`; `from` opens folders on this machine only.".into());
            }
            Ok(json!(px.worlds.create(a["name"].as_str().unwrap_or("world"), from.as_deref(), made_by)?))
        }
        "parallax_fork" => Ok(json!(px.worlds.fork(w(a)?, a["name"].as_str())?)),
        "parallax_preview" => px.preview(w(a)?, &step_of(a)).await,
        "parallax_do" => {
            let then = a.get("then").filter(|t| t.is_object()).map(step_of);
            Ok(json!(px.act(w(a)?, &step_of(a), then).await?))
        }
        "parallax_undo" => px.undo(a["change"].as_str().ok_or("Needs `change`.")?),
        "parallax_branch" => Ok(json!(px.branch(w(a)?, &step_of(a), a["name"].as_str()).await?)),
        "parallax_script" => Ok(json!({"output": px.script(w(a)?, a["code"].as_str().ok_or("Needs `code`.")?).await?})),
        "parallax_race" => {
            let attempts: Vec<crate::race::Attempt> = serde_json::from_value(a["attempts"].clone()).map_err(|e| format!("attempts: {e}"))?;
            px.race(w(a)?, attempts, a["test"].as_str().ok_or("Needs `test`.")?).await
        }
        "parallax_timeline" => Ok(json!(px.worlds.timeline(w(a)?))),
        "parallax_rewind" => Ok(json!({"present_kept_as_checkpoint": px.worlds.rewind(w(a)?, a["checkpoint"].as_u64().ok_or("Needs `checkpoint`.")?)?})),
        "parallax_diff" => {
            let mine = px.worlds.files(w(a)?)?;
            let other = match (a["other"].as_str(), a["checkpoint"].as_u64()) {
                (Some(o), _) => px.worlds.files(o)?,
                (None, Some(n)) => px.worlds.checkpoint_files(w(a)?, n)?,
                _ => return Err("Diff against `other` (a world) or a `checkpoint`.".into()),
            };
            Ok(crate::world::diff_dirs(&other, &mine))
        }
        "parallax_keep" => px.worlds.keep(w(a)?),
        "parallax_discard" => {
            px.worlds.discard(w(a)?)?;
            Ok(json!({"discarded": w(a)?}))
        }
        // Vaults: the host's own token may act for an agent (`as`); anyone else is themselves.
        v if v.starts_with("parallax_vault") => {
            let who = if owner == "*" { a["as"].as_str().filter(|s| !s.is_empty()).unwrap_or("local") } else { owner };
            let name = a["name"].as_str().unwrap_or_default();
            let home = &px.home;
            let hide: Vec<String> = a["hide"].as_array().into_iter().flatten().filter_map(|s| s.as_str()).filter(|s| s.len() >= 6).map(str::to_string).collect();
            crate::vaults::HIDE.scope(hide, async move { match v {
                "parallax_vaults" => Ok(crate::vaults::list(home, who).await),
                "parallax_vault_open" => crate::vaults::open_sized(home, who, name, a["network"].as_bool(), (a["cpus"].is_u64() || a["memory_gb"].is_number()).then(|| (a["cpus"].as_u64().unwrap_or(2), a["memory_gb"].as_f64().unwrap_or(4.0)))).await,
                "parallax_vault_resize" => crate::vaults::resize(home, who, name, a["cpus"].as_u64(), a["memory_gb"].as_f64(), a["disk_gb"].as_u64()).await,
                "parallax_vault_job_start" => crate::vaults::job_start(home, who, name, &crate::vaults::with_env(home, who, name, &a["env"], a["command"].as_str().ok_or("Needs `command`.")?).await?, a["label"].as_str()).await,
                "parallax_vault_job" => crate::vaults::job(home, who, name, a["job"].as_str().ok_or("Needs `job`.")?, a["tail"].as_u64().unwrap_or(40)).await,
                "parallax_vault_job_stop" => crate::vaults::job_stop(home, who, name, a["job"].as_str().ok_or("Needs `job`.")?).await,
                "parallax_vault_run" => crate::vaults::run(home, who, name, &crate::vaults::with_env(home, who, name, &a["env"], a["command"].as_str().ok_or("Needs `command`.")?).await?, a["timeout"].as_u64().unwrap_or(60)).await,
                "parallax_vault_read" => crate::vault_files::read(home, who, name, a["path"].as_str().ok_or("Needs `path`.")?, a["from_line"].as_u64().unwrap_or(1), a["lines"].as_u64()).await,
                "parallax_vault_write" => crate::vault_files::write(home, who, name, a["path"].as_str().ok_or("Needs `path`.")?, a["content"].as_str().ok_or("Needs `content`.")?).await,
                "parallax_vault_edit" => crate::vault_files::edit(home, who, name, a["path"].as_str().ok_or("Needs `path`.")?, &crate::vault_files::edits_of(a)?).await,
                "parallax_vault_search" => crate::vault_files::search(home, who, name, a["pattern"].as_str().ok_or("Needs `pattern`.")?, a["path"].as_str(), a["files"].as_str()).await,
                "parallax_vault_files" => crate::vault_files::files(home, who, name, a["path"].as_str(), a["pattern"].as_str()).await,
                "parallax_vault_term" => {
                    let wrapped = match a["command"].as_str() {
                        Some(c) => Some(crate::vaults::with_env(home, who, name, &a["env"], c).await?),
                        None => None,
                    };
                    let keys: Vec<String> = a["keys"].as_array().into_iter().flatten().filter_map(|k| k.as_str().map(str::to_string)).collect();
                    crate::vault_term::term(home, who, name, a["session"].as_str(), wrapped.as_deref(), a["input"].as_str(), &keys, a["wait"].as_u64(), a["reset"].as_bool().unwrap_or(false)).await
                }
                "parallax_vault_page" => crate::vault_page::page(home, who, name, a).await,
                "parallax_vault_app" => crate::vault_apps::app(home, who, name, a).await,
                "parallax_vault_publish" => crate::vault_apps::publish(home, who, name, a).await,
                "parallax_vault_launch" => crate::vaults::launch(home, who, name, a["app"].as_str().ok_or("Needs `app`.")?).await,
                "parallax_vault_look" => crate::vaults::look(home, who, name, a["app"].as_str()).await,
                "parallax_vault_act" => crate::vaults::act(home, who, name, a["app"].as_str(), &a["steps"]).await,
                "parallax_vault_sleep" => crate::vaults::sleep(home, who, name).await,
                "parallax_vault_discard" => crate::vaults::discard(home, who, name).await,
                "parallax_vaults_sleep_all" if owner == "*" => Ok(json!({"slept": crate::vaults::sleep_all(home).await})),
                "parallax_vaults_awake" if owner == "*" => Ok(json!({"awake": crate::vaults::awake_count().await})),
                _ => Err(format!("No tool `{v}`.")),
            } }).await
        }
        "parallax_waiting" => Ok(json!(px.ledger.waiting().into_iter().filter(|e| owner == "*" || px.worlds.get(&e.world).is_ok_and(|w| w.owner == owner)).collect::<Vec<_>>())),
        other => Err(format!("No tool {other}.")),
    }
}

/// One JSON-RPC message in, its answer out (`None` for a notification).
pub async fn handle(px: &Arc<Parallax>, msg: &Value, owner: &str) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg["method"].as_str().unwrap_or("");
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": PROTOCOL,
            "capabilities": {"tools": {"listChanged": false}, "experimental": {"parallax.verbs": {"version": 1, "verbs": ["preview", "do", "undo", "branch"]}}},
            "serverInfo": {"name": "parallax", "version": env!("CARGO_PKG_VERSION")},
            "instructions": "Parallax is a computer built for agents. Open a world (an instant copy of a folder, or empty), act in it through engines with parallax_do, preview before big changes, undo what went wrong, branch to try alternatives, race attempts against a test. Outside actions (sending, paying, publishing) wait for the person.",
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => {
            let name = msg.pointer("/params/name").and_then(Value::as_str).unwrap_or("");
            let args = msg.pointer("/params/arguments").cloned().unwrap_or(json!({}));
            Ok(match call(px, name, &args, owner).await {
                // A page's picture goes as a picture, so a model sees it. Cookie asks for it in the
                // words (`shot_in_text`) and shows it to its model itself.
                Ok(mut v) if v["shot"].is_string() && args["shot_in_text"] != true => {
                    let shot = v.as_object_mut().and_then(|o| o.remove("shot")).unwrap_or(Value::Null);
                    json!({"content": [
                        {"type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default()},
                        {"type": "image", "data": shot, "mimeType": "image/jpeg"}
                    ], "isError": false})
                }
                Ok(v) => json!({"content": [{"type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default()}], "isError": false}),
                Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
            })
        }
        m if m.starts_with("notifications/") => return None,
        _ => Err(json!({"code": -32601, "message": format!("No method {method}")})),
    };
    id.map(|id| match result {
        Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
        Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": e}),
    })
}

/// Serve MCP on stdin/stdout, one JSON message per line.
pub async fn stdio(px: Arc<Parallax>) -> Result<(), String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut out = tokio::io::stdout();
    while let Some(line) = lines.next_line().await.map_err(|e| e.to_string())? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(answer) = handle(&px, &msg, "*").await {
            out.write_all(format!("{answer}\n").as_bytes()).await.map_err(|e| e.to_string())?;
            out.flush().await.map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// How to add Parallax to each AI, for the person to paste.
pub fn setup(binary: &str) -> Value {
    json!({
        "claude_code": format!("claude mcp add parallax -- {binary} mcp"),
        "codex": format!("[mcp_servers.parallax]\ncommand = \"{binary}\"\nargs = [\"mcp\"]"),
        "claude_desktop": {"mcpServers": {"parallax": {"command": binary, "args": ["mcp"]}}},
        "chatgpt": "Run `parallax serve` on a host with an https address, then add a connector in ChatGPT with the URL https://<host>/mcp and the token from `parallax token`.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_ai_opens_a_world_does_previews_undoes_and_cannot_approve() {
        let d = tempfile::tempdir().unwrap();
        let px = Parallax::open(d.path()).unwrap();
        let init = handle(&px, &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}), "t").await.unwrap();
        assert_eq!(init["result"]["capabilities"]["experimental"]["parallax.verbs"]["version"], 1);
        let list = handle(&px, &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}), "t").await.unwrap();
        let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
        assert!(names.contains(&"parallax_do") && !names.iter().any(|n| n.contains("approve")), "no tool says yes for the person");
        let world = call(&px, "parallax_open", &json!({"name": "t"}), "t").await.unwrap();
        let wid = world["id"].as_str().unwrap().to_string();
        let pv = call(&px, "parallax_preview", &json!({"world": wid, "engine": "files", "action": "write", "args": {"path": "a.txt", "text": "hi"}}), "t").await.unwrap();
        assert_eq!(pv["changes"]["files"][0]["path"], "a.txt");
        assert!(!px.worlds.files(&wid).unwrap().join("a.txt").exists(), "a preview changes nothing");
        let done = call(&px, "parallax_do", &json!({"world": wid, "engine": "files", "action": "write", "args": {"path": "a.txt", "text": "hi"}}), "t").await.unwrap();
        assert!(px.worlds.files(&wid).unwrap().join("a.txt").exists());
        call(&px, "parallax_undo", &json!({"change": done["change"]}), "t").await.unwrap();
        assert!(!px.worlds.files(&wid).unwrap().join("a.txt").exists(), "undone");
        // An outside action waits at the wall.
        let click = call(&px, "parallax_do", &json!({"world": wid, "engine": "browser", "action": "click", "args": {"ref": 1, "what": "Buy"}}), "t").await.unwrap();
        assert!(click["waiting"].is_string());
        assert_eq!(px.ledger.waiting().len(), 1);
        assert!(handle(&px, &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}), "t").await.is_none());
    }
}
