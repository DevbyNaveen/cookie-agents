//! Publishing: what an agent built, at an address of its own (2026-11-29).
//!
//! An agent builds a site (a page, a dashboard, a small web app made of files)
//! in its folder or one of its worlds. `publish_site` copies that folder as it
//! is now and serves it from the team's **apps address**: a separate address
//! from the team's own, so nothing a site runs can reach Cookie.
//!
//! - **Private first.** A published site gets a link with a long key in it:
//!   only someone holding the link opens it. The agent hands the person that link.
//! - **Public is the person's call.** `site_go_public` gives the site a short,
//!   guessable address (`/<name>/`). It asks the person every time, with the
//!   name and what is in it, and whatever trust the agent has earned.
//! - **Checked before it goes public.** A page that asks for a password and
//!   sends it elsewhere, or dresses up as a well-known sign-in, is refused:
//!   the commonest abuse of sites built by AI is the fake login page.
//! - **A copy, not a window.** What is served is the copy made at publishing;
//!   later changes in the folder don't show until it is published again.
//!   Unpublishing removes the copy and the address at once.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cookie_harness::tool::{tool, Effect, Tool};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{util, Team};

pub const PUBLISH_TOOL: &str = "publish_site";
pub const PUBLIC_TOOL: &str = "site_go_public";
pub const UNPUBLISH_TOOL: &str = "unpublish_site";
const MAX_FILES: usize = 3000;
const MAX_BYTES: u64 = 300 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Site {
    pub slug: String,
    pub agent: String,
    pub title: String,
    pub public: bool,
    /// The key in its private link.
    pub key: String,
    pub published_at: u64,
    pub bytes: u64,
    pub files: usize,
}

/// A name for an address: lowercase letters, digits and single dashes.
pub fn slug_of(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_matches('-').chars().take(48).collect()
}

/// Names that would be mistaken for the team's own pages.
const RESERVED: [&str; 12] = ["api", "f", "a", "mcp", "events", "hooks", "hand", "link", "j", "challenge", "healthz", "admin"];

/// Why a site may not go public, if anything in it looks like a fake sign-in page.
pub fn looks_like_phishing(html: &str) -> Option<String> {
    let h = html.to_lowercase();
    let asks_password = h.contains("type=\"password\"") || h.contains("type='password'") || h.contains("type=password");
    if !asks_password {
        return None;
    }
    // Where its forms send what is typed.
    let mut elsewhere = None;
    let mut rest = h.as_str();
    while let Some(i) = rest.find("action=") {
        let v = rest[i + 7..].trim_start_matches(['"', '\'']);
        let end = v.find(['"', '\'', ' ', '>']).unwrap_or(v.len());
        let target = &v[..end];
        if target.starts_with("http://") || target.starts_with("https://") || target.starts_with("//") {
            elsewhere = Some(target.to_string());
        }
        rest = &rest[i + 7..];
    }
    if let Some(t) = elsewhere {
        return Some(format!("it asks for a password and sends it to another site ({})", util::clip(&t, 60)));
    }
    const BRANDS: [&str; 16] = ["microsoft", "office 365", "outlook", "google", "gmail", "apple id", "icloud", "paypal", "amazon", "facebook", "instagram", "netflix", "dropbox", "docusign", "coinbase", "binance"];
    const WORDS: [&str; 5] = ["sign in to", "log in to", "login to", "verify your", "confirm your"];
    let brand = BRANDS.iter().find(|b| h.contains(*b));
    if let (Some(b), true) = (brand, WORDS.iter().any(|w| h.contains(w))) {
        return Some(format!("it asks for a password on a page that presents itself as {b}'s sign-in"));
    }
    None
}

