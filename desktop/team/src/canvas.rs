//! Cookie Canvas: whatever an agent makes, opened in place (2026-11-29).
//!
//! An agent makes a deck, a PDF, a sheet, a picture, a recording, a video, a
//! page. The chat shows it as a card; a tap opens it over the chat, drawn for
//! what it is: slides as slides, a PDF as pages, a sheet as a grid, a video
//! playing. It works the same whichever computer the team runs on (this Mac,
//! the cloud) and wherever the person looks (the app, a browser, a phone).
//!
//! - **Links, not copies.** Each file is reached through a short-lived signed
//!   link (`/f/<token>`): HMAC over the agent, the file and an expiry, with a
//!   key only the team holds. Opening one checks again that the agent may still
//!   read the file (`chat_file_path`), so a link can't outlive a permission.
//!   Links stream (byte ranges), so a long video seeks and a large PDF opens.
//! - **Drawn on the team's computer.** Slides and documents become a PDF
//!   (LibreOffice), a PDF becomes page images (Poppler), a video gives a poster
//!   frame (ffmpeg), a sheet becomes rows; on a Mac without them, Quick Look
//!   still gives a first look. Each result is kept by the file's size and time,
//!   so it is drawn once.
//! - **Safe to look at.** Files are served with a sandboxing policy and never
//!   sniffed: a web page or SVG opened from a link runs nothing.
//! - **Versions.** A file in a Parallax world has the world's checkpoints; any
//!   of them can be looked at, and one restored as a new, undoable change.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use base64::Engine as _;
use ring::hmac;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::chatfiles::kind_of;
use crate::Team;

/// How long a link to look at a file lasts.
pub const VIEW_SECS: u64 = 60 * 60;
/// How long a link the person shares lasts.
pub const SHARE_SECS: u64 = 7 * 24 * 60 * 60;
/// The most one ranged answer carries.
const RANGE_MAX: u64 = 8 * 1024 * 1024;
/// The most text the viewer reads in one file.
const TEXT_MAX: u64 = 2 * 1024 * 1024;
/// Pages drawn as images at most (a long PDF is still read whole as a PDF).
const PAGES_MAX: u32 = 120;
/// Rows and columns of a sheet shown at most.
const ROWS_MAX: usize = 5000;
const COLS_MAX: usize = 80;
/// How long one drawing may take.
const RENDER_SECS: u64 = 180;

/* ─────────────── links ─────────────── */

const SECRET_NAME: &str = "file-links";

fn secret(team: &Team) -> Result<Vec<u8>, String> {
    static CACHE: OnceLock<std::sync::Mutex<Option<(PathBuf, Vec<u8>)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some((root, s)) = cache.lock().unwrap().as_ref() {
        if *root == team.paths.root {
            return Ok(s.clone());
        }
    }
    let hexed = match team.keys.get(SECRET_NAME) {
        Some(s) if s.len() >= 64 => s,
        _ => {
            let s = crate::util::random_hex(32);
            team.keys.set(SECRET_NAME, &s)?;
            s
        }
    };
    let bytes = hexed.into_bytes();
    *cache.lock().unwrap() = Some((team.paths.root.clone(), bytes.clone()));
    Ok(bytes)
}

/// What a link names: an agent's file (checked again when opened) or something drawn from one.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Link {
    /// The agent whose file it is.
    pub a: String,
    /// The file, as the agent may read it (an absolute path or `world:…`), or a drawn file's
    /// name under the agent's drawings when `r` is set.
    pub p: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub r: bool,
    /// Something kept with a job (`replay`: its browser pictures), under the agent's own folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub k: Option<String>,
    /// Expires (epoch seconds).
    pub e: u64,
}

pub fn sign(team: &Team, link: &Link) -> Result<String, String> {
    let body = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(serde_json::to_vec(link).map_err(|e| e.to_string())?);
    let key = hmac::Key::new(hmac::HMAC_SHA256, &secret(team)?);
    let tag = hmac::sign(&key, body.as_bytes());
    Ok(format!("{body}.{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(tag.as_ref())))
}

pub fn verify(team: &Team, token: &str, now: u64) -> Result<Link, String> {
    let (body, tag) = token.split_once('.').ok_or("Not a Cookie link.")?;
    let tag = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(tag).map_err(|_| "Not a Cookie link.")?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, &secret(team)?);
    hmac::verify(&key, body.as_bytes(), &tag).map_err(|_| "That link isn't one Cookie made.")?;
    let link: Link = serde_json::from_slice(&base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(body).map_err(|_| "Not a Cookie link.")?).map_err(|_| "Not a Cookie link.")?;
    if link.e < now {
        return Err("That link has expired; open the file from the chat again.".into());
    }
    Ok(link)
}

fn url_for(team: &Team, link: &Link) -> Result<String, String> {
    Ok(format!("/f/{}", sign(team, link)?))
}

/* ─────────────── serving ─────────────── */

/// What a link answers: the whole file, part of it, or why not.
pub struct Served {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub file: Option<(PathBuf, u64, u64)>,
    pub body: Vec<u8>,
}

impl Served {
    fn error(status: u16, msg: &str) -> Self {
        Served { status, headers: vec![("content-type".into(), "text/plain; charset=utf-8".into())], file: None, body: msg.as_bytes().to_vec() }
    }

    /// The bytes, read now (for the app's own file address, which answers from memory).
    pub fn read(self) -> (u16, Vec<(String, String)>, Vec<u8>) {
        match self.file {
            Some((path, start, len)) => {
                use std::io::{Read, Seek, SeekFrom};
                let mut out = Vec::with_capacity(len as usize);
                let ok = std::fs::File::open(&path).and_then(|mut f| {
                    f.seek(SeekFrom::Start(start))?;
                    f.take(len).read_to_end(&mut out)
                });
                match ok {
                    Ok(_) => (self.status, self.headers, out),
                    Err(e) => (500, vec![], e.to_string().into_bytes()),
                }
            }
            None => (self.status, self.headers, self.body),
        }
    }
}

/// `bytes=a-b`, `bytes=a-`, `bytes=-n` as `(start, len)` within `size`.
pub fn range_of(header: Option<&str>, size: u64) -> Option<Result<(u64, u64), ()>> {
    let spec = header?.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (a, b) = first.split_once('-')?;
    let r = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        if n == 0 || size == 0 {
            return Some(Err(()));
        }
        let n = n.min(size);
        (size - n, n)
    } else {
        let start: u64 = a.parse().ok()?;
        if start >= size {
            return Some(Err(()));
        }
        let end = if b.is_empty() { size - 1 } else { b.parse::<u64>().ok()?.min(size - 1) };
        if end < start {
            return Some(Err(()));
        }
        (start, end - start + 1)
    };
    Some(Ok(r))
}

