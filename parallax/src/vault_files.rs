//! Files inside a vault: read, write, edit and search them without a shell.
//!
//! The vault's own small tools do the work (awk, grep, find, base64), so a
//! vault needs nothing installed. An edit is exact replacement: the text must
//! be there, once, or the edit says why not. Several edits apply in order, all
//! or none; the file is replaced in one rename, keeps its permissions, and is
//! left alone if something else changed it meanwhile.

use std::path::Path;

use base64::Engine as _;
use serde_json::{json, Value};

use crate::util;
use crate::vaults::{raw, sh_quote};

/// Lines one read shows, unless fewer are asked for.
const READ_LINES: u64 = 400;
/// The most text one answer holds (a cloud computer's command channel carries little more).
const ANSWER_CHARS: usize = 18_000;
/// The largest file read whole, for an edit, and the most one write holds.
const FILE_BYTES: usize = 4_000_000;
/// Base64 sent per command: a shell argument holds at most 128 KB.
const CHUNK: usize = 60_000;
const SEARCH_LINES: usize = 200;
const LIST_FILES: usize = 400;
/// Folders a search or a listing never enters.
const SKIP: [&str; 10] = ["node_modules", ".git", "dist", "build", ".next", "target", "__pycache__", ".venv", "venv", ".cache"];

// What the scripts below answer with, as exit codes.
const NOT_THERE: i32 = 44;
const NOT_TEXT: i32 = 45;
const TOO_BIG: i32 = 46;
const CHANGED: i32 = 47;
const IS_FOLDER: i32 = 48;
const BAD_PATTERN: i32 = 49;

/// A path in the vault: absolute, or from `/root`, where commands start.
pub fn path_of(path: &str) -> Result<String, String> {
    let p = path.trim();
    if p.is_empty() || p.len() > 1_000 || p.chars().any(char::is_control) {
        return Err("Give a path, like `app/src/main.tsx` (from /root) or `/etc/hosts`.".into());
    }
    let p = p.strip_prefix("~/").unwrap_or(p);
    Ok(if p.starts_with('/') { p.to_string() } else { format!("/root/{}", p.trim_start_matches("./")) })
}

fn said(code: i32, path: &str, output: &str) -> String {
    match code {
        NOT_THERE => format!("`{path}` doesn't exist."),
        NOT_TEXT => format!("`{path}` isn't text."),
        TOO_BIG => format!("`{path}` is over {} MB, too large for this.", FILE_BYTES / 1_000_000),
        CHANGED => format!("`{path}` was changed by something else meanwhile, so nothing was written. Read it again."),
        IS_FOLDER => format!("`{path}` is a folder."),
        BAD_PATTERN => "That isn't a valid pattern.".into(),
        _ => format!("That didn't work (exit {code}): {}", util::ends(output.trim(), 600)),
    }
}

/// A text file's lines, numbered, or a folder's contents.
pub async fn read(home: &Path, owner: &str, name: &str, path: &str, from: u64, lines: Option<u64>) -> Result<Value, String> {
    let path = path_of(path)?;
    let from = from.max(1);
    let to = from.saturating_add(lines.unwrap_or(READ_LINES).clamp(1, READ_LINES)) - 1;
    let script = format!(
        "f={q}; [ -e \"$f\" ] || exit {NOT_THERE}; \
         if [ -d \"$f\" ]; then echo FOLDER; ls -1Ap -- \"$f\" | head -n {LIST_FILES}; exit 0; fi; \
         if [ -s \"$f\" ] && ! LC_ALL=C grep -qI '' \"$f\"; then exit {NOT_TEXT}; fi; \
         echo FILE; awk 'NR>={from} && NR<={to} {{l=$0; if (length(l) > 2000) l=substr(l, 1, 2000) \" [line cut]\"; printf \"%6d  %s\\n\", NR, l}} END {{print \"COOKIE_LINES \" NR}}' \"$f\"",
        q = sh_quote(&path)
    );
    let (code, out) = raw(home, owner, name, &script, 20).await?;
    if code != 0 {
        return Err(said(code, &path, &out));
    }
    if let Some(list) = out.strip_prefix("FOLDER\n") {
        return Ok(json!({"folder": path, "contents": list.trim_end()}));
    }
    let body = out.strip_prefix("FILE\n").unwrap_or(&out);
    let (text, total) = body.trim_end().rsplit_once("COOKIE_LINES ").ok_or("The file couldn't be read.")?;
    let total: u64 = total.trim().parse().unwrap_or(0);
    if total > 0 && from > total {
        return Err(format!("`{path}` has {total} lines."));
    }
    // As many whole lines as one answer holds; the next read starts right after them.
    let (mut shown, mut last) = (String::new(), from.saturating_sub(1));
    for line in text.trim_end_matches('\n').split('\n').filter(|_| total > 0) {
        if !shown.is_empty() && shown.chars().count() + line.chars().count() > ANSWER_CHARS {
            break;
        }
        shown.push_str(line);
        shown.push('\n');
        last += 1;
    }
    let more = (last < total).then(|| format!("{} more lines: read again with from_line {}", total - last, last + 1));
    Ok(json!({"file": path, "lines": total, "text": shown.trim_end_matches('\n'), "more": more}))
}