fn copy_tree(from: &Path, to: &Path, files: &mut usize, bytes: &mut u64, depth: usize) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for e in std::fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Ok(ft) = e.file_type() else { continue };
        // Never a hidden file, a link out of the folder, or a dependency cache.
        if name.starts_with('.') || ft.is_symlink() || matches!(name.as_str(), "node_modules" | "__pycache__" | "target" | "checkpoints") {
            continue;
        }
        if ft.is_dir() {
            if depth < 12 {
                copy_tree(&e.path(), &to.join(&name), files, bytes, depth + 1)?;
            }
        } else if ft.is_file() {
            *files += 1;
            *bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
            if *files > MAX_FILES || *bytes > MAX_BYTES {
                return Err(format!("That folder is too large to publish (more than {MAX_FILES} files or {} MB).", MAX_BYTES / 1024 / 1024));
            }
            std::fs::copy(e.path(), to.join(&name)).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn media(p: &Path) -> &'static str {
    match p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "pdf" => "application/pdf",
        "csv" => "text/csv; charset=utf-8",
        "txt" | "md" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        "webmanifest" => "application/manifest+json",
        _ => "application/octet-stream",
    }
}

impl Team {
    fn sites_path(&self) -> PathBuf {
        self.paths.root.join("published.json")
    }

    fn sites_dir(&self) -> PathBuf {
        self.paths.root.join("published")
    }

    pub fn sites(&self) -> Vec<Site> {
        util::read_json(&self.sites_path())
    }