fn disposition(name: &str, download: bool) -> String {
    let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || ".-_ ".contains(c) { c } else { '_' }).collect();
    let enc: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"._-".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("{}; filename=\"{safe}\"; filename*=UTF-8''{enc}", if download { "attachment" } else { "inline" })
}

impl Team {
    /// Answer a file link: checks it, then the file (with its byte range when asked).
    pub fn serve_link(&self, token: &str, range: Option<&str>, download: bool) -> Served {
        let link = match verify(self, token, crate::util::now()) {
            Ok(l) => l,
            Err(e) => return Served::error(403, &e),
        };
        let real = if link.k.as_deref() == Some("replay") {
            match crate::util::inside(&self.paths.agent(&link.a).join("replays"), &link.p) {
                Some(p) => p,
                None => return Served::error(404, "Not found."),
            }
        } else if link.r {
            match crate::util::inside(&self.drawings(&link.a), &link.p) {
                Some(p) => p,
                None => return Served::error(404, "Not found."),
            }
        } else {
            match self.chat_file_path(&link.a, &link.p) {
                Ok(p) => p,
                Err(e) => return Served::error(404, &e),
            }
        };
        let size = match std::fs::metadata(&real) {
            Ok(m) if m.is_file() => m.len(),
            _ => return Served::error(404, "That file isn't there any more."),
        };
        let name = real.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let media = media_type(&real);
        let mut headers = vec![
            ("content-type".to_string(), media.to_string()),
            ("accept-ranges".into(), "bytes".into()),
            ("x-content-type-options".into(), "nosniff".into()),
            // Opened on its own, a page or an SVG runs nothing and reaches nothing.
            ("content-security-policy".into(), "sandbox; default-src 'none'; img-src 'self' data:; media-src 'self'; style-src 'unsafe-inline'; font-src data:".into()),
            ("cache-control".into(), "private, max-age=300".into()),
            ("content-disposition".into(), disposition(&name, download)),
            ("referrer-policy".into(), "no-referrer".into()),
        ];
        match range_of(range, size) {
            Some(Ok((start, len))) => {
                let len = len.min(RANGE_MAX);
                headers.push(("content-range".into(), format!("bytes {start}-{}/{size}", start + len - 1)));
                headers.push(("content-length".into(), len.to_string()));
                Served { status: 206, headers, file: Some((real, start, len)), body: Vec::new() }
            }
            Some(Err(())) => {
                headers.push(("content-range".into(), format!("bytes */{size}")));
                Served { status: 416, headers, file: None, body: Vec::new() }
            }
            None => {
                headers.push(("content-length".into(), size.to_string()));
                Served { status: 200, headers, file: Some((real, 0, size)), body: Vec::new() }
            }
        }
    }

    /// Where an agent's drawings are kept (`<root>/drawings/<agent>`).
    fn drawings(&self, agent: &str) -> PathBuf {
        let a: String = agent.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
        self.paths.root.join("drawings").join(a)
    }

    /// A link to look at a file, `secs` long.
    pub fn file_link(&self, agent: &str, spec: &str, secs: u64) -> Result<String, String> {
        url_for(self, &Link { a: agent.into(), p: spec.into(), r: false, k: None, e: crate::util::now() + secs })
    }

    fn drawing_link(&self, agent: &str, rel: &str) -> Result<String, String> {
        url_for(self, &Link { a: agent.into(), p: rel.into(), r: true, k: None, e: crate::util::now() + VIEW_SECS })
    }

    /// A link to something kept with a job (its replay's pictures).
    pub(crate) fn replay_link(&self, agent: &str, rel: &str) -> Result<String, String> {
        url_for(self, &Link { a: agent.into(), p: rel.into(), r: false, k: Some("replay".into()), e: crate::util::now() + VIEW_SECS })
    }
}

/// The media type a file is served as (what browsers need to show it, never to run it).
pub fn media_type(p: &Path) -> &'static str {
    let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "m4a" | "aac" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "flac" => "audio/flac",
        "pdf" => "application/pdf",
        "csv" => "text/csv; charset=utf-8",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        // Text of every kind (a page's source, code, data) is served as plain text: shown, never run.
        "txt" | "md" | "markdown" | "json" | "yaml" | "yml" | "toml" | "log" | "html" | "htm" | "xml" | "ics" | "tsv" | "js" | "ts" | "py" | "rs" | "css" | "sh" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/* ─────────────── what a file is ─────────────── */

