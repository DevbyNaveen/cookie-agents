//! Decks as decks, not drawings (2026-11-29).
//!
//! A deck an agent makes with Parallax's slides engine is data: a title, a
//! theme, and slides each with a layout, a title, text, bullets, columns and
//! notes. The engine keeps that data beside what it made (`.<file>.deck.json`);
//! a deck made before it did is found in the world's history (the `make` call
//! that wrote it, with its arguments). So the person can open the deck in the
//! canvas and change it as a deck (a title, a bullet, the layout, the order,
//! the theme), and saving makes the deck again through the engine, as one
//! change in the world: checkpointed first, in Versions, undoable.
//!
//! **Pointing at a part.** A slide's shapes are read from the `.pptx` itself
//! (its XML: where each box is, what it says) and matched to the deck's fields,
//! so a box the person marks on the slide becomes "slide 3, its title" or
//! "slide 3, bullet 2": what to edit in place, or exactly what to ask the agent
//! to change and nothing else.

use std::io::Read;
use std::path::Path;

use serde_json::{json, Value};

use crate::Team;

/// What the deck's text fields are called, in the order a slide shows them.
const TEXT_FIELDS: [&str; 3] = ["kicker", "title", "text"];
const LIST_FIELDS: [&str; 3] = ["bullets", "left", "right"];
const MAX_SLIDES: usize = 80;