/// A file's bytes, and the hash it had when they were read.
async fn load(home: &Path, owner: &str, name: &str, path: &str) -> Result<(String, Vec<u8>), String> {
    let script = format!(
        "f={q}; [ -e \"$f\" ] || exit {NOT_THERE}; [ -d \"$f\" ] && exit {IS_FOLDER}; \
         [ \"$(wc -c < \"$f\")\" -le {FILE_BYTES} ] || exit {TOO_BIG}; sha256sum < \"$f\" | cut -c1-64; base64 -w0 < \"$f\"",
        q = sh_quote(path)
    );
    let (code, out) = raw(home, owner, name, &script, 30).await?;
    if code != 0 {
        return Err(said(code, path, &out));
    }
    let (hash, data) = out.split_once('\n').ok_or("The file couldn't be read.")?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|e| format!("The file couldn't be read: {e}"))?;
    Ok((hash.trim().to_string(), bytes))
}

/// Put `bytes` at `path`: written beside it, then renamed over it. With `expect`, only if the
/// file there still has that hash.
pub(crate) async fn store(home: &Path, owner: &str, name: &str, path: &str, bytes: &[u8], expect: Option<&str>) -> Result<(), String> {
    if bytes.len() > FILE_BYTES {
        return Err(format!("That is over {} MB; split it.", FILE_BYTES / 1_000_000));
    }
    let part = format!("/tmp/.cookie-{}.b64", util::random_hex(6));
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    // Base64 is plain ASCII, so any split is a clean one; it is decoded whole at the end.
    let mut first = true;
    let mut rest = data.as_str();
    while first || !rest.is_empty() {
        let (now, then) = rest.split_at(rest.len().min(CHUNK));
        let (code, out) = raw(home, owner, name, &format!("umask 077; printf %s '{now}' {} {part}", if first { ">" } else { ">>" }), 20).await?;
        if code != 0 {
            let _ = raw(home, owner, name, &format!("rm -f {part}"), 10).await;
            return Err(said(code, path, &out));
        }
        first = false;
        rest = then;
    }
    let check = match expect {
        Some(hash) => format!("[ \"$(sha256sum < \"$f\" | cut -c1-64)\" = {hash} ] || exit {CHANGED}; "),
        None => String::new(),
    };
    let script = format!(
        "set -e; f={q}; trap 'rm -f {part} \"$n\"' EXIT; n=; mkdir -p -- \"$(dirname -- \"$f\")\"; f=$(readlink -f -- \"$f\"); \
         if [ -d \"$f\" ]; then exit {IS_FOLDER}; fi; n=\"$(dirname -- \"$f\")/.cookie-$$.tmp\"; base64 -d {part} > \"$n\"; \
         {check}if [ -e \"$f\" ]; then chmod --reference=\"$f\" -- \"$n\"; chown --reference=\"$f\" -- \"$n\"; fi; mv -f -- \"$n\" \"$f\"",
        q = sh_quote(path)
    );
    let (code, out) = raw(home, owner, name, &script, 30).await?;
    if code == 0 {
        Ok(())
    } else {
        Err(said(code, path, &out))
    }
}

/// A secret as Cookie shows it (masked) must not be written over the real one.
fn not_masked(text: &str) -> Result<(), String> {
    if text.contains("[secret removed]") {
        return Err("`[secret removed]` is how a secret was shown to you, not the secret: writing it would break the real one. Edit only the lines around it.".into());
    }
    Ok(())
}

/// `*.{ts,tsx}` as the patterns it stands for (one level of braces).
fn spread(glob: &str) -> Vec<String> {
    match (glob.find('{'), glob.rfind('}')) {
        (Some(a), Some(b)) if a < b => glob[a + 1..b].split(',').map(|m| format!("{}{}{}", &glob[..a], m.trim(), &glob[b + 1..])).collect(),
        _ => vec![glob.to_string()],
    }
}

