//! A job, played back (2026-11-29).
//!
//! Every job leaves a record: its signed trace (each tool call, when it started
//! and ended, what was decided about it, under the job's id), its conversation
//! (each call's arguments and what came back), its receipts, the changes it
//! made in its Parallax worlds, and, when it used its browser, a picture of each
//! page it read (`browser::snap`). The replay puts them on one timeline, in
//! order, so the person can step through what the agent did and saw: what it
//! looked up, what it opened, what it changed, what was asked of them and what
//! they said.

use std::collections::HashMap;

use cookie_harness::Session;
use serde_json::{json, Value};

use crate::store::Job;
use crate::{util, Team};

/// The most of a call's arguments and its answer the replay carries.
const ARGS_MAX: usize = 1_500;
const RESULT_MAX: usize = 2_500;

impl Team {
    /// The job's timeline: its steps, its pages, its changes, in order.
    pub async fn job_replay(&self, agent: &str, job_id: &str) -> Result<Value, String> {
        if job_id.is_empty() || !job_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err("Not a job.".into());
        }
        let job = util::read_jsonl::<Job>(&self.paths.jobs(agent)).into_iter().rev().find(|j| j.id == job_id);
        let running: Value = util::read_json(&self.paths.agent(agent).join("running.json"));
        let (started, finished) = match &job {
            Some(j) => (j.started_at, j.finished_at),
            None if running["job"] == job_id => (running["started_at"].as_u64().unwrap_or(0), None),
            None => return Err("No such job.".into()),
        };

        // The calls, from the trace: in order, with their times and the decisions on them.
        #[derive(Default)]
        struct Call {
            tool: String,
            start: Option<u64>,
            end: Option<u64>,
            verdict: Option<String>,
        }
        let mut order: Vec<String> = Vec::new();
        let mut calls: HashMap<String, Call> = HashMap::new();
        for v in util::read_jsonl::<Value>(&self.paths.trace(agent)) {
            if v["run"].as_str() != Some(job_id) {
                continue;
            }
            let Some(id) = v["fields"]["id"].as_str() else { continue };
            let c = calls.entry(id.to_string()).or_insert_with(|| {
                order.push(id.to_string());
                Call::default()
            });
            match v["kind"].as_str() {
                Some("call") => {
                    c.start = v["at"].as_u64();
                    c.tool = v["fields"]["tool"].as_str().unwrap_or("").to_string();
                }
                Some("result") => c.end = v["at"].as_u64(),
                Some("decision") => c.verdict = v["fields"]["verdict"].as_str().map(str::to_string),
                _ => {}
            }
        }

        // Their arguments and answers, from the conversation.
        let mut args: HashMap<String, (String, Value)> = HashMap::new();
        let mut results: HashMap<String, (String, bool)> = HashMap::new();
        let path = self.paths.session(agent);
        if path.exists() {
            if let Ok(session) = Session::load(&path).await {
                for m in session.messages() {
                    for (id, name, a) in m.tool_calls() {
                        if calls.contains_key(id) {
                            args.insert(id.to_string(), (name.to_string(), a.clone()));
                        }
                    }
                    for c in m.content() {
                        if let cookie_harness::message::Content::ToolResult { id, output, is_error } = c {
                            if calls.contains_key(id) {
                                results.insert(id.clone(), (output.clone(), *is_error));
                            }
                        }
                    }
                }
            }
        }
        let receipts: HashMap<String, Value> = job.as_ref().map(|j| j.receipts.iter().map(|r| (r.receipt.id.clone(), json!({"decision": r.receipt.decision, "outcome": r.receipt.outcome, "because": r.because_line(), "from_data": r.receipt.from_data}))).collect()).unwrap_or_default();

        let mut events: Vec<Value> = Vec::new();
        for id in &order {
            let c = &calls[id];
            let (name, a) = args.get(id).cloned().unwrap_or_else(|| (c.tool.clone(), Value::Null));
            let (_, did, with) = crate::steps::words(self, &name, &a);
            let (kind, detail) = crate::steps::brief(&name, &a);
            let (out, failed) = results.get(id).cloned().unwrap_or_default();
            events.push(json!({
                "type": "step",
                "at": c.start.unwrap_or(started * 1000),
                "ms": c.start.zip(c.end).map(|(s, e)| e.saturating_sub(s)),
                "tool": name,
                "did": did,
                "with": with,
                "kind": kind,
                "detail": detail,
                "args": util::clip(&serde_json::to_string_pretty(&a).unwrap_or_default(), ARGS_MAX),
                "result": util::clip(&out, RESULT_MAX),
                "failed": failed,
                "verdict": c.verdict,
                "receipt": receipts.get(id),
            }));
        }

        // The pages its browser showed, kept with the job.
        for f in util::read_jsonl::<Value>(&self.paths.agent(agent).join("replays").join(job_id).join("frames.jsonl")) {
            let Some(file) = f["file"].as_str() else { continue };
            events.push(json!({"type": "page", "at": f["at"], "url": f["url"], "picture": self.replay_link(agent, &format!("{job_id}/{file}"))?}));
        }

