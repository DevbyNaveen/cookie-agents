//! A terminal in a vault that stays open between calls.
//!
//! `vault_run` starts a fresh shell each time. A terminal keeps its folder, its
//! variables and what is running in it: start a dev server, leave it running,
//! look at what it says, type into a program that asks something, press Ctrl-C.
//!
//! Each session is a bash on a terminal of its own (`script`, in every Ubuntu),
//! fed through a pipe. Its files are in `/run/cookie-term/<session>`: `in` (what
//! is typed), `log` (all it showed), `from` (how much was already reported),
//! `exit` (how the last command ended; missing while one is running).

use std::path::Path;

use base64::Engine as _;
use serde_json::{json, Value};

use crate::vaults::{raw, sh_quote};

/// In memory, so nothing of a session outlives the machine it ran on.
#[cfg(not(test))]
const BASE: &str = "/run/cookie-term";
#[cfg(test)]
const BASE: &str = "/tmp/cookie-term-test";
/// The most of what it showed that one call carries, and the size at which its record is started anew.
const MOST_SHOWN: usize = 400_000;
const MOST_LOG: usize = 20_000_000;
/// The most one call waits (a computer behind a proxy must answer within a minute), and how
/// long with nothing new shown before it answers with what there is.
const MOST_WAIT: u64 = 40;
const QUIET: u64 = 8;
const ANSWER_CHARS: usize = 16_000;
/// The most typed at once: it travels as one shell argument.
const MOST_INPUT: usize = 60_000;

fn session_of(name: Option<&str>) -> Result<String, String> {
    let n = name.map(str::trim).filter(|n| !n.is_empty()).unwrap_or("main");
    if n.len() > 30 || !n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("A session's name is letters, digits, - and _.".into());
    }
    Ok(n.to_string())
}

/// A key as the bytes a terminal sends for it.
fn key_bytes(key: &str) -> Result<Vec<u8>, String> {
    let k = key.trim().to_ascii_lowercase();
    Ok(match k.as_str() {
        // What a keyboard's Enter sends.
        "enter" => vec![b'\r'],
        "tab" => vec![b'\t'],
        "esc" | "escape" => vec![0x1b],
        "up" => b"\x1b[A".to_vec(),
        "down" => b"\x1b[B".to_vec(),
        "right" => b"\x1b[C".to_vec(),
        "left" => b"\x1b[D".to_vec(),
        "backspace" => vec![0x7f],
        _ => match k.strip_prefix("c-").or_else(|| k.strip_prefix("ctrl-")).map(str::as_bytes) {
            Some([c @ b'a'..=b'z']) => vec![c - b'a' + 1],
            _ => return Err("A key is enter, tab, esc, up, down, left, right, backspace, or C-c (any letter).".into()),
        },
    })
}

/// What a terminal showed, as plain text: no colours or cursor moves, and a line redrawn in
/// place (a progress bar) as it was last.
pub(crate) fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    // Up to its final letter.
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    // A title: up to a bell, or an escape and a backslash.
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' {
                            break;
                        }
                        if c == '\u{1b}' {
                            chars.next();
                            break;
                        }
                    }
                }
                // A string for the terminal itself: up to an escape and a backslash.
                Some('P' | 'X' | '^' | '_') => {
                    chars.next();
                    while let Some(c) = chars.next() {
                        if c == '\u{1b}' {
                            chars.next();
                            break;
                        }
                    }
                }
                // Two more letters: a choice of letters (`ESC ( B`) and the like.
                Some(' ' | '#' | '%' | '(' | ')' | '*' | '+') => {
                    chars.next();
                    chars.next();
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            },
            '\u{8}' => {
                if !out.ends_with('\n') {
                    out.pop();
                }
            }
            '\n' | '\t' | '\r' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.replace("\r\n", "\n").split('\n').map(|l| l.trim_end_matches('\r').rsplit('\r').next().unwrap_or("")).collect::<Vec<_>>().join("\n")
}