/// `find`'s way of matching one pattern: by name, or by the path under the folder when it has a slash.
fn find_match(folder: &str, glob: &str) -> String {
    if glob.contains('/') {
        // `**` and `*` both cross folders in `find -path`.
        let tail = glob.trim_start_matches("./").replace("**/", "*").replace("**", "*");
        format!("-path {}", sh_quote(&format!("{}/{tail}", folder.trim_end_matches('/'))))
    } else {
        format!("-name {}", sh_quote(glob))
    }
}

/// Write a whole file, making its folders.
pub async fn write(home: &Path, owner: &str, name: &str, path: &str, content: &str) -> Result<Value, String> {
    let path = path_of(path)?;
    not_masked(content)?;
    store(home, owner, name, &path, content.as_bytes(), None).await?;
    let problems = after_write(home, owner, name, &path).await;
    Ok(json!({"wrote": path, "bytes": content.len(), "lines": content.lines().count(), "problems": problems}))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub old: String,
    pub new: String,
    pub all: bool,
}

/// The edits a call asks for: one (`old_text`, `new_text`) or a list in `edits`.
pub fn edits_of(a: &Value) -> Result<Vec<Edit>, String> {
    let one = |v: &Value| -> Result<Edit, String> {
        Ok(Edit {
            old: v["old_text"].as_str().ok_or("Each edit needs `old_text`.")?.to_string(),
            new: v["new_text"].as_str().ok_or("Each edit needs `new_text`.")?.to_string(),
            all: v["replace_all"].as_bool().unwrap_or(false),
        })
    };
    match a["edits"].as_array() {
        Some(list) if !list.is_empty() => list.iter().map(one).collect(),
        _ => Ok(vec![one(a)?]),
    }
}

/// `edits` applied to `text` in order, each on what the one before left. The new text, and the
/// first line each changed.
pub fn apply(text: &str, edits: &[Edit]) -> Result<(String, Vec<usize>), String> {
    let mut text = text.to_string();
    let mut lines = Vec::new();
    for (i, e) in edits.iter().enumerate() {
        let which = if edits.len() > 1 { format!("Edit {}: ", i + 1) } else { String::new() };
        if e.old.is_empty() {
            return Err(format!("{which}`old_text` is empty. To make a new file, write it instead."));
        }
        if e.old == e.new {
            return Err(format!("{which}`old_text` and `new_text` are the same."));
        }
        // In a file whose lines all end the Windows way, so do the new ones; mixed ends stay as they are.
        let windows = text.contains("\r\n") && text.matches('\n').count() == text.matches("\r\n").count();
        let fit = |s: &str| if windows { s.replace("\r\n", "\n").replace('\n', "\r\n") } else { s.to_string() };
        let (old, new) = (fit(&e.old), fit(&e.new));
        // Places that overlap count too: "aa" is in "aaa" twice, and which was meant isn't known.
        let at: Vec<usize> = text.char_indices().map(|(i, _)| i).filter(|&i| text[i..].starts_with(&old)).collect();
        let line_of = |byte: usize| text[..byte].matches('\n').count() + 1;
        match at.len() {
            0 if !e.all && loose(&text, &e.old).is_some() => {
                let range = loose(&text, &e.old).expect("just found");
                lines.push(line_of(range.start));
                text.replace_range(range, new.trim_end_matches(['\n', '\r']));
            }
            0 if e.new.trim().len() >= 12 && text.contains(&new) => return Err(format!("{which}the old text isn't in the file, and the new text already is: this edit looks done. Read the file to be sure.")),
            0 => {
                let first = e.old.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
                let near = text.lines().enumerate().find(|(_, l)| !first.is_empty() && l.trim() == first).map(|(n, l)| format!(" (line {} has `{}`: check the spaces and the lines around it)", n + 1, util::clip(l.trim_end(), 200))).unwrap_or_default();
                return Err(format!("{which}that text isn't in the file{near}. Read the file again and copy the text exactly."));
            }
            n if n > 1 && !e.all => {
                let places: Vec<String> = at.iter().take(8).map(|b| line_of(*b).to_string()).collect();
                return Err(format!("{which}that text is in the file {n} times (lines {}). Include more of the lines around it so it is found once, or set replace_all.", places.join(", ")));
            }
            _ => {
                lines.push(line_of(at[0]));
                text = if e.all { text.replace(&old, &new) } else { text.replacen(&old, &new, 1) };
            }
        }
    }
    Ok((text, lines))
}

