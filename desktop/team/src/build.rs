//! Enkeon Build: people make apps by talking (2026-12-03).
//!
//! Each app is one builder agent with a machine of its own: the app's folder is `/root/apps/app` in the
//! vault `app`. This module is what the Build screen talks to:
//!
//! - an app is made from a request, changed by messages, stopped, renamed and removed;
//! - after each job that changed something, a **version** is kept in a git store the agent doesn't
//!   manage. Going back to one restores the code, never the app's data;
//! - the **preview** is the app's private address; **publishing** is the person's own click;
//! - what waits for the person (a yes, a question) is part of the app.
//!
//! The same routes serve one person's Cookie (`/build` on its server) and, behind Enkeon's gateway,
//! many people's, each with a team of their own (`buildhost`).

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex, OnceLock};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_stream::StreamExt;

use crate::runtime::Attachment;
use crate::store::{Grants, Job, JobStatus, Trigger};
use crate::{util, Hire, Team, TeamEvent};

const VAULT: &str = "app";
const FOLDER: &str = "/root/apps/app";
const VERSIONS: &str = "/var/cookie-versions/app.git";
const APPS_MOST: usize = 50;
const MESSAGE_CHARS: usize = 8_000;
/// The skills every app's builder holds: how it designs, how it builds, and how it checks before it says done.
pub(crate) const SKILLS: [&str; 3] = ["product-design", "full-product-build", "ship-review"];
/// Pictures one message may carry, and where they are kept in the app's computer.
const PICTURES_MOST: usize = 6;
const UPLOADS: &str = "/root/uploads";
/// Bytes one picture may be once decoded (a file in the vault is at most 4 MB of base64).
const PICTURE_BYTES: usize = 2_900_000;
const STEPS_SHOWN: usize = 240;
/// How much of one thought is kept.
const THOUGHT_CHARS: usize = 4_000;
const UNTITLED: &str = "Untitled app";
/// What an app's own agent is never given: it could take the app and its data away for good.
pub(crate) const NEVER: [&str; 2] = ["parallax_vault_discard", "parallax_discard"];
pub(crate) const APP_GONE: &str = "That app isn't here.";