impl Team {
    /// The deck a made deck (`.pptx` or `.html` in one of the agent's worlds) was made from.
    pub fn deck_source(&self, agent: &str, path: &str) -> Result<Value, String> {
        let (world, rel, real) = self.world_deck(agent, path)?;
        if let Some(kept) = parallax::engines::slides::source_path(&real).filter(|p| p.is_file()) {
            let deck: Value = serde_json::from_slice(&std::fs::read(&kept).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            return Ok(json!({"deck": deck, "from": "kept", "world": world, "path": rel, "siblings": siblings(&real)}));
        }
        match self.deck_in_history(&world, &rel, None) {
            Some(deck) if deck.is_object() => Ok(json!({"deck": deck, "from": "history", "world": world, "path": rel, "siblings": siblings(&real)})),
            _ => Err("This deck wasn't made from a deck Cookie knows (it was made some other way), so it can be marked and asked about, not edited here.".into()),
        }
    }

    /// The deck `rel` was last made from, in the world's history: the latest, or the latest
    /// before checkpoint `before` was taken (by order in the history, which a clock can't tie).
    pub(crate) fn deck_in_history(&self, world: &str, rel: &str, before: Option<u64>) -> Option<Value> {
        let px = self.parallax().ok()?;
        let events = px.worlds.timeline(world);
        let end = before.and_then(|n| events.iter().position(|e| e.kind == "checkpoint" && e.checkpoint == Some(n))).unwrap_or(events.len());
        events[..end].iter().rev().find_map(|e| {
            let made = e.engine.as_deref() == Some("slides") && matches!(e.action.as_deref(), Some("make") | Some("html"));
            let args = e.args.as_ref()?;
            (made && args["to"].as_str().map(|t| t.trim_start_matches("./")) == Some(rel)).then(|| args["deck"].clone()).filter(Value::is_object)
        })
    }

    /// Make the deck again from `deck`: the file opened and its sibling (the `.pptx` and the
    /// `.html` of the same name), each through the slides engine, as changes in the world.
    pub async fn deck_save(&self, agent: &str, path: &str, deck: Value) -> Result<Value, String> {
        let (world, rel, real) = self.world_deck(agent, path)?;
        let slides = deck["slides"].as_array().ok_or("A deck has slides.")?;
        if slides.is_empty() || slides.len() > MAX_SLIDES {
            return Err(format!("A deck has 1 to {MAX_SLIDES} slides."));
        }
        let px = self.parallax()?;
        let mut made = Vec::new();
        let mut targets = vec![rel.clone()];
        let dir = Path::new(&rel).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        for s in siblings(&real) {
            targets.push(if dir.is_empty() { s } else { format!("{dir}/{s}") });
        }
        let mut undo = None;
        for to in targets {
            let action = if to.ends_with(".html") { "html" } else { "make" };
            let step = parallax::Step { engine: "slides".into(), action: action.into(), args: json!({"deck": deck, "to": to}) };
            let out = px.act(&world, &step, None).await?;
            undo = undo.or(out.change.clone());
            made.push(json!({"path": to, "change": out.change, "result": out.result}));
        }
        Ok(json!({"made": made, "undo": undo, "world": world}))
    }

    /// The shapes on slide `n` (from 1) of a `.pptx`: what each says, where it is (as fractions
    /// of the slide), and which deck fields it shows when the deck is known.
    pub fn slide_shapes(&self, agent: &str, path: &str, n: usize) -> Result<Value, String> {
        let real = self.chat_file_path(agent, path)?;
        if !real.extension().is_some_and(|e| e.eq_ignore_ascii_case("pptx")) {
            return Err("Parts of a slide are read from a PowerPoint (.pptx) deck.".into());
        }
        let (size, shapes) = read_slide(&real, n)?;
        let deck = self.deck_source(agent, path).ok().map(|d| d["deck"]["slides"][n.saturating_sub(1)].clone());
        let shapes: Vec<Value> = shapes
            .into_iter()
            .map(|mut s| {
                if let Some(slide) = deck.as_ref() {
                    s["fields"] = json!(fields_for(slide, &s["paragraphs"]));
                }
                s
            })
            .collect();
        Ok(json!({"slide": n, "size": size, "shapes": shapes}))
    }

    /// A deck in one of the agent's worlds: (world, path in it, real path).
    fn world_deck(&self, agent: &str, path: &str) -> Result<(String, String, std::path::PathBuf), String> {
        let real = self.chat_file_path(agent, path)?;
        let ext = real.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if !matches!(ext.as_str(), "pptx" | "html" | "htm") {
            return Err("Only a deck (.pptx or .html) opens as a deck.".into());
        }
        for (id, files) in self.own_worlds(agent) {
            if let Ok(rel) = real.strip_prefix(&files) {
                return Ok((id, rel.to_string_lossy().into_owned(), real));
            }
        }
        Err("A deck is edited where it was made: in one of the agent's Parallax worlds.".into())
    }
}

/// The other made versions of the same deck beside it (`deck.pptx` ↔ `deck.html`), by name.
fn siblings(real: &Path) -> Vec<String> {
    let Some(stem) = real.file_stem().map(|s| s.to_string_lossy().into_owned()) else { return Vec::new() };
    let own = real.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    ["pptx", "html"]
        .into_iter()
        .filter(|e| *e != own && !(own == "htm" && *e == "html"))
        .map(|e| format!("{stem}.{e}"))
        .filter(|n| real.with_file_name(n).is_file())
        .collect()
}

fn norm(s: &str) -> String {
    s.trim().trim_start_matches(['•', '-', '–', '“', '"']).trim_end_matches(['”', '"']).split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Which of the slide's fields a shape's paragraphs show (`title`, `bullets.2`, …).
fn fields_for(slide: &Value, paragraphs: &Value) -> Vec<String> {
    let paras: Vec<String> = paragraphs.as_array().into_iter().flatten().filter_map(Value::as_str).map(norm).filter(|p| !p.is_empty()).collect();
    let mut out = Vec::new();
    for f in TEXT_FIELDS {
        if let Some(t) = slide[f].as_str().map(norm).filter(|t| !t.is_empty()) {
            if paras.iter().any(|p| *p == t || (t.len() > 12 && (p.contains(&t) || t.contains(p.as_str())))) {
                out.push(f.to_string());
            }
        }
    }
    for f in LIST_FIELDS {
        for (i, item) in slide[f].as_array().into_iter().flatten().enumerate() {
            if let Some(t) = item.as_str().map(norm).filter(|t| !t.is_empty()) {
                if paras.contains(&t) {
                    out.push(format!("{f}.{i}"));
                }
            }
        }
    }
    out
}

/* ─────────────── reading a .pptx ─────────────── */

fn zip_text(z: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Result<String, String> {
    let mut f = z.by_name(name).map_err(|_| format!("The deck has no {name}."))?;
    let mut s = String::new();
    f.read_to_string(&mut s).map_err(|e| e.to_string())?;
    Ok(s)
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let i = tag.find(&key)? + key.len();
    let j = tag[i..].find('"')? + i;
    Some(&tag[i..j])
}

/// Each `<tag …>…</tag>` (or self-closed) element in order, whole.
fn elements<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{tag}"), format!("</{tag}>"));
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = xml[at..].find(&open) {
        let start = at + i;
        let after = xml.as_bytes().get(start + open.len()).copied();
        if !matches!(after, Some(b' ') | Some(b'>') | Some(b'/')) {
            at = start + open.len();
            continue;
        }
        let end = match xml[start..].find(&close) {
            Some(j) => start + j + close.len(),
            None => match xml[start..].find("/>") {
                Some(j) => start + j + 2,
                None => break,
            },
        };
        out.push(&xml[start..end]);
        at = end;
    }
    out
}

fn unescape(s: &str) -> String {
    // Numeric references (`&#8226;`, `&#x2022;`) first, then the named ones, `&amp;` last.
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("&#") {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 2..];
        let end = tail.find(';').filter(|e| *e <= 8);
        let code = end.and_then(|e| {
            let n = &tail[..e];
            match n.strip_prefix('x').or_else(|| n.strip_prefix('X')) {
                Some(h) => u32::from_str_radix(h, 16).ok(),
                None => n.parse::<u32>().ok(),
            }
        });
        match (end, code.and_then(char::from_u32)) {
            (Some(e), Some(c)) => {
                out.push(c);
                rest = &tail[e + 1..];
            }
            _ => {
                out.push_str("&#");
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// The slide's size (EMU) and its shapes: name, kind, paragraphs, box (fractions of the slide).
fn read_slide(pptx: &Path, n: usize) -> Result<(Value, Vec<Value>), String> {
    let f = std::fs::File::open(pptx).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|_| "That isn't a PowerPoint file Cookie can read.")?;
    let pres = zip_text(&mut z, "ppt/presentation.xml")?;
    let sz = elements(&pres, "p:sldSz").into_iter().next().ok_or("The deck has no slide size.")?;
    let (cx, cy) = (attr(sz, "cx").and_then(|v| v.parse::<f64>().ok()).unwrap_or(12_192_000.0), attr(sz, "cy").and_then(|v| v.parse::<f64>().ok()).unwrap_or(6_858_000.0));
    // The slides in order: presentation.xml's list, through its relationships.
    let ids: Vec<String> = elements(&pres, "p:sldId").iter().filter_map(|t| attr(t, "r:id").map(str::to_string)).collect();
    let rel_id = ids.get(n.saturating_sub(1)).ok_or_else(|| format!("The deck has {} slides.", ids.len()))?;
    let rels = zip_text(&mut z, "ppt/_rels/presentation.xml.rels")?;
    let target = elements(&rels, "Relationship").into_iter().find(|r| attr(r, "Id") == Some(rel_id.as_str())).and_then(|r| attr(r, "Target")).ok_or("The slide's file isn't listed.")?;
    let file = format!("ppt/{}", target.trim_start_matches('/').trim_start_matches("ppt/"));
    let xml = zip_text(&mut z, &file)?;
    let mut shapes = Vec::new();
    for (kind, tag) in [("text", "p:sp"), ("picture", "p:pic")] {
        for el in elements(&xml, tag) {
            let name = elements(el, "p:cNvPr").into_iter().next().and_then(|t| attr(t, "name")).map(unescape).unwrap_or_default();
            let off = elements(el, "a:off").into_iter().next();
            let ext = elements(el, "a:ext").into_iter().find(|t| attr(t, "cx").is_some());
            let bx = match (off, ext) {
                (Some(o), Some(e)) => {
                    let g = |t: &str, k: &str| attr(t, k).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
                    json!({"x": g(o, "x") / cx, "y": g(o, "y") / cy, "w": g(e, "cx") / cx, "h": g(e, "cy") / cy})
                }
                _ => Value::Null,
            };
            let paragraphs: Vec<String> = elements(el, "a:p")
                .into_iter()
                .map(|p| elements(p, "a:t").into_iter().map(|t| unescape(t.split_once('>').map(|x| x.1).unwrap_or("").trim_end_matches("</a:t>"))).collect::<String>())
                .filter(|p| !p.trim().is_empty())
                .collect();
            if kind == "text" && paragraphs.is_empty() {
                continue;
            }
            shapes.push(json!({"name": name, "kind": kind, "paragraphs": paragraphs, "text": paragraphs.join("\n"), "box": bx}));
        }
    }
    Ok((json!({"cx": cx, "cy": cy}), shapes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small but real .pptx (the parts PowerPoint needs to find a slide and its shapes).
    fn pptx(dir: &Path) -> std::path::PathBuf {
        use std::io::Write;
        let p = dir.join("deck.pptx");
        let f = std::fs::File::create(&p).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let o: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
        z.start_file("ppt/presentation.xml", o).unwrap();
        z.write_all(br#"<p:presentation xmlns:p="p" xmlns:r="r"><p:sldIdLst><p:sldId id="256" r:id="rId7"/><p:sldId id="257" r:id="rId8"/></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/></p:presentation>"#).unwrap();
        z.start_file("ppt/_rels/presentation.xml.rels", o).unwrap();
        z.write_all(br#"<Relationships><Relationship Id="rId7" Target="slides/slide1.xml"/><Relationship Id="rId8" Target="slides/slide2.xml"/></Relationships>"#).unwrap();
        z.start_file("ppt/slides/slide1.xml", o).unwrap();
        z.write_all(b"<p:sld/>").unwrap();
        z.start_file("ppt/slides/slide2.xml", o).unwrap();
        z.write_all(br#"<p:sld><p:spTree>
<p:sp><p:nvSpPr><p:cNvPr id="2" name="Title 1"/></p:nvSpPr><p:spPr><a:xfrm><a:off x="609600" y="342900"/><a:ext cx="10972800" cy="1143000"/></a:xfrm></p:spPr><p:txBody><a:p><a:r><a:t>Traction &amp; roadmap</a:t></a:r></a:p></p:txBody></p:sp>
<p:sp><p:nvSpPr><p:cNvPr id="3" name="Body"/></p:nvSpPr><p:spPr><a:xfrm><a:off x="609600" y="1714500"/><a:ext cx="6096000" cy="3429000"/></a:xfrm></p:spPr><p:txBody><a:p><a:r><a:t>&#8226; </a:t></a:r><a:r><a:t>Team based in Europe</a:t></a:r></a:p><a:p><a:r><a:t>Roadmap: Mac first</a:t></a:r></a:p></p:txBody></p:sp>
<p:pic><p:nvPicPr><p:cNvPr id="4" name="Picture 3"/></p:nvPicPr><p:spPr><a:xfrm><a:off x="7000000" y="1714500"/><a:ext cx="4000000" cy="3000000"/></a:xfrm></p:spPr></p:pic>
</p:spTree></p:sld>"#).unwrap();
        z.finish().unwrap();
        p
    }

    #[test]
    fn a_slide_s_shapes_are_read_with_where_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let (size, shapes) = read_slide(&pptx(dir.path()), 2).unwrap();
        assert_eq!(size["cx"], 12_192_000.0);
        assert_eq!(shapes.len(), 3, "{shapes:?}");
        assert_eq!(shapes[0]["name"], "Title 1");
        assert_eq!(shapes[0]["text"], "Traction & roadmap");
        let b = &shapes[0]["box"];
        assert!((b["x"].as_f64().unwrap() - 0.05).abs() < 0.001 && (b["w"].as_f64().unwrap() - 0.9).abs() < 0.001, "{b}");
        assert_eq!(shapes[1]["paragraphs"], json!(["• Team based in Europe", "Roadmap: Mac first"]));
        assert_eq!(shapes[2]["kind"], "picture");
        assert!(read_slide(&pptx(dir.path()), 3).unwrap_err().contains("2 slides"));
    }

    #[test]
    fn shapes_are_matched_to_the_deck_s_fields() {
        let slide = json!({"layout": "bullets", "title": "Traction & roadmap", "bullets": ["Team based in Europe", "Roadmap: Mac first", "Other"]});
        assert_eq!(fields_for(&slide, &json!(["Traction & roadmap"])), vec!["title"]);
        assert_eq!(fields_for(&slide, &json!(["• Team based in Europe", "Roadmap: Mac first"])), vec!["bullets.0", "bullets.1"]);
        assert!(fields_for(&slide, &json!(["Something else"])).is_empty());
    }

    #[tokio::test]
    async fn a_deck_is_found_edited_and_made_again_as_an_undoable_change() {
        let dir = tempfile::tempdir().unwrap();
        let team = Team::open(dir.path()).unwrap();
        let px = team.parallax().unwrap();
        let w = px.worlds.create("slides", None, "anna").unwrap();
        let files = px.worlds.files(&w.id).unwrap();
        // Made earlier, before decks were kept: an HTML deck, found through the world's history.
        let deck = json!({"title": "Enkeon", "theme": "warm", "slides": [{"layout": "title", "title": "Enkeon", "text": "One memory"}, {"layout": "bullets", "title": "Why", "bullets": ["Tools forget", "Decisions get lost"]}]});
        let made = px.act(&w.id, &parallax::Step { engine: "slides".into(), action: "html".into(), args: json!({"deck": deck, "to": "deck.html"}) }, None).await.unwrap();
        assert!(made.change.is_some());
        let kept = parallax::engines::slides::source_path(&files.join("deck.html")).unwrap();
        std::fs::remove_file(&kept).unwrap();
        let src = team.deck_source("anna", "deck.html").unwrap();
        assert_eq!(src["from"], "history");
        assert_eq!(src["deck"]["slides"][1]["bullets"][1], "Decisions get lost");
        assert!(team.deck_source("ben", &format!("world:{}/deck.html", w.id)).is_err(), "another agent's deck");
        // The person changes a bullet and saves: made again, kept beside it, undoable.
        let mut edited = src["deck"].clone();
        edited["slides"][1]["bullets"][1] = json!("Decisions get lost between tools");
        let saved = team.deck_save("anna", "deck.html", edited).await.unwrap();
        assert!(std::fs::read_to_string(files.join("deck.html")).unwrap().contains("Decisions get lost between tools"));
        assert_eq!(team.deck_source("anna", "deck.html").unwrap()["from"], "kept");
        // Putting the earlier version back from Versions puts its deck back too.
        let v = team.versions("anna", "deck.html").unwrap();
        let before = v["versions"].as_array().unwrap().iter().find(|x| x["checkpoint"].is_u64()).unwrap()["checkpoint"].as_u64().unwrap();
        let r = team.restore_version("anna", "deck.html", before).unwrap();
        assert!(!std::fs::read_to_string(files.join("deck.html")).unwrap().contains("between tools"));
        let back = team.deck_source("anna", "deck.html").unwrap();
        assert_eq!(back["deck"]["slides"][1]["bullets"][1], "Decisions get lost", "the deck read back is the one shown");
        assert_eq!(back["from"], "kept");
        // And the restore itself is undone by rewinding to the checkpoint it kept.
        px.worlds.rewind(&w.id, r["undo_checkpoint"].as_u64().unwrap()).unwrap();
        assert!(std::fs::read_to_string(files.join("deck.html")).unwrap().contains("between tools"));
        assert_eq!(team.deck_source("anna", "deck.html").unwrap()["deck"]["slides"][1]["bullets"][1], "Decisions get lost between tools");
        px.undo(saved["undo"].as_str().unwrap()).unwrap();
        assert!(team.deck_save("anna", "deck.html", json!({"slides": []})).await.is_err());
    }
}
