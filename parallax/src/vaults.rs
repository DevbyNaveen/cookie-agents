//! Vaults an agent keeps: a whole Linux computer of its own, with a desktop.
//!
//! - **Its own machine.** Each vault is a Firecracker microVM booted from the
//!   host's vault image (`<images>/vmlinux`, `<images>/rootfs.ext4`): its own
//!   kernel, its own disk (a copy of the image, made once), no network, and a
//!   hidden desktop (Xvfb, the accessibility bus) its apps draw on.
//! - **Hands inside.** `look` and `act` run Cookie Hands in the vault
//!   (`hands look`, `hands act`): the same outline with refs, the same steps.
//! - **Asleep is files.** `sleep` pauses it at once and writes its memory and
//!   state to disk in the background; the next use waits for that, then
//!   restores it exactly where it was, in well under a second.
//! - **The internet, only when asked.** A vault made with `network` gets its
//!   own tap device and a /30 of its own behind the host's NAT; the host lets
//!   it reach the internet and nothing else: not the instance's metadata
//!   (its credentials), not the private network, not other vaults, not the
//!   host. Without it, a vault has no network at all. The choice is made when
//!   the vault is made, and kept.
//! - **Each agent sees only its own** (vault names are kept per owner).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};

use crate::sizes::{Vault, VaultImage, VaultNet};

/// Running vaults, by their key (`owner/name`). Shared, so a long command in
/// one vault never holds up another.
fn running() -> &'static tokio::sync::Mutex<HashMap<String, Arc<Vault>>> {
    static R: OnceLock<tokio::sync::Mutex<HashMap<String, Arc<Vault>>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// Vaults writing themselves to disk right now.
fn sleeping() -> &'static Mutex<std::collections::HashSet<String>> {
    static S: OnceLock<Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// The /30 for vault number `n`: 172.30.0.0/16 holds 16,384 of them.
fn net_for(n: u32) -> VaultNet {
    let base = n * 4;
    let ip = |x: u32| format!("172.30.{}.{}", (base + x) >> 8, (base + x) & 0xff);
    VaultNet { tap: format!("pxt{n}"), guest_mac: format!("06:00:ac:1e:{:02x}:{:02x}", (n >> 8) & 0xff, n & 0xff), host_ip: ip(1), guest_ip: ip(2) }
}

/// The smallest vault number no vault on this host uses.
fn free_net_number(home: &Path) -> u32 {
    let mut used = std::collections::HashSet::new();
    for owner in std::fs::read_dir(home.join("vaults")).into_iter().flatten().flatten() {
        for v in std::fs::read_dir(owner.path()).into_iter().flatten().flatten() {
            if let Ok(t) = std::fs::read_to_string(v.path().join("net")) {
                if let Ok(n) = t.trim().parse::<u32>() {
                    used.insert(n);
                }
            }
        }
    }
    (0..16_384).find(|n| !used.contains(n)).unwrap_or(0)
}

/// The host side of a vault's link: its tap device, up, with the host's address.
async fn tap_up(n: &VaultNet) -> Result<(), String> {
    let sh = |c: String| async move { tokio::process::Command::new("sh").arg("-c").arg(c).output().await.map(|o| o.status.success()).unwrap_or(false) };
    // Made fresh each time, so a restored vault finds its device as it left it.
    sh(format!("ip link del {} 2>/dev/null", n.tap)).await;
    if !sh(format!("ip tuntap add dev {} mode tap && ip addr add {}/30 dev {} && ip link set {} up", n.tap, n.host_ip, n.tap, n.tap)).await {
        return Err("Couldn't set up the vault's network on the host.".into());
    }
    Ok(())
}

/// When each running vault was last used (epoch seconds), so an idle one can sleep.
fn used() -> &'static Mutex<HashMap<String, u64>> {
    static U: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    U.get_or_init(Default::default)
}

fn touch(k: &str) {
    used().lock().unwrap().insert(k.to_string(), crate::util::now());
}

/// The running vaults, as `(owner, name)`.
pub async fn awake() -> Vec<(String, String)> {
    running().lock().await.keys().filter_map(|k| k.split_once('/')).map(|(o, n)| (o.to_string(), n.to_string())).collect()
}