fn script_head(s: &str) -> String {
    format!(
        "d={BASE}/{s}; alive() {{ [ -s $d/pid ] && kill -0 \"$(cat $d/pid)\" 2>/dev/null; }}; \
         stop() {{ [ -s $d/pid ] && kill -HUP \"$(cat $d/pid)\" 2>/dev/null; [ -s $d/host ] && kill -KILL -\"$(cat $d/host)\" 2>/dev/null; rm -rf $d; }}; \
         back() {{ [ -f $d/exit ] && return 0; alive || return 1; set -- $(sed 's/^.*) //' /proc/\"$(cat $d/pid)\"/stat); [ \"$3\" = \"$6\" ]; }}; \
         mkdir -p {BASE}; exec 9>{BASE}/{s}.lock; flock -w 10 9 || {{ echo LOCKED; exit 4; }}; "
    )
}

/// The script that makes a session's terminal, when it has none.
fn script_start() -> String {
    // The shell: no echo, no prompt, no line editor, so what comes back is only what programs show.
    let rc = "stty -echo rows 50 cols 200 2>/dev/null\nPS1=\nPS2=\nPROMPT_COMMAND=\nHISTFILE=\ncd /root\necho $$ > $COOKIE_TERM/pid\n";
    let host = "echo $$ > $COOKIE_TERM/host\nsleep infinity > $COOKIE_TERM/in &\nexec script -q -f --output-limit 64MB -c \"bash --noediting --rcfile $COOKIE_TERM/rc -i\" $COOKIE_TERM/log < $COOKIE_TERM/in > /dev/null 2>&1\n";
    format!(
        "if ! alive; then command -v script >/dev/null || {{ echo NOSCRIPT; exit 3; }}; stop 2>/dev/null; mkdir -p $d; mkfifo $d/in; : > $d/log; echo 0 > $d/from; echo 0 > $d/exit; \
         printf %s {} > $d/rc; printf %s {} > $d/host.sh; export COOKIE_TERM=$d TERM=dumb HOME=/root LANG=C.UTF-8 PAGER=cat GIT_PAGER=cat; \
         setsid -f sh $d/host.sh </dev/null >/dev/null 2>&1 9>&-; i=0; while [ ! -s $d/pid ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i+1)); done; \
         alive || {{ echo NOSTART; exit 3; }}; sleep 0.1; fi; ",
        sh_quote(rc),
        sh_quote(host)
    )
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Use a terminal: run `command`, or type `input` / press `keys` into what is running, or (with
/// none of them) look at what it shows. Waits until the command ends, it goes quiet, or `wait` passes.
#[allow(clippy::too_many_arguments)]
pub async fn term(home: &Path, owner: &str, name: &str, session: Option<&str>, command: Option<&str>, input: Option<&str>, keys: &[String], wait: Option<u64>, reset: bool) -> Result<Value, String> {
    let s = session_of(session)?;
    if command.is_some() && (input.is_some() || !keys.is_empty()) {
        return Err("Give `command` (something new to run) or `input`/`keys` (for what is running), not both.".into());
    }
    let mut typed = input.unwrap_or("").as_bytes().to_vec();
    if input.is_some_and(|i| !i.is_empty() && !i.ends_with('\n')) && keys.is_empty() {
        typed.push(b'\n');
    }
    let mut interrupts = false;
    for k in keys {
        let bytes = key_bytes(k)?;
        interrupts |= bytes == [3];
        typed.extend(bytes);
    }
    // A terminal holds one line of at most 4,095 characters.
    if input.is_some_and(|i| i.lines().any(|l| l.len() > 4_000)) {
        return Err("One line typed into a program can be at most 4,000 characters. Put it in a file and give the program the file.".into());
    }
    if typed.len() > MOST_INPUT || command.is_some_and(|c| c.len() > MOST_INPUT) {
        return Err("That is too long to type; write it to a file and run the file.".into());
    }
    let mut script = script_head(&s);
    if reset {
        script.push_str("stop; ");
    }
    script.push_str(&script_start());
    if let Some(c) = command.filter(|c| !c.trim().is_empty()) {
        // Run from a file, in the session's own shell: any length, any lines, and `cd` and variables stay.
        script.push_str(&format!(
            "[ -f $d/exit ] || {{ echo BUSY; exit 4; }}; echo {} | base64 -d > $d/cmd; wc -c < $d/log > $d/from; rm -f $d/exit $d/int; date +%s > $d/since; \
             timeout 3 sh -c 'printf \". %s/cmd; echo \\$? > %s/exit\\n\" '$d' '$d' > '$d'/in' || {{ echo 1 > $d/exit; echo NOTYPED; exit 4; }}; ",
            b64(c.as_bytes())
        ));
    }
    if !typed.is_empty() {
        // Typed only into something that is running: with nothing there it would run as a command nobody tracks.
        script.push_str("[ -f $d/exit ] && { echo IDLE; exit 4; }; ");
        if interrupts {
            script.push_str("touch $d/int; ");
        }
        script.push_str(&format!("timeout 3 sh -c 'echo {} | base64 -d > '$d'/in' || {{ echo NOTYPED; exit 4; }}; ", b64(&typed)));
    }
    let wait = wait.unwrap_or(20).clamp(1, MOST_WAIT);
    // The lock is let go before waiting, so another call can look or press a key meanwhile. An
    // interrupted command ends when the shell has its terminal back, however long it takes to close.
    script.push_str(&format!(
        "flock -u 9; t=0; q=0; was=$(wc -c < $d/log); while [ $t -lt {} ] && [ $q -lt {} ] && alive; do [ -f $d/exit ] && break; sleep 0.2; \
         if [ -f $d/int ] && [ $t -gt 1 ] && back && sleep 0.2 && back; then [ -f $d/exit ] || echo 130 > $d/exit; rm -f $d/int; break; fi; \
         now=$(wc -c < $d/log); if [ \"$now\" = \"$was\" ]; then q=$((q+1)); else q=0; was=$now; fi; t=$((t+1)); done; sleep 0.15; \
         flock -w 5 9; if ! alive; then st=ended; elif [ -f $d/exit ]; then st=ready; else st=running; fi; \
         end=$(wc -c < $d/log); from=$(cat $d/from); [ $((end-from)) -gt {MOST_SHOWN} ] && {{ lost=$((end-from-{MOST_SHOWN})); from=$((end-{MOST_SHOWN})); }}; \
         echo \"STATE $st $(cat $d/exit 2>/dev/null || echo -) $(( $(date +%s) - $(cat $d/since 2>/dev/null || date +%s) )) ${{lost:-0}}\"; \
         tail -c +$((from+1)) $d/log | head -c $((end-from)) | base64 -w0; echo $end > $d/from; \
         if [ $st = ready ] && [ $end -gt {MOST_LOG} ]; then stop; fi",
        wait * 5,
        QUIET * 5
    ));
    let (code, out) = raw(home, owner, name, &script, wait + 25).await?;
    match out.trim() {
        "BUSY" => return Err(format!("Something is still running in `{s}`. Look at it (call with no command), type to it with `input`, stop it with keys [\"C-c\"], or use another session.")),
        "IDLE" => return Err(format!("Nothing is running in `{s}`, so there is nothing to type into. Run something with `command`.")),
        "NOTYPED" => return Err("The terminal didn't take what was typed; try again, or start it anew with reset.".into()),
        "LOCKED" => return Err(format!("Another call is using `{s}` right now; try again, or use another session.")),
        "NOSCRIPT" => return Err("This vault has no `script` program (package bsdutils), which a terminal needs.".into()),
        "NOSTART" => return Err("The terminal didn't start; try again with reset.".into()),
        _ => {}
    }
    let (head, data) = out.split_once('\n').unwrap_or((out.as_str(), ""));
    let mut words = head.split_whitespace();
    if code != 0 || words.next() != Some("STATE") {
        return Err(format!("The terminal didn't answer (exit {code}): {}", crate::util::ends(out.trim(), 600)));
    }
    let state = words.next().unwrap_or("running").to_string();
    let exit = words.next().and_then(|w| w.parse::<i64>().ok());
    let seconds = words.next().and_then(|w| w.parse::<u64>().ok()).unwrap_or(0);
    let lost = words.next().and_then(|w| w.parse::<u64>().ok()).unwrap_or(0);
    let shown = base64::engine::general_purpose::STANDARD.decode(data.trim()).map(|b| plain(&String::from_utf8_lossy(&b))).unwrap_or_default();
    Ok(json!({
        "session": s,
        "state": state,
        "exit_code": if state == "ready" { exit } else { None },
        // How long it has run: watching something quiet is not going round in circles.
        "seconds": seconds,
        "output": crate::vaults::kept(home, owner, name, shown.trim_matches('\n'), ANSWER_CHARS).await,
        "lost": if lost > 0 { Some(format!("{lost} earlier bytes were too many to show")) } else { None },
        "note": match state.as_str() {
            "running" => Some("Still running, and it keeps running. Call again to see more, type with `input`, or stop it with keys [\"C-c\"]."),
            "ended" => Some("This terminal has ended (its shell exited, or it printed more than 64 MB). The next command starts a new one."),
            _ => None,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_terminal_shows_reads_as_text() {
        assert_eq!(plain("\u{1b}[32mok\u{1b}[0m\r\n"), "ok\n");
        assert_eq!(plain("10%\r50%\r100%\r\ndone"), "100%\ndone");
        assert_eq!(plain("\u{1b}]0;title\u{7}hi"), "hi");
        assert_eq!(plain("ab\u{8}c"), "ac");
        assert_eq!(plain("\u{1b}(Bok\u{1b}Pq#0\u{1b}\\!"), "ok!");
    }

    #[test]
    fn keys_are_the_bytes_a_terminal_sends() {
        assert_eq!(key_bytes("C-c").unwrap(), vec![3]);
        assert_eq!(key_bytes("ctrl-d").unwrap(), vec![4]);
        assert_eq!(key_bytes("Enter").unwrap(), vec![b'\r']);
        assert!(key_bytes("C-cc").is_err() && key_bytes("F13").is_err());
    }

    #[cfg(target_os = "linux")]
    async fn t(session: &str, command: Option<&str>, input: Option<&str>, keys: &[&str], wait: u64, reset: bool) -> Result<Value, String> {
        let keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
        term(Path::new("/tmp"), crate::vaults::TEST_SHELL, "v", Some(session), command, input, &keys, Some(wait), reset).await
    }

    #[cfg(target_os = "linux")]
    fn out(v: &Value) -> &str {
        v["output"].as_str().unwrap_or("")
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_terminal_remembers_and_gives_exit_codes() {
        t("mem", Some("cd /tmp; export X=5"), None, &[], 10, true).await.unwrap();
        let v = t("mem", Some("echo $X $PWD"), None, &[], 10, false).await.unwrap();
        assert_eq!((out(&v), v["state"].as_str(), v["exit_code"].as_i64()), ("5 /tmp", Some("ready"), Some(0)));
        assert_eq!(t("mem", Some("(exit 7)"), None, &[], 10, false).await.unwrap()["exit_code"], 7);
        let v = t("mem", Some("cat <<'A'\na!\\b $X\nA"), None, &[], 10, false).await.unwrap();
        assert_eq!(out(&v), "a!\\b $X", "heredocs, ! and backslashes are left as written");
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn what_runs_is_watched_typed_into_and_stopped() {
        assert!(t("run", None, Some("ls"), &[], 2, true).await.unwrap_err().contains("Nothing is running"));
        assert_eq!(t("run", Some("sleep 60"), None, &[], 1, false).await.unwrap()["state"], "running");
        assert!(t("run", Some("ls"), None, &[], 1, false).await.unwrap_err().contains("still running"));
        assert_eq!(t("run", None, None, &["C-c"], 10, false).await.unwrap()["exit_code"], 130);
        let v = t("run", Some("read -r a; echo got $a"), Some(""), &[], 1, false).await;
        assert!(v.is_err(), "a command or something typed, not both");
        t("run", Some("read -r a; echo got $a"), None, &[], 1, false).await.unwrap();
        assert!(out(&t("run", None, Some("pie"), &[], 10, false).await.unwrap()).contains("got pie"));
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_flood_is_cut_and_the_terminal_lives_on() {
        let v = t("flood", Some("seq 1 200000"), None, &[], 30, true).await.unwrap();
        assert!(out(&v).chars().count() < 20_000 && out(&v).contains("200000"));
        assert_eq!(out(&t("flood", Some("echo here"), None, &[], 10, false).await.unwrap()), "here");
    }

    #[test]
    fn a_session_name_is_plain() {
        assert_eq!(session_of(None).unwrap(), "main");
        assert!(session_of(Some("a; rm -rf /")).is_err() && session_of(Some("../x")).is_err());
    }
}
