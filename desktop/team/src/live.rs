//! Live sheets: a sheet that keeps itself up to date from the company's data
//! (2026-11-29).
//!
//! An agent ties a CSV in its folder to a read-only query on a database the
//! person connected through Enkeon (PostgreSQL, MySQL, Snowflake, BigQuery):
//! the SQL, which connection, how often. The person says yes once, with the
//! query in front of them. From then on Cookie runs it on that schedule
//! (Enkeon's `query_database`: a read-only transaction, a time limit, a row
//! cap) and writes the rows into the sheet, columns in the query's order. The
//! canvas shows it as live, when it was last brought up to date, and lets the
//! person bring it up to date now, chart it, or stop it.

use std::sync::Arc;

use cookie_harness::tool::{tool, Effect, Tool};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{util, Team};

pub const MAKE_TOOL: &str = "make_live_sheet";
const MIN_MINUTES: u64 = 5;
const MAX_MINUTES: u64 = 7 * 24 * 60;
const MAX_SHEETS: usize = 50;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LiveSheet {
    pub id: String,
    pub agent: String,
    /// The CSV it keeps, in the agent's own folder.
    pub path: String,
    pub sql: String,
    #[serde(default)]
    pub connection: Option<String>,
    pub every_minutes: u64,
    #[serde(default)]
    pub last_run: u64,
    #[serde(default)]
    pub last_ok: u64,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub rows: usize,
    pub created_at: u64,
}

impl LiveSheet {
    fn due(&self, now: u64) -> bool {
        now.saturating_sub(self.last_run) >= self.every_minutes * 60
    }
}

/// An object's keys and values in the order they were written (`serde_json::Map` sorts them).
struct Ordered(Vec<(String, Value)>);

impl<'de> Deserialize<'de> for Ordered {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Ordered;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut m: A) -> Result<Ordered, A::Error> {
                let mut out = Vec::new();
                while let Some((k, v)) = m.next_entry::<String, Value>()? {
                    out.push((k, v));
                }
                Ok(Ordered(out))
            }
        }
        d.deserialize_map(V)
    }
}