/// The one place whose lines are the same but for spaces at their ends and the kind of quotes or
/// dashes: what a model gets wrong when it copies text. Nothing when there are none, or two.
fn loose(text: &str, old: &str) -> Option<std::ops::Range<usize>> {
    let plain = |l: &str| -> String {
        l.trim_end()
            .chars()
            .map(|c| match c {
                '\u{2018}' | '\u{2019}' => '\'',
                '\u{201c}' | '\u{201d}' => '"',
                '\u{2013}' | '\u{2014}' => '-',
                '\u{a0}' => ' ',
                c => c,
            })
            .collect()
    };
    let want: Vec<String> = old.trim_end_matches(['\n', '\r']).split('\n').map(plain).collect();
    if want.iter().map(|l| l.trim().len()).sum::<usize>() < 8 {
        return None;
    }
    let mut lines: Vec<(usize, usize, String)> = Vec::new();
    let mut at = 0;
    for l in text.split('\n') {
        lines.push((at, at + l.trim_end_matches('\r').len(), plain(l)));
        at += l.len() + 1;
    }
    let mut found = lines.windows(want.len()).filter(|w| w.iter().zip(&want).all(|(l, w)| l.2 == *w)).map(|w| w[0].0..w[w.len() - 1].1);
    match (found.next(), found.next()) {
        (Some(one), None) => Some(one),
        _ => None,
    }
}

/// What the project itself says about a file just written: its own formatter run on it, and the type
/// errors in it now. Both only when the project has them, and never long enough to wait for.
async fn after_write(home: &Path, owner: &str, name: &str, path: &str) -> Value {
    let ext = path.rsplit('.').next().unwrap_or("");
    if !matches!(ext, "ts" | "tsx" | "js" | "jsx" | "css" | "html" | "vue" | "svelte") || path.contains("/node_modules/") {
        return Value::Null;
    }
    let types = if matches!(ext, "ts" | "tsx") {
        "if [ -x \"$d/node_modules/.bin/tsc\" ] && [ -f \"$d/tsconfig.json\" ]; then c=tsconfig.json; [ -f \"$d/tsconfig.app.json\" ] && c=tsconfig.app.json; \
         r=$(cd \"$d\" && timeout 12 ./node_modules/.bin/tsc --noEmit --pretty false --incremental --tsBuildInfoFile /tmp/.cookie-tsc-$(printf %s \"$d\" | cksum | cut -d' ' -f1) -p $c 2>/dev/null); [ $? -ne 124 ] && printf '%s\\n' \"$r\" | grep -F \"${f#$d/}(\" | head -8; fi"
    } else {
        ":"
    };
    let script = format!(
        "f={q}; d=$(dirname -- \"$f\"); while [ \"$d\" != / ] && [ ! -d \"$d/node_modules\" ]; do d=$(dirname -- \"$d\"); done; [ \"$d\" = / ] && exit 0; \
         if [ -x \"$d/node_modules/.bin/prettier\" ]; then (cd \"$d\" && timeout 8 ./node_modules/.bin/prettier --write -- \"$f\") >/dev/null 2>&1; \
         elif [ -x \"$d/node_modules/.bin/biome\" ]; then (cd \"$d\" && timeout 8 ./node_modules/.bin/biome format --write -- \"$f\") >/dev/null 2>&1; fi; {types}",
        q = sh_quote(path)
    );
    match raw(home, owner, name, &script, 25).await {
        Ok((_, out)) if !out.trim().is_empty() => Value::String(util::clip(out.trim(), 1_500)),
        _ => Value::Null,
    }
}

/// Change part of a file. The answer shows the lines around the first change as they are now.
pub async fn edit(home: &Path, owner: &str, name: &str, path: &str, edits: &[Edit]) -> Result<Value, String> {
    let path = path_of(path)?;
    for e in edits {
        not_masked(&e.new)?;
    }
    let (hash, bytes) = load(home, owner, name, &path).await?;
    let text = String::from_utf8(bytes).map_err(|_| said(NOT_TEXT, &path, ""))?;
    let (changed, lines) = apply(&text, edits)?;
    store(home, owner, name, &path, changed.as_bytes(), Some(&hash)).await?;
    let problems = after_write(home, owner, name, &path).await;
    // As it is after the project's formatter, so the next edit's text matches.
    let changed = match load(home, owner, name, &path).await {
        Ok((_, b)) => String::from_utf8(b).unwrap_or(changed),
        Err(_) => changed,
    };
    let first = lines.first().copied().unwrap_or(1);
    let from = first.saturating_sub(3).max(1);
    let now: Vec<String> = changed.lines().enumerate().skip(from - 1).take(12).map(|(i, l)| format!("{:>6}  {}", i + 1, util::clip(l, 200))).collect();
    Ok(json!({"edited": path, "changes": lines.len(), "at_lines": lines, "now": now.join("\n"), "problems": problems}))
}

