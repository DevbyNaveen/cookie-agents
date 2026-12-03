//! Enkeon Build's automations (2026-12-04): a task given to an app's chat on a schedule.
//!
//! The hour is the person's own, in their time zone, through clock changes. A run is a message in the
//! app's chat, so it has steps, an answer and a version, and counts against the month's allowance like
//! any other. While Cookie is busy on that app a run waits; one missed while the host was off happens
//! once, then the schedule goes on.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, State};
use axum::Json;
use chrono::{DateTime, Datelike, Duration as Span, LocalResult, NaiveTime, TimeZone, Utc, Weekday};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::build::{id_ok, Answer, Refused};
use crate::{util, Team, TeamEvent};

const MOST: usize = 20;
const TASK_CHARS: usize = 2_000;
const DAYS: [(&str, Weekday); 7] = [
    ("mon", Weekday::Mon), ("tue", Weekday::Tue), ("wed", Weekday::Wed), ("thu", Weekday::Thu),
    ("fri", Weekday::Fri), ("sat", Weekday::Sat), ("sun", Weekday::Sun),
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "every", rename_all = "snake_case")]
pub(crate) enum When {
    Hours { n: u32 },
    Day { at: String },
    Weekday { at: String },
    Week { day: String, at: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Automation {
    id: String,
    app: String,
    task: String,
    when: When,
    tz: String,
    on: bool,
    /// Seconds. What comes next, and when it last ran.
    next: u64,
    #[serde(default)]
    last: Option<u64>,
    /// Why the last run didn't start, in plain words.
    #[serde(default)]
    problem: Option<String>,
}

fn time_of(at: &str) -> Result<NaiveTime, String> {
    NaiveTime::parse_from_str(at.trim(), "%H:%M").map_err(|_| "A time is like 08:30.".to_string())
}

fn day_of(day: &str) -> Result<Weekday, String> {
    DAYS.iter().find(|(n, _)| *n == day).map(|(_, w)| *w).ok_or_else(|| "That isn't a day of the week.".to_string())
}

/// The first run after `after`, in seconds.
fn next_after(w: &When, tz: &str, after: u64) -> Result<u64, String> {
    let tz: Tz = tz.parse().map_err(|_| "That time zone isn't known.".to_string())?;
    let (time, day): (NaiveTime, Box<dyn Fn(Weekday) -> bool>) = match w {
        When::Hours { n } if (1..=168).contains(n) => return Ok(after + u64::from(*n) * 3_600),
        When::Hours { .. } => return Err("Every 1 to 168 hours.".into()),
        When::Day { at } => (time_of(at)?, Box::new(|_| true)),
        When::Weekday { at } => (time_of(at)?, Box::new(|d| !matches!(d, Weekday::Sat | Weekday::Sun))),
        When::Week { day, at } => {
            let want = day_of(day)?;
            (time_of(at)?, Box::new(move |d| d == want))
        }
    };
    let from: DateTime<Utc> = DateTime::from_timestamp(after as i64, 0).ok_or("That time can't be read.")?;
    let today = from.with_timezone(&tz).date_naive();
    for n in 0..=8 {
        let date = today + Span::days(n);
        if !day(date.weekday()) {
            continue;
        }
        // An hour that comes twice is the first; one that is skipped is the hour after it.
        let local = date.and_time(time);
        let at = match tz.from_local_datetime(&local) {
            LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => Some(t),
            LocalResult::None => tz.from_local_datetime(&(local + Span::hours(1))).earliest(),
        };
        if let Some(t) = at.map(|t| t.timestamp()).filter(|t| *t > from.timestamp()) {
            return Ok(t as u64);
        }
    }
    Err("No day fits that.".into())
}

fn one() -> std::sync::MutexGuard<'static, ()> {
    static L: Mutex<()> = Mutex::new(());
    L.lock().unwrap_or_else(|e| e.into_inner())
}

fn view(a: &Automation) -> Value {
    json!({"id": a.id, "app": a.app, "task": a.task, "when": a.when, "tz": a.tz, "on": a.on, "next": a.on.then_some(a.next * 1_000), "last": a.last.map(|t| t * 1_000), "problem": a.problem})
}

impl Team {
    fn automations_path(&self) -> PathBuf {
        self.paths.root.join("build-automations.json")
    }