/// Files read as text in the viewer.
fn texty(p: &Path) -> bool {
    let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "txt" | "md" | "markdown" | "json" | "yaml" | "yml" | "toml" | "log" | "html" | "htm" | "xml" | "ics" | "csv" | "tsv" | "js" | "ts" | "tsx" | "jsx" | "py" | "rs" | "go" | "java" | "c" | "h" | "cpp" | "css" | "sh" | "sql" | "rb" | "swift" | "kt")
}

/// Office files LibreOffice turns into a PDF.
fn office(p: &Path) -> bool {
    let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "ppt" | "pptx" | "pps" | "ppsx" | "odp" | "key" | "doc" | "docx" | "odt" | "rtf" | "pages" | "xls" | "xlsx" | "ods" | "numbers")
}

fn sheet_ext(p: &Path) -> bool {
    let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "csv" | "tsv" | "xlsx" | "xlsm" | "xls" | "ods")
}

/// The kind the canvas draws it as (finer than the chat's: code and pages apart from text).
pub fn view_of(p: &Path) -> &'static str {
    let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "md" | "markdown" => "page",
        "html" | "htm" => "web",
        "csv" | "tsv" => "sheet",
        "json" | "yaml" | "yml" | "toml" | "xml" | "js" | "ts" | "tsx" | "jsx" | "py" | "rs" | "go" | "java" | "c" | "h" | "cpp" | "css" | "sh" | "sql" | "rb" | "swift" | "kt" => "code",
        _ => match kind_of(p).0 {
            "slides" => "slides",
            "document" => "document",
            "sheet" => "sheet",
            "pdf" => "pdf",
            "image" => "image",
            "video" => "video",
            "audio" => "audio",
            "text" => "text",
            _ => "file",
        },
    }
}

