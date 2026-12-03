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

/// A vault's jail: its own user, made for it and kept, and a folder it can't see out of.
fn jail_for(home: &Path, dir: &Path, k: &str) -> Result<Option<crate::sizes::Jail>, String> {
    let there = crate::sizes::jailer();
    if there.is_none() {
        // A host for other people says so, and then never runs one without.
        if std::env::var("PARALLAX_REQUIRE_JAILER").as_deref() == Ok("1") {
            return Err("This host runs vaults only inside Firecracker's jailer, and there is none.".into());
        }
        return Ok(None);
    }
    let file = dir.join("uid");
    let uid = match std::fs::read_to_string(&file).ok().and_then(|t| t.trim().parse::<u32>().ok()) {
        Some(u) => u,
        None => {
            static ONE: Mutex<()> = Mutex::new(());
            let _one = ONE.lock().unwrap();
            let used: std::collections::HashSet<u32> = std::fs::read_dir(home.join("vaults"))
                .into_iter()
                .flatten()
                .flatten()
                .flat_map(|o| std::fs::read_dir(o.path()).into_iter().flatten().flatten())
                .filter_map(|v| std::fs::read_to_string(v.path().join("uid")).ok()?.trim().parse().ok())
                .collect();
            let u = (200_000..260_000).find(|u| !used.contains(u)).ok_or("No user is left for another vault.")?;
            std::fs::write(&file, u.to_string()).map_err(|e| e.to_string())?;
            u
        }
    };
    use sha2::{Digest, Sha256};
    let id: String = Sha256::digest(k.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
    Ok(Some(crate::sizes::Jail { base: home.join("j"), id, uid }))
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
async fn tap_up(n: &VaultNet, uid: Option<u32>) -> Result<(), String> {
    let sh = |c: String| async move { tokio::process::Command::new("sh").arg("-c").arg(c).output().await.map(|o| o.status.success()).unwrap_or(false) };
    // Made fresh each time, so a restored vault finds its device as it left it.
    sh(format!("ip link del {} 2>/dev/null", n.tap)).await;
    if !sh(format!("ip tuntap add dev {} mode tap{} && ip addr add {}/30 dev {} && ip link set {} up", n.tap, uid.map(|u| format!(" user {u}")).unwrap_or_default(), n.host_ip, n.tap, n.tap)).await {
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
pub(crate) fn sh_quote(s: &str) -> String {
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
    let jail = jail_for(home, &dir, k)?;
    if let Some(n) = &net {
        tap_up(n, jail.as_ref().map(|j| j.uid)).await?;
    }
    let (vcpus, mem_mib) = size_of(None, kept_size(&dir));
    let image = VaultImage { kernel, rootfs: disk, vcpus, mem_mib };
    let (state, mem) = (dir.join("state"), dir.join("mem"));
    // A snapshot names its files by where they were: one made outside a jail can't wake inside one.
    let was_jailed = std::fs::metadata(dir.join("jailed")).is_ok();
    if was_jailed != jail.is_some() {
        let _ = std::fs::remove_file(&state);
        let _ = std::fs::remove_file(&mem);
    }
    if jail.is_some() {
        std::fs::write(dir.join("jailed"), "").map_err(|e| e.to_string())?;
    } else {
        let _ = std::fs::remove_file(dir.join("jailed"));
    }
    // A stale socket from before would stop Firecracker from binding it again.
    let rt = dir.join("run");
    let _ = std::fs::remove_dir_all(&rt);
    // A snapshot is the memory that goes with the disk as it was then. Once the vault runs, its disk
    // moves on, so the snapshot is used once: set aside before it wakes and gone after. If the host
    // stops in between, the set-aside one is never loaded onto a newer disk; the vault boots fresh.
    let (waking_state, waking_mem) = (dir.join("state.waking"), dir.join("mem.waking"));
    let _ = std::fs::remove_file(&waking_state);
    let _ = std::fs::remove_file(&waking_mem);
    let set_aside = state.exists() && mem.exists() && std::fs::rename(&state, &waking_state).is_ok() && std::fs::rename(&mem, &waking_mem).is_ok();
    if !set_aside {
        // Half a snapshot (or half a move) is none.
        for p in [&state, &mem, &waking_state, &waking_mem] {
            let _ = std::fs::remove_file(p);
        }
    }
    let mut restored = set_aside;
    let v = if set_aside {
        match Vault::start(name, &rt, &image, Some((waking_state.as_path(), waking_mem.as_path())), net.as_ref(), jail.as_ref()).await {
            Ok(v) => v,
            // It may have begun to run: its memory can't be trusted with the disk any more.
            Err(e) => {
                eprintln!("parallax: vault {k} couldn't wake from its snapshot ({e}); booting it fresh");
                restored = false;
                let _ = std::fs::remove_dir_all(&rt);
                Vault::start(name, &rt, &image, None, net.as_ref(), jail.as_ref()).await?
            }
        }
    } else {
        Vault::start(name, &rt, &image, None, net.as_ref(), jail.as_ref()).await?
    };
    // Firecracker holds the memory file open; the name can go.
    let _ = std::fs::remove_file(&waking_state);
    let _ = std::fs::remove_file(&waking_mem);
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

#[cfg(all(test, target_os = "linux"))]
pub(crate) const TEST_SHELL: &str = "test-shell";

/// Run a shell command in a vault: its exit code and everything it said, uncut.
pub(crate) async fn raw(home: &Path, owner: &str, name: &str, command: &str, timeout: u64) -> Result<(i32, String), String> {
    raw_whole(home, owner, name, command, timeout).await.map(|(code, out)| (code, hidden(out)))
}

tokio::task_local! {
    /// Secret values the call now being answered must not show (`mcp`).
    pub(crate) static HIDE: Vec<String>;
}

/// `text` without the values to hide, the longest first: one may be the start of another.
pub(crate) fn hidden(text: String) -> String {
    HIDE.try_with(|list| {
        let mut list: Vec<&String> = list.iter().collect();
        list.sort_by_key(|s| std::cmp::Reverse(s.len()));
        list.into_iter().fold(text.clone(), |t, s| if t.contains(s.as_str()) { t.replace(s.as_str(), "[secret]") } else { t })
    })
    .unwrap_or(text)
}

async fn raw_whole(home: &Path, owner: &str, name: &str, command: &str, timeout: u64) -> Result<(i32, String), String> {
    // Tests run the real scripts in a plain shell, as a vault's own agent would.
    #[cfg(all(test, target_os = "linux"))]
    if owner == TEST_SHELL {
        let secs = timeout.clamp(1, 600).to_string();
        let out = tokio::process::Command::new("/usr/bin/timeout").args(["--kill-after=2", &secs, "/bin/sh", "-c", command]).stdin(std::process::Stdio::null()).output().await.map_err(|e| e.to_string())?;
        return Ok((out.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))));
    }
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
    r
}

/// Run a shell command in a vault (its desktop is `DISPLAY=:0`). Long output keeps its start and its end.
pub async fn run(home: &Path, owner: &str, name: &str, command: &str, timeout: u64) -> Result<Value, String> {
    let (code, output) = raw(home, owner, name, command, timeout).await?;
    Ok(json!({"code": code, "output": kept(home, owner, name, &output, 16_000).await}))
}

pub async fn is_awake(owner: &str, name: &str) -> bool {
    running().lock().await.contains_key(&key(owner, name))
}

/// A connection to `port` inside a vault, waking it when it is asleep.
pub(crate) async fn tunnel(home: &Path, owner: &str, name: &str, port: u16) -> Result<tokio::net::UnixStream, String> {
    let name = clean(name)?;
    let k = key(owner, &name);
    if !running().lock().await.contains_key(&k) {
        open(home, owner, &name, None).await?;
    }
    let v = running().lock().await.get(&k).cloned().ok_or("The vault is still starting.")?;
    touch(&k);
    v.tunnel(port).await
}

/// `command` with `env` (names and values) in its environment. The values go in a file only root
/// reads, gone before the command starts, so they are in no log and no later command.
pub(crate) async fn with_env(home: &Path, owner: &str, name: &str, env: &Value, command: &str) -> Result<String, String> {
    let Some(map) = env.as_object().filter(|m| !m.is_empty()) else { return Ok(command.to_string()) };
    let mut lines = String::new();
    for (k, v) in map {
        let ok = !k.is_empty() && !k.starts_with(|c: char| c.is_ascii_digit()) && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        let (true, Some(v)) = (ok, v.as_str()) else { return Err(format!("`{k}` isn't a name for the environment.")) };
        lines.push_str(&format!("export {k}={}\n", sh_quote(v)));
    }
    let file = format!("/run/.cookie-env-{}", crate::util::random_hex(8));
    let (code, _) = raw(home, owner, name, &format!("umask 077; : > {file}"), 10).await?;
    if code != 0 {
        return Err("The vault couldn't take the secrets.".into());
    }
    crate::vault_files::store(home, owner, name, &file, lines.as_bytes(), None).await?;
    // Each in the command alone: a terminal's later commands don't keep them.
    Ok(format!("( . {file}; rm -f {file}; {command}\n)"))
}

/// Where the whole of a long output is kept in the vault, and how many are.
#[cfg(not(test))]
const OUTPUTS: &str = "/var/cookie-out";
#[cfg(test)]
const OUTPUTS: &str = "/tmp/cookie-out-test";
const OUTPUTS_KEPT: usize = 40;

/// Output as a model gets it: whole when short; else its start and its end, and the whole of it in a
/// file there, with the line where the cut is.
pub(crate) async fn kept(home: &Path, owner: &str, name: &str, output: &str, most: usize) -> String {
    let output = &hidden(output.to_string());
    if output.chars().count() <= most {
        return output.to_string();
    }
    let file = format!("{OUTPUTS}/{}.log", crate::util::new_id("out"));
    let whole = output.as_bytes();
    let shown = crate::util::ends(output, most);
    let upto = whole.len().min(3_900_000);
    if crate::vault_files::store(home, owner, name, &file, &whole[..upto], None).await.is_err() {
        return shown;
    }
    let _ = raw(home, owner, name, &format!("ls -1t {OUTPUTS} 2>/dev/null | tail -n +{} | while read f; do rm -f {OUTPUTS}/\"$f\"; done", OUTPUTS_KEPT + 1), 10).await;
    let first_cut = output.chars().take(most / 3).filter(|c| *c == '\n').count() + 1;
    format!("{shown}\n[The whole output is in {file}; what is left out above starts at line {first_cut}. Read it there with parallax_vault_read, or search it.]")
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

#[cfg(not(test))]
const JOBS: &str = "/var/cookie-jobs";
#[cfg(test)]
const JOBS: &str = "/tmp/cookie-jobs-test";

/// `up PID`: running, and not a finished process nobody has collected yet.
pub(crate) const UP: &str = "up() { [ -n \"$1\" ] && [ -r /proc/$1/stat ] && [ \"$(sed 's/^.*) //' /proc/$1/stat | cut -c1)\" != Z ]; };";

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
        "{UP} cd {JOBS} 2>/dev/null || {{ echo NOJOB; exit 0; }}; [ -f {id}.start ] || {{ echo NOJOB; exit 0; }}; \
         if [ -f {id}.exit ]; then echo STATE done $(cat {id}.exit) $(cat {id}.start) $(cat {id}.end 2>/dev/null || date +%s); \
         elif up $(cat {id}.pid 2>/dev/null); then echo STATE running - $(cat {id}.start) $(date +%s); \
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
    let script = format!("p=$(cat {JOBS}/{id}.pid 2>/dev/null) && kill -TERM -$p 2>/dev/null; sleep 1; kill -KILL -$p 2>/dev/null; sleep 0.3; {UP} up \"$p\" && {{ echo STILL; exit 5; }}; [ -f {JOBS}/{id}.exit ] || echo 143 > {JOBS}/{id}.exit; date +%s > {JOBS}/{id}.end; echo stopped");
    let r = run(home, owner, name, &script, 20).await?;
    if r["code"] != 0 {
        return Err("The job didn't stop. Try again, or put the vault to sleep.".into());
    }
    Ok(json!({"job": id, "state": "stopped"}))
}

/// How many jobs are running in a vault now (0 when it isn't awake: nothing runs asleep).
pub async fn jobs_running(home: &Path, owner: &str, name: &str) -> usize {
    let Ok(name) = clean(name) else { return 0 };
    if !running().lock().await.contains_key(&key(owner, &name)) {
        return 0;
    }
    let script = format!("{UP} n=0; for p in {JOBS}/*.pid; do [ -f $p ] || continue; [ -f ${{p%.pid}}.exit ] && continue; up $(cat $p) && n=$((n+1)); done; echo $n");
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
    // Written beside and then named, so a snapshot cut off half-way is never taken for a whole one.
    let (state, mem) = (dir.join("state.new"), dir.join("mem.new"));
    let r = v.snapshot(&state, &mem).await;
    v.stop().await;
    let r = r.and_then(|_| std::fs::rename(&mem, dir.join("mem")).and_then(|_| std::fs::rename(&state, dir.join("state"))).map_err(|e| e.to_string()));
    if r.is_err() {
        for p in [&state, &mem, &dir.join("state"), &dir.join("mem")] {
            let _ = std::fs::remove_file(p);
        }
    }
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
    crate::vault_apps::forget_vault(home, owner, &name);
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

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_job_stops_with_everything_it_started() {
        // A vault's jobs run in root's home: without root there is nothing to test.
        if std::fs::read_dir("/root").is_err() {
            eprintln!("skipped: run as root");
            return;
        }
        let (h, o) = (Path::new("/tmp"), TEST_SHELL);
        let j = job_start(h, o, "v", "sleep 300 & sleep 300", None).await.unwrap();
        let id = j["job"].as_str().unwrap().to_string();
        assert_eq!(job(h, o, "v", &id, 5).await.unwrap()["state"], "running");
        job_stop(h, o, "v", &id).await.unwrap();
        assert_ne!(job(h, o, "v", &id, 5).await.unwrap()["state"], "running");
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_command_gets_its_environment_and_leaves_no_file() {
        let (h, o) = (Path::new("/tmp"), TEST_SHELL);
        let c = with_env(h, o, "v", &json!({"KEY_A": "it's $x"}), "printf %s \"$KEY_A\"").await;
        // Only root may write /run; elsewhere it is refused, not run without.
        let Ok(c) = c else { return };
        assert!(!c.contains("it's"));
        assert_eq!(raw(h, o, "v", &c, 10).await.unwrap(), (0, "it's $x".into()));
        assert!(with_env(h, o, "v", &json!({"A;B": "x"}), "true").await.is_err());
    }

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