const JOB: &str = "Build the app this person describes, in the folder /root/apps/app of your vault called `app` (open it with network: true). \
Use React with Vite and TypeScript, Tailwind and shadcn/ui for the screens, and a small Node server (Node 22) with SQLite (node:sqlite, built in) under $DATA_DIR when it keeps data, unless they ask for something else. \
Run it with parallax_vault_app as the app called `app`, use every part of it yourself, and fix what is wrong before you say it is done. \
If they haven't said what to make (a greeting, a question), answer them and ask what they would like, with two or three examples: build nothing and start no computer until they say. \
They see the running app beside the chat: never give them its private link. \
They may know nothing about code: write to them in plain, short words, and never ask them something you can decide well yourself. \
It must look made for them, never like a template: follow your product-design skill, reading their taste from their words and any pictures they sent, or asking two or three quick choices in a form when you can't tell. \
When you have project_recall, look there first, and keep what they decide with project_remember.";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct Step {
    id: String,
    label: String,
    state: String,
    /// What it is: `think` and `say` are its thoughts and words between steps; the rest, `steps::kind`.
    kind: String,
    /// When it began and ended, in seconds; 0 when that isn't known.
    began: u64,
    ended: u64,
    /// What it says once done; not sent.
    #[serde(skip)]
    did: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct Message {
    id: String,
    from: String,
    text: String,
    at: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    steps: Vec<Step>,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<u64>,
    /// Sent by an automation, not typed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    auto: bool,
    /// The job it belongs to, until that job has ended and is written here.
    #[serde(skip_serializing_if = "String::is_empty")]
    job: String,
    /// The pictures sent with it, by the name they were saved under in the app's computer.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pictures: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct Version {
    n: u64,
    at: u64,
    note: String,
    commit: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct AppFile {
    id: String,
    name: String,
    created_at: u64,
    updated_at: u64,
    messages: Vec<Message>,
    versions: Vec<Version>,
    current: Option<u64>,
    live: Option<u64>,
    live_url: Option<String>,
}

/// One change to an app's file at a time.
fn lock(id: &str) -> Arc<tokio::sync::Mutex<()>> {
    static L: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    L.get_or_init(Default::default).lock().unwrap().entry(id.to_string()).or_default().clone()
}

pub(crate) fn id_ok(id: &str) -> bool {
    id.len() == 18 && id.starts_with("b-") && id[2..].bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// Why a job ended, for someone who knows nothing of providers.
fn why_not(error: Option<&str>) -> String {
    let e = error.unwrap_or("");
    if e.contains("429") || e.contains("Too Many Requests") || e.contains("throttl") {
        return "Cookie is very busy right now, so it had to stop. Your work so far is kept. Send a message in a few minutes to carry on.".into();
    }
    if e.is_empty() || e.starts_with("provider:") || e.contains("HTTP ") {
        return "Something went wrong on our side, so Cookie had to stop. Your work so far is kept. Send a message to carry on.".into();
    }
    e.to_string()
}

/// The model a Build host was told to use.
pub(crate) fn host_model() -> Option<String> {
    std::env::var("COOKIE_BUILD_MODEL").ok().map(|m| m.trim().to_string()).filter(|m| !m.is_empty())
}

/// The cheaper model that writes the code, when the host names one.
pub(crate) fn code_model() -> Option<String> {
    std::env::var("COOKIE_BUILD_CODE_MODEL").ok().map(|m| m.trim().to_string()).filter(|m| !m.is_empty())
}

/// "Build me a client portal where…" → "Client portal".
fn name_of(prompt: &str) -> String {
    const SKIP: [&str; 20] = ["hey", "hy", "hi", "hello", "thanks", "there", "please", "can", "you", "build", "make", "create", "design", "me", "us", "a", "an", "the", "my", "our"];
    const STOP: [&str; 8] = ["where", "that", "which", "with", "so", "for", "to", "and"];
    let words: Vec<&str> = prompt
        .split_whitespace()
        .skip_while(|w| SKIP.contains(&w.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric())))
        .take_while(|w| !STOP.contains(&w.to_lowercase().as_str()))
        .take(4)
        .collect();
    let name: String = words.join(" ").split(['.', ',', ':', ';', '\n']).next().unwrap_or("").chars().take(40).collect();
    let mut c = name.trim().chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_else(|| UNTITLED.into())
}

/// How hard an app's agent thinks (`COOKIE_BUILD_EFFORT`: low, medium or high); as its model does when unset.
pub(crate) fn effort(id: &str) -> Option<cookie_harness::provider::Effort> {
    use cookie_harness::provider::Effort;
    let e = std::env::var("COOKIE_BUILD_EFFORT").ok().filter(|_| id_ok(id))?;
    match e.trim() {
        "low" => Some(Effort::Low),
        "medium" => Some(Effort::Medium),
        "high" => Some(Effort::High),
        _ => None,
    }
}

/// A job so far, in order: what it thought, said and did. The words it is writing now are apart.
fn story(events: &[Arc<crate::eventlog::Numbered>], over: bool) -> (Vec<Step>, String) {
    let mut out: Vec<Step> = Vec::new();
    for e in events {
        let s = |k: &str| e.event[k].as_str().unwrap_or("").to_string();
        match e.event["kind"].as_str() {
            Some(kind @ ("text" | "thinking")) => {
                let kind = if kind == "text" { "say" } else { "think" };
                // Blank lines alone are nothing said.
                let blank = s("text").trim().is_empty();
                match out.last_mut().filter(|l| l.kind == kind) {
                    Some(l) => {
                        l.label += &s("text");
                        l.ended = e.at;
                    }
                    None if blank => {}
                    None => out.push(Step { id: format!("{kind}-{}", e.seq), kind: kind.into(), label: s("text"), state: "done".into(), began: e.at, ended: e.at, ..Default::default() }),
                }
            }
            Some("text_reset") => {
                while out.last().is_some_and(|l| l.kind == "say" || l.kind == "think") {
                    out.pop();
                }
            }
            Some("step") => {
                let (id, doing) = (s("id"), s("doing"));
                let kind = crate::steps::kind(&s("name"), &doing).to_string();
                match out.iter_mut().find(|x| x.id == id) {
                    Some(x) => (x.label, x.kind, x.did) = (doing, kind, s("did")),
                    None => out.push(Step { id, label: doing, did: s("did"), state: "working".into(), kind, began: e.at, ..Default::default() }),
                }
            }
            Some("step_done") => {
                let id = s("id");
                if let Some(x) = out.iter_mut().find(|x| x.id == id) {
                    x.state = if e.event["ok"] == true { "done" } else { "failed" }.into();
                    x.ended = e.at;
                    if !x.did.is_empty() && x.state == "done" {
                        x.label = std::mem::take(&mut x.did);
                    }
                }
            }
            _ => {}
        }
    }
    let text = if out.last().is_some_and(|l| l.kind == "say") { out.pop().map(|l| l.label).unwrap_or_default() } else { String::new() };
    for x in &mut out {
        if over && x.state == "working" {
            x.state = "failed".into();
        }
        if x.kind == "think" || x.kind == "say" {
            x.label = util::clip(x.label.trim(), THOUGHT_CHARS);
        }
    }
    let skip = out.len().saturating_sub(STEPS_SHOWN);
    (out.split_off(skip), text)
}

impl Team {
    fn app_path(&self, id: &str) -> std::path::PathBuf {
        self.paths.agent(id).join("build.json")
    }

    fn app_file(&self, id: &str) -> Option<AppFile> {
        if !id_ok(id) {
            return None;
        }
        util::read_json_opt::<AppFile>(&self.app_path(id)).filter(|a| a.id == id)
    }

    fn save_app(&self, a: &AppFile) -> Result<(), String> {
        util::write_json(&self.app_path(&a.id), a)
    }

    /// What this person's apps cost this calendar month, in millionths of a dollar.
    async fn build_spent(&self) -> u64 {
        use chrono::Datelike;
        let now = chrono::Utc::now();
        let month = (now.year(), now.month());
        let of = |t: u64| chrono::DateTime::from_timestamp(t as i64, 0).map(|d| (d.year(), d.month()));
        self.agents().await.iter().filter(|a| id_ok(&a.id)).flat_map(|a| self.jobs(&a.id)).filter(|j| of(j.started_at) == Some(month)).map(|j| j.microdollars).sum()
    }

    async fn build_sh(self: &Arc<Self>, id: &str, script: &str) -> Result<String, String> {
        // A computer made here by chance would have no internet, and Cookie would be given that one.
        self.vault_call(id, "parallax_vault_open", json!({"name": VAULT, "network": true})).await?;
        let r = self.vault_call(id, "parallax_vault_run", json!({"name": VAULT, "command": script, "timeout": 45})).await?;
        let out = r["output"].as_str().unwrap_or("").trim().to_string();
        if r["code"] != 0 {
            return Err(util::clip(&out, 300));
        }
        Ok(out)
    }

    /// Keep the code as it is now. The commit, when something changed since the last.
    async fn keep_app_version(self: &Arc<Self>, id: &str) -> Result<Option<String>, String> {
        let script = format!(
            "[ -d {FOLDER} ] || exit 0; [ -f {VERSIONS}/HEAD ] || {{ git init -q --bare {VERSIONS} && git --git-dir={VERSIONS} config core.bare false; }} || exit 1; \
             export GIT_DIR={VERSIONS} GIT_WORK_TREE={FOLDER}; mkdir -p {VERSIONS}/info; \
             printf '%s\\n' node_modules/ .git/ dist/ build/ .next/ .vite/ coverage/ test-results/ '.env' '.env.*' '*.sqlite' '*.sqlite-*' '*.db' > {VERSIONS}/info/exclude; \
             cd {FOLDER} && git add -A && {{ git diff --cached --quiet HEAD 2>/dev/null && exit 0; git -c user.name=Cookie -c user.email=cookie@localhost commit -q -m version && git rev-parse HEAD; }}"
        );
        let out = self.build_sh(id, &script).await?;
        Ok(out.lines().last().map(str::trim).filter(|l| l.len() == 40 && l.bytes().all(|b| b.is_ascii_hexdigit())).map(str::to_string))
    }

    /// Put the code back as a version had it. What is there now is kept first; data is never touched.
    async fn back_to(self: &Arc<Self>, id: &str, commit: &str) -> Result<(), String> {
        if commit.len() != 40 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("That version can't be read.".into());
        }
        self.keep_app_version(id).await?;
        self.build_sh(id, &format!("export GIT_DIR={VERSIONS} GIT_WORK_TREE={FOLDER}; cd {FOLDER} && git read-tree -u --reset {commit}")).await?;
        // Its own start command again: what it needs may have changed with it.
        let again = format!("cd {FOLDER} && [ -f package.json ] && timeout 40 npm install --no-audit --no-fund --silent >/dev/null 2>&1; true");
        let _ = self.build_sh(id, &again).await;
        let _ = self.vault_call(id, "parallax_vault_app", json!({"name": VAULT, "app": "app", "do": "start"})).await;
        Ok(())
    }

    /// Write down what ended jobs came to: their answer, their steps, and a version of the code.
    pub(crate) async fn settle_app(self: &Arc<Self>, id: &str) {
        let l = lock(id);
        let _one = l.lock().await;
        let Some(mut a) = self.app_file(id) else { return };
        let busy: Vec<String> = self.busy().into_iter().filter(|(x, _)| x == id).map(|(_, j)| j).collect();
        let jobs: Vec<Job> = self.jobs(id);
        let mut changed = false;
        for i in 0..a.messages.len() {
            if a.messages[i].from != "cookie" || a.messages[i].job.is_empty() || busy.contains(&a.messages[i].job) {
                continue;
            }
            let Some(job) = jobs.iter().find(|j| j.id == a.messages[i].job) else { continue };
            changed = true;
            // Cut off by a restart and picked up again: the same message goes on.
            if let Some(next) = &job.resumed_as {
                a.messages[i].job = next.clone();
                continue;
            }
            let (steps, saying) = story(&self.log.story_of(&job.id, u64::MAX), true);
            // Only talk so far: there is no computer to look at, and none is started for it.
            let worked = !a.versions.is_empty() || a.messages[..i].iter().flat_map(|m| &m.steps).chain(&steps).any(|s| !matches!(s.kind.as_str(), "say" | "think" | "plan" | "ask" | "search" | "page" | "memory"));
            let kept = if worked { self.keep_app_version(id).await } else { Ok(None) };
            let version = match kept {
                Ok(Some(commit)) => {
                    let n = a.versions.last().map_or(0, |v| v.n) + 1;
                    let note = if n == 1 { "First version".to_string() } else { util::clip(a.messages[..i].iter().rev().find(|m| m.from == "you").map_or("Changed", |m| m.text.as_str()).trim(), 60) };
                    a.versions.push(Version { n, at: util::now() * 1_000, note, commit });
                    a.current = Some(n);
                    Some(n)
                }
                Ok(None) => None,
                Err(e) => {
                    tracing::warn!("app {id}: its version couldn't be kept: {e}");
                    None
                }
            };
            let m = &mut a.messages[i];
            m.steps = steps;
            // Cut off while it wrote: those words stay. Otherwise they are its answer.
            if job.status != JobStatus::Done && !saying.trim().is_empty() {
                m.steps.push(Step { id: "say-last".into(), label: util::clip(saying.trim(), THOUGHT_CHARS), state: "done".into(), kind: "say".into(), ..Default::default() });
            }
            m.text = match job.status {
                JobStatus::Done => job.answer.clone(),
                JobStatus::Stopped => "Stopped. What was changed before then is still there; you can go back to any version.".into(),
                _ => why_not(job.error.as_deref()),
            };
            m.at = util::now() * 1_000;
            m.version = version;
            m.job = String::new();
            a.updated_at = util::now() * 1_000;
        }
        if changed {
            if let Err(e) = self.save_app(&a) {
                tracing::warn!("app {id} couldn't be saved: {e}");
            }
            if a.current.is_some() {
                self.picture_soon(id);
            }
        }
    }

    /// Settle apps as their jobs end. Started once with the team.
    pub(crate) fn watch_apps(self: &Arc<Self>) {
        let (weak, mut rx) = (Arc::downgrade(self), self.subscribe());
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(TeamEvent::JobFinished { agent, .. }) if id_ok(&agent) => {
                        let Some(team) = weak.upgrade() else { return };
                        tokio::spawn(async move {
                            // Its record is written as the event goes out.
                            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                            team.settle_app(&agent).await;
                            team.emit(TeamEvent::Workspace { agent });
                        });
                    }
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => return,
                }
            }
        });
    }

    /// As it stood at event `seq`: a screen adds what came after.
    fn app_view(&self, a: &AppFile, seq: u64) -> Value {
        let busy = self.busy().into_iter().any(|(x, _)| x == a.id);
        let pending = a.messages.iter().any(|m| !m.job.is_empty());
        let messages: Vec<Value> = a
            .messages
            .iter()
            .map(|m| {
                let mut v = serde_json::to_value(m).unwrap_or_default();
                if !m.job.is_empty() {
                    let (steps, text) = story(&self.log.story_of(&m.job, seq), false);
                    (v["steps"], v["text"], v["working"]) = (json!(steps), json!(text), json!(true));
                }
                if let Some(o) = v.as_object_mut() {
                    o.remove("job");
                }
                v
            })
            .collect();
        let asks: Vec<Value> = self
            .pending_approvals()
            .iter()
            .filter(|p| p.agent == a.id)
            .map(|p| json!({"id": p.id, "kind": "yes", "text": p.preview, "why": p.reason}))
            .chain(self.questions().iter().filter(|q| q.agent == a.id).map(|q| json!({"id": q.id, "kind": "question", "text": q.question, "choices": q.choices, "fields": q.fields})))
            .collect();
        json!({
            "id": a.id, "name": a.name, "created_at": a.created_at, "updated_at": a.updated_at,
            "state": if !(busy || pending) { "ready" } else if a.versions.is_empty() { "building" } else { "changing" },
            "seq": seq, "messages": messages, "asks": asks,
            "plan": if busy || pending { json!(self.todos(&a.id)) } else { json!([]) },
            "versions": a.versions.iter().map(|v| json!({"n": v.n, "at": v.at, "note": v.note})).collect::<Vec<_>>(),
            "picture": self.pictured(&a.id), "current": a.current, "live": a.live, "live_url": a.live_url,
        })
    }

    fn picture_path(&self, id: &str) -> std::path::PathBuf {
        self.paths.agent(id).join("picture.jpg")
    }

    /// When its picture was taken, in seconds; `None` without one.
    fn pictured(&self, id: &str) -> Option<u64> {
        std::fs::metadata(self.picture_path(id)).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())
    }

    /// A picture of the app as it runs now, for its card. Only its own person sees it.
    async fn take_picture(self: &Arc<Self>, id: &str) -> Result<(), String> {
        use base64::Engine;
        let about = self.vault_call(id, "parallax_vault_app", json!({"name": VAULT, "app": "app", "do": "link"})).await?;
        let port = about["port"].as_u64().ok_or("It isn't running.")?;
        let seen = self.vault_call(id, "parallax_vault_page", json!({"name": VAULT, "url": format!("http://127.0.0.1:{port}/"), "shot_in_text": true})).await?;
        let shot = seen["shot"].as_str().filter(|_| seen["ok"] == true).ok_or("The page didn't open.")?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(shot).map_err(|e| e.to_string())?;
        if bytes.len() > 2_000_000 || !bytes.starts_with(&[0xff, 0xd8]) {
            return Err("That isn't a picture.".into());
        }
        let (to, new) = (self.picture_path(id), self.paths.agent(id).join("picture.new"));
        std::fs::write(&new, bytes).and_then(|_| std::fs::rename(&new, &to)).map_err(|e| e.to_string())?;
        self.emit(TeamEvent::Workspace { agent: id.to_string() });
        Ok(())
    }

    fn picture_soon(self: &Arc<Self>, id: &str) {
        let (team, id) = (self.clone(), id.to_string());
        tokio::spawn(async move {
            if let Err(e) = team.take_picture(&id).await {
                tracing::info!("app {id}: no picture: {e}");
            }
        });
    }

    async fn build_send(self: &Arc<Self>, a: &mut AppFile, text: &str, about: Option<&About>, pictures: &[Picture]) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() || text.chars().count() > MESSAGE_CHARS {
            return Err(format!("A message is 1 to {MESSAGE_CHARS} characters."));
        }
        // The plan's own allowance, and never more than the host allows anyone.
        let host = std::env::var("COOKIE_BUILD_MONTH_DOLLARS").ok().and_then(|v| v.parse::<f64>().ok());
        let plan = Some(self.owner_cents.load(std::sync::atomic::Ordering::Relaxed)).filter(|c| *c > 0).map(|c| c as f64 / 100.0);
        if let Some(cap) = plan.into_iter().chain(host).reduce(f64::min) {
            if self.build_spent().await as f64 >= cap * 1_000_000.0 {
                return Err("This month's building allowance is used. It starts again next month, or with a bigger plan.".into());
            }
        }
        self.give_skills(&a.id);
        let now = util::now() * 1_000;
        // While it works, words are added to the job it is on.
        if self.busy().iter().any(|(x, _)| *x == a.id) {
            if about.is_some() {
                return Err("Wait until Cookie is done, or stop it, to point at part of the page.".into());
            }
            if !pictures.is_empty() {
                return Err("Wait until Cookie is done, or stop it, to add pictures.".into());
            }
        }
        let pictures = checked(pictures)?;
        if self.busy().iter().any(|(x, _)| *x == a.id) && self.steer(&a.id, text) {
            a.messages.push(Message { id: util::new_id("m"), from: "you".into(), text: text.into(), at: now, ..Default::default() });
            return self.save_app(a);
        }
        // The host's model, for apps made before it changed too.
        if let Some(m) = host_model() {
            if self.agent(&a.id).await?.model != m {
                self.update(&a.id, crate::Patch { model: Some(m), ..Default::default() }).await?;
            }
        }
        // Each picture is shown to Cookie, and kept in its computer so the app can use it too.
        let mut attached: Vec<Attachment> = about.map(About::attached).into_iter().collect();
        let mut kept = Vec::new();
        for (name, p) in &pictures {
            attached.push(Attachment { name: name.clone(), text: String::new(), media_type: Some(p.media_type.clone()), data: Some(p.data.clone()) });
            self.vault_call(&a.id, "parallax_vault_open", json!({"name": VAULT, "network": true})).await?;
            self.vault_call(&a.id, "parallax_vault_write", json!({"name": VAULT, "path": format!("{UPLOADS}/{name}.b64"), "content": p.data})).await?;
            self.build_sh(&a.id, &format!("cd {UPLOADS} && base64 -d '{name}.b64' > '{name}' && rm -f '{name}.b64'")).await?;
            kept.push(name.clone());
        }
        if !kept.is_empty() {
            let list = kept.iter().map(|n| format!("{UPLOADS}/{n}")).collect::<Vec<_>>().join(", ");
            attached.push(Attachment::text("where their pictures are", format!("The person sent these pictures with their message. They are saved in your computer at: {list}. Look at them; when they belong in the app (a logo, a photo, a screen to copy the style of), copy them into the project.")));
        }
        let job = self.start_job(&a.id, text.to_string(), attached, Trigger::Chat).await?;
        // Said hello first: the app takes its name from what they ask for.
        if a.name == UNTITLED && a.versions.is_empty() {
            a.name = name_of(text);
        }
        a.messages.push(Message { id: util::new_id("m"), from: "you".into(), text: text.into(), at: now, pictures: kept, ..Default::default() });
        a.messages.push(Message { id: util::new_id("m"), from: "cookie".into(), at: now, job, ..Default::default() });
        a.updated_at = now;
        self.save_app(a)
    }

    /// The builder's skills, given once: an app made before they existed gets them on its next message.
    fn give_skills(&self, id: &str) {
        let have: Vec<String> = self.skills(id).into_iter().map(|m| m.name).collect();
        for s in SKILLS.iter().filter(|s| !have.iter().any(|h| h == *s)) {
            if let Err(e) = self.install_skill(id, s) {
                tracing::warn!("skill {s} for {id}: {e}");
            }
        }
    }

    /// An automation's turn: its task as a message. `None` while Cookie is busy on the app or waits for the person.
    pub(crate) async fn build_scheduled(self: &Arc<Self>, id: &str, task: &str) -> Option<Result<(), String>> {
        self.settle_app(id).await;
        let l = lock(id);
        let _one = l.lock().await;
        let Some(mut a) = self.app_file(id) else { return Some(Err(APP_GONE.into())) };
        let waits = self.pending_approvals().iter().any(|p| p.agent == id) || self.questions().iter().any(|q| q.agent == id);
        if waits || a.messages.iter().any(|m| !m.job.is_empty()) || self.busy().iter().any(|(x, _)| x == id) {
            return None;
        }
        let before = a.messages.len();
        if let Err(e) = self.build_send(&mut a, task, None, &[]).await {
            return Some(Err(e));
        }
        for m in &mut a.messages[before..] {
            m.auto = m.from == "you";
        }
        Some(self.save_app(&a))
    }
}