/// `query_database`'s answer (a heading, a count line, then one JSON object per row) as CSV.
pub fn rows_to_csv(answer: &str) -> Result<(String, usize), String> {
    let rows: Vec<Ordered> = answer.lines().filter(|l| l.trim_start().starts_with('{')).filter_map(|l| serde_json::from_str::<Ordered>(l).ok()).collect();
    if rows.is_empty() {
        if answer.contains("0 rows") {
            return Ok((String::new(), 0));
        }
        return Err(util::clip(answer.trim(), 300));
    }
    let mut cols: Vec<String> = rows[0].0.iter().map(|(k, _)| k.clone()).collect();
    for r in &rows[1..] {
        for (k, _) in &r.0 {
            if !cols.contains(k) {
                cols.push(k.clone());
            }
        }
    }
    let cell = |v: Option<&Value>| -> String {
        let s = match v {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
        };
        if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
    };
    let mut out = cols.iter().map(|c| cell(Some(&Value::String(c.clone())))).collect::<Vec<_>>().join(",");
    out.push('\n');
    for r in &rows {
        out.push_str(&cols.iter().map(|c| cell(r.0.iter().find(|(k, _)| k == c).map(|(_, v)| v))).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    Ok((out, rows.len()))
}

impl Team {
    fn live_path(&self) -> std::path::PathBuf {
        self.paths.root.join("live.json")
    }

    pub fn live_sheets(&self) -> Vec<LiveSheet> {
        util::read_json(&self.live_path())
    }

    fn edit_live<T>(&self, f: impl FnOnce(&mut Vec<LiveSheet>) -> T) -> Result<T, String> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _g = LOCK.lock().unwrap();
        let mut all = self.live_sheets();
        let out = f(&mut all);
        util::write_json(&self.live_path(), &all)?;
        Ok(out)
    }

    /// The live sheet that keeps this file, if one does.
    pub fn live_of(&self, agent: &str, real: &std::path::Path) -> Option<LiveSheet> {
        let work = self.paths.work(agent);
        let work = work.canonicalize().unwrap_or(work);
        self.live_sheets().into_iter().find(|l| l.agent == agent && util::inside(&work, &l.path).and_then(|p| p.canonicalize().ok()).as_deref() == Some(real))
    }

    /// Run one live sheet's query now and write its rows. Through `run` (Enkeon's
    /// `query_database`, or a stand-in in tests).
    pub async fn live_refresh_with<F, Fut>(&self, id: &str, run: F) -> Result<Value, String>
    where
        F: FnOnce(Value) -> Fut,
        Fut: std::future::Future<Output = Result<(String, bool), String>>,
    {
        let sheet = self.live_sheets().into_iter().find(|l| l.id == id).ok_or("No such live sheet.")?;
        let now = util::now();
        let mut args = json!({"sql": sheet.sql, "limit": 200});
        if let Some(c) = &sheet.connection {
            args["connection"] = json!(c);
        }
        let result = match run(args).await {
            Ok((text, false)) => rows_to_csv(&text),
            Ok((text, true)) => Err(util::clip(text.trim(), 300)),
            Err(e) => Err(e),
        };
        let wrote = result.and_then(|(csv, n)| {
            std::fs::create_dir_all(self.paths.work(&sheet.agent)).map_err(|e| e.to_string())?;
            let dest = util::inside(&self.paths.work(&sheet.agent), &sheet.path).ok_or("The sheet's place isn't in the agent's folder.")?;
            if let Some(p) = dest.parent() {
                std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            let tmp = dest.with_extension("csv.part");
            std::fs::write(&tmp, csv).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
            Ok(n)
        });
        let out = self.edit_live(|all| {
            if let Some(l) = all.iter_mut().find(|l| l.id == id) {
                l.last_run = now;
                match &wrote {
                    Ok(n) => {
                        l.last_ok = now;
                        l.rows = *n;
                        l.last_error = None;
                    }
                    Err(e) => l.last_error = Some(e.clone()),
                }
            }
        });
        out?;
        match wrote {
            Ok(n) => Ok(json!({"rows": n, "at": now})),
            Err(e) => Err(format!("The sheet couldn't be brought up to date: {e}")),
        }
    }

    /// Run it now through Enkeon (the team's own sign-in).
    pub async fn live_refresh(&self, id: &str) -> Result<Value, String> {
        self.live_refresh_with(id, |args| async move {
            let enkeon = crate::pair::enkeon().ok_or("Live sheets read your databases through Enkeon: sign in with Enkeon (Settings → Enkeon).")?;
            let client = enkeon.client().await.map_err(|e| e.to_string())?;
            client.call_tool("query_database", args).await.map_err(|e| e.to_string())
        })
        .await
    }

    pub fn live_stop(&self, id: &str) -> Result<(), String> {
        self.edit_live(|all| all.retain(|l| l.id != id))
    }

    /// Every minute: the live sheets that are due, brought up to date.
    pub fn spawn_live(self: &Arc<Self>) {
        let w = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                let Some(team) = w.upgrade() else { return };
                let now = util::now();
                for l in team.live_sheets().into_iter().filter(|l| l.due(now)) {
                    if let Err(e) = team.live_refresh(&l.id).await {
                        tracing::info!(sheet = %l.id, error = %e, "live sheet not refreshed");
                    }
                }
            }
        });
    }
}