/// A program the drawing uses, if this computer has it.
fn program(names: &[&str]) -> Option<PathBuf> {
    let extra = ["/Applications/LibreOffice.app/Contents/MacOS", "/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/lib/libreoffice/program"];
    for name in names {
        for dir in std::env::var("PATH").unwrap_or_default().split(':').chain(extra) {
            let p = Path::new(dir).join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn soffice() -> Option<PathBuf> {
    program(&["soffice", "libreoffice"])
}

/// What this computer can draw: the viewer offers what it can.
pub fn abilities() -> Value {
    json!({
        "office": soffice().is_some(),
        "pages": program(&["pdftoppm"]).is_some(),
        "poster": program(&["ffmpeg"]).is_some(),
        "quicklook": cfg!(target_os = "macos") && Path::new("/usr/bin/qlmanage").exists(),
    })
}

impl Team {
    /// Everything the canvas needs to show a file: what it is, a link to it, its text when it is
    /// text, and what more can be drawn from it.
    pub fn thing(&self, agent: &str, path: &str) -> Result<Value, String> {
        let real = self.chat_file_path(agent, path)?;
        let meta = std::fs::metadata(&real).map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Err("That's a folder, not a file.".into());
        }
        let spec = self.spec_of(agent, &real);
        let view = view_of(&real);
        let text = (texty(&real) && meta.len() <= TEXT_MAX).then(|| std::fs::read_to_string(&real).ok()).flatten();
        let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
        let world = spec.strip_prefix("world:").and_then(|r| r.split_once('/')).map(|(id, _)| id.split('@').next().unwrap_or(id).to_string());
        let (kind, _) = kind_of(&real);
        Ok(json!({
            "name": real.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            "spec": spec,
            "path": real.to_string_lossy(),
            "size": meta.len(),
            "modified": modified,
            "kind": kind,
            "view": view,
            "media_type": media_type(&real),
            "url": self.file_link(agent, &spec, VIEW_SECS)?,
            "download": format!("{}?dl=1", self.file_link(agent, &spec, VIEW_SECS)?),
            "text": text,
            "world": world,
            "can": {
                "pdf": office(&real) && soffice().is_some(),
                "pages": (office(&real) && soffice().is_some() || view == "pdf") && program(&["pdftoppm"]).is_some(),
                "table": sheet_ext(&real),
                "poster": view == "video" && program(&["ffmpeg"]).is_some(),
                "thumb": matches!(view, "image") || ((office(&real) || view == "pdf" || view == "video") && (program(&["pdftoppm"]).is_some() || abilities()["quicklook"] == true)),
                "versions": world.is_some(),
                "deck": world.is_some() && matches!(view, "slides" | "web") && (real.extension().is_some_and(|e| e.eq_ignore_ascii_case("pptx")) || parallax::engines::slides::source_path(&real).is_some_and(|p| p.is_file()) || view == "slides"),
            },
            "live": self.live_of(agent, &real).map(|l| json!({"id": l.id, "every_minutes": l.every_minutes, "last_ok": l.last_ok, "last_error": l.last_error, "rows": l.rows, "sql": l.sql})),
        }))
    }

    /// The stable name of a file the agent may read: `world:<id>/<path>` inside its worlds, else its path.
    fn spec_of(&self, agent: &str, real: &Path) -> String {
        for (id, files) in self.own_worlds(agent) {
            if let Ok(rel) = real.strip_prefix(&files) {
                return format!("world:{id}/{}", rel.to_string_lossy());
            }
        }
        real.to_string_lossy().into_owned()
    }

    /// Draw something from a file: `pdf` (slides and documents as a PDF), `pages` (each page or
    /// slide as a picture), `thumb` (a first look), `poster` (a video's frame), `table` (a sheet's rows).
    pub async fn draw(&self, agent: &str, path: &str, what: &str) -> Result<Value, String> {
        let real = self.chat_file_path(agent, path)?;
        let meta = std::fs::metadata(&real).map_err(|e| e.to_string())?;
        let stamp = {
            let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
            let h = Sha256::digest(format!("{}\n{}\n{modified}", real.display(), meta.len()).as_bytes());
            h.iter().take(12).map(|b| format!("{b:02x}")).collect::<String>()
        };
        let dir = self.drawings(agent).join(&stamp);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let link = |rel: String| self.drawing_link(agent, &format!("{stamp}/{rel}"));
        match what {
            "pdf" => {
                let pdf = self.as_pdf(&real, &dir).await?;
                Ok(json!({"url": if pdf == real { self.file_link(agent, &self.spec_of(agent, &real), VIEW_SECS)? } else { link("doc.pdf".into())? }}))
            }
            "pages" => {
                let pdf = self.as_pdf(&real, &dir).await?;
                let pages = pages_of(&pdf, &dir.join("pages"), 1600).await?;
                let urls: Result<Vec<String>, String> = pages.iter().map(|n| link(format!("pages/{n}"))).collect();
                Ok(json!({"pages": urls?, "count": pages.len()}))
            }
            "thumb" => {
                let view = view_of(&real);
                if view == "image" {
                    return Ok(json!({"url": self.file_link(agent, &self.spec_of(agent, &real), VIEW_SECS)?}));
                }
                let out = dir.join("thumb.png");
                if !out.exists() {
                    if view == "video" && program(&["ffmpeg"]).is_some() {
                        poster(&real, &out).await?;
                    } else if (view == "pdf" || office(&real)) && program(&["pdftoppm"]).is_some() && (view == "pdf" || soffice().is_some()) {
                        let pdf = self.as_pdf(&real, &dir).await?;
                        first_page(&pdf, &out, 720).await?;
                    } else {
                        quicklook(&real, &dir, 720).await?;
                    }
                }
                Ok(json!({"url": link("thumb.png".into())?}))
            }
            "poster" => {
                let out = dir.join("poster.jpg");
                if !out.exists() {
                    poster(&real, &out).await?;
                }
                Ok(json!({"url": link("poster.jpg".into())?}))
            }
            "table" => tokio::task::spawn_blocking(move || table_of(&real)).await.map_err(|e| e.to_string())?,
            _ => Err(format!("Cookie doesn't draw `{what}`.")),
        }
    }

    /// The file as a PDF: itself, or LibreOffice's (one at a time, each in its own profile).
    async fn as_pdf(&self, real: &Path, dir: &Path) -> Result<PathBuf, String> {
        if view_of(real) == "pdf" {
            return Ok(real.to_path_buf());
        }
        if !office(real) {
            return Err("Only slides, documents and sheets become a PDF.".into());
        }
        let out = dir.join("doc.pdf");
        if out.exists() {
            return Ok(out);
        }
        let soffice = soffice().ok_or("Showing slides and documents here needs LibreOffice on the team's computer.")?;
        static ONE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let _turn = ONE.acquire().await.map_err(|e| e.to_string())?;
        if out.exists() {
            return Ok(out);
        }
        let work = dir.join("lo");
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
        let profile = format!("-env:UserInstallation=file://{}", work.join("profile").display());
        let mut cmd = tokio::process::Command::new(&soffice);
        cmd.arg(&profile).args(["--headless", "--norestore", "--nolockcheck", "--convert-to", "pdf", "--outdir"]).arg(&work).arg(real).kill_on_drop(true);
        let run = tokio::time::timeout(Duration::from_secs(RENDER_SECS), cmd.output()).await.map_err(|_| "Turning it into a PDF took too long.")?.map_err(|e| e.to_string())?;
        let made = std::fs::read_dir(&work).ok().into_iter().flatten().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "pdf"));
        match made {
            Some(p) => {
                std::fs::rename(&p, &out).map_err(|e| e.to_string())?;
                let _ = std::fs::remove_dir_all(&work);
                Ok(out)
            }
            None => Err(format!("LibreOffice couldn't read it: {}", String::from_utf8_lossy(&run.stderr).lines().last().unwrap_or("no reason given"))),
        }
    }
}

/// Each page of a PDF as a PNG `width` wide, numbered in order; drawn once.
async fn pages_of(pdf: &Path, out: &Path, width: u32) -> Result<Vec<String>, String> {
    let done = out.join(".done");
    if !done.exists() {
        let tool = program(&["pdftoppm"]).ok_or("Showing pages needs Poppler (pdftoppm) on the team's computer.")?;
        let _ = std::fs::remove_dir_all(out);
        std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
        let mut cmd = tokio::process::Command::new(tool);
        cmd.args(["-png", "-scale-to-x", &width.to_string(), "-scale-to-y", "-1", "-l", &PAGES_MAX.to_string()]).arg(pdf).arg(out.join("p")).kill_on_drop(true);
        let r = tokio::time::timeout(Duration::from_secs(RENDER_SECS), cmd.output()).await.map_err(|_| "Drawing the pages took too long.")?.map_err(|e| e.to_string())?;
        if !r.status.success() {
            return Err(format!("The pages couldn't be drawn: {}", String::from_utf8_lossy(&r.stderr).lines().next().unwrap_or("")));
        }
        std::fs::write(&done, b"").map_err(|e| e.to_string())?;
    }
    let mut pages: Vec<String> = std::fs::read_dir(out).map_err(|e| e.to_string())?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("p-") && n.ends_with(".png")).collect();
    // p-1.png … p-10.png, or p-01.png: by the number.
    pages.sort_by_key(|n| n.trim_start_matches("p-").trim_end_matches(".png").parse::<u32>().unwrap_or(0));
    Ok(pages)
}