/// Sleep the vaults nobody has used for `idle_secs` (and that no call is
/// using now), or, with `owner`, every idle-or-not vault of that owner that
/// no call is using. A command still running keeps its vault awake.
pub async fn sleep_quiet(home: &Path, idle_secs: u64, owner: Option<&str>) -> Vec<String> {
    let now = crate::util::now();
    let quiet: Vec<String> = {
        let run = running().lock().await;
        let seen = used().lock().unwrap();
        run.iter()
            .filter(|(k, v)| {
                let idle = now.saturating_sub(seen.get(*k).copied().unwrap_or(0)) >= idle_secs;
                let mine = owner.is_some_and(|o| k.split_once('/').is_some_and(|(ko, _)| ko == owner_dir(o)));
                Arc::strong_count(v) == 1 && (idle || mine)
            })
            .map(|(k, _)| k.clone())
            .collect()
    };
    let mut slept = Vec::new();
    for k in quiet {
        if let Some((o, n)) = k.split_once('/') {
            // A vault with a job still running is working, not idle (the check itself counts as use).
            if owner.is_none() && jobs_running(home, o, n).await > 0 {
                continue;
            }
            if sleep(home, o, n).await.is_ok() {
                used().lock().unwrap().remove(&k);
                slept.push(k.clone());
            }
        }
    }
    slept
}

/// One open at a time per vault, so two calls never boot it twice.
fn opening() -> &'static Mutex<std::collections::HashSet<String>> {
    static O: OnceLock<Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    O.get_or_init(Default::default)
}

/// Where the vault image lives: `PARALLAX_VAULT_IMAGES`, else `<home>/images`.
fn images(home: &Path) -> PathBuf {
    std::env::var_os("PARALLAX_VAULT_IMAGES").map(PathBuf::from).unwrap_or_else(|| home.join("images"))
}

/// A name a person or agent can read, safe as a folder: letters, digits, - and _.
fn clean(name: &str) -> Result<String, String> {
    let n: String = name.trim().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let n = n.trim_matches('-').chars().take(40).collect::<String>();
    if n.is_empty() {
        Err("Give the vault a name, like \"spreadsheets\".".into())
    } else {
        Ok(n)
    }
}

fn owner_dir(owner: &str) -> String {
    clean(owner).unwrap_or_else(|_| "local".into())
}

fn dir_of(home: &Path, owner: &str, name: &str) -> PathBuf {
    home.join("vaults").join(owner_dir(owner)).join(name)
}

fn key(owner: &str, name: &str) -> String {
    format!("{}/{name}", owner_dir(owner))
}

/// Quote for `sh -c`: one argument, whatever it holds.
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The vaults an owner has: awake or asleep.
pub async fn list(home: &Path, owner: &str) -> Value {
    let run = running().lock().await;
    let base = home.join("vaults").join(owner_dir(owner));
    let mut out = Vec::new();
    for e in std::fs::read_dir(&base).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let awake = run.contains_key(&key(owner, &name));
        let going = sleeping().lock().unwrap().contains(&key(owner, &name));
        let asleep = e.path().join("state").exists();
        let network = e.path().join("net").exists();
        out.push(json!({"name": name, "network": network, "state": if awake { "awake" } else if going { "going to sleep" } else if asleep { "asleep" } else { "off" }}));
    }
    json!(out)
}

/// Open a vault: wake it from its snapshot, or boot it fresh (the first time, its disk is copied from the image).
pub async fn open(home: &Path, owner: &str, name: &str, network: Option<bool>) -> Result<Value, String> {
    open_sized(home, owner, name, network, None).await
}