        // What it changed in its worlds while it worked.
        let (from, to) = (started, finished.unwrap_or_else(util::now) + 5);
        if let Ok(px) = self.parallax() {
            for (id, _) in self.own_worlds(agent) {
                let name = px.worlds.get(&id).map(|w| w.name).unwrap_or_default();
                for e in px.worlds.timeline(&id) {
                    if e.at < from || e.at > to || !matches!(e.kind.as_str(), "do" | "undo" | "merge" | "rewind" | "kept" | "made" | "forked") {
                        continue;
                    }
                    // An action that changed no file is already a step; only real changes are shown.
                    if e.files.is_empty() && e.kind == "do" {
                        continue;
                    }
                    events.push(json!({"type": "change", "at": e.at * 1000, "world": id, "world_name": name, "what": e.what, "files": e.files, "change": e.change}));
                }
            }
        }
        events.sort_by_key(|e| e["at"].as_u64().unwrap_or(0));

        Ok(json!({
            "job": {
                "id": job_id,
                "input": job.as_ref().map(|j| util::clip(&j.input, 2_000)).unwrap_or_else(|| running["input"].as_str().unwrap_or("").to_string()),
                "answer": job.as_ref().map(|j| util::clip(&j.answer, 4_000)),
                "status": job.as_ref().map(|j| format!("{:?}", j.status).to_lowercase()).unwrap_or_else(|| "running".into()),
                "started_at": started,
                "finished_at": finished,
                "tokens": job.as_ref().map(|j| j.tokens),
            },
            "events": events,
        }))
    }

    /// The agent's jobs that can be played back, newest first (id, when, what it was asked, how it ended).
    pub fn replayable_jobs(&self, agent: &str, limit: usize) -> Value {
        let jobs = util::read_jsonl::<Job>(&self.paths.jobs(agent));
        json!(jobs.iter().rev().take(limit).map(|j| json!({"id": j.id, "at": j.started_at, "input": util::clip(&j.input, 140), "status": format!("{:?}", j.status).to_lowercase(), "steps": j.steps.len()})).collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_job_plays_back_its_steps_pages_and_changes_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let team = Team::open(dir.path()).unwrap();
        let a = "anna";
        std::fs::create_dir_all(team.paths.agent(a)).unwrap();
        let t0 = 1_800_000_000u64;
        // The trace: one call in this job, one in another.
        for (kind, id, run, at, extra) in [
            ("call", "c1", "job-1", t0 * 1000 + 100, json!({"tool": "web_search"})),
            ("decision", "c1", "job-1", t0 * 1000 + 101, json!({"verdict": "allowed"})),
            ("result", "c1", "job-1", t0 * 1000 + 900, json!({})),
            ("call", "c9", "job-2", t0 * 1000 + 50, json!({"tool": "recall"})),
        ] {
            let mut fields = extra;
            fields["id"] = json!(id);
            util::append_jsonl(&team.paths.trace(a), &json!({"at": at, "run": run, "kind": kind, "fields": fields})).unwrap();
        }
        // The conversation as the harness keeps it on disk.
        util::append_jsonl(&team.paths.session(a), &json!({"role": "assistant", "origin": {"origin": "model"}, "content": [{"type": "tool_call", "id": "c1", "name": "web_search", "args": {"query": "Q3 numbers"}}]})).unwrap();
        util::append_jsonl(&team.paths.session(a), &json!({"role": "user", "origin": {"origin": "system"}, "content": [{"type": "tool_result", "id": "c1", "output": "3 results", "is_error": false}]})).unwrap();
        util::append_jsonl(&team.paths.jobs(a), &Job { id: "job-1".into(), agent: a.into(), started_at: t0, finished_at: Some(t0 + 5), input: "Find Q3".into(), ..Default::default() }).unwrap();
        // A page it read.
        let pics = team.paths.agent(a).join("replays/job-1");
        std::fs::create_dir_all(&pics).unwrap();
        std::fs::write(pics.join("1.jpg"), b"\xff\xd8jpeg").unwrap();
        util::append_jsonl(&pics.join("frames.jsonl"), &json!({"at": t0 * 1000 + 950, "url": "https://example.com", "file": "1.jpg"})).unwrap();

        let r = team.job_replay(a, "job-1").await.unwrap();
        let ev = r["events"].as_array().unwrap();
        assert_eq!(ev.len(), 2, "this job's call and page, not the other job's: {ev:?}");
        assert_eq!(ev[0]["type"], "step");
        assert_eq!(ev[0]["tool"], "web_search");
        assert_eq!(ev[0]["ms"], 800);
        assert!(ev[0]["args"].as_str().unwrap().contains("Q3 numbers"));
        assert_eq!(ev[0]["result"], "3 results");
        assert_eq!(ev[0]["verdict"], "allowed");
        assert_eq!(ev[1]["type"], "page");
        let link = ev[1]["picture"].as_str().unwrap();
        let (status, _, body) = team.serve_link(link.trim_start_matches("/f/"), None, false).read();
        assert_eq!((status, body), (200, b"\xff\xd8jpeg".to_vec()), "its picture is served by its link");
        assert_eq!(r["job"]["input"], "Find Q3");
        assert!(team.job_replay(a, "../x").await.is_err());
        assert!(team.job_replay(a, "job-404").await.is_err());
    }
}