async fn first_page(pdf: &Path, out: &Path, width: u32) -> Result<(), String> {
    let tool = program(&["pdftoppm"]).ok_or("No Poppler here.")?;
    let stem = out.with_extension("");
    let mut cmd = tokio::process::Command::new(tool);
    cmd.args(["-png", "-singlefile", "-f", "1", "-l", "1", "-scale-to-x", &width.to_string(), "-scale-to-y", "-1"]).arg(pdf).arg(&stem).kill_on_drop(true);
    let r = tokio::time::timeout(Duration::from_secs(60), cmd.output()).await.map_err(|_| "Too slow.")?.map_err(|e| e.to_string())?;
    if r.status.success() && out.exists() {
        Ok(())
    } else {
        Err("The first page couldn't be drawn.".into())
    }
}

async fn poster(video: &Path, out: &Path) -> Result<(), String> {
    let tool = program(&["ffmpeg"]).ok_or("A video's picture needs ffmpeg on the team's computer.")?;
    let mut cmd = tokio::process::Command::new(tool);
    cmd.args(["-nostdin", "-loglevel", "error", "-y", "-ss", "1", "-i"]).arg(video).args(["-frames:v", "1", "-vf", "scale=960:-2"]).arg(out).kill_on_drop(true);
    let r = tokio::time::timeout(Duration::from_secs(60), cmd.output()).await.map_err(|_| "Too slow.")?.map_err(|e| e.to_string())?;
    if r.status.success() && out.exists() {
        return Ok(());
    }
    // A clip shorter than a second: its first frame.
    let mut cmd = tokio::process::Command::new(program(&["ffmpeg"]).unwrap_or_default());
    cmd.args(["-nostdin", "-loglevel", "error", "-y", "-i"]).arg(video).args(["-frames:v", "1", "-vf", "scale=960:-2"]).arg(out).kill_on_drop(true);
    let r = cmd.output().await.map_err(|e| e.to_string())?;
    if r.status.success() && out.exists() {
        Ok(())
    } else {
        Err("The video's picture couldn't be made.".into())
    }
}

/// macOS Quick Look's first look (slides, documents, PDFs, videos), as `thumb.png` in `dir`.
async fn quicklook(file: &Path, dir: &Path, size: u32) -> Result<(), String> {
    if !(cfg!(target_os = "macos") && Path::new("/usr/bin/qlmanage").exists()) {
        return Err("No first look can be drawn on this computer.".into());
    }
    let tmp = dir.join("ql");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let mut cmd = tokio::process::Command::new("/usr/bin/qlmanage");
    cmd.args(["-t", "-s", &size.to_string(), "-o"]).arg(&tmp).arg(file).kill_on_drop(true);
    let _ = tokio::time::timeout(Duration::from_secs(30), cmd.output()).await;
    let made = std::fs::read_dir(&tmp).ok().into_iter().flatten().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "png"));
    let r = match made {
        Some(p) => std::fs::rename(p, dir.join("thumb.png")).map_err(|e| e.to_string()),
        None => Err("Quick Look couldn't draw it.".into()),
    };
    let _ = std::fs::remove_dir_all(&tmp);
    r
}

/* ─────────────── sheets ─────────────── */

/// A sheet's rows: CSV and TSV by their own rules, Excel and OpenDocument through calamine.
pub fn table_of(p: &Path) -> Result<Value, String> {
    let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if ext == "csv" || ext == "tsv" {
        let bytes = std::fs::read(p).map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim_start_matches('\u{feff}');
        let sep = if ext == "tsv" { '\t' } else { sniff_sep(text) };
        let (rows, total) = parse_delimited(text, sep, ROWS_MAX);
        return Ok(json!({"sheets": [sheet_json("Sheet 1", rows, total)]}));
    }
    use calamine::Reader;
    let mut wb = calamine::open_workbook_auto(p).map_err(|e| format!("The sheet couldn't be read: {e}"))?;
    let names = wb.sheet_names().to_vec();
    let mut sheets = Vec::new();
    for name in names.iter().take(20) {
        let Ok(range) = wb.worksheet_range(name) else { continue };
        let total = range.height();
        let rows: Vec<Vec<String>> = range.rows().take(ROWS_MAX).map(|r| r.iter().take(COLS_MAX).map(cell_text).collect()).collect();
        sheets.push(sheet_json(name, rows, total));
    }
    if sheets.is_empty() {
        return Err("The workbook has no sheets Cookie can read.".into());
    }
    Ok(json!({"sheets": sheets}))
}

fn cell_text(c: &calamine::Data) -> String {
    use calamine::Data;
    match c {
        Data::Empty => String::new(),
        Data::String(s) => s.clone(),
        Data::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                format!("{f}")
            }
        }
        Data::Int(i) => i.to_string(),
        Data::Bool(b) => b.to_string(),
        Data::DateTime(d) => d.as_datetime().map(|t| t.format("%Y-%m-%d %H:%M").to_string().trim_end_matches(" 00:00").to_string()).unwrap_or_else(|| d.to_string()),
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        Data::Error(e) => format!("#{e:?}"),
    }
}

fn sheet_json(name: &str, mut rows: Vec<Vec<String>>, total: usize) -> Value {
    // Trailing empty columns and rows say nothing.
    while rows.last().is_some_and(|r| r.iter().all(|c| c.trim().is_empty())) {
        rows.pop();
    }
    let width = rows.iter().map(|r| r.iter().rposition(|c| !c.trim().is_empty()).map_or(0, |i| i + 1)).max().unwrap_or(0).min(COLS_MAX);
    for r in &mut rows {
        r.resize(width, String::new());
    }
    json!({"name": name, "rows": rows, "total_rows": total.max(rows.len()), "cut": total > ROWS_MAX})
}

