//! No ceiling but the plan (2026-11-29).
//!
//! An agent that lacks something gets it; it does not say "I don't have that".
//!
//! - **The plan is the only ceiling.** How big an agent's computer may be, how
//!   many long jobs run at once, how many parts work side by side, how many
//!   sites stay published: each is a field of the plan ([`Plan`]), not a number
//!   in the code. On the person's own computer the plan is `own`: whatever the
//!   hardware holds. Safety is not a limit of the plan and does not move:
//!   sending, paying, deleting and going public still wait for the person.
//! - **Its own computer, sized to the work.** A vault opens at the size the
//!   work needs and is resized when it turns out to need more
//!   (`parallax_vault_open`, `parallax_vault_resize`), within the plan.
//! - **Long jobs.** A build, a download, a training run starts with
//!   `parallax_vault_job_start` and runs for hours or days; Cookie watches it
//!   and wakes the agent with how it ended, so nothing waits on a request.
//! - **Getting a tool.** `vault_install` installs packages in the agent's
//!   vault after checking each one is real and not brand new (models invent
//!   package names, and attackers register them); anything else it installs
//!   with its own shell, as root, in its own machine.

use std::sync::Arc;
use std::time::Duration;

use cookie_harness::tool::{tool, Effect, Tool};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::store::Trigger;
use crate::{util, Team};

pub const INSTALL_TOOL: &str = "vault_install";
/// A package younger than this is refused: a name a model made up and someone registered
/// yesterday looks exactly like this.
const YOUNGEST_DAYS: i64 = 14;

/// What a plan allows. Every ceiling an agent can reach is here.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Plan {
    pub name: String,
    /// The largest computer one agent may have.
    pub vault_cpus: u64,
    pub vault_memory_gb: f64,
    pub vault_disk_gb: u64,
    /// Long jobs running at once, across the team.
    pub jobs_at_once: usize,
    /// Parts of one piece of work done side by side (`workers`), and how many at a time.
    pub parts: usize,
    pub parts_at_once: usize,
    /// Sites kept published.
    pub published_sites: usize,
}

impl Default for Plan {
    fn default() -> Self {
        Plan::named("own")
    }
}

impl Plan {
    /// The plans. `own` is the person's own computer or server: the hardware is the limit.
    pub fn named(name: &str) -> Plan {
        let p = |name: &str, c: u64, m: f64, d: u64, j: usize, parts: usize, at: usize, sites: usize| Plan { name: name.into(), vault_cpus: c, vault_memory_gb: m, vault_disk_gb: d, jobs_at_once: j, parts, parts_at_once: at, published_sites: sites };
        match name.trim().to_ascii_lowercase().as_str() {
            "free" => p("free", 2, 4.0, 8, 1, 8, 2, 1),
            "pro" | "starter" | "team" => p("pro", 4, 16.0, 40, 4, 24, 8, 10),
            "max" | "scale" | "ultra" => p("max", 16, 64.0, 200, 16, 64, 16, 100),
            _ => p("own", 64, 512.0, 2000, 64, 64, 16, 1000),
        }
    }
}

/// What `plan.json` holds for a plan Enkeon gave (`GET …/parallax/usage` → `plan`): its name and
/// the computer sizes, marked as Enkeon's. `None` when Enkeon sent no plan (an older gateway).
pub fn plan_file(plan: &Value) -> Option<Value> {
    let name = plan["name"].as_str().filter(|n| matches!(*n, "free" | "pro" | "max"))?;
    let mut out = json!({"name": name, "source": "enkeon"});
    for k in ["vault_cpus", "vault_memory_gb", "vault_disk_gb"] {
        if plan[k].is_number() {
            out[k] = plan[k].clone();
        }
    }
    Some(out)
}

/// A long job Cookie is watching for an agent.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Watched {
    pub agent: String,
    pub vault: String,
    pub job: String,
    #[serde(default)]
    pub label: String,
    pub started_at: u64,
}

impl Team {
    /// The plan in force: `plan.json` (a name, and any field set by hand), else `own`.
    pub fn plan(&self) -> Plan {
        let v: Value = util::read_json(&self.paths.root.join("plan.json"));
        let mut plan = serde_json::to_value(Plan::named(v["name"].as_str().unwrap_or("own"))).unwrap_or_default();
        if let (Some(base), Some(over)) = (plan.as_object_mut(), v.as_object()) {
            for (k, val) in over {
                if base.contains_key(k) && k != "name" {
                    base.insert(k.clone(), val.clone());
                }
            }
        }
        serde_json::from_value(plan).unwrap_or_default()
    }