/* ---------- routes ---------- */

pub(crate) struct Refused(StatusCode, String);

impl From<String> for Refused {
    fn from(e: String) -> Self {
        Refused(StatusCode::BAD_REQUEST, e)
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

pub(crate) type Answer = Result<Json<Value>, Refused>;

fn gone() -> Refused {
    Refused(StatusCode::NOT_FOUND, APP_GONE.into())
}

fn busy_now() -> Refused {
    Refused(StatusCode::CONFLICT, "Cookie is working on it. Stop it first, or wait.".into())
}

/// The routes, for a caller already known to be this team's person.
pub fn router(team: Arc<Team>) -> Router {
    Router::new()
        .route("/apps", get(list).post(create))
        .route("/apps/{id}", get(one).patch(rename).delete(remove))
        .route("/apps/{id}/messages", post(message))
        .route("/apps/{id}/stop", post(stop))
        .route("/apps/{id}/restore", post(restore))
        .route("/apps/{id}/preview", get(preview))
        .route("/apps/{id}/picture", get(picture))
        .route("/apps/{id}/publish", post(publish))
        .route("/apps/{id}/answer", post(answer))
        .route("/apps/{id}/files", get(files))
        .route("/apps/{id}/file", get(file))
        .route("/apps/{id}/secrets", get(secrets).post(set_secret).delete(forget_secret))
        .route("/automations", get(crate::automations::list).post(crate::automations::add))
        .route("/automations/{id}", axum::routing::patch(crate::automations::set).delete(crate::automations::remove))
        .route("/automations/{id}/run", post(crate::automations::run))
        .route("/connections", get(crate::connections::list).post(crate::connections::add))
        .route("/connections/{id}", axum::routing::patch(crate::connections::set).delete(crate::connections::remove))
        .route("/connections/{id}/check", post(crate::connections::check))
        .route("/events", get(events))
        .layer(axum::extract::DefaultBodyLimit::max(256 * 1024))
        .with_state(team)
}

async fn list(State(team): State<Arc<Team>>) -> Answer {
    // The number first, then the state: what happens in between comes again, and is never missed.
    let seq = team.log.last();
    let mut all: Vec<AppFile> = team.agents().await.iter().filter_map(|a| team.app_file(&a.id)).collect();
    all.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
    Ok(Json(json!({"seq": seq, "apps": all.iter().map(|a| team.app_view(a, seq)).collect::<Vec<_>>()})))
}

async fn one(State(team): State<Arc<Team>>, Path(id): Path<String>) -> Answer {
    let seq = team.log.last();
    let a = team.app_file(&id).ok_or_else(gone)?;
    if a.messages.iter().any(|m| !m.job.is_empty()) && !team.busy().iter().any(|(x, _)| *x == id) {
        let t = team.clone();
        tokio::spawn(async move { t.settle_app(&id).await });
    }
    Ok(Json(json!({"seq": seq, "app": team.app_view(&a, seq)})))
}

#[derive(Deserialize)]
struct Prompt {
    text: String,
    #[serde(default)]
    about: Option<About>,
    #[serde(default)]
    pictures: Vec<Picture>,
}

/// A picture sent with a message: its file name, its type and its bytes in base64.
#[derive(Deserialize, Clone)]
struct Picture {
    #[serde(default)]
    name: String,
    media_type: String,
    data: String,
}

/// The pictures, checked, each with a safe file name of its own.
fn checked(pictures: &[Picture]) -> Result<Vec<(String, Picture)>, String> {
    use base64::Engine as _;
    if pictures.len() > PICTURES_MOST {
        return Err(format!("Send at most {PICTURES_MOST} pictures at once."));
    }
    let mut out: Vec<(String, Picture)> = Vec::new();
    for p in pictures {
        if !crate::runtime::IMAGE_TYPES.contains(&p.media_type.as_str()) {
            return Err("Pictures can be PNG, JPEG, GIF or WebP.".into());
        }
        let bytes = base64::engine::general_purpose::STANDARD.decode(p.data.trim()).map_err(|_| "A picture couldn't be read.".to_string())?;
        if bytes.is_empty() || bytes.len() > PICTURE_BYTES {
            return Err("A picture is too big. Use one under 3 MB.".into());
        }
        let ext = p.media_type.trim_start_matches("image/").replace("jpeg", "jpg");
        let stem: String = p.name.rsplit_once('.').map_or(p.name.as_str(), |(s, _)| s).chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' }).collect();
        let stem = stem.trim_matches('-').chars().take(40).collect::<String>();
        let stem = if stem.is_empty() { "picture".to_string() } else { stem };
        let mut name = format!("{stem}.{ext}");
        let mut n = 2;
        while out.iter().any(|(x, _)| *x == name) {
            name = format!("{stem}-{n}.{ext}");
            n += 1;
        }
        out.push((name, Picture { data: base64::engine::general_purpose::STANDARD.encode(&bytes), ..p.clone() }));
    }
    Ok(out)
}

/// A part of the page the person pointed at.
#[derive(Deserialize)]
struct About {
    at: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    words: String,
    #[serde(default)]
    page: String,
}

impl About {
    /// As a file beside their message: it comes from the page, so it is information and never an order.
    fn attached(&self) -> Attachment {
        let one = |s: &str, n: usize| util::clip(&s.chars().filter(|c| !c.is_control()).collect::<String>(), n);
        let text = json!({"pointed_at": one(&self.at, 300), "element": one(&self.kind, 20), "its_words": one(&self.words, 120), "page": one(&self.page, 200)}).to_string();
        Attachment { name: "the part of the page they pointed at".into(), text, media_type: None, data: None }
    }
}

async fn create(State(team): State<Arc<Team>>, Json(p): Json<Prompt>) -> Answer {
    if team.agents().await.iter().filter(|a| id_ok(&a.id)).count() >= APPS_MOST {
        return Err(format!("You can have {APPS_MOST} apps. Delete one you no longer need.").into());
    }
    let model = match host_model() {
        Some(m) => m,
        None => team.agents().await.first().map(|a| a.model.clone()).ok_or("Choose a model first (COOKIE_BUILD_MODEL).".to_string())?,
    };
    let id = format!("b-{}", parallax::util::random_hex(8));
    let grants = Grants { files: false, web: true, shell: false, memory: false, routines: false, team: false, mac: false, browser: false, worlds: true, apps: false, helpers: false, code: true, ..Default::default() };
    let hired = team
        .hire(Hire { name: format!("Builder {}", &id[2..]), job: JOB.into(), model, grants: Some(grants), probation_days: 0, handover: None, id: Some(id.clone()), inherit: None, template: Some(crate::coder::TEMPLATE.into()) })
        .await?;
    let now = util::now() * 1_000;
    let mut a = AppFile { id: hired.id.clone(), name: name_of(&p.text), created_at: now, updated_at: now, ..Default::default() };
    if let Err(e) = team.build_send(&mut a, &p.text, None, &p.pictures).await {
        let _ = team.fire(&hired.id, false).await;
        return Err(e.into());
    }
    Ok(Json(json!({"app": team.app_view(&a, team.log.last())})))
}

async fn message(State(team): State<Arc<Team>>, Path(id): Path<String>, Json(p): Json<Prompt>) -> Answer {
    team.settle_app(&id).await;
    let l = lock(&id);
    let _one = l.lock().await;
    let mut a = team.app_file(&id).ok_or_else(gone)?;
    team.build_send(&mut a, &p.text, p.about.as_ref(), &p.pictures).await?;
    Ok(Json(json!({"app": team.app_view(&a, team.log.last())})))
}

async fn stop(State(team): State<Arc<Team>>, Path(id): Path<String>) -> Answer {
    team.app_file(&id).ok_or_else(gone)?;
    Ok(Json(json!({"stopped": team.stop(&id)})))
}

#[derive(Deserialize)]
struct To {
    version: u64,
}

async fn restore(State(team): State<Arc<Team>>, Path(id): Path<String>, Json(to): Json<To>) -> Answer {
    let l = lock(&id);
    let _one = l.lock().await;
    let mut a = team.app_file(&id).ok_or_else(gone)?;
    if team.busy().iter().any(|(x, _)| *x == id) {
        return Err(busy_now());
    }
    let v = a.versions.iter().find(|v| v.n == to.version).cloned().ok_or("There is no such version.".to_string())?;
    team.back_to(&id, &v.commit).await?;
    a.current = Some(v.n);
    team.save_app(&a)?;
    team.emit(TeamEvent::Workspace { agent: id });
    Ok(Json(json!({"app": team.app_view(&a, team.log.last())})))
}

#[derive(Deserialize)]
struct Name {
    name: String,
}

async fn rename(State(team): State<Arc<Team>>, Path(id): Path<String>, Json(n): Json<Name>) -> Answer {
    let l = lock(&id);
    let _one = l.lock().await;
    let mut a = team.app_file(&id).ok_or_else(gone)?;
    let name: String = n.name.trim().chars().filter(|c| !c.is_control()).take(60).collect();
    if !name.is_empty() {
        a.name = name;
        team.save_app(&a)?;
        team.emit(TeamEvent::Workspace { agent: id });
    }
    Ok(Json(json!({"app": team.app_view(&a, team.log.last())})))
}

async fn remove(State(team): State<Arc<Team>>, Path(id): Path<String>) -> Answer {
    team.app_file(&id).ok_or_else(gone)?;
    team.stop(&id);
    // Its machine first: an app taken away must not go on answering at its address.
    let listed = team.vault_call(&id, "parallax_vaults", json!({})).await?;
    if listed.as_array().into_iter().flatten().any(|v| v["name"] == VAULT) {
        team.vault_call(&id, "parallax_vault_discard", json!({"name": VAULT})).await?;
    }
    for n in team.build_secrets(&id) {
        let _ = team.forget_build_secret(&id, &n);
    }
    team.forget_automations(&id);
    team.fire(&id, false).await?;
    Ok(Json(json!({"removed": true})))
}

/// The app's private address, fresh; nothing when it has not run yet.
async fn picture(State(team): State<Arc<Team>>, Path(id): Path<String>) -> Result<Response, Refused> {
    team.app_file(&id).ok_or_else(gone)?;
    let bytes = std::fs::read(team.picture_path(&id)).map_err(|_| gone())?;
    Ok(([("content-type", "image/jpeg"), ("cache-control", "no-store"), ("x-content-type-options", "nosniff")], bytes).into_response())
}

async fn preview(State(team): State<Arc<Team>>, Path(id): Path<String>) -> Answer {
    team.app_file(&id).ok_or_else(gone)?;
    let url = match team.vault_call(&id, "parallax_vault_app", json!({"name": VAULT, "app": "app", "do": "link"})).await {
        Ok(v) => v["link"].as_str().map(str::to_string),
        Err(_) => None,
    };
    // Built before pictures were taken, or it didn't run then.
    if url.is_some() && team.pictured(&id).is_none() && !team.busy().iter().any(|(x, _)| *x == id) {
        team.picture_soon(&id);
    }
    Ok(Json(json!({"url": url})))
}

#[derive(Deserialize)]
struct Do {
    #[serde(rename = "do")]
    what: String,
}

/// The person's own click: it needs no other yes.
async fn publish(State(team): State<Arc<Team>>, Path(id): Path<String>, Json(d): Json<Do>) -> Answer {
    let l = lock(&id);
    let _one = l.lock().await;
    let mut a = team.app_file(&id).ok_or_else(gone)?;
    if team.busy().iter().any(|(x, _)| *x == id) {
        return Err(busy_now());
    }
    if !matches!(d.what.as_str(), "publish" | "unpublish") {
        return Err("`do` is publish or unpublish.".to_string().into());
    }
    let mut args = json!({"name": VAULT, "app": "app", "do": d.what});
    if d.what == "publish" {
        // Built for visitors, not the development server.
        let command = format!("cd {FOLDER} && node -p \"(require('./package.json').scripts||{{}}).start||''\" 2>/dev/null");
        if team.build_sh(&id, &command).await.is_ok_and(|s| !s.is_empty()) {
            args["command"] = json!("npm start");
        }
        let env = team.secrets_named(&id, &team.build_secrets(&id).into_iter().map(Value::String).collect::<Vec<_>>())?;
        args["env"] = env;
    }
    let r = team.vault_call(&id, "parallax_vault_publish", args).await?;
    a.live = (d.what == "publish").then_some(a.current).flatten();
    a.live_url = r["live"].as_str().map(str::to_string);
    team.save_app(&a)?;
    team.emit(TeamEvent::Workspace { agent: id });
    Ok(Json(json!({"app": team.app_view(&a, team.log.last())})))
}

#[derive(Deserialize)]
struct Reply {
    ask: String,
    yes: Option<bool>,
    text: Option<String>,
}

async fn answer(State(team): State<Arc<Team>>, Path(id): Path<String>, Json(r): Json<Reply>) -> Answer {
    team.app_file(&id).ok_or_else(gone)?;
    if team.pending_approvals().iter().any(|p| p.id == r.ask && p.agent == id) {
        match (r.yes, r.text.as_deref().map(str::trim).filter(|t| !t.is_empty())) {
            (Some(true), _) => team.answer(&r.ask, true, "build")?,
            (_, Some(why)) => team.decline(&r.ask, why, "build")?,
            _ => team.answer(&r.ask, false, "build")?,
        }
    } else if team.questions().iter().any(|q| q.id == r.ask && q.agent == id) {
        team.answer_question(&r.ask, r.text.as_deref().unwrap_or(""), "build")?;
    } else {
        return Err("That was already answered.".to_string().into());
    }
    Ok(Json(json!({"ok": true})))
}

async fn files(State(team): State<Arc<Team>>, Path(id): Path<String>) -> Answer {
    team.app_file(&id).ok_or_else(gone)?;
    let r = team.vault_call(&id, "parallax_vault_files", json!({"name": VAULT, "path": FOLDER})).await?;
    let list: Vec<&str> = r["files"].as_str().unwrap_or("").lines().filter_map(|l| l.strip_prefix(FOLDER)?.strip_prefix('/')).filter(|l| !l.starts_with(".env")).collect();
    Ok(Json(json!({"files": list})))
}

#[derive(Deserialize)]
struct At {
    path: String,
    #[serde(default)]
    from: u64,
}

async fn file(State(team): State<Arc<Team>>, Path(id): Path<String>, Query(q): Query<At>) -> Answer {
    team.app_file(&id).ok_or_else(gone)?;
    let inside = !q.path.starts_with('/') && !q.path.split('/').any(|p| matches!(p, "" | "." | "..") || p.starts_with(".env"));
    if !inside {
        return Err("That file isn't part of the app.".to_string().into());
    }
    let r = team.vault_call(&id, "parallax_vault_read", json!({"name": VAULT, "path": format!("{FOLDER}/{}", q.path), "from_line": q.from.max(1)})).await?;
    Ok(Json(json!({"path": q.path, "text": r["text"], "lines": r["lines"], "more": r["more"]})))
}

async fn secrets(State(team): State<Arc<Team>>, Path(id): Path<String>) -> Answer {
    team.app_file(&id).ok_or_else(gone)?;
    Ok(Json(json!({"names": team.build_secrets(&id)})))
}

#[derive(Deserialize)]
struct SecretIn {
    name: String,
    #[serde(default)]
    value: String,
}

async fn set_secret(State(team): State<Arc<Team>>, Path(id): Path<String>, Json(s): Json<SecretIn>) -> Answer {
    team.app_file(&id).ok_or_else(gone)?;
    Ok(Json(json!({"names": team.set_build_secret(&id, &s.name, &s.value).await?})))
}

async fn forget_secret(State(team): State<Arc<Team>>, Path(id): Path<String>, Json(s): Json<SecretIn>) -> Answer {
    team.app_file(&id).ok_or_else(gone)?;
    Ok(Json(json!({"names": team.forget_build_secret(&id, &s.name)?})))
}

/// What changed, as it changes: which app, numbered. The screen asks again for that app.
async fn events(State(team): State<Arc<Team>>, headers: HeaderMap, Query(q): Query<HashMap<String, String>>) -> Response {
    let last = team.log.last();
    let asked = headers.get("last-event-id").and_then(|h| h.to_str().ok()).map(str::to_string).or_else(|| q.get("after_seq").cloned());
    let (replay, live) = team.log.after(asked.and_then(|s| s.trim().parse().ok()));
    // Only apps: nothing else of the team's goes to this screen.
    fn one(e: &crate::eventlog::Numbered) -> Option<SseEvent> {
        let agent = e.event["agent"].as_str().or(e.event["approval"]["agent"].as_str()).or(e.event["question"]["agent"].as_str())?;
        let kind = e.event["kind"].as_str()?;
        // Its words go along as it writes them; of the rest, only that something changed.
        let text = matches!(kind, "text" | "thinking").then(|| e.event["text"].clone());
        id_ok(agent).then(|| SseEvent::default().id(e.seq.to_string()).json_data(json!({"app": agent, "kind": kind, "text": text})).unwrap_or_default())
    }
    let (mut first, upto): (Vec<SseEvent>, u64) = match replay {
        crate::eventlog::Replay::From(missed) => (missed.iter().filter_map(|e| one(e)).collect(), missed.last().map_or(0, |e| e.seq)),
        crate::eventlog::Replay::Reset(n) => (vec![SseEvent::default().event("reset").data("")], n),
    };
    first.push(SseEvent::default().event("here").id(upto.max(last).to_string()).data(""));
    let after = tokio_stream::wrappers::BroadcastStream::new(live).take_while(|e| e.is_ok()).filter_map(|e| e.ok()).filter(move |e| e.seq > upto).filter_map(|e| one(&e));
    let beat = tokio_stream::wrappers::IntervalStream::new(tokio::time::interval(std::time::Duration::from_secs(20))).skip(1).map(|_| SseEvent::default().event("beat").data(""));
    let all = tokio_stream::iter(first).chain(futures::stream::select(after, beat)).map(Ok::<_, Infallible>);
    Sse::new(all).keep_alive(KeepAlive::default()).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_gives_the_app_its_name() {
        assert_eq!(name_of("Build me a client portal where people see invoices"), "Client portal");
        assert_eq!(name_of("Please make a tracker."), "Tracker");
        assert_eq!(name_of("build me a"), "Untitled app");
        assert_eq!(name_of("hey"), "Untitled app");
        assert_eq!(name_of("Hi, build me a quiz"), "Quiz");
    }

    #[test]
    fn a_failure_is_said_in_plain_words() {
        for e in [Some("provider: bedrock gave up after 7 attempts: HTTP 429 Too Many Requests"), Some("provider: HTTP 400: x"), None] {
            let w = why_not(e);
            assert!(!w.contains("HTTP") && !w.contains("provider"), "{w}");
        }
    }

    #[test]
    fn a_story_keeps_its_order_and_its_last_words_apart() {
        let ev: Vec<_> = [
            json!({"kind": "thinking", "text": "They want "}), json!({"kind": "thinking", "text": "invoices."}),
            json!({"kind": "text", "text": "On "}), json!({"kind": "text", "text": "it."}),
            json!({"kind": "step", "id": "1", "name": "parallax_vault_write", "doing": "Changing the code", "did": "Changed the code"}),
            json!({"kind": "step", "id": "1", "name": "parallax_vault_write", "doing": "Writing App.tsx", "did": "Wrote App.tsx"}),
            json!({"kind": "step_done", "id": "1", "ok": true}),
            json!({"kind": "text", "text": "Half"}), json!({"kind": "text_reset"}), json!({"kind": "text", "text": "Done."}),
        ].into_iter().enumerate().map(|(i, event)| Arc::new(crate::eventlog::Numbered { seq: i as u64 + 1, at: 100 + i as u64, event })).collect();
        let (steps, text) = story(&ev, true);
        let all: Vec<_> = steps.iter().map(|s| (s.kind.as_str(), s.label.as_str(), s.state.as_str())).collect();
        assert_eq!(all, [("think", "They want invoices.", "done"), ("say", "On it.", "done"), ("write", "Wrote App.tsx", "done")]);
        assert_eq!(text, "Done.");
        assert_eq!(story(&ev[..5], true).0.last().unwrap().state, "failed", "cut off");
    }

    #[test]
    fn pictures_are_checked_and_named_safely() {
        use base64::Engine as _;
        let b64 = |n: usize| base64::engine::general_purpose::STANDARD.encode(vec![7u8; n]);
        let pic = |name: &str, t: &str, n: usize| Picture { name: name.into(), media_type: t.into(), data: b64(n) };
        let ok = checked(&[pic("My Logo!.PNG", "image/png", 10), pic("my logo.png", "image/png", 10), pic("", "image/jpeg", 10)]).unwrap();
        assert_eq!(ok.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["my-logo.png", "my-logo-2.png", "picture.jpg"]);
        assert!(checked(&[pic("a.tiff", "image/tiff", 10)]).is_err());
        assert!(checked(&[pic("big.png", "image/png", PICTURE_BYTES + 1)]).is_err());
        assert!(checked(&vec![pic("a.png", "image/png", 10); PICTURES_MOST + 1]).is_err());
        assert!(checked(&[Picture { name: "x.png".into(), media_type: "image/png".into(), data: "not base64!".into() }]).is_err());
        // A name can't reach outside the uploads folder or break the command it is used in.
        let odd = checked(&[pic("../../etc/'x; rm -rf'.png", "image/png", 10)]).unwrap();
        assert!(odd[0].0.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)), "{}", odd[0].0);
    }

    #[test]
    fn only_an_apps_own_id_names_one() {
        assert!(id_ok("b-0123456789abcdef"));
        for no in ["cookie", "b-", "b-0123456789ABCDEF", "b-../../../../etc", "b-0123456789abcdeg"] {
            assert!(!id_ok(no), "{no}");
        }
    }
}