fn sniff_sep(text: &str) -> char {
    let head: String = text.lines().take(5).collect::<Vec<_>>().join("\n");
    [',', ';', '\t', '|'].into_iter().max_by_key(|c| head.matches(*c).count()).unwrap_or(',')
}

/// RFC 4180: quoted fields, doubled quotes, separators and newlines inside quotes.
pub fn parse_delimited(text: &str, sep: char, max_rows: usize) -> (Vec<Vec<String>>, usize) {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut total = 0usize;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.is_empty() {
            quoted = true;
        } else if c == sep {
            row.push(std::mem::take(&mut field));
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            total += 1;
            if rows.len() < max_rows {
                rows.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
        } else {
            field.push(c);
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        total += 1;
        if rows.len() < max_rows {
            rows.push(row);
        }
    }
    (rows, total)
}

/* ─────────────── versions ─────────────── */

impl Team {
    /// How a file in a world looked at each checkpoint where it changed, newest first, and now.
    pub fn versions(&self, agent: &str, path: &str) -> Result<Value, String> {
        let real = self.chat_file_path(agent, path)?;
        let spec = self.spec_of(agent, &real);
        let Some(rest) = spec.strip_prefix("world:") else { return Ok(json!({"versions": []})) };
        let (id, rel) = rest.split_once('/').ok_or("Not a world file.")?;
        let px = self.parallax()?;
        let digest = |p: &Path| std::fs::read(p).ok().map(|b| Sha256::digest(&b).to_vec());
        let now = digest(&real);
        let mut seen: Vec<Vec<u8>> = now.iter().cloned().collect();
        let mut out = vec![json!({"checkpoint": null, "at": std::fs::metadata(&real).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()), "what": "Now", "spec": spec, "url": self.file_link(agent, &spec, VIEW_SECS)?})];
        let mut events: Vec<_> = px.worlds.timeline(id).into_iter().filter(|e| e.checkpoint.is_some() && e.kind == "checkpoint").collect();
        events.sort_by(|a, b| b.at.cmp(&a.at));
        for e in events.into_iter().take(50) {
            let n = e.checkpoint.unwrap_or_default();
            let Ok(base) = px.worlds.checkpoint_files(id, n) else { continue };
            let Some(old) = crate::util::inside(&base, rel).filter(|p| p.is_file()) else { continue };
            let Some(d) = digest(&old) else { continue };
            if seen.contains(&d) {
                continue;
            }
            seen.push(d);
            let vspec = format!("world:{id}@{n}/{rel}");
            out.push(json!({"checkpoint": n, "at": e.at, "what": e.what, "spec": vspec, "url": self.file_link(agent, &vspec, VIEW_SECS)?}));
        }
        // The same file in the world's copies (forks, branches) and in the world it was copied from.
        let here = px.worlds.get(id).ok();
        for w in px.worlds.list() {
            let related = w.owner == agent && w.id != id && (w.parent.as_deref() == Some(id) || here.as_ref().and_then(|h| h.parent.as_deref()) == Some(w.id.as_str()));
            if !related {
                continue;
            }
            let Ok(base) = px.worlds.files(&w.id) else { continue };
            let Some(other) = crate::util::inside(&base, rel).filter(|p| p.is_file()) else { continue };
            let Some(d) = digest(&other) else { continue };
            if seen.contains(&d) {
                continue;
            }
            seen.push(d);
            let ospec = format!("world:{}/{rel}", w.id);
            let at = std::fs::metadata(&other).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs());
            let what = if w.parent.as_deref() == Some(id) { format!("In the copy “{}”", w.name) } else { format!("In “{}”, where this was copied from", w.name) };
            out.push(json!({"checkpoint": null, "branch": w.id, "at": at, "what": what, "spec": ospec, "url": self.file_link(agent, &ospec, VIEW_SECS)?}));
        }
        Ok(json!({"versions": out}))
    }

    /// Two versions side by side: what the viewer needs to show them together and mark what
    /// changed. Pages (slides, PDFs, documents) come with a fingerprint each, so a changed slide
    /// is found without anyone looking; sheets come as rows, text as text, pictures as links.
    pub async fn compare_versions(&self, agent: &str, a: &str, b: &str) -> Result<Value, String> {
        let (ta, tb) = (self.thing(agent, a)?, self.thing(agent, b)?);
        let view = ta["view"].as_str().unwrap_or("file").to_string();
        let side = |t: &Value| json!({"spec": t["spec"], "name": t["name"], "url": t["url"], "size": t["size"], "modified": t["modified"], "text": t["text"]});
        let mut out = json!({"view": view, "a": side(&ta), "b": side(&tb)});
        match view.as_str() {
            "slides" | "pdf" | "document" => {
                for (key, spec) in [("a", a), ("b", b)] {
                    let d = self.draw(agent, spec, "pages").await?;
                    let real = self.chat_file_path(agent, spec)?;
                    let stamp = self.page_prints(agent, &real)?;
                    out[key]["pages"] = d["pages"].clone();
                    out[key]["prints"] = json!(stamp);
                }
            }
            "sheet" => {
                out["a"]["table"] = self.draw(agent, a, "table").await?;
                out["b"]["table"] = self.draw(agent, b, "table").await?;
            }
            _ => {}
        }
        Ok(out)
    }

    /// A fingerprint of each drawn page of a file (its PNG's SHA-256, short), in order.
    fn page_prints(&self, agent: &str, real: &Path) -> Result<Vec<String>, String> {
        let meta = std::fs::metadata(real).map_err(|e| e.to_string())?;
        let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
        let h = Sha256::digest(format!("{}\n{}\n{modified}", real.display(), meta.len()).as_bytes());
        let stamp: String = h.iter().take(12).map(|b| format!("{b:02x}")).collect();
        let dir = self.drawings(agent).join(stamp).join("pages");
        let mut pages: Vec<(u32, PathBuf)> = std::fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten().filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            let k = n.strip_prefix("p-")?.strip_suffix(".png")?.parse::<u32>().ok()?;
            Some((k, e.path()))
        }).collect();
        pages.sort_by_key(|(k, _)| *k);
        Ok(pages.into_iter().map(|(_, p)| std::fs::read(&p).map(|b| Sha256::digest(&b).iter().take(8).map(|x| format!("{x:02x}")).collect()).unwrap_or_default()).collect())
    }

    /// Put back how a file was at checkpoint `n`: the present is kept first as a checkpoint, so
    /// restoring is itself undone by rewinding to it.
    pub fn restore_version(&self, agent: &str, path: &str, n: u64) -> Result<Value, String> {
        let real = self.chat_file_path(agent, path)?;
        let spec = self.spec_of(agent, &real);
        let rest = spec.strip_prefix("world:").ok_or("Only a file in a world has versions.")?;
        let (id, rel) = rest.split_once('/').ok_or("Not a world file.")?;
        let old = self.chat_file_path(agent, &format!("world:{id}@{n}/{rel}"))?;
        let px = self.parallax()?;
        let undo = px.worlds.checkpoint(id, &format!("Before restoring {rel} as it was at checkpoint {n}"))?;
        std::fs::copy(&old, &real).map_err(|e| e.to_string())?;
        // A deck keeps the deck it was made from beside it: that goes back too, or (when that
        // version had none) goes, so the deck is read from the world's history again.
        if let (Some(old_src), Some(src)) = (parallax::engines::slides::source_path(&old), parallax::engines::slides::source_path(&real)) {
            if old_src.is_file() {
                std::fs::copy(&old_src, &src).map_err(|e| e.to_string())?;
            } else if let Some(deck) = self.deck_in_history(id, rel, Some(n)) {
                // That version kept none: the deck it was made from, as the history had it then.
                std::fs::write(&src, serde_json::to_vec_pretty(&deck).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            } else if src.is_file() {
                std::fs::remove_file(&src).map_err(|e| e.to_string())?;
            }
        }
        Ok(json!({"restored": rel, "from_checkpoint": n, "undo_checkpoint": undo, "world": id}))
    }

    /// A link the person can send: a week long, on the team's public address.
    pub async fn share_link(&self, agent: &str, path: &str) -> Result<Value, String> {
        let base = self.settings().await.server.public_url.ok_or("Sharing a file needs your team online: it has no public address (Settings → Connections → Sharing).")?;
        let real = self.chat_file_path(agent, path)?;
        let spec = self.spec_of(agent, &real);
        let link = self.file_link(agent, &spec, SHARE_SECS)?;
        Ok(json!({"url": format!("{}{link}", base.trim_end_matches('/')), "expires_in_days": SHARE_SECS / 86_400}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn team() -> (tempfile::TempDir, std::sync::Arc<Team>) {
        let dir = tempfile::tempdir().unwrap();
        let t = Team::open(dir.path()).unwrap();
        (dir, t)
    }

    #[test]
    fn a_link_opens_only_as_signed_and_only_until_it_ends() {
        let (_d, t) = team();
        let link = Link { a: "anna".into(), p: "/x/deck.pptx".into(), r: false, k: None, e: 2_000 };
        let tok = sign(&t, &link).unwrap();
        assert_eq!(verify(&t, &tok, 1_000).unwrap(), link);
        assert!(verify(&t, &tok, 2_001).unwrap_err().contains("expired"));
        // Another agent's name, or another file, breaks the signature.
        let (body, tag) = tok.split_once('.').unwrap();
        let forged = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(serde_json::to_vec(&Link { a: "ben".into(), ..link.clone() }).unwrap());
        assert!(verify(&t, &format!("{forged}.{tag}"), 1_000).is_err());
        assert!(verify(&t, &format!("{body}.AAAA"), 1_000).is_err());
        // Another team's key opens nothing.
        let (_d2, other) = team();
        assert!(verify(&other, &tok, 1_000).is_err());
    }

    #[test]
    fn ranges_are_read_as_browsers_send_them() {
        assert_eq!(range_of(Some("bytes=0-99"), 1000), Some(Ok((0, 100))));
        assert_eq!(range_of(Some("bytes=900-"), 1000), Some(Ok((900, 100))));
        assert_eq!(range_of(Some("bytes=-100"), 1000), Some(Ok((900, 100))));
        assert_eq!(range_of(Some("bytes=0-5000"), 1000), Some(Ok((0, 1000))));
        assert_eq!(range_of(Some("bytes=1000-"), 1000), Some(Err(())));
        assert_eq!(range_of(None, 1000), None);
        assert_eq!(range_of(Some("items=0-1"), 1000), None);
    }

    #[test]
    fn a_link_serves_the_file_in_pieces_and_never_as_something_that_runs() {
        let (_d, t) = team();
        let work = t.paths.work("anna");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("clip.mp4"), vec![7u8; 1000]).unwrap();
        std::fs::write(work.join("page.html"), "<script>alert(1)</script>").unwrap();
        let link = t.file_link("anna", "clip.mp4", 60).unwrap();
        let tok = link.trim_start_matches("/f/");
        let s = t.serve_link(tok, Some("bytes=10-19"), false);
        assert_eq!(s.status, 206);
        let (_, headers, body) = s.read();
        assert_eq!(body, vec![7u8; 10]);
        assert!(headers.iter().any(|(k, v)| k == "content-range" && v == "bytes 10-19/1000"));
        assert!(headers.iter().any(|(k, v)| k == "content-type" && v == "video/mp4"));
        let page = t.file_link("anna", "page.html", 60).unwrap();
        let (status, headers, _) = t.serve_link(page.trim_start_matches("/f/"), None, false).read();
        assert_eq!(status, 200);
        assert!(headers.iter().any(|(k, v)| k == "content-type" && v.starts_with("text/plain")), "a page is served as text");
        assert!(headers.iter().any(|(k, v)| k == "content-security-policy" && v.starts_with("sandbox")));
        assert!(headers.iter().any(|(k, v)| k == "x-content-type-options" && v == "nosniff"));
        // A file the agent may no longer read: the link opens nothing.
        std::fs::remove_file(work.join("clip.mp4")).unwrap();
        assert_eq!(t.serve_link(tok, None, false).status, 404);
        assert_eq!(t.serve_link("garbage", None, false).status, 403);
    }

    #[test]
    fn sheets_read_quotes_separators_and_newlines() {
        let (rows, total) = parse_delimited("name,note\n\"Ann, Jr.\",\"said \"\"hi\"\"\"\nBen,\"two\nlines\"\n", ',', 100);
        assert_eq!(total, 3);
        assert_eq!(rows, vec![vec!["name", "note"], vec!["Ann, Jr.", "said \"hi\""], vec!["Ben", "two\nlines"]]);
        assert_eq!(sniff_sep("a;b;c\n1;2;3"), ';');
        let (rows, total) = parse_delimited("a\nb\nc\nd\n", ',', 2);
        assert_eq!((rows.len(), total), (2, 4), "cut at the most shown, the total still counted");
    }

    #[test]
    fn an_excel_workbook_reads_as_sheets() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.xlsx");
        let v = table_of(&p).unwrap();
        let s = &v["sheets"][0];
        assert_eq!(s["rows"][0], json!(["Region", "Q3 revenue", "Closed"]));
        assert_eq!(s["rows"][1], json!(["North", "1200", "2026-09-30"]));
    }

    #[test]
    fn files_are_drawn_as_what_they_are() {
        assert_eq!(view_of(Path::new("d.pptx")), "slides");
        assert_eq!(view_of(Path::new("d.key")), "slides");
        assert_eq!(view_of(Path::new("r.docx")), "document");
        assert_eq!(view_of(Path::new("q.xlsx")), "sheet");
        assert_eq!(view_of(Path::new("q.csv")), "sheet");
        assert_eq!(view_of(Path::new("a.md")), "page");
        assert_eq!(view_of(Path::new("a.html")), "web");
        assert_eq!(view_of(Path::new("main.rs")), "code");
        assert_eq!(view_of(Path::new("c.mov")), "video");
        assert_eq!(view_of(Path::new("x.bin")), "file");
    }

    #[test]
    fn a_world_file_is_found_by_its_name_and_has_versions() {
        let (_d, t) = team();
        let px = t.parallax().unwrap();
        let w = px.worlds.create("slides", None, "anna").unwrap();
        let files = px.worlds.files(&w.id).unwrap();
        std::fs::write(files.join("deck.md"), "v1").unwrap();
        px.worlds.checkpoint(&w.id, "first draft").unwrap();
        std::fs::write(files.join("deck.md"), "v2").unwrap();
        // The agent named it by its bare name: found in its world.
        let th = t.thing("anna", "deck.md").unwrap();
        assert_eq!(th["spec"], format!("world:{}/deck.md", w.id));
        assert_eq!(th["text"], "v2");
        assert!(t.thing("ben", "deck.md").is_err(), "another agent's world is not reachable");
        assert!(t.thing("ben", &format!("world:{}/deck.md", w.id)).is_err());
        let v = t.versions("anna", "deck.md").unwrap();
        let list = v["versions"].as_array().unwrap();
        assert_eq!(list.len(), 2, "now and the first draft");
        assert_eq!(list[1]["what"], "first draft");
        let old = t.thing("anna", list[1]["spec"].as_str().unwrap()).unwrap();
        assert_eq!(old["text"], "v1");
        let r = t.restore_version("anna", "deck.md", list[1]["checkpoint"].as_u64().unwrap()).unwrap();
        assert_eq!(std::fs::read_to_string(files.join("deck.md")).unwrap(), "v1");
        // Restoring kept the present: rewinding to it brings v2 back.
        px.worlds.rewind(&w.id, r["undo_checkpoint"].as_u64().unwrap()).unwrap();
        assert_eq!(std::fs::read_to_string(files.join("deck.md")).unwrap(), "v2");
        // A copy of the world (a fork) with its own version of the file: listed beside the checkpoints.
        let fork = px.worlds.fork(&w.id, Some("bolder")).unwrap();
        std::fs::write(px.worlds.files(&fork.id).unwrap().join("deck.md"), "v3 bolder").unwrap();
        let v = t.versions("anna", &format!("world:{}/deck.md", w.id)).unwrap();
        let branch = v["versions"].as_array().unwrap().iter().find(|x| x["branch"].is_string()).expect("the fork's version");
        assert!(branch["what"].as_str().unwrap().contains("bolder"));
        assert_eq!(t.thing("anna", branch["spec"].as_str().unwrap()).unwrap()["text"], "v3 bolder");
        let made = t.made_since("anna", 0);
        assert!(made.iter().any(|m| m == &format!("world:{}/deck.md", w.id)), "{made:?}");
    }
}