    /// Set the plan by name (the gateway's tier when signed in; `own` on one's own computer).
    pub fn set_plan(&self, name: &str) -> Result<Plan, String> {
        let p = Plan::named(name);
        util::write_json(&self.paths.root.join("plan.json"), &json!({"name": p.name}))?;
        Ok(p)
    }

    /// Do this team's agents work on computers Enkeon hosts (no machine of its own for them)?
    fn on_enkeon_computers(&self) -> bool {
        parallax::sizes::vault_available().is_err() && self.computer().is_none() && self.hosted_computers().is_some()
    }

    /// The plan follows the Enkeon subscription while the team's computers are Enkeon's:
    /// its name and sizes are what Enkeon says (and Enkeon holds every call to them itself, so
    /// this file is what the agents are told, not the lock). On one's own hardware it is `own`.
    /// A plan someone set by hand (no `source`) is left as it is.
    pub async fn sync_plan(&self) -> Plan {
        let path = self.paths.root.join("plan.json");
        let now: Value = util::read_json(&path);
        let from_enkeon = now["source"] == "enkeon";
        if !self.on_enkeon_computers() {
            if from_enkeon {
                let _ = std::fs::remove_file(&path);
            }
            return self.plan();
        }
        if now.is_object() && !from_enkeon {
            return self.plan();
        }
        if let Ok(u) = self.hosted_usage().await {
            if let Some(next) = plan_file(&u["plan"]) {
                if next != now {
                    let _ = util::write_json(&path, &next);
                    tracing::info!(plan = %next["name"], "plan follows the Enkeon subscription");
                }
            }
        }
        self.plan()
    }