/// Lines that match a pattern (an extended regular expression), in the text files under a folder.
pub async fn search(home: &Path, owner: &str, name: &str, pattern: &str, path: Option<&str>, files: Option<&str>) -> Result<Value, String> {
    if pattern.trim().is_empty() || pattern.contains('\0') {
        return Err("Give a `pattern` to look for.".into());
    }
    let path = path_of(path.unwrap_or("/root"))?;
    // Searched from inside the folder, so a folder that is itself called `dist` is still searched.
    let skip: Vec<String> = SKIP.iter().map(|d| format!("-name {d}")).collect();
    let only = files.map(|g| format!("\\( {} \\)", spread(g).iter().map(|g| find_match(".", g)).collect::<Vec<_>>().join(" -o "))).unwrap_or_default();
    let p = sh_quote(pattern);
    let script = format!(
        "f={q}; [ -e \"$f\" ] || exit {NOT_THERE}; printf '' | grep -E -e {p} >/dev/null 2>&1; [ $? -gt 1 ] && exit {BAD_PATTERN}; \
         if [ -d \"$f\" ]; then cd \"$f\" && find . -mindepth 1 -type d \\( {} \\) -prune -o -type f {only} -print0 2>/dev/null | xargs -0 -r grep -nHIE -e {p} -- 2>/dev/null; \
         else grep -nHIE -e {p} -- \"$f\" 2>/dev/null; fi | cut -c1-300 | head -n {}; echo COOKIE_END",
        skip.join(" -o "),
        SEARCH_LINES + 1,
        q = sh_quote(&path)
    );
    let (code, out) = raw(home, owner, name, &script, 40).await?;
    if matches!(code, NOT_THERE | BAD_PATTERN) {
        return Err(said(code, &path, &out));
    }
    let Some(out) = out.trim_end().strip_suffix("COOKIE_END") else {
        return Err("The search took too long. Narrow it with `path` or `files`.".into());
    };
    let lines: Vec<&str> = out.lines().take(SEARCH_LINES).map(|l| l.strip_prefix("./").unwrap_or(l)).collect();
    Ok(json!({"matches": lines.len(), "more": out.lines().count() > SEARCH_LINES, "in": path, "lines": util::ends(&lines.join("\n"), ANSWER_CHARS)}))
}