/// How big a vault may be on this host: `PARALLAX_VAULT_MAX_CPUS` / `PARALLAX_VAULT_MAX_MEM_MIB`,
/// else every core and three quarters of the host's memory.
pub fn host_max() -> (u8, u32) {
    let env = |k: &str| std::env::var(k).ok().and_then(|v| v.trim().parse::<u64>().ok());
    let cores = std::thread::available_parallelism().map(|n| n.get() as u64).unwrap_or(2);
    let mem = std::fs::read_to_string("/proc/meminfo").ok().and_then(|t| t.lines().find(|l| l.starts_with("MemTotal:")).and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())).map(|kb| kb / 1024 * 3 / 4).unwrap_or(2048);
    (env("PARALLAX_VAULT_MAX_CPUS").unwrap_or(cores).clamp(1, 32) as u8, env("PARALLAX_VAULT_MAX_MEM_MIB").unwrap_or(mem).clamp(512, 262_144) as u32)
}

/// A size asked for (`cpus`, `memory_gb`), held to what this host allows.
pub fn size_of(want: Option<(u64, f64)>, kept: Option<(u8, u32)>) -> (u8, u32) {
    let (max_c, max_m) = host_max();
    let (c, m) = match (want, kept) {
        (Some((c, gb)), _) => (c, (gb * 1024.0) as u64),
        (None, Some((c, m))) => (c as u64, m as u64),
        (None, None) => (2, 4096),
    };
    (c.clamp(1, max_c as u64) as u8, m.clamp(512, max_m as u64) as u32)
}

fn kept_size(dir: &Path) -> Option<(u8, u32)> {
    let t = std::fs::read_to_string(dir.join("size")).ok()?;
    let mut it = t.split_whitespace();
    Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
}