/// `make_live_sheet`: the agent proposes, the person says yes once (`always_ask`).
pub(crate) fn tool_for(team: &Arc<Team>, agent: &str) -> Arc<dyn Tool> {
    let (w, a) = (Arc::downgrade(team), agent.to_string());
    Arc::new(
        tool(
            MAKE_TOOL,
            "Make a sheet that keeps itself up to date from a database the person connected through Enkeon: a CSV in your folder that \
             Cookie fills with the rows of a read-only SQL query (at most 200) every so many minutes. Use describe_database first so the \
             SQL is right; try it once with query_database. The person says yes once to the query and how often. They see it live in \
             the canvas (and can chart it); point them to it by its path.",
            json!({"type": "object", "properties": {
                "path": {"type": "string", "description": "the CSV in your folder, like `live/weekly-sales.csv`"},
                "sql": {"type": "string", "description": "one read-only SELECT, columns in the order they should appear"},
                "connection": {"type": "string", "description": "which connected database, by name or id; omit when there is one"},
                "every_minutes": {"type": "integer", "minimum": MIN_MINUTES, "maximum": MAX_MINUTES},
            }, "required": ["path", "sql", "every_minutes"]}),
            Effect::Write,
            move |args: Value| {
                let (w, a) = (w.clone(), a.clone());
                async move {
                    let team = w.upgrade().ok_or("Cookie is closing.")?;
                    let path = args["path"].as_str().unwrap_or("").trim().trim_start_matches("./").to_string();
                    std::fs::create_dir_all(team.paths.work(&a)).map_err(|e| e.to_string())?;
                    if !path.to_ascii_lowercase().ends_with(".csv") || util::inside(&team.paths.work(&a), &path).is_none() {
                        return Err("A live sheet is a .csv in your own folder, like live/sales.csv.".into());
                    }
                    let sql = args["sql"].as_str().unwrap_or("").trim().to_string();
                    let head = sql.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
                    if !(head == "select" || head == "with") || sql.contains(';') {
                        return Err("The query is one read-only SELECT (or WITH … SELECT), with no `;`.".into());
                    }
                    let every = args["every_minutes"].as_u64().unwrap_or(60).clamp(MIN_MINUTES, MAX_MINUTES);
                    let id = util::new_id("live");
                    let sheet = LiveSheet {
                        id: id.clone(),
                        agent: a.clone(),
                        path: path.clone(),
                        sql,
                        connection: args["connection"].as_str().map(str::trim).filter(|c| !c.is_empty()).map(str::to_string),
                        every_minutes: every,
                        created_at: util::now(),
                        ..Default::default()
                    };
                    team.edit_live(|all| {
                        all.retain(|l| !(l.agent == a && l.path == path));
                        if all.len() < MAX_SHEETS {
                            all.push(sheet);
                            Ok(())
                        } else {
                            Err(format!("There are already {MAX_SHEETS} live sheets; stop one first."))
                        }
                    })??;
                    // Filled now, so the person sees it at once.
                    match team.live_refresh(&id).await {
                        Ok(v) => Ok(format!("`{path}` is live: {} rows now, brought up to date every {every} minutes.", v["rows"])),
                        Err(e) => Ok(format!("`{path}` is set to stay live every {every} minutes, but the first run failed: {e}")),
                    }
                }
            },
        )
        .with_preview(|args| {
            format!(
                "A live sheet: {} kept up to date every {} minutes from this read-only query{}:\n{}",
                args["path"].as_str().unwrap_or("?"),
                args["every_minutes"].as_u64().unwrap_or(0),
                args["connection"].as_str().map(|c| format!(" on {c}")).unwrap_or_default(),
                args["sql"].as_str().unwrap_or("")
            )
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_become_csv_with_the_query_s_column_order() {
        let answer = "Shop — MySQL ro@db/shop\n2 row(s)\n{\"region\":\"North\",\"total\":\"1,200\",\"note\":null}\n{\"region\":\"West, Coast\",\"total\":\"9\",\"note\":\"said \\\"hi\\\"\"}\n";
        let (csv, n) = rows_to_csv(answer).unwrap();
        assert_eq!(n, 2);
        assert_eq!(csv, "region,total,note\nNorth,\"1,200\",\n\"West, Coast\",9,\"said \"\"hi\"\"\"\n");
        assert_eq!(rows_to_csv("Shop\n0 rows.").unwrap().1, 0);
        assert!(rows_to_csv("no database is connected").is_err());
    }

    #[tokio::test]
    async fn a_live_sheet_fills_on_schedule_and_says_when_it_fails() {
        let dir = tempfile::tempdir().unwrap();
        let team = Team::open(dir.path()).unwrap();
        team.edit_live(|all| all.push(LiveSheet { id: "l1".into(), agent: "anna".into(), path: "live/sales.csv".into(), sql: "SELECT 1".into(), every_minutes: 5, created_at: 1, ..Default::default() })).unwrap();
        assert!(team.live_sheets()[0].due(util::now()));
        let v = team.live_refresh_with("l1", |args| async move {
            assert_eq!(args["sql"], "SELECT 1");
            Ok(("x\n1 row(s)\n{\"a\":1,\"b\":\"two\"}".to_string(), false))
        }).await.unwrap();
        assert_eq!(v["rows"], 1);
        let csv = team.paths.work("anna").join("live/sales.csv");
        assert_eq!(std::fs::read_to_string(&csv).unwrap(), "a,b\n1,two\n");
        let l = &team.live_sheets()[0];
        assert!(l.last_ok > 0 && l.last_error.is_none() && !l.due(util::now()));
        assert_eq!(team.live_of("anna", &csv.canonicalize().unwrap()).unwrap().id, "l1");
        // A failure keeps the last good rows and says why.
        assert!(team.live_refresh_with("l1", |_| async { Ok(("query failed: no such table".to_string(), true)) }).await.is_err());
        assert_eq!(std::fs::read_to_string(&csv).unwrap(), "a,b\n1,two\n");
        assert!(team.live_sheets()[0].last_error.as_deref().unwrap().contains("no such table"));
        team.live_stop("l1").unwrap();
        assert!(team.live_sheets().is_empty());
    }
}