    fn edit_sites<T>(&self, f: impl FnOnce(&mut Vec<Site>) -> T) -> Result<T, String> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _g = LOCK.lock().unwrap();
        let mut all = self.sites();
        let out = f(&mut all);
        util::write_json(&self.sites_path(), &all)?;
        Ok(out)
    }

    /// The apps address, when the team has one.
    pub async fn apps_url(&self) -> Option<String> {
        self.settings().await.server.apps_url.filter(|u| !u.is_empty())
    }

    /// A site's addresses: its private link always, its public one when it is public.
    pub fn site_links(&self, base: &str, s: &Site) -> Value {
        // With an apps address like `https://*.apps.example`, each site has a host of its own: no site
        // can reach another's pages, cookies or storage.
        if base.contains("://*.") {
            let base = base.replacen("*", &s.slug, 1);
            return json!({"private": format!("{base}/~{}/{}/", s.key, s.slug), "public": s.public.then(|| format!("{base}/"))});
        }
        json!({"private": format!("{base}/~{}/{}/", s.key, s.slug), "public": s.public.then(|| format!("{base}/{}/", s.slug))})
    }

    /// A folder the agent may publish: in its own folder, or `world:<id>/<dir>` in one of its worlds.
    fn site_folder(&self, agent: &str, folder: &str) -> Result<PathBuf, String> {
        let raw = folder.trim().trim_start_matches("./").trim_end_matches('/');
        let dir = if let Some(rest) = raw.strip_prefix("world:") {
            let (id, rel) = rest.split_once('/').unwrap_or((rest, ""));
            let (_, files) = self.own_worlds(agent).into_iter().find(|(w, _)| w == id).ok_or("That world isn't this agent's.")?;
            if rel.is_empty() { files } else { util::inside(&files, rel).ok_or("That folder isn't in the world.")? }
        } else {
            let work = self.paths.work(agent);
            std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
            let here = if raw.is_empty() { Some(work.clone()) } else { util::inside(&work, raw) };
            match here.filter(|p| p.is_dir()) {
                Some(p) => p,
                // Not in its folder: the same path in one of its worlds, newest first.
                None => self.own_worlds(agent).into_iter().find_map(|(_, files)| util::inside(&files, raw).filter(|p| p.is_dir())).ok_or_else(|| format!("There is no folder `{raw}` in your folder or your worlds."))?,
            }
        };
        let dir = dir.canonicalize().map_err(|_| "That folder isn't there.".to_string())?;
        if !dir.join("index.html").is_file() {
            return Err("A site needs an index.html at the top of its folder.".into());
        }
        Ok(dir)
    }

    /// Publish (or publish again) a folder as a site: a private link at once.
    pub async fn publish_site(&self, agent: &str, folder: &str, name: &str) -> Result<Value, String> {
        let base = self.apps_url().await.ok_or("Publishing needs an apps address for your team, and it has none yet (the team must be online: Settings → Connections → Sharing).")?;
        let slug = slug_of(name);
        if slug.len() < 3 || RESERVED.contains(&slug.as_str()) {
            return Err("Give the site a name of at least three letters (and not one of Cookie's own pages).".into());
        }
        let src = self.site_folder(agent, folder)?;
        let existing = self.sites().into_iter().find(|s| s.slug == slug);
        if let Some(s) = &existing {
            if s.agent != agent {
                return Err(format!("Another agent already published a site called {slug}; pick another name."));
            }
        } else {
            let (n, most) = (self.sites().len(), self.plan().published_sites);
            if n >= most {
                return Err(format!("{n} sites are published, the most the {} plan keeps. Unpublish one first.", self.plan().name));
            }
        }
        // Copied beside the old one, then swapped, so a visitor never sees half a site.
        let dest = self.sites_dir().join(&slug);
        let staged = self.sites_dir().join(format!(".{slug}.new"));
        let _ = std::fs::remove_dir_all(&staged);
        let (mut files, mut bytes) = (0usize, 0u64);
        if let Err(e) = copy_tree(&src, &staged, &mut files, &mut bytes, 0) {
            let _ = std::fs::remove_dir_all(&staged);
            return Err(e);
        }
        let _ = std::fs::remove_dir_all(&dest);
        std::fs::rename(&staged, &dest).map_err(|e| e.to_string())?;
        let title = std::fs::read_to_string(dest.join("index.html")).ok().and_then(|h| {
            let l = h.to_lowercase();
            let (a, b) = (l.find("<title>")? + 7, l.find("</title>")?);
            (a <= b).then(|| util::clip(h[a..b].trim(), 80))
        });
        let site = Site {
            slug: slug.clone(),
            agent: agent.into(),
            title: title.filter(|t| !t.is_empty()).unwrap_or_else(|| name.trim().to_string()),
            // Publishing again keeps its link and whether it is public.
            public: existing.as_ref().is_some_and(|s| s.public),
            key: existing.map(|s| s.key).unwrap_or_else(|| util::random_hex(12)),
            published_at: util::now(),
            bytes,
            files,
        };
        // A public site republished with a fake sign-in in it stops being public.
        let mut site = site;
        let mut note = None;
        if site.public {
            if let Some(why) = self.site_problem(&slug) {
                site.public = false;
                note = Some(format!("It is no longer public: {why}."));
            }
        }
        self.edit_sites(|all| {
            all.retain(|s| s.slug != slug);
            all.push(site.clone());
        })?;
        Ok(json!({"site": site.slug, "title": site.title, "files": files, "links": self.site_links(&base, &site), "public": site.public, "note": note}))
    }

    /// The first thing in a published site that looks like a fake sign-in, if any.
    fn site_problem(&self, slug: &str) -> Option<String> {
        fn walk(dir: &Path, depth: usize) -> Option<String> {
            for e in std::fs::read_dir(dir).ok()?.flatten() {
                let p = e.path();
                if p.is_dir() {
                    if depth < 12 {
                        if let Some(w) = walk(&p, depth + 1) {
                            return Some(w);
                        }
                    }
                } else if p.extension().is_some_and(|x| x == "html" || x == "htm") {
                    if let Some(why) = std::fs::read_to_string(&p).ok().as_deref().and_then(looks_like_phishing) {
                        return Some(format!("in {} {why}", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
                    }
                }
            }
            None
        }
        walk(&self.sites_dir().join(slug), 0)
    }

    /// Make a site public (or private again). Public is refused for a site that fails the check.
    pub async fn set_site_public(&self, slug: &str, public: bool, agent: Option<&str>) -> Result<Value, String> {
        let base = self.apps_url().await.ok_or("The team has no apps address.")?;
        let site = self.sites().into_iter().find(|s| s.slug == slug && agent.is_none_or(|a| s.agent == a)).ok_or("There is no such site of yours.")?;
        if public {
            if let Some(why) = self.site_problem(slug) {
                return Err(format!("This site can't be public: {why}. It stays on its private link."));
            }
        }
        self.edit_sites(|all| {
            if let Some(s) = all.iter_mut().find(|s| s.slug == slug) {
                s.public = public;
            }
        })?;
        let site = Site { public, ..site };
        Ok(json!({"site": slug, "public": public, "links": self.site_links(&base, &site)}))
    }

    pub fn unpublish_site(&self, slug: &str, agent: Option<&str>) -> Result<(), String> {
        let found = self.edit_sites(|all| {
            let n = all.len();
            all.retain(|s| !(s.slug == slug && agent.is_none_or(|a| s.agent == a)));
            n != all.len()
        })?;
        if !found {
            return Err("There is no such site of yours.".into());
        }
        let dir = self.sites_dir().join(slug_of(slug));
        if dir.starts_with(self.sites_dir()) {
            let _ = std::fs::remove_dir_all(dir);
        }
        Ok(())
    }

    /// Where a request is asking in the one-address form, when it is on the apps address; `None` when it is
    /// not. `Some(Err)`: on it, but no site's.
    pub fn site_path(apps: &str, host: &str, path: &str) -> Option<Result<String, ()>> {
        let apps = apps.split("://").nth(1).unwrap_or("").trim_end_matches('/').to_ascii_lowercase();
        if apps.is_empty() {
            return None;
        }
        let Some(suffix) = apps.strip_prefix('*') else { return (host == apps).then(|| Ok(path.to_string())) };
        let slug = host.strip_suffix(suffix).filter(|_| suffix.starts_with('.'))?;
        if slug.is_empty() || slug.contains('.') || slug_of(slug) != slug {
            return Some(Err(()));
        }
        Some(match path.strip_prefix("/~").and_then(|p| p.split_once('/')) {
            // A private link names its site; on another site's host it opens nothing.
            Some((_, rest)) if rest == slug || rest.starts_with(&format!("{slug}/")) => Ok(path.to_string()),
            Some(_) => Err(()),
            None => Ok(format!("/{slug}{path}")),
        })
    }

    /// The file a request on the apps address asks for: `(status, media type, path, private)`.
    /// `/<slug>/…` for a public site; `/~<key>/<slug>/…` for any site by its private link.
    pub fn site_file(&self, path: &str) -> Result<(PathBuf, &'static str, bool), u16> {
        let path = path.split(['?', '#']).next().unwrap_or("");
        let p = path.trim_start_matches('/');
        let (key, after) = match p.strip_prefix('~') {
            Some(r) => {
                let (k, rest) = r.split_once('/').unwrap_or((r, ""));
                (Some(k), rest)
            }
            None => (None, p),
        };
        let (slug, rest) = match after.split_once('/') {
            Some((s, r)) => (s, Some(r)),
            None => (after, None),
        };
        let site = self.sites().into_iter().find(|s| s.slug == slug).ok_or(404u16)?;
        match key {
            Some(k) if k.len() == site.key.len() && k.bytes().zip(site.key.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0 => {}
            Some(_) => return Err(404),
            None if site.public => {}
            None => return Err(404),
        }
        // `/site` without its slash: sent to `/site/`, so relative links work.
        let Some(rest) = rest else { return Err(301) };
        let rel = percent_decode(rest);
        let rel = if rel.is_empty() || rel.ends_with('/') { format!("{rel}index.html") } else { rel };
        let root = self.sites_dir().join(&site.slug);
        let file = util::inside(&root, &rel).ok_or(404u16)?;
        let file = if file.is_dir() { file.join("index.html") } else { file };
        if !file.is_file() {
            // A single-page app: unknown paths without an extension get its index.
            let spa = root.join("index.html");
            if !rel.rsplit('/').next().unwrap_or("").contains('.') && spa.is_file() {
                return Ok((spa, "text/html; charset=utf-8", key.is_some()));
            }
            return Err(404);
        }
        let m = media(&file);
        Ok((file, m, key.is_some()))
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The agent's tools: publish (a private link), go public (asks the person), unpublish.
pub(crate) fn tools(team: &Arc<Team>, agent: &str) -> Vec<Arc<dyn Tool>> {
    let (w1, a1) = (Arc::downgrade(team), agent.to_string());
    let (w2, a2) = (Arc::downgrade(team), agent.to_string());
    let (w3, a3) = (Arc::downgrade(team), agent.to_string());
    vec![
        Arc::new(tool(
            PUBLISH_TOOL,
            "Put a site you built on the web: a folder with an index.html at its top (pages, a dashboard, a web app made of files), in your \
             folder or `world:<id>/<folder>`. It is copied as it is now and served at an address of its own. You get a private link (only \
             someone holding it opens the site): give that to the person. Publish again under the same name to update it. To make it \
             open to anyone at a short address, use site_go_public.",
            json!({"type": "object", "properties": {
                "folder": {"type": "string", "description": "the folder to publish, e.g. `site` or `world:w-12ab/dist`"},
                "name": {"type": "string", "description": "its name in the address, e.g. `q3-report`"}
            }, "required": ["folder", "name"]}),
            Effect::Write,
            move |args: Value| {
                let (w, a) = (w1.clone(), a1.clone());
                async move {
                    let team = w.upgrade().ok_or("Cookie is closing.")?;
                    let v = team.publish_site(&a, args["folder"].as_str().unwrap_or(""), args["name"].as_str().unwrap_or("")).await?;
                    Ok(serde_json::to_string_pretty(&v).unwrap_or_default())
                }
            },
        )),
        Arc::new(
            tool(
                PUBLIC_TOOL,
                "Make a site you published open to anyone at its short address. The person is asked every time. A site with a page that \
                 asks for a password and sends it elsewhere, or that imitates a well-known sign-in, is refused.",
                json!({"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]}),
                Effect::Outbound,
                move |args: Value| {
                    let (w, a) = (w2.clone(), a2.clone());
                    async move {
                        let team = w.upgrade().ok_or("Cookie is closing.")?;
                        let v = team.set_site_public(&slug_of(args["name"].as_str().unwrap_or("")), true, Some(&a)).await?;
                        Ok(serde_json::to_string_pretty(&v).unwrap_or_default())
                    }
                },
            )
            .with_preview(|args| format!("Make the site “{}” public: anyone with its address can open it, until you make it private or unpublish it.", args["name"].as_str().unwrap_or("?"))),
        ),
        Arc::new(tool(
            UNPUBLISH_TOOL,
            "Take a site you published off the web: its address stops working at once.",
            json!({"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]}),
            Effect::Write,
            move |args: Value| {
                let (w, a) = (w3.clone(), a3.clone());
                async move {
                    let team = w.upgrade().ok_or("Cookie is closing.")?;
                    let slug = slug_of(args["name"].as_str().unwrap_or(""));
                    team.unpublish_site(&slug, Some(&a))?;
                    Ok(format!("{slug} is no longer published."))
                }
            },
        )),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fake_sign_in_page_is_recognised_and_an_honest_form_is_not() {
        assert!(looks_like_phishing("<h1>Sign in to Microsoft</h1><form><input type=\"password\"></form>").unwrap().contains("microsoft"));
        assert!(looks_like_phishing("<form action='https://evil.example/collect'><input type=password></form>").unwrap().contains("another site"));
        assert!(looks_like_phishing("<form action=\"/login\"><input type=\"password\"></form><p>My app</p>").is_none(), "an app's own login");
        assert!(looks_like_phishing("<p>Sign in to Google to continue</p>").is_none(), "no password asked");
    }

    #[test]
    fn each_site_answers_only_on_its_own_host() {
        let at = |h: &str, p: &str| Team::site_path("https://*.apps.example", h, p);
        assert_eq!(at("shop.apps.example", "/a.js"), Some(Ok("/shop/a.js".into())));
        assert_eq!(at("shop.apps.example", "/~k/shop/a.js"), Some(Ok("/~k/shop/a.js".into())));
        assert_eq!(at("shop.apps.example", "/~k/other/a.js"), Some(Err(())));
        assert_eq!(at("a.b.apps.example", "/"), Some(Err(())), "never the team's own pages");
        assert_eq!(at("cookie.example", "/"), None);
        assert_eq!(Team::site_path("https://apps.example", "apps.example", "/shop/"), Some(Ok("/shop/".into())));
    }

    #[test]
    fn names_become_safe_addresses() {
        assert_eq!(slug_of("  Q3 Report (final)! "), "q3-report-final");
        assert_eq!(slug_of("../../etc"), "etc");
        assert_eq!(slug_of("~key"), "key");
    }

    #[tokio::test]
    async fn a_site_is_private_until_the_person_makes_it_public_and_gone_when_unpublished() {
        let dir = tempfile::tempdir().unwrap();
        let team = Team::open(dir.path()).unwrap();
        assert!(team.publish_site("anna", "site", "demo").await.unwrap_err().contains("apps address"));
        team.update_settings(|s| s.server.apps_url = Some("https://apps.example".into())).await.unwrap();
        let work = team.paths.work("anna");
        std::fs::create_dir_all(work.join("site/assets")).unwrap();
        std::fs::write(work.join("site/index.html"), "<title>Demo</title><h1>hi</h1>").unwrap();
        std::fs::write(work.join("site/assets/app.js"), "console.log(1)").unwrap();
        std::fs::write(work.join("site/.env"), "SECRET=1").unwrap();
        assert!(team.publish_site("anna", "nope", "demo").await.is_err());
        let v = team.publish_site("anna", "site", "Demo Site").await.unwrap();
        assert_eq!((v["site"].as_str(), v["title"].as_str(), v["files"].as_u64()), (Some("demo-site"), Some("Demo"), Some(2)));
        let private = v["links"]["private"].as_str().unwrap().strip_prefix("https://apps.example").unwrap().to_string();
        assert!(v["links"]["public"].is_null());
        // Its private link opens it; its short address does not, and neither does a wrong key.
        let (f, m, _) = team.site_file(&private).unwrap();
        assert!(f.ends_with("index.html") && m.starts_with("text/html"));
        assert_eq!(team.site_file(&format!("{private}assets/app.js")).unwrap().1, "text/javascript; charset=utf-8");
        assert_eq!(team.site_file("/demo-site/").unwrap_err(), 404);
        assert_eq!(team.site_file("/~000000000000000000000000/demo-site/").unwrap_err(), 404);
        assert_eq!(team.site_file(&format!("{private}.env")).unwrap_err(), 404, "hidden files are never copied");
        assert_eq!(team.site_file(&format!("{private}../../settings.json")).unwrap_err(), 404);
        assert_eq!(team.site_file(&format!("{private}some/route")).unwrap().1, "text/html; charset=utf-8", "an app's own routes get its index");
        // Another agent can't touch it.
        assert!(team.set_site_public("demo-site", true, Some("ben")).await.is_err());
        assert!(team.publish_site("ben", "site", "demo-site").await.is_err());
        // Public: its short address works. With a fake sign-in in it, it can't be.
        team.set_site_public("demo-site", true, Some("anna")).await.unwrap();
        assert!(team.site_file("/demo-site/").is_ok());
        assert_eq!(team.site_file("/demo-site").unwrap_err(), 301);
        std::fs::write(work.join("site/login.html"), "<h1>Sign in to PayPal</h1><input type=\"password\">").unwrap();
        let again = team.publish_site("anna", "site", "demo-site").await.unwrap();
        assert_eq!(again["public"], false, "republished with a fake sign-in: private again");
        assert!(again["note"].as_str().unwrap().contains("paypal"));
        assert!(team.set_site_public("demo-site", true, Some("anna")).await.unwrap_err().contains("can't be public"));
        assert_eq!(again["links"]["private"], v["links"]["private"], "its link is kept across publishes");
        team.unpublish_site("demo-site", Some("anna")).unwrap();
        assert_eq!(team.site_file(&private).unwrap_err(), 404);
        assert!(team.sites().is_empty());
    }
}