/// The files under a folder, by name (`*.tsx`), newest folders' noise left out.
pub async fn files(home: &Path, owner: &str, name: &str, path: Option<&str>, pattern: Option<&str>) -> Result<Value, String> {
    let path = path_of(path.unwrap_or("/root"))?;
    let skip: Vec<String> = SKIP.iter().map(|d| format!("-name {d}")).collect();
    let named = pattern.map(|g| format!("\\( {} \\)", spread(g).iter().map(|g| find_match(&path, g)).collect::<Vec<_>>().join(" -o "))).unwrap_or_default();
    // Sorted before it is cut, so a cut list is the first of them, not any of them.
    let script = format!(
        "f={q}; [ -e \"$f\" ] || exit {NOT_THERE}; find \"$f\" -mindepth 1 -type d \\( {} \\) -prune -o -type f {named} -print 2>/dev/null | sort | head -n {}; echo COOKIE_END",
        skip.join(" -o "),
        LIST_FILES + 1,
        q = sh_quote(&path)
    );
    let (code, out) = raw(home, owner, name, &script, 40).await?;
    if code == NOT_THERE {
        return Err(said(code, &path, &out));
    }
    let Some(out) = out.trim_end().strip_suffix("COOKIE_END") else {
        return Err("The listing took too long. Give a smaller folder in `path`.".into());
    };
    let list: Vec<&str> = out.lines().take(LIST_FILES).collect();
    Ok(json!({"count": list.len(), "more": out.lines().count() > LIST_FILES, "files": util::ends(&list.join("\n"), ANSWER_CHARS)}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(old: &str, new: &str) -> Edit {
        Edit { old: old.into(), new: new.into(), all: false }
    }

    #[test]
    fn a_path_is_absolute_or_from_root() {
        assert_eq!(path_of("app/a.ts").unwrap(), "/root/app/a.ts");
        assert_eq!(path_of("./a.ts").unwrap(), "/root/a.ts");
        assert_eq!(path_of("~/a.ts").unwrap(), "/root/a.ts");
        assert_eq!(path_of("/etc/hosts").unwrap(), "/etc/hosts");
        assert!(path_of(" ").is_err() && path_of("a\nb").is_err());
    }

    #[test]
    fn an_edit_lands_where_its_text_is_found_once_or_says_why_not() {
        assert_eq!(apply("a\nb\nc\n", &[e("b", "B")]).unwrap(), ("a\nB\nc\n".into(), vec![2]));
        assert!(apply("x\nx\n", &[e("x", "y")]).unwrap_err().contains("lines 1, 2"));
        assert_eq!(apply("x\nx\n", &[Edit { all: true, ..e("x", "y") }]).unwrap().0, "y\ny\n");
        assert!(apply("fn a() {\n    run();\n}\n", &[e("\trun();", "go();")]).unwrap_err().contains("line 2"));
        assert_eq!(apply("a\r\nb\r\n", &[e("a\nb", "c\nd")]).unwrap().0, "c\r\nd\r\n");
        assert_eq!(apply("one two", &[e("one", "1"), e("1 two", "1 2")]).unwrap().0, "1 2", "each sees the one before");
        assert!(apply("one", &[e("one", "1"), e("gone", "x")]).unwrap_err().starts_with("Edit 2:"));
    }

    #[test]
    fn overlaps_line_ends_and_masked_secrets() {
        assert!(apply("aaa", &[e("aa", "b")]).is_err(), "found twice, overlapping");
        assert_eq!(apply("a\r\nb\r\n", &[e("a", "x\ny")]).unwrap().0, "x\r\ny\r\nb\r\n");
        assert!(not_masked("KEY=[secret removed]").is_err());
        assert_eq!(spread("*.{ts,tsx}"), vec!["*.ts", "*.tsx"]);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn real_files_are_read_written_and_searched_whole() {
        let dir = tempfile::tempdir().unwrap();
        let (h, o) = (Path::new("/tmp"), crate::vaults::TEST_SHELL);
        let at = |p: &str| dir.path().join(p).display().to_string();
        let odd = at("dist/it's a $file.ts");
        write(h, o, "v", &odd, "one\ntwo\n").await.unwrap();
        edit(h, o, "v", &odd, &[e("two", "TWO")]).await.unwrap();
        assert_eq!(std::fs::read_to_string(&odd).unwrap(), "one\nTWO\n");
        // A folder called dist is skipped inside another, but searched when asked for.
        assert_eq!(search(h, o, "v", "TWO", Some(&at("dist")), Some("*.{ts,tsx}")).await.unwrap()["matches"], 1);
        assert_eq!(search(h, o, "v", "TWO", Some(&at("")), None).await.unwrap()["matches"], 0);
        assert!(search(h, o, "v", "(", Some(&at("")), None).await.is_err(), "a broken pattern is said");
        // A long file is read in whole lines, each exactly once.
        let long: String = (1..=3000).map(|n| format!("line {n} {}\n", "x".repeat(40))).collect();
        write(h, o, "v", &at("long.txt"), &long).await.unwrap();
        let (mut from, mut seen) = (1u64, 0usize);
        while from <= 3000 {
            let v = read(h, o, "v", &at("long.txt"), from, None).await.unwrap();
            let n = v["text"].as_str().unwrap().lines().count();
            assert!(n > 0);
            seen += n;
            from += n as u64;
        }
        assert_eq!(seen, 3000);
        // Its permissions stay.
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&odd, std::fs::Permissions::from_mode(0o755)).unwrap();
        edit(h, o, "v", &odd, &[e("one", "1")]).await.unwrap();
        assert_eq!(std::fs::metadata(&odd).unwrap().permissions().mode() & 0o777, 0o755);
    }

    #[test]
    fn one_edit_or_a_list() {
        assert_eq!(edits_of(&json!({"old_text": "a", "new_text": "b"})).unwrap(), vec![e("a", "b")]);
        assert_eq!(edits_of(&json!({"edits": [{"old_text": "a", "new_text": "b"}, {"old_text": "c", "new_text": "d"}]})).unwrap().len(), 2);
        assert!(edits_of(&json!({})).is_err());
    }
}
