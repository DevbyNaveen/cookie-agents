//! Seeing an app that runs in a vault, and using it as a person would.
//!
//! A browser in the vault itself opens the page (an app on `localhost` there is
//! reachable from nowhere else), takes steps by what a person sees (a button's
//! name, a field's label), and answers with what the page shows, everything that
//! went wrong (script errors, failed requests, error answers, a layout too wide),
//! and a picture. Sign-ins and saved data stay between calls, unless `fresh`.
//!
//! The browser (Playwright's Chromium) is set up in the vault the first time,
//! as a job: it needs the vault's network and takes a few minutes.

use std::path::Path;

use serde_json::{json, Value};

use crate::util;
use crate::vault_files::store;
use crate::vaults::{job, job_start, raw, sh_quote};

const DIR: &str = "/opt/cookie-eyes";
const EYES: &str = include_str!("eyes.mjs");
const PLAYWRIGHT: &str = "1.55.0";

/// What sets the browser up. `ready` is written only when every step worked.
fn setup() -> String {
    format!(
        "set -e; export DEBIAN_FRONTEND=noninteractive; mkdir -p {DIR}; cd {DIR}; rm -f ready; \
         if ! command -v npm >/dev/null || ! node -e 'process.exit(+process.versions.node.split(\".\")[0] < 18 ? 1 : 0)'; then apt-get update -qq; apt-get install -y -qq --no-install-recommends nodejs npm ca-certificates; fi; \
         [ -f package.json ] || printf %s '{{\"private\":true,\"type\":\"module\"}}' > package.json; \
         npm install --no-audit --no-fund --silent playwright@{PLAYWRIGHT}; npx playwright install --with-deps chromium; echo {PLAYWRIGHT} > ready"
    )
}

/// Whether the browser is set up, starting the set-up when it isn't. `Some(answer)`: not yet.
async fn set_up(home: &Path, owner: &str, name: &str) -> Result<Option<Value>, String> {
    let (_, out) = raw(home, owner, name, &format!("cat {DIR}/ready 2>/dev/null; echo; cat {DIR}/job 2>/dev/null"), 20).await?;
    let mut lines = out.lines();
    if lines.next().unwrap_or("").trim() == PLAYWRIGHT {
        return Ok(None);
    }
    let running = lines.next().unwrap_or("").trim().to_string();
    if !running.is_empty() {
        match job(home, owner, name, &running, 15).await {
            Ok(v) if v["state"] == "running" => {
                return Ok(Some(json!({"setting_up": true, "job": running, "note": "The vault's browser is being set up (a few minutes, once). Go on with something else and try again."})));
            }
            Ok(v) => {
                // It ended and left no `ready`: say why once, and let the next call try again.
                let _ = raw(home, owner, name, &format!("rm -f {DIR}/job"), 10).await;
                return Err(format!(
                    "The vault's browser couldn't be set up. It needs a vault with the internet (network: true when it is made). The end of its log:\n{}",
                    util::ends(v["log_tail"].as_str().unwrap_or(""), 1_500)
                ));
            }
            Err(_) => {}
        }
    }
    let started = job_start(home, owner, name, &setup(), Some("set up the browser that checks apps")).await?;
    let id = started["job"].as_str().unwrap_or("").to_string();
    raw(home, owner, name, &format!("mkdir -p {DIR} && printf %s {} > {DIR}/job", sh_quote(&id)), 10).await?;
    Ok(Some(json!({"setting_up": true, "job": id, "note": "Setting up the vault's browser (a few minutes, once). Go on with something else and try again."})))
}

/// The eyes as this build has them: put there when missing or older.
async fn eyes_there(home: &Path, owner: &str, name: &str) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let want: String = Sha256::digest(EYES.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    let (_, have) = raw(home, owner, name, &format!("sha256sum < {DIR}/eyes.mjs 2>/dev/null | cut -c1-64"), 10).await?;
    if have.trim() != want {
        store(home, owner, name, &format!("{DIR}/eyes.mjs"), EYES.as_bytes(), None).await?;
    }
    Ok(())
}

/// An address of an app in the vault itself.
fn on_this_machine(url: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(url) else { return false };
    matches!(u.scheme(), "http" | "https") && u.host_str().is_some_and(|h| matches!(h, "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]") || h.ends_with(".localhost"))
}

/// One set-up at a time, per vault.
static SETTING_UP: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Open a page in the vault's browser, do `steps`, and say what happened. `shot` is a JPEG in base64.
pub async fn page(home: &Path, owner: &str, name: &str, a: &Value) -> Result<Value, String> {
    let url = a["url"].as_str().map(str::trim).filter(|u| !u.is_empty());
    if let Some(u) = url {
        if !on_this_machine(u) {
            return Err("This looks at apps running in the vault: give an address on localhost, like http://localhost:3000/. For other sites, use your browser tools.".into());
        }
    }
    let first_opens = a["steps"].as_array().and_then(|s| s.first()).is_some_and(|s| s["do"] == "open");
    if url.is_none() && !first_opens {
        return Err("Give the `url` to open.".into());
    }
    {
        let _one = SETTING_UP.lock().await;
        if let Some(waiting) = set_up(home, owner, name).await? {
            return Ok(waiting);
        }
    }
    eyes_there(home, owner, name).await?;
    let ask = format!("/tmp/.cookie-eyes-{}.json", util::random_hex(6));
    let request = json!({"url": url, "steps": a["steps"], "device": a["device"], "dark": a["dark"], "fresh": a["fresh"], "picture": a["picture"]});
    store(home, owner, name, &ask, request.to_string().as_bytes(), None).await?;
    let (code, out) = raw(home, owner, name, &format!("cd {DIR} && flock -w 5 {DIR}/eyes.lock timeout --kill-after=2 40 node eyes.mjs {ask} 2>/tmp/.cookie-eyes.err; c=$?; rm -f {ask}; exit $c"), 42).await?;
    let line = out.lines().rev().find(|l| l.starts_with('{')).unwrap_or("");
    match serde_json::from_str::<Value>(line) {
        Ok(v) => Ok(v),
        // Killed by the time limit, or it never started.
        Err(_) if code == 124 || code == 137 => Err("The page and its steps took longer than 42 seconds. Use fewer steps, or check that the app answers.".into()),
        Err(_) => {
            let (_, err) = raw(home, owner, name, "tail -c 1500 /tmp/.cookie-eyes.err 2>/dev/null", 10).await.unwrap_or_default();
            Err(format!("The vault's browser didn't answer (exit {code}).\n{}", util::ends(err.trim(), 1_200)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_looks_only_at_this_machine() {
        for yes in ["http://localhost:3000/", "http://127.0.0.1:8080/x", "http://[::1]:5173", "https://app.localhost/"] {
            assert!(on_this_machine(yes), "{yes}");
        }
        for no in ["https://example.com", "http://localhost.evil.com", "http://169.254.169.254/", "file:///etc/passwd", "http://localhost@evil.com/", "localhost:3000"] {
            assert!(!on_this_machine(no), "{no}");
        }
    }
}
