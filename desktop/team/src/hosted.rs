//! Computers Enkeon hosts (2026-11-29): an agent's own Linux machine, for a
//! person signed in with Enkeon, on their plan's hours.
//!
//! A vault needs Linux with KVM. A team on such a host runs vaults itself; a
//! person with their own cloud computer runs them there. Everyone else who is
//! signed in with Enkeon gets Enkeon's: the same Parallax tools, sent to
//! `{gateway}/v1/projects/{p}/parallax/mcp` with the Mac's personal key. The
//! gateway checks the person and their plan (Free 5 hours a month, Pro 40,
//! Max 150) and signs the call through to the host, which keeps each
//! person's computers apart, puts an idle one to sleep (asleep costs
//! nothing), and stops waking new work when the month's hours are used.
//!
//! Each agent keeps its own vaults: a vault's name on the host starts with a
//! short mark of the agent's id, which only that agent's tools add and read.

#[cfg(test)]
use std::sync::Arc;
use std::time::Duration;

#[cfg(test)]
use cookie_harness::tool::Tool;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::{util, Team};

/// How long one call may take: the host is behind a CDN that waits 60 seconds for an answer.
const CALL_TIMEOUT_SECS: u64 = 70;
/// The longest one command may run there; a longer job runs in the background and is checked on.
pub(crate) const MOST_COMMAND_SECS: u64 = 50;

fn http() -> &'static reqwest::Client {
    static C: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    C.get_or_init(|| reqwest::Client::builder().timeout(Duration::from_secs(CALL_TIMEOUT_SECS)).user_agent(concat!("cookie-desktop/", env!("CARGO_PKG_VERSION"))).build().unwrap_or_default())
}

/// The mark an agent's vault names carry on the host: 8 hex of its id.
pub(crate) fn mark(agent: &str) -> String {
    Sha256::digest(agent.as_bytes()).iter().take(4).map(|b| format!("{b:02x}")).collect()
}

/// The vault's name as the host keeps it.
fn host_name(agent: &str, name: &str) -> String {
    format!("{}-{}", mark(agent), name.trim())
}

/// The host's list, cut to this agent's vaults, under the names the agent gave them.
fn own_vaults(agent: &str, listed: &Value) -> Value {
    let prefix = format!("{}-", mark(agent));
    Value::Array(
        listed
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| {
                let name = v["name"].as_str()?.strip_prefix(&prefix)?.to_string();
                let mut v = v.clone();
                v["name"] = json!(name);
                Some(v)
            })
            .collect(),
    )
}

/// A tool result's text, as JSON when it is.
fn result_value(answer: &Value) -> Result<Value, String> {
    if let Some(e) = answer.get("error") {
        return Err(e["message"].as_str().unwrap_or("The computer host refused.").to_string());
    }
    let text = answer.pointer("/result/content/0/text").and_then(Value::as_str).unwrap_or("").to_string();
    if answer.pointer("/result/isError").and_then(Value::as_bool) == Some(true) {
        return Err(text);
    }
    Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

impl Team {
    /// Where hosted computers are reached, and the key, when this Cookie is signed in with Enkeon.
    pub(crate) fn hosted_computers(&self) -> Option<(String, String)> {
        // On a host for many people: reached directly, as this team's person.
        if self.owner.get().is_some() {
            return Some((String::new(), String::new()));
        }
        let p: crate::pair::Paired = util::read_json(&self.paths.root.join("enkeon.json"));
        let key = self.paired_key()?;
        (!p.gateway.is_empty() && !p.project.is_empty()).then(|| (format!("{}/v1/projects/{}/parallax", p.gateway.trim_end_matches('/'), p.project), key))
    }

    /// One Parallax tool call on Enkeon's host.
    pub async fn hosted_px(&self, tool: &str, args: &Value) -> Result<Value, String> {
        let (base, key) = self.hosted_computers().ok_or("Sign in with Enkeon (Settings → Enkeon) for a computer Enkeon hosts.")?;
        let msg = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}});
        let resp = match self.owner.get() {
            Some(owner) => {
                let hours = self.owner_hours.load(std::sync::atomic::Ordering::Relaxed);
                crate::buildhost::signed(http(), owner, hours, "POST", "/mcp", serde_json::to_vec(&msg).map_err(|e| e.to_string())?).await?
            }
            None => http().post(format!("{base}/mcp")).bearer_auth(&key).json(&msg).send().await.map_err(|e| format!("Couldn't reach Enkeon: {}", e.without_url()))?,
        };
        let status = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        match status.as_u16() {
            200..=299 | 402 => result_value(&v),
            503 => Err("Enkeon's hosted computers aren't switched on yet.".into()),
            _ => Err(v.pointer("/error/message").or(v.get("error")).or(v.get("message")).and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("Enkeon answered {status}."))),
        }
    }

    /// This month's hours on Enkeon's computers.
    pub async fn hosted_usage(&self) -> Result<Value, String> {
        let (base, key) = self.hosted_computers().ok_or("Not signed in with Enkeon.")?;
        if let Some(owner) = self.owner.get() {
            let hours = self.owner_hours.load(std::sync::atomic::Ordering::Relaxed);
            return crate::buildhost::signed(http(), owner, hours, "GET", "/usage", Vec::new()).await?.json().await.map_err(|e| e.to_string());
        }
        let resp = http().get(format!("{base}/usage")).bearer_auth(&key).timeout(Duration::from_secs(20)).send().await.map_err(|e| format!("Couldn't reach Enkeon: {}", e.without_url()))?;
        let status = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            return Err(v.pointer("/error/message").or(v.get("error")).and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("Enkeon answered {status}.")));
        }
        Ok(v)
    }
}