    fn automations(&self) -> Vec<Automation> {
        util::read_json(&self.automations_path())
    }

    /// Change the list, whole, and keep it.
    fn change_automations<T>(&self, f: impl FnOnce(&mut Vec<Automation>) -> Result<T, String>) -> Result<T, String> {
        let _one = one();
        let mut list = self.automations();
        let out = f(&mut list)?;
        util::write_json(&self.automations_path(), &list)?;
        Ok(out)
    }

    /// An app is gone: so are its automations.
    pub(crate) fn forget_automations(&self, app: &str) {
        if self.automations().iter().any(|a| a.app == app) {
            let _ = self.change_automations(|l| { l.retain(|a| a.app != app); Ok(()) });
        }
    }

    /// Start what is due. An app Cookie is working on keeps its turn until it is free.
    async fn automations_due(self: &Arc<Self>) {
        let now = util::now();
        for a in self.automations().into_iter().filter(|a| a.on && a.next <= now) {
            // `None`: Cookie is busy on that app, or it waits for the person; try again soon.
            let Some(r) = self.build_scheduled(&a.app, &a.task).await else { continue };
            let gone = matches!(&r, Err(e) if e == crate::build::APP_GONE);
            let _ = self.change_automations(|l| {
                if gone {
                    l.retain(|x| x.id != a.id);
                } else if let Some(x) = l.iter_mut().find(|x| x.id == a.id) {
                    match next_after(&x.when, &x.tz, now) {
                        Ok(t) => x.next = t,
                        Err(_) => x.on = false,
                    }
                    if r.is_ok() {
                        x.last = Some(now);
                    }
                    x.problem = r.as_ref().err().cloned();
                }
                Ok(())
            });
            self.emit(TeamEvent::Workspace { agent: a.app });
        }
    }

    /// Look twice a minute. Started once with the team.
    pub(crate) fn watch_automations(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut every = tokio::time::interval(std::time::Duration::from_secs(30));
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                every.tick().await;
                let Some(team) = weak.upgrade() else { return };
                team.automations_due().await;
            }
        });
    }
}

/* ---------- routes ---------- */

fn all(team: &Team) -> Json<Value> {
    Json(json!({"automations": team.automations().iter().map(view).collect::<Vec<_>>()}))
}

fn no_such() -> String {
    "That automation isn't here.".to_string()
}

fn task_ok(task: &str) -> Result<String, String> {
    let t = task.trim();
    if t.is_empty() || t.chars().count() > TASK_CHARS {
        return Err(format!("Say what to do, in 1 to {TASK_CHARS} characters."));
    }
    Ok(t.to_string())
}

pub(crate) async fn list(State(team): State<Arc<Team>>) -> Answer {
    Ok(all(&team))
}

#[derive(Deserialize)]
pub(crate) struct Add {
    app: String,
    task: String,
    when: When,
    tz: String,
}

pub(crate) async fn add(State(team): State<Arc<Team>>, Json(a): Json<Add>) -> Answer {
    if !id_ok(&a.app) || !team.agents().await.iter().any(|x| x.id == a.app) {
        return Err(Refused::from(crate::build::APP_GONE.to_string()));
    }
    let task = task_ok(&a.task)?;
    let next = next_after(&a.when, &a.tz, util::now())?;
    team.change_automations(|l| {
        if l.len() >= MOST {
            return Err(format!("You can have {MOST} automations. Remove one you don't use."));
        }
        l.push(Automation { id: format!("a-{}", util::random_hex(8)), app: a.app, task, when: a.when, tz: a.tz, on: true, next, last: None, problem: None });
        Ok(())
    })?;
    Ok(all(&team))
}