    /// At start and every half hour: the plan, from the subscription.
    pub fn spawn_plan_sync(self: &Arc<Self>) {
        let w = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                let Some(team) = w.upgrade() else { return };
                team.sync_plan().await;
                drop(team);
                tokio::time::sleep(Duration::from_secs(30 * 60)).await;
            }
        });
    }

    /// Buy extra computer-hours for this month with the Enkeon project's credits. The person's
    /// own act (Settings → Usage and plan): never a tool an agent has.
    pub async fn buy_hours(&self, hours: u64) -> Result<Value, String> {
        let (base, key) = self.hosted_computers().ok_or("Sign in with Enkeon first.")?;
        let resp = reqwest::Client::new().post(format!("{base}/hours")).bearer_auth(&key).json(&json!({"hours": hours})).timeout(Duration::from_secs(30)).send().await.map_err(|e| format!("Couldn't reach Enkeon: {}", e.without_url()))?;
        let status = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let said = v.pointer("/error/message").or(v.get("error")).or(v.get("message")).and_then(Value::as_str).unwrap_or("");
            return Err(if said.is_empty() { format!("Enkeon answered {status}.") } else { said.trim_start_matches("payment required: ").to_string() });
        }
        Ok(v)
    }

    /// One call to the agent's own computer, wherever it runs: on this host (KVM), on the
    /// person's cloud computer, or on a computer Enkeon hosts.
    pub async fn vault_call(self: &Arc<Self>, agent: &str, tool: &str, mut args: Value) -> Result<Value, String> {
        if parallax::sizes::vault_available().is_ok() {
            let px = self.parallax()?;
            return parallax::mcp::call(&px, tool, &args, agent).await;
        }
        if self.computer().is_some() {
            args["as"] = json!(agent);
            return self.computer_px(tool, &args).await;
        }
        if self.hosted_computers().is_some() {
            return crate::hosted::call(self, agent, tool, args).await;
        }
        Err("This agent has no computer of its own yet: sign in with Enkeon for one, or set up a cloud computer (Settings → Usage and plan).".into())
    }

    /// A vault call's size held to the plan (asked for in `open` and `resize`).
    pub(crate) fn within_plan(&self, tool: &str, args: &mut Value) {
        if !matches!(tool, "parallax_vault_open" | "parallax_vault_resize") {
            return;
        }
        let p = self.plan();
        if let Some(c) = args["cpus"].as_u64() {
            args["cpus"] = json!(c.min(p.vault_cpus));
        }
        if let Some(m) = args["memory_gb"].as_f64() {
            args["memory_gb"] = json!(m.min(p.vault_memory_gb));
        }
        if let Some(d) = args["disk_gb"].as_u64() {
            args["disk_gb"] = json!(d.min(p.vault_disk_gb));
        }
    }

    fn watched_path(&self) -> std::path::PathBuf {
        self.paths.root.join("vault-jobs.json")
    }

    pub fn watched_jobs(&self) -> Vec<Watched> {
        util::read_json(&self.watched_path())
    }

    fn edit_watched<T>(&self, f: impl FnOnce(&mut Vec<Watched>) -> T) -> Result<T, String> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _g = LOCK.lock().unwrap();
        let mut all = self.watched_jobs();
        let out = f(&mut all);
        util::write_json(&self.watched_path(), &all)?;
        Ok(out)
    }

    /// May another long job start now? (The plan's count, across the team.)
    pub(crate) fn may_start_job(&self) -> Result<(), String> {
        let p = self.plan();
        let n = self.watched_jobs().len();
        if n >= p.jobs_at_once {
            return Err(format!("{n} long jobs are already running, the most the {} plan runs at once. Wait for one to end, or stop one.", p.name));
        }
        Ok(())
    }

    /// A job an agent started: watched from now until it ends.
    pub(crate) fn watch_job(&self, agent: &str, vault: &str, result: &Value, label: &str) {
        let Some(job) = result["job"].as_str() else { return };
        let w = Watched { agent: agent.into(), vault: vault.into(), job: job.into(), label: util::clip(label, 80), started_at: util::now() };
        let _ = self.edit_watched(|all| all.push(w));
    }

    /// Look at each watched job once; an ended one wakes its agent with how it went.
    pub async fn check_jobs(self: &Arc<Self>) -> usize {
        let mut ended = 0;
        for w in self.watched_jobs() {
            let r = self.vault_call(&w.agent, "parallax_vault_job", json!({"name": w.vault, "job": w.job, "tail": 25})).await;
            let (state, text) = match &r {
                Ok(v) if v["state"] == "running" => continue,
                Ok(v) => (
                    v["state"].as_str().unwrap_or("stopped").to_string(),
                    format!(
                        "Your long job {} in vault `{}` ({}) has ended: {} after {}, exit code {}. The end of its log:\n{}\nCarry on from here: check the result, and tell the person what came of it if they are waiting on it.",
                        w.job,
                        w.vault,
                        if w.label.is_empty() { "no label" } else { &w.label },
                        v["state"].as_str().unwrap_or("stopped"),
                        v["seconds"].as_u64().map(|s| if s >= 3600 { format!("{:.1} hours", s as f64 / 3600.0) } else { format!("{} minutes", (s / 60).max(1)) }).unwrap_or_else(|| "some time".into()),
                        v["exit_code"].as_i64().map(|c| c.to_string()).unwrap_or_else(|| "unknown".into()),
                        util::clip(v["log_tail"].as_str().unwrap_or(""), 3000),
                    ),
                ),
                // The job is gone with its vault: say so once.
                Err(e) if e.contains("no such job") || e.contains("no such vault") => ("lost".into(), format!("Your long job {} in vault `{}` can no longer be found ({e}). Decide whether to start it again.", w.job, w.vault)),
                // Out of reach for now (a host asleep, a network blip): look again next time.
                Err(_) => continue,
            };
            let _ = self.edit_watched(|all| all.retain(|x| !(x.agent == w.agent && x.job == w.job)));
            ended += 1;
            tracing::info!(agent = %w.agent, job = %w.job, state = %state, "long job ended");
            // An app's agent looks at its own long jobs while it works.
            if crate::build::id_ok(&w.agent) {
                continue;
            }
            let _ = self.give_work(&w.agent, text, Trigger::Inbox).await;
        }
        ended
    }

    /// Every minute: the long jobs agents left running.
    pub fn spawn_job_watch(self: &Arc<Self>) {
        let w = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                let Some(team) = w.upgrade() else { return };
                if !team.watched_jobs().is_empty() {
                    team.check_jobs().await;
                }
            }
        });
    }
}