/// One vault call on a computer Enkeon hosts, as this agent: its vaults carry its mark on the
/// host, added on the way in and taken off on the way out.
pub(crate) async fn call(team: &Team, agent: &str, tool: &str, mut args: Value) -> Result<Value, String> {
    if let Some(v) = args["name"].as_str().map(str::to_string) {
        args["name"] = json!(host_name(agent, &v));
    }
    if tool == "parallax_vault_run" {
        args["timeout"] = json!(args["timeout"].as_u64().unwrap_or(MOST_COMMAND_SECS).clamp(1, MOST_COMMAND_SECS));
    }
    let prefix = format!("{}-", mark(agent));
    Ok(match team.hosted_px(tool, &args).await? {
        r if tool == "parallax_vaults" => own_vaults(agent, &r),
        Value::String(s) => Value::String(s.replace(&prefix, "")),
        mut v => {
            if let Some(name) = v["vault"].as_str().and_then(|s| s.strip_prefix(&prefix)).map(str::to_string) {
                v["vault"] = json!(name);
            }
            v
        }
    })
}

/// What an agent is told about a vault on a computer Enkeon hosts.
pub(crate) const ABOUT: &str = "It runs on a computer Enkeon hosts for you: you are root in it, can install anything, and it keeps its disk between jobs. \
     It counts against the person's monthly computer-hours while awake, and sleeps by itself when idle; put it to sleep when you're done. \
     One command may run at most 50 seconds: anything longer is a job (parallax_vault_job_start), which runs on for hours and tells you when it ends.";

/// A vault tool, run on a computer Enkeon hosts, as this agent.
#[cfg(test)]
pub(crate) fn vault_tool(team: &Arc<Team>, agent: &str, spec: &Value) -> Arc<dyn Tool> {
    crate::computer::vault_tool(team, agent, spec, ABOUT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::{get, post};

    #[test]
    fn each_agent_sees_only_its_own_vaults() {
        let listed = json!([
            {"name": format!("{}-sheets", mark("anna")), "state": "asleep"},
            {"name": format!("{}-sheets", mark("ben")), "state": "awake"},
        ]);
        assert_eq!(own_vaults("anna", &listed), json!([{"name": "sheets", "state": "asleep"}]));
        assert_ne!(host_name("anna", "x"), host_name("ben", "x"));
        assert!(host_name("anna", "x").len() <= 40, "fits the host's 40-character names");
    }

    #[test]
    fn answers_and_refusals_read_as_the_agent_needs() {
        assert_eq!(result_value(&json!({"result": {"content": [{"type": "text", "text": "{\"vault\":\"v\"}"}], "isError": false}})).unwrap(), json!({"vault": "v"}));
        assert_eq!(result_value(&json!({"result": {"content": [{"type": "text", "text": "No such world."}], "isError": true}})).unwrap_err(), "No such world.");
        assert!(result_value(&json!({"error": {"code": -32000, "message": "This month's 5 computer-hours are used."}})).unwrap_err().contains("5 computer-hours"));
    }

    #[tokio::test]
    async fn a_signed_in_cookie_reaches_the_hosted_computer_with_its_key() {
        let seen = Arc::new(std::sync::Mutex::new(Vec::<(String, Value)>::new()));
        let s2 = seen.clone();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let app = axum::Router::new()
            .route(
                "/v1/projects/p1/parallax/mcp",
                post(move |h: axum::http::HeaderMap, axum::Json(b): axum::Json<Value>| {
                    let s2 = s2.clone();
                    async move {
                        s2.lock().unwrap().push((h["authorization"].to_str().unwrap().to_string(), b.clone()));
                        let name = b["params"]["arguments"]["name"].as_str().unwrap_or("").to_string();
                        axum::Json(json!({"jsonrpc": "2.0", "id": 1, "result": {"content": [{"type": "text", "text": json!({"vault": name, "state": "awake"}).to_string()}], "isError": false}}))
                    }
                }),
            )
            .route("/v1/projects/p1/parallax/usage", get(|| async { axum::Json(json!({"hours_used": 1.5, "hours_allowed": 40})) }));
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });

        let dir = tempfile::tempdir().unwrap();
        let team = Team::open(dir.path()).unwrap();
        std::fs::write(dir.path().join("enkeon.json"), json!({"gateway": base, "project": "p1"}).to_string()).unwrap();
        std::fs::write(dir.path().join("test-enkeon-key"), "tr_sk_personal").unwrap();
        let spec = parallax::mcp::tools().into_iter().find(|t| t["name"] == "parallax_vault_open").unwrap();
        let t = vault_tool(&team, "anna", &spec);
        let out = t.call(json!({"name": "sheets"})).await.unwrap();
        assert!(out.contains("\"vault\": \"sheets\""), "the agent sees its own name back: {out}");
        let (auth, body) = seen.lock().unwrap()[0].clone();
        assert_eq!(auth, "Bearer tr_sk_personal");
        assert_eq!(body["params"]["arguments"]["name"], host_name("anna", "sheets"));
        assert_eq!(team.hosted_usage().await.unwrap()["hours_allowed"], 40);
        let run = parallax::mcp::tools().into_iter().find(|t| t["name"] == "parallax_vault_run").unwrap();
        vault_tool(&team, "anna", &run).call(json!({"name": "sheets", "command": "make", "timeout": 600})).await.unwrap();
        assert_eq!(seen.lock().unwrap()[1].1["params"]["arguments"]["timeout"], MOST_COMMAND_SECS, "a command fits the CDN's 60 seconds");
    }
}