/// Open a vault, at a size when one is asked for (a new vault's size, kept from then on; an
/// existing one keeps its own: `resize` changes it).
pub async fn open_sized(home: &Path, owner: &str, name: &str, network: Option<bool>, size: Option<(u64, f64)>) -> Result<Value, String> {
    let name = clean(name)?;
    {
        let dir = dir_of(home, owner, &name);
        if !dir.join("disk.ext4").exists() {
            if let Some(want) = size {
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let (c, m) = size_of(Some(want), None);
                std::fs::write(dir.join("size"), format!("{c} {m}")).map_err(|e| e.to_string())?;
            }
        }
    }
    let k = key(owner, &name);
    // Still writing itself to disk: wait for that (at most three minutes).
    for _ in 0..360 {
        if !sleeping().lock().unwrap().contains(&k) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    touch(&k);
    if running().lock().await.contains_key(&k) {
        return Ok(json!({"vault": name, "state": "awake"}));
    }
    if !opening().lock().unwrap().insert(k.clone()) {
        return Err("That vault is opening already; try again in a moment.".into());
    }
    // Its own task: a caller that goes away (a proxy's timeout) can't stop a boot halfway, and
    // the vault is never left marked as opening.
    let (home2, owner2, name2, k2) = (home.to_path_buf(), owner.to_string(), name.clone(), k.clone());
    let boot = tokio::spawn(async move {
        let r = open_inner(&home2, &owner2, &name2, &k2, network).await;
        opening().lock().unwrap().remove(&k2);
        r
    });
    match tokio::time::timeout(std::time::Duration::from_secs(open_wait_secs()), boot).await {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => Err(format!("The vault's start broke off: {e}")),
        Err(_) => Ok(json!({"vault": name, "state": "opening", "note": "Its first start copies its disk and takes a little longer. Use it again in a moment."})),
    }
}

/// How long `open` waits for a boot before answering "opening" (`PARALLAX_OPEN_WAIT_SECS`):
/// a host behind a proxy with a short timeout answers before the proxy gives up.
fn open_wait_secs() -> u64 {
    std::env::var("PARALLAX_OPEN_WAIT_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(600)
}

async fn open_inner(home: &Path, owner: &str, name: &str, k: &str, network: Option<bool>) -> Result<Value, String> {
    let imgs = images(home);
    let kernel = imgs.join("vmlinux");
    let base = imgs.join("rootfs.ext4");
    if !kernel.exists() || !base.exists() {
        return Err(format!("This host has no vault image yet ({}).", imgs.display()));
    }
    let dir = dir_of(home, owner, name);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let disk = dir.join("disk.ext4");
    let started = std::time::Instant::now();
    let fresh = !disk.exists();
    if fresh {
        let ok = tokio::process::Command::new("cp").arg("--reflink=auto").arg("--sparse=always").arg(&base).arg(&disk).status().await.map_err(|e| e.to_string())?.success();
        if !ok {
            return Err("Couldn't make the vault's disk.".into());
        }
    }
    // Its network, chosen when it was made and kept: a number for its /30, or none.
    let net_file = dir.join("net");
    if fresh && network.unwrap_or(false) {
        std::fs::write(&net_file, free_net_number(home).to_string()).map_err(|e| e.to_string())?;
    }
    let net = std::fs::read_to_string(&net_file).ok().and_then(|t| t.trim().parse::<u32>().ok()).map(net_for);
    if let Some(n) = &net {
        tap_up(n).await?;
    }
    let (vcpus, mem_mib) = size_of(None, kept_size(&dir));
    let image = VaultImage { kernel, rootfs: disk, vcpus, mem_mib };
    let (state, mem) = (dir.join("state"), dir.join("mem"));
    // A stale socket from before would stop Firecracker from binding it again.
    let rt = dir.join("run");
    let _ = std::fs::remove_dir_all(&rt);
    let snapshot = (state.exists() && mem.exists()).then_some((state.as_path(), mem.as_path()));
    let restored = snapshot.is_some();
    let v = Vault::start(name, &rt, &image, snapshot, net.as_ref()).await?;
    // Wait for the agent inside (a fresh boot takes a few seconds; a restore, none).
    let mut ready = false;
    for _ in 0..60 {
        if v.exec("true", 5).await.is_ok() {
            ready = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    if !ready {
        v.stop().await;
        return Err("The vault started but its agent never answered.".into());
    }
    running().lock().await.insert(k.to_string(), Arc::new(v));
    Ok(json!({"vault": name, "state": "awake", "cpus": vcpus, "memory_gb": (mem_mib as f64 / 102.4).round() / 10.0, "network": net.is_some(), "how": if restored { "woke from its snapshot" } else if fresh { "booted for the first time" } else { "booted" }, "ms": started.elapsed().as_millis() as u64}))
}

/// Run a shell command in a vault (its desktop is `DISPLAY=:0`). Output is cut at 16 KB.
pub async fn run(home: &Path, owner: &str, name: &str, command: &str, timeout: u64) -> Result<Value, String> {
    let name = clean(name)?;
    let k = key(owner, &name);
    if !running().lock().await.contains_key(&k) {
        open(home, owner, &name, None).await?;
    }
    let v = running().lock().await.get(&k).cloned().ok_or("The vault is still starting (its first start copies its disk); use it again in a moment.")?;
    touch(&k);
    let r = v.exec(command, timeout.clamp(1, 600)).await;
    // Used until the command ends: a long one is not idle.
    touch(&k);
    let (code, output) = r?;
    let output = if output.len() > 16_000 { format!("{}…", &output[..output.char_indices().nth(16_000).map(|(i, _)| i).unwrap_or(output.len())]) } else { output };
    Ok(json!({"code": code, "output": output}))
}

/// Start an app on the vault's desktop, detached, so the call returns at once.
pub async fn launch(home: &Path, owner: &str, name: &str, app: &str) -> Result<Value, String> {
    let cmd = format!("setsid -f sh -c {} >/dev/null 2>&1 </dev/null; sleep 1; echo started", sh_quote(app));
    run(home, owner, name, &cmd, 15).await
}

/// Cookie Hands inside the vault: `hands look` and `hands act`.
pub async fn look(home: &Path, owner: &str, name: &str, app: Option<&str>) -> Result<Value, String> {
    let app = app.map(|a| format!(" --app {}", sh_quote(a))).unwrap_or_default();
    run(home, owner, name, &format!("hands look{app}"), 30).await
}

pub async fn act(home: &Path, owner: &str, name: &str, app: Option<&str>, steps: &Value) -> Result<Value, String> {
    let app = app.map(|a| format!(" --app {}", sh_quote(a))).unwrap_or_default();
    run(home, owner, name, &format!("hands act{app} --steps {}", sh_quote(&steps.to_string())), 50).await
}

/// Change a vault's size: processors, memory, and (only ever larger) its disk. It restarts:
/// its disk and everything installed stay; what was running in memory does not.
pub async fn resize(home: &Path, owner: &str, name: &str, cpus: Option<u64>, memory_gb: Option<f64>, disk_gb: Option<u64>) -> Result<Value, String> {
    let name = clean(name)?;
    let dir = dir_of(home, owner, &name);
    let disk = dir.join("disk.ext4");
    if !disk.exists() {
        return Err("There is no such vault yet: open it first (it can be opened at a size).".into());
    }
    let k = key(owner, &name);
    if jobs_running(home, owner, &name).await > 0 {
        return Err("A job is running in that vault; resizing restarts it. Stop the job or wait for it.".into());
    }
    if let Some(v) = take(&k).await {
        v.stop().await;
    }
    let _ = std::fs::remove_file(dir.join("state"));
    let _ = std::fs::remove_file(dir.join("mem"));
    let now = kept_size(&dir).unwrap_or((2, 2048));
    let (c, m) = size_of(Some((cpus.unwrap_or(now.0 as u64), memory_gb.unwrap_or(now.1 as f64 / 1024.0))), None);
    std::fs::write(dir.join("size"), format!("{c} {m}")).map_err(|e| e.to_string())?;
    let mut grown = None;
    if let Some(gb) = disk_gb {
        let have = std::fs::metadata(&disk).map(|m| m.len()).unwrap_or(0);
        let max = std::env::var("PARALLAX_VAULT_MAX_DISK_GB").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(200);
        let want = gb.min(max) * 1024 * 1024 * 1024;
        if want > have {
            let sh = |c: String| async move { tokio::process::Command::new("sh").arg("-c").arg(c).output().await.map(|o| o.status.success()).unwrap_or(false) };
            let d = sh_quote(&disk.to_string_lossy());
            if !sh(format!("truncate -s {want} {d} && (e2fsck -fy {d} >/dev/null 2>&1; resize2fs {d} >/dev/null 2>&1)")).await {
                return Err("The disk couldn't be made larger on this host.".into());
            }
            grown = Some(gb.min(max));
        }
    }
    let (max_c, max_m) = host_max();
    Ok(json!({"vault": name, "cpus": c, "memory_gb": (m as f64 / 102.4).round() / 10.0, "disk_gb": grown, "most_here": {"cpus": max_c, "memory_gb": max_m / 1024}, "note": "It starts at this size the next time it's used; its disk and software are kept."}))
}

/* ---------- long jobs: started, left to run, checked on ---------- */

const JOBS: &str = "/var/cookie-jobs";

fn job_id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Start a command that keeps running after the call returns (hours, days): its output goes
/// to a log, its exit code is kept, and the vault stays awake while it runs.
pub async fn job_start(home: &Path, owner: &str, name: &str, command: &str, label: Option<&str>) -> Result<Value, String> {
    let id = format!("job-{}", crate::util::random_hex(4));
    let label: String = label.unwrap_or("").chars().filter(|c| !c.is_control()).take(80).collect();
    let script = format!(
        "mkdir -p {JOBS} && cd /root && printf %s {} > {JOBS}/{id}.label && date +%s > {JOBS}/{id}.start &&          setsid -f sh -c {} > {JOBS}/{id}.log 2>&1 </dev/null && sleep 0.3 && echo started",
        sh_quote(&label),
        sh_quote(&format!("echo $$ > {JOBS}/{id}.pid; ( {command} ); echo $? > {JOBS}/{id}.exit; date +%s > {JOBS}/{id}.end")),
    );
    let r = run(home, owner, name, &script, 20).await?;
    if r["code"] != 0 {
        return Err(format!("The job couldn't start: {}", r["output"].as_str().unwrap_or("")));
    }
    Ok(json!({"job": id, "vault": clean(name)?, "state": "running", "note": "It keeps running on its own. Check it with parallax_vault_job; you are told when it ends."}))
}

/// One job: running or done, its exit code, how long, and the end of its log.
pub async fn job(home: &Path, owner: &str, name: &str, id: &str, tail: u64) -> Result<Value, String> {
    if !job_id_ok(id) {
        return Err("Not a job id.".into());
    }
    let n = tail.clamp(1, 400);
    let script = format!(
        "cd {JOBS} 2>/dev/null || {{ echo NOJOB; exit 0; }}; [ -f {id}.start ] || {{ echo NOJOB; exit 0; }}; \
         if [ -f {id}.exit ]; then echo STATE done $(cat {id}.exit) $(cat {id}.start) $(cat {id}.end 2>/dev/null || date +%s); \
         elif kill -0 $(cat {id}.pid 2>/dev/null) 2>/dev/null; then echo STATE running - $(cat {id}.start) $(date +%s); \
         else echo STATE lost - $(cat {id}.start) $(date +%s); fi; echo LABEL $(cat {id}.label 2>/dev/null); echo LOG; tail -n {n} {id}.log 2>/dev/null"
    );
    let r = run(home, owner, name, &script, 20).await?;
    let out = r["output"].as_str().unwrap_or("");
    if out.trim_start().starts_with("NOJOB") {
        return Err("There is no such job in that vault.".into());
    }
    let mut lines = out.lines();
    let state: Vec<&str> = lines.next().unwrap_or("").split_whitespace().collect();
    let label = lines.next().unwrap_or("").strip_prefix("LABEL ").unwrap_or("").to_string();
    let log: String = lines.skip(1).collect::<Vec<_>>().join("\n");
    let num = |i: usize| state.get(i).and_then(|v| v.parse::<u64>().ok());
    Ok(json!({
        "job": id,
        "state": match state.get(1).copied() { Some("done") => "done", Some("running") => "running", _ => "stopped" },
        "exit_code": state.get(2).and_then(|v| v.parse::<i64>().ok()),
        "seconds": num(4).zip(num(3)).map(|(e, s)| e.saturating_sub(s)),
        "label": label,
        "log_tail": log,
    }))
}

/// Stop a job (it and everything it started).
pub async fn job_stop(home: &Path, owner: &str, name: &str, id: &str) -> Result<Value, String> {
    if !job_id_ok(id) {
        return Err("Not a job id.".into());
    }
    let script = format!("p=$(cat {JOBS}/{id}.pid 2>/dev/null) && kill -TERM -- -$p 2>/dev/null; sleep 1; kill -KILL -- -$p 2>/dev/null; [ -f {JOBS}/{id}.exit ] || echo 143 > {JOBS}/{id}.exit; date +%s > {JOBS}/{id}.end; echo stopped");
    run(home, owner, name, &script, 20).await?;
    Ok(json!({"job": id, "state": "stopped"}))
}

/// How many jobs are running in a vault now (0 when it isn't awake: nothing runs asleep).
pub async fn jobs_running(home: &Path, owner: &str, name: &str) -> usize {
    let Ok(name) = clean(name) else { return 0 };
    if !running().lock().await.contains_key(&key(owner, &name)) {
        return 0;
    }
    let script = format!("n=0; for p in {JOBS}/*.pid; do [ -f $p ] || continue; [ -f ${{p%.pid}}.exit ] && continue; kill -0 $(cat $p) 2>/dev/null && n=$((n+1)); done; echo $n");
    match run(home, owner, &name, &script, 10).await {
        Ok(r) => r["output"].as_str().and_then(|o| o.trim().parse().ok()).unwrap_or(0),
        Err(_) => 0,
    }
}

/// Take a vault out of the running set and wait until no call is using it.
async fn take(k: &str) -> Option<Vault> {
    let arc = running().lock().await.remove(k)?;
    let mut arc = arc;
    for _ in 0..600 {
        match Arc::try_unwrap(arc) {
            Ok(v) => return Some(v),
            Err(a) => {
                arc = a;
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }
    None
}

async fn write_to_disk(home: &Path, owner: &str, name: &str, v: Vault) -> Result<(), String> {
    let dir = dir_of(home, owner, name);
    let r = v.snapshot(&dir.join("state"), &dir.join("mem")).await;
    v.stop().await;
    r
}

/// Sleep a vault: it stops at once and writes its memory and state to disk in
/// the background. Free while asleep; the next use wakes it exactly there.
pub async fn sleep(home: &Path, owner: &str, name: &str) -> Result<Value, String> {
    let name = clean(name)?;
    let k = key(owner, &name);
    if !running().lock().await.contains_key(&k) {
        return Err("That vault isn't awake.".into());
    }
    sleeping().lock().unwrap().insert(k.clone());
    let (home, owner2, name2) = (home.to_path_buf(), owner.to_string(), name.clone());
    tokio::spawn(async move {
        if let Some(v) = take(&k).await {
            if let Err(e) = write_to_disk(&home, &owner2, &name2, v).await {
                eprintln!("parallax: vault {k} couldn't sleep: {e}");
            }
        }
        sleeping().lock().unwrap().remove(&k);
    });
    Ok(json!({"vault": name, "state": "going to sleep", "note": "It's being written to disk; using it again wakes it as soon as that's done."}))
}

/// Sleep every awake vault and wait until each is on disk (the host is going to sleep).
pub async fn sleep_all(home: &Path) -> usize {
    let keys: Vec<String> = running().lock().await.keys().cloned().collect();
    let mut n = 0;
    for k in keys {
        if let (Some((owner, name)), Some(v)) = (k.split_once('/'), take(&k).await) {
            if write_to_disk(home, owner, name, v).await.is_ok() {
                n += 1;
            }
        }
    }
    // And any still writing in the background.
    for _ in 0..360 {
        if sleeping().lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    n
}

/// Throw a vault away: its disk, memory and state.
pub async fn discard(home: &Path, owner: &str, name: &str) -> Result<Value, String> {
    let name = clean(name)?;
    if let Some(v) = take(&key(owner, &name)).await {
        v.stop().await;
    }
    let dir = dir_of(home, owner, &name);
    if let Some(n) = std::fs::read_to_string(dir.join("net")).ok().and_then(|t| t.trim().parse::<u32>().ok()) {
        let _ = tokio::process::Command::new("ip").args(["link", "del", &net_for(n).tap]).output().await;
    }
    if dir.starts_with(home.join("vaults")) && dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    Ok(json!({"vault": name, "state": "gone"}))
}

/// How many are awake: the host stays up while any is.
pub async fn awake_count() -> usize {
    running().lock().await.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe_folders_and_each_owner_has_their_own() {
        assert_eq!(clean(" My Sheets! ").unwrap(), "My-Sheets");
        assert_eq!(clean("../../etc").unwrap(), "etc", "no way out of the vaults folder");
        assert!(clean("  ").is_err());
        let home = Path::new("/h");
        assert_ne!(dir_of(home, "anna", "x"), dir_of(home, "ben", "x"));
        assert!(dir_of(home, "../x", "y").starts_with("/h/vaults"));
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn each_vault_gets_its_own_small_network() {
        let a = net_for(0);
        assert_eq!((a.host_ip.as_str(), a.guest_ip.as_str(), a.tap.as_str()), ("172.30.0.1", "172.30.0.2", "pxt0"));
        let b = net_for(64);
        assert_eq!((b.host_ip.as_str(), b.guest_ip.as_str()), ("172.30.1.1", "172.30.1.2"), "64 × 4 = 256: the next /24");
        assert!(net_for(16_383).tap.len() <= 15, "Linux device names are 15 characters at most");
        assert_ne!(net_for(1).guest_mac, net_for(2).guest_mac);
        let home = std::env::temp_dir().join(format!("px-net-{}", std::process::id()));
        std::fs::create_dir_all(home.join("vaults/a/one")).unwrap();
        std::fs::write(home.join("vaults/a/one/net"), "0").unwrap();
        assert_eq!(free_net_number(&home), 1, "a used number isn't given twice");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn without_an_image_a_vault_says_so() {
        let home = std::env::temp_dir().join(format!("px-vault-{}", std::process::id()));
        let e = open(&home, "a", "x", None).await.unwrap_err();
        assert!(e.contains("no vault image"), "{e}");
        assert_eq!(list(&home, "a").await, json!([]));
        let _ = std::fs::remove_dir_all(&home);
    }
}