#[derive(Deserialize)]
pub(crate) struct Change {
    task: Option<String>,
    when: Option<When>,
    tz: Option<String>,
    on: Option<bool>,
}

pub(crate) async fn set(State(team): State<Arc<Team>>, Path(id): Path<String>, Json(c): Json<Change>) -> Answer {
    team.change_automations(|l| {
        let a = l.iter_mut().find(|a| a.id == id).ok_or_else(no_such)?;
        let mut new = a.clone();
        if let Some(t) = &c.task {
            new.task = task_ok(t)?;
        }
        new.when = c.when.unwrap_or(new.when);
        new.tz = c.tz.unwrap_or(new.tz);
        new.on = c.on.unwrap_or(new.on);
        new.next = next_after(&new.when, &new.tz, util::now())?;
        new.problem = None;
        *a = new;
        Ok(())
    })?;
    Ok(all(&team))
}

pub(crate) async fn remove(State(team): State<Arc<Team>>, Path(id): Path<String>) -> Answer {
    team.change_automations(|l| { l.retain(|a| a.id != id); Ok(()) })?;
    Ok(all(&team))
}

/// Run it now, outside its schedule.
pub(crate) async fn run(State(team): State<Arc<Team>>, Path(id): Path<String>) -> Answer {
    let a = team.automations().into_iter().find(|a| a.id == id).ok_or_else(no_such)?;
    team.build_scheduled(&a.app, &a.task).await.ok_or_else(|| "Cookie is working on that app. Try again when it is done.".to_string())??;
    team.change_automations(|l| {
        if let Some(x) = l.iter_mut().find(|x| x.id == id) {
            x.last = Some(util::now());
            x.problem = None;
        }
        Ok(())
    })?;
    Ok(all(&team))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> u64 {
        DateTime::parse_from_rfc3339(s).unwrap().timestamp() as u64
    }

    #[test]
    fn the_hour_stays_the_persons_own_through_clock_changes() {
        let w = When::Day { at: "09:00".into() };
        // Riga: +02:00 in winter, +03:00 from 28 March 2027.
        assert_eq!(next_after(&w, "Europe/Riga", at("2027-03-26T12:00:00Z")).unwrap(), at("2027-03-27T07:00:00Z"));
        assert_eq!(next_after(&w, "Europe/Riga", at("2027-03-27T12:00:00Z")).unwrap(), at("2027-03-28T06:00:00Z"));
        // 03:30 doesn't come that night: the hour after it.
        assert_eq!(next_after(&When::Day { at: "03:30".into() }, "Europe/Riga", at("2027-03-27T22:00:00Z")).unwrap(), at("2027-03-28T01:30:00Z"));
    }

    #[test]
    fn days_are_kept() {
        // 4 December 2026 is a Friday.
        let after = at("2026-12-04T10:00:00Z");
        assert_eq!(next_after(&When::Weekday { at: "09:00".into() }, "UTC", after).unwrap(), at("2026-12-07T09:00:00Z"));
        assert_eq!(next_after(&When::Week { day: "fri".into(), at: "09:00".into() }, "UTC", after).unwrap(), at("2026-12-11T09:00:00Z"));
        assert_eq!(next_after(&When::Hours { n: 6 }, "UTC", after).unwrap(), after + 21_600);
    }

    #[test]
    fn what_makes_no_sense_is_refused() {
        for w in [When::Hours { n: 0 }, When::Day { at: "25:00".into() }, When::Week { day: "someday".into(), at: "09:00".into() }] {
            assert!(next_after(&w, "UTC", 0).is_err(), "{w:?}");
        }
        assert!(next_after(&When::Hours { n: 1 }, "Mars/Base", 0).is_err());
    }
}