/* ─────────────── installing what it lacks ─────────────── */

fn http() -> &'static reqwest::Client {
    static C: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    C.get_or_init(|| reqwest::Client::builder().timeout(Duration::from_secs(20)).user_agent("cookie-installer/1").build().unwrap_or_default())
}

/// A package name as its registry allows them (so it can go into a command and a URL as it is).
pub fn name_ok(manager: &str, name: &str) -> bool {
    let n = name.trim();
    let chars_ok = |extra: &[char]| n.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(&c));
    !n.is_empty()
        && n.len() <= 120
        && !n.starts_with(['-', '.'])
        && match manager {
            "pip" => chars_ok(&['-', '_', '.']),
            "npm" => chars_ok(&['-', '_', '.', '@', '/']) && n.matches('/').count() <= 1 && (n.contains('/') == n.starts_with('@')),
            "apt" => chars_ok(&['-', '+', '.']) && n.chars().all(|c| !c.is_ascii_uppercase()),
            _ => false,
        }
}

/// When a package first appeared, from what its registry says.
pub fn first_seen(manager: &str, meta: &Value) -> Option<chrono::DateTime<chrono::Utc>> {
    let parse = |s: &str| chrono::DateTime::parse_from_rfc3339(s).map(|d| d.with_timezone(&chrono::Utc)).ok().or_else(|| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").ok().map(|d| d.and_utc()));
    match manager {
        "npm" => meta["time"]["created"].as_str().and_then(parse),
        "pip" => meta["releases"].as_object()?.values().filter_map(|files| files.as_array()).flatten().filter_map(|f| f["upload_time_iso_8601"].as_str().or(f["upload_time"].as_str()).and_then(parse)).min(),
        _ => None,
    }
}

/// Is this package real, and old enough to trust by default? `Err` says why not, for the agent.
pub fn judge(manager: &str, name: &str, status: u16, meta: &Value, now: chrono::DateTime<chrono::Utc>) -> Result<String, String> {
    if status == 404 {
        return Err(format!("There is no {manager} package called `{name}`: the name doesn't exist. Look up the real name (search the web or the project's page) before installing."));
    }
    if !(200..300).contains(&status) {
        return Err(format!("The {manager} registry answered {status} for `{name}`; try again in a moment."));
    }
    let Some(first) = first_seen(manager, meta) else {
        return Err(format!("`{name}` exists on {manager} but has no releases to install."));
    };
    let days = (now - first).num_days();
    if days < YOUNGEST_DAYS {
        return Err(format!(
            "`{name}` first appeared on {manager} {days} day{} ago. A package this new isn't installed without the person's say: ask them (ask_person), saying what it is and why you need it, or find an established package that does the same.",
            if days == 1 { "" } else { "s" }
        ));
    }
    Ok(format!("{name} (on {manager} for {})", if days > 730 { format!("{} years", days / 365) } else { format!("{days} days") }))
}

async fn check(manager: &str, name: &str) -> Result<String, String> {
    let url = match manager {
        "pip" => format!("https://pypi.org/pypi/{name}/json"),
        "npm" => format!("https://registry.npmjs.org/{}", name.replace('/', "%2F")),
        _ => return Ok(name.to_string()),
    };
    let r = http().get(url).send().await.map_err(|e| format!("The {manager} registry is out of reach: {}", e.without_url()))?;
    let status = r.status().as_u16();
    let meta: Value = r.json().await.unwrap_or(Value::Null);
    judge(manager, name, status, &meta, chrono::Utc::now())
}

/// `vault_install`: packages into the agent's own vault, each checked first.
pub(crate) fn install_tool(team: &Arc<Team>, agent: &str) -> Arc<dyn Tool> {
    let (w, a) = (Arc::downgrade(team), agent.to_string());
    Arc::new(tool(
        INSTALL_TOOL,
        "Install software in one of your vaults (your own Linux computers, where you are root) when a job needs something that isn't there: \
         system packages (apt), Python packages (pip) or Node packages (npm). Each pip and npm name is checked first: it must exist and not be \
         brand new (a made-up name is refused, with why). It runs as a long job; you get its id and the end of its log. For anything else \
         (a binary, a repo, a model), use the vault's own shell: curl, git, make.",
        json!({"type": "object", "properties": {
            "vault": {"type": "string", "description": "the vault's name (made if it doesn't exist, with the internet)"},
            "manager": {"type": "string", "enum": ["apt", "pip", "npm"]},
            "packages": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 40, "description": "exact names; a version as name==1.2 (pip) or name@1.2 (npm)"}
        }, "required": ["vault", "manager", "packages"]}),
        Effect::Write,
        move |args: Value| {
            let (w, a) = (w.clone(), a.clone());
            async move {
                let team = w.upgrade().ok_or("Cookie is closing.")?;
                let manager = args["manager"].as_str().unwrap_or("").to_string();
                let vault = args["vault"].as_str().unwrap_or("").trim().to_string();
                let wanted: Vec<String> = args["packages"].as_array().into_iter().flatten().filter_map(|p| p.as_str()).map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
                if vault.is_empty() || wanted.is_empty() {
                    return Err("Name the vault and the packages.".into());
                }
                let mut ok = Vec::new();
                let mut said = Vec::new();
                for spec in &wanted {
                    // The name without its version.
                    let name = match manager.as_str() {
                        "pip" => spec.split(['=', '<', '>', '~', '!', '[']).next().unwrap_or(spec).trim(),
                        "npm" => match spec.rfind('@') { Some(i) if i > 0 => &spec[..i], _ => spec },
                        _ => spec.as_str(),
                    };
                    let version_ok = spec[name.len()..].chars().all(|c| c.is_ascii_alphanumeric() || "=<>~!.,@-_*^[]".contains(c));
                    if !name_ok(&manager, name) || !version_ok {
                        return Err(format!("`{spec}` isn't a {manager} package name."));
                    }
                    said.push(check(&manager, name).await?);
                    ok.push(spec.clone());
                }
                let list = ok.iter().map(|p| format!("'{}'", p.replace('\'', ""))).collect::<Vec<_>>().join(" ");
                let command = match manager.as_str() {
                    "apt" => format!("export DEBIAN_FRONTEND=noninteractive; apt-get update -qq && apt-get install -y --no-install-recommends {list}"),
                    "pip" => format!("(command -v pip3 >/dev/null || (export DEBIAN_FRONTEND=noninteractive; apt-get update -qq && apt-get install -y python3-pip python3-venv)) && pip3 install --break-system-packages {list}"),
                    _ => format!("(command -v npm >/dev/null || (export DEBIAN_FRONTEND=noninteractive; apt-get update -qq && apt-get install -y nodejs npm)) && npm install -g {list}"),
                };
                // Its vault, made with the internet when it is new (an existing one keeps its own choice).
                team.vault_call(&a, "parallax_vault_open", json!({"name": vault, "network": true})).await?;
                team.may_start_job()?;
                let started = team.vault_call(&a, "parallax_vault_job_start", json!({"name": vault, "command": command, "label": format!("install {}", ok.join(" "))})).await?;
                let job = started["job"].as_str().ok_or("The install didn't start.")?.to_string();
                // Most installs end within the minute: wait for that, then hand the rest to the watcher.
                for _ in 0..8 {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    let st = team.vault_call(&a, "parallax_vault_job", json!({"name": vault, "job": job, "tail": 12})).await?;
                    if st["state"] != "running" {
                        let code = st["exit_code"].as_i64().unwrap_or(-1);
                        let tail = util::clip(st["log_tail"].as_str().unwrap_or(""), 1500);
                        return if code == 0 { Ok(format!("Installed in `{vault}`: {}.\n{tail}", said.join(", "))) } else { Err(format!("The install failed (exit {code}):\n{tail}")) };
                    }
                }
                team.watch_job(&a, &vault, &started, &format!("install {}", ok.join(" ")));
                Ok(format!("Installing in `{vault}` ({}): still running as job {job}. You'll be told when it ends; check it with parallax_vault_job.", said.join(", ")))
            }
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_is_the_only_ceiling_and_its_fields_can_be_set() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let team = rt.block_on(async { Team::open(dir.path()).unwrap() });
        assert_eq!(team.plan().name, "own");
        assert!(Plan::named("free").vault_memory_gb < Plan::named("pro").vault_memory_gb && Plan::named("pro").vault_cpus < Plan::named("max").vault_cpus);
        team.set_plan("pro").unwrap();
        let mut args = json!({"name": "v", "cpus": 64, "memory_gb": 512.0, "disk_gb": 9000});
        team.within_plan("parallax_vault_resize", &mut args);
        assert_eq!((args["cpus"].as_u64(), args["memory_gb"].as_f64(), args["disk_gb"].as_u64()), (Some(4), Some(16.0), Some(40)));
        let mut run = json!({"name": "v", "cpus": 64});
        team.within_plan("parallax_vault_run", &mut run);
        assert_eq!(run["cpus"], 64, "only sizes are held to the plan");
        // A field set by hand wins over the plan's own.
        util::write_json(&dir.path().join("plan.json"), &json!({"name": "pro", "vault_cpus": 32})).unwrap();
        assert_eq!((team.plan().vault_cpus, team.plan().vault_memory_gb), (32, 16.0));
        // The count of long jobs is the plan's.
        util::write_json(&dir.path().join("plan.json"), &json!({"name": "free"})).unwrap();
        team.watch_job("a", "v", &json!({"job": "job-1"}), "train");
        assert!(team.may_start_job().unwrap_err().contains("free plan"));
    }

    #[tokio::test]
    async fn the_plan_follows_enkeon_only_when_enkeon_says_one_and_a_hand_set_plan_stays() {
        assert_eq!(plan_file(&json!({"name": "pro", "tier": "team", "hours": 40, "vault_cpus": 4, "vault_memory_gb": 16.0, "vault_disk_gb": 40})), Some(json!({"name": "pro", "source": "enkeon", "vault_cpus": 4, "vault_memory_gb": 16.0, "vault_disk_gb": 40})));
        assert_eq!(plan_file(&Value::Null), None, "an older gateway sends no plan: nothing changes");
        assert_eq!(plan_file(&json!({"name": "own"})), None, "Enkeon never hands out `own`");
        // Not on Enkeon's computers: a plan Enkeon gave earlier is dropped, a hand-set one is kept.
        let dir = tempfile::tempdir().unwrap();
        let team = Team::open(dir.path()).unwrap();
        util::write_json(&dir.path().join("plan.json"), &json!({"name": "free", "source": "enkeon"})).unwrap();
        assert_eq!(team.sync_plan().await.name, "own");
        team.set_plan("pro").unwrap();
        assert_eq!(team.sync_plan().await.name, "pro");
        assert!(team.buy_hours(5).await.unwrap_err().contains("Sign in"));
    }

    #[test]
    fn a_made_up_or_brand_new_package_is_refused_with_why() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-29T00:00:00Z").unwrap().with_timezone(&chrono::Utc);
        assert!(judge("pip", "reqeusts-pro", 404, &Value::Null, now).unwrap_err().contains("doesn't exist"));
        let old = json!({"releases": {"1.0": [{"upload_time_iso_8601": "2019-03-01T10:00:00.000000Z"}], "2.0": [{"upload_time_iso_8601": "2026-11-20T10:00:00.000000Z"}]}});
        assert!(judge("pip", "requests", 200, &old, now).unwrap().contains("7 years"), "judged by when it first appeared, not its latest release");
        let fresh = json!({"time": {"created": "2026-11-25T08:00:00.000Z"}});
        let e = judge("npm", "left-padd", 200, &fresh, now).unwrap_err();
        assert!(e.contains("3 days ago") && e.contains("ask_person"), "{e}");
        assert!(judge("npm", "express", 200, &json!({"time": {"created": "2010-12-29T19:38:25.450Z"}}), now).is_ok());
        assert!(judge("pip", "empty", 200, &json!({"releases": {}}), now).is_err());
    }

    #[test]
    fn package_names_cannot_carry_a_command() {
        for ok in [("pip", "scikit-learn"), ("pip", "ruamel.yaml"), ("npm", "@types/node"), ("npm", "express"), ("apt", "libreoffice-impress"), ("apt", "g++")] {
            assert!(name_ok(ok.0, ok.1), "{ok:?}");
        }
        for bad in [("pip", "requests; rm -rf /"), ("pip", "$(curl x)"), ("npm", "a/b"), ("npm", "@a/b/c"), ("apt", "curl && id"), ("apt", "-o=x"), ("pip", ""), ("brew", "wget")] {
            assert!(!name_ok(bad.0, bad.1), "{bad:?}");
        }
    }
}
