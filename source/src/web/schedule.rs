//! Scheduled collections: daily, weekly or monthly at a time of day in a chosen time zone. The
//! web service starts them like a collection from the page (same options, uploads included).
//! A schedule that comes due while another collection runs waits for it, up to an hour.

use super::config::{write_private, WebConfig};
use super::runs::{CollectOptions, Runs};
use anyhow::{anyhow, bail, Result};
use chrono::{DateTime, Datelike, Duration as CDuration, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long a due schedule waits for a running collection before it is skipped.
const MAX_WAIT_MIN: i64 = 60;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Fired {
    pub at: i64,
    #[serde(default)]
    pub due: i64,
    #[serde(default)]
    pub run: Option<String>,
    /// started, skipped or error
    pub status: String,
    #[serde(default)]
    pub message: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// daily, weekly or monthly
    pub frequency: String,
    /// HH:MM, 24-hour
    pub time: String,
    /// weekly: 1 = Monday … 7 = Sunday
    #[serde(default)]
    pub weekdays: Vec<u32>,
    /// monthly: 1-31 (shorter months run on their last day), or -1 for the last day
    #[serde(default)]
    pub monthday: i32,
    /// local, UTC or an IANA name such as Asia/Riyadh
    pub timezone: String,
    pub options: CollectOptions,
    #[serde(default)]
    pub created: i64,
    #[serde(default)]
    pub history: Vec<Fired>,
}

fn yes() -> bool {
    true
}

impl Schedule {
    pub fn validate(&mut self, cfg: &WebConfig) -> Result<()> {
        self.name = self.name.trim().to_string();
        if self.name.is_empty() || self.name.chars().count() > 64 || self.name.chars().any(|c| c.is_control()) {
            bail!("the name must be 1 to 64 characters");
        }
        parse_time(&self.time)?;
        crate::util::parse_zone(&self.timezone)?;
        match self.frequency.as_str() {
            "daily" => {}
            "weekly" => {
                self.weekdays.sort();
                self.weekdays.dedup();
                if self.weekdays.is_empty() || self.weekdays.iter().any(|d| !(1..=7).contains(d)) {
                    bail!("choose at least one day of the week");
                }
            }
            "monthly" => {
                if !(self.monthday == -1 || (1..=31).contains(&self.monthday)) {
                    bail!("choose a day of the month (1-31 or the last day)");
                }
            }
            _ => bail!("the frequency must be daily, weekly or monthly"),
        }
        // the same checks as starting a collection from the page
        super::runs::collect_args(cfg, &self.options, "schedule-check")?;
        Ok(())
    }

    /// "Every Sunday at 02:00 (Asia/Riyadh)"
    pub fn describe(&self) -> String {
        const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
        let when = match self.frequency.as_str() {
            "daily" => "Every day".to_string(),
            "weekly" if self.weekdays.len() == 7 => "Every day".to_string(),
            "weekly" if self.weekdays == [1, 2, 3, 4, 5] => "Every weekday (Monday to Friday)".to_string(),
            "weekly" if self.weekdays == [1, 2, 3, 4, 7] => "Sunday to Thursday".to_string(),
            "weekly" => format!("Every {}", self.weekdays.iter().filter_map(|d| DAYS.get(*d as usize - 1)).cloned().collect::<Vec<_>>().join(", ")),
            "monthly" if self.monthday == -1 => "On the last day of every month".to_string(),
            "monthly" => format!("On day {} of every month", self.monthday),
            _ => "?".to_string(),
        };
        format!("{when} at {} ({})", self.time, zone_name(&self.timezone))
    }
}

fn zone_name(z: &str) -> String {
    let t = z.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("local") { format!("server time, {}", chrono::Local::now().format("UTC%:z")) } else { t.to_string() }
}

fn parse_time(s: &str) -> Result<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M").map_err(|_| anyhow!("the time must be HH:MM (24-hour), e.g. 02:00"))
}

fn last_day(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1).and_then(|d| d.pred_opt()).map(|d| d.day()).unwrap_or(28)
}

fn matches(s: &Schedule, d: NaiveDate) -> bool {
    match s.frequency.as_str() {
        "daily" => true,
        "weekly" => s.weekdays.contains(&d.weekday().number_from_monday()),
        "monthly" => {
            let last = last_day(d.year(), d.month());
            let want = if s.monthday == -1 { last } else { (s.monthday as u32).min(last) };
            d.day() == want
        }
        _ => false,
    }
}

/// A wall-clock time in `tz` as UTC: inside a DST gap it moves forward to the first valid
/// minute; when the clock goes back it takes the first of the two.
fn to_utc<Z: TimeZone>(tz: &Z, ndt: NaiveDateTime) -> Option<DateTime<Utc>> {
    for step in 0..=240 {
        match tz.from_local_datetime(&(ndt + CDuration::minutes(step))) {
            LocalResult::Single(d) => return Some(d.with_timezone(&Utc)),
            LocalResult::Ambiguous(a, b) => return Some(a.with_timezone(&Utc).min(b.with_timezone(&Utc))),
            LocalResult::None => continue,
        }
    }
    None
}

fn next_in<Z: TimeZone>(s: &Schedule, tz: &Z, after: DateTime<Utc>, n: usize) -> Vec<DateTime<Utc>> {
    let Ok(t) = parse_time(&s.time) else { return Vec::new() };
    let mut out = Vec::new();
    let mut d = after.with_timezone(tz).date_naive() - CDuration::days(1);
    for _ in 0..800 {
        if matches(s, d)
            && let Some(u) = to_utc(tz, d.and_time(t))
            && u > after
        {
            out.push(u);
            if out.len() >= n {
                break;
            }
        }
        d = match d.succ_opt() {
            Some(x) => x,
            None => break,
        };
    }
    out
}

/// The next `n` run times after `after`.
pub fn next_runs(s: &Schedule, after: DateTime<Utc>, n: usize) -> Vec<DateTime<Utc>> {
    match crate::util::parse_zone(&s.timezone) {
        Ok(crate::util::Zone::Local) => next_in(s, &chrono::Local, after, n),
        Ok(crate::util::Zone::Utc) => next_in(s, &Utc, after, n),
        Ok(crate::util::Zone::Named(z)) => next_in(s, &z, after, n),
        Err(_) => Vec::new(),
    }
}

/// "Sun 2026-12-13 02:00" in the schedule's zone, with the UTC offset.
pub fn label(s: &Schedule, t: DateTime<Utc>) -> String {
    let f = "%a %Y-%m-%d %H:%M (UTC%:z)";
    match crate::util::parse_zone(&s.timezone) {
        Ok(crate::util::Zone::Named(z)) => t.with_timezone(&z).format(f).to_string(),
        Ok(crate::util::Zone::Utc) => t.format("%a %Y-%m-%d %H:%M (UTC)").to_string(),
        _ => t.with_timezone(&chrono::Local).format(f).to_string(),
    }
}

pub struct Scheduler {
    cfg: WebConfig,
    runs: Arc<Runs>,
    list: Mutex<Vec<Schedule>>,
    next: Mutex<HashMap<String, DateTime<Utc>>>,
}

impl Scheduler {
    pub fn load(cfg: &WebConfig, runs: Arc<Runs>) -> Arc<Scheduler> {
        let list: Vec<Schedule> = std::fs::read(cfg.schedules()).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| serde_json::from_value(v["schedules"].clone()).ok()).unwrap_or_default();
        let s = Arc::new(Scheduler { cfg: cfg.clone(), runs, list: Mutex::new(list), next: Mutex::new(HashMap::new()) });
        s.replan_all();
        s
    }

    fn save(&self) -> Result<()> {
        let list = self.list.lock().unwrap().clone();
        write_private(&self.cfg.schedules(), &serde_json::to_vec_pretty(&json!({"schedules": list}))?, 0o600, &self.cfg.data)
    }

    /// Next due time of every enabled schedule, counted from now (missed runs are not caught up).
    fn replan_all(&self) {
        let now = Utc::now();
        let list = self.list.lock().unwrap().clone();
        let mut next = self.next.lock().unwrap();
        next.clear();
        for s in list.iter().filter(|s| s.enabled) {
            if let Some(t) = next_runs(s, now, 1).first() {
                next.insert(s.id.clone(), *t);
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<Schedule> {
        self.list.lock().unwrap().iter().find(|s| s.id == id).cloned()
    }

    /// The list for the page: next runs and the outcome of the last run.
    pub fn view(&self) -> Vec<Value> {
        let list = self.list.lock().unwrap().clone();
        let next = self.next.lock().unwrap().clone();
        let now = Utc::now();
        list.iter()
            .map(|s| {
                let upcoming = if s.enabled { next_runs(s, now, 3) } else { Vec::new() };
                let last = s.history.first().map(|f| {
                    let run = f.run.as_ref().and_then(|r| self.runs.get(r));
                    json!({
                        "at": f.at,
                        "due": f.due,
                        "status": run.as_ref().map(|r| r.status.clone()).unwrap_or_else(|| f.status.clone()),
                        "run": f.run,
                        "message": run.as_ref().map(|r| r.message.clone()).filter(|m| !m.is_empty()).unwrap_or_else(|| f.message.clone()),
                        "ok": run.as_ref().map(|r| r.ok),
                        "failed": run.as_ref().map(|r| r.failed),
                        "uploaded": run.as_ref().map(|r| r.uploaded),
                        "upload_failed": run.as_ref().map(|r| r.upload_failed),
                    })
                });
                let waiting = next.get(&s.id).map(|t| *t <= now && s.enabled).unwrap_or(false);
                json!({
                    "id": s.id,
                    "name": s.name,
                    "enabled": s.enabled,
                    "frequency": s.frequency,
                    "time": s.time,
                    "weekdays": s.weekdays,
                    "monthday": s.monthday,
                    "timezone": s.timezone,
                    "options": s.options,
                    "created": s.created,
                    "describe": s.describe(),
                    "next": upcoming.iter().map(|t| json!({"at": t.timestamp(), "label": label(s, *t)})).collect::<Vec<_>>(),
                    "waiting": waiting,
                    "last": last,
                    "history": s.history.iter().take(10).map(|f| {
                        let run = f.run.as_ref().and_then(|r| self.runs.get(r));
                        json!({"at": f.at, "due": f.due, "run": f.run, "status": run.as_ref().map(|r| r.status.clone()).unwrap_or_else(|| f.status.clone()), "message": f.message})
                    }).collect::<Vec<_>>(),
                })
            })
            .collect()
    }

    pub fn create(&self, mut s: Schedule) -> Result<String> {
        s.validate(&self.cfg)?;
        let mut list = self.list.lock().unwrap();
        if list.iter().any(|x| x.name.eq_ignore_ascii_case(&s.name)) {
            bail!("a schedule named '{}' already exists", s.name);
        }
        if list.len() >= 100 {
            bail!("at most 100 schedules");
        }
        s.id = format!("s-{}", super::store::hex(&super::config::random_bytes::<5>()));
        s.created = Utc::now().timestamp();
        s.history.clear();
        let id = s.id.clone();
        list.push(s);
        drop(list);
        self.save()?;
        self.replan_all();
        Ok(id)
    }

    pub fn update(&self, id: &str, mut s: Schedule) -> Result<()> {
        s.validate(&self.cfg)?;
        let mut list = self.list.lock().unwrap();
        if list.iter().any(|x| x.id != id && x.name.eq_ignore_ascii_case(&s.name)) {
            bail!("a schedule named '{}' already exists", s.name);
        }
        let cur = list.iter_mut().find(|x| x.id == id).ok_or_else(|| anyhow!("no such schedule"))?;
        s.id = cur.id.clone();
        s.created = cur.created;
        s.history = std::mem::take(&mut cur.history);
        *cur = s;
        drop(list);
        self.save()?;
        self.replan_all();
        Ok(())
    }

    pub fn set_enabled(&self, id: &str, on: bool) -> Result<()> {
        let mut list = self.list.lock().unwrap();
        list.iter_mut().find(|x| x.id == id).ok_or_else(|| anyhow!("no such schedule"))?.enabled = on;
        drop(list);
        self.save()?;
        self.replan_all();
        Ok(())
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        let mut list = self.list.lock().unwrap();
        let n = list.len();
        list.retain(|x| x.id != id);
        if list.len() == n {
            bail!("no such schedule");
        }
        drop(list);
        self.save()?;
        self.replan_all();
        Ok(())
    }

    /// Schedules that use an upload destination (names).
    pub fn using_destination(&self, dest: &str) -> Vec<String> {
        self.list.lock().unwrap().iter().filter(|s| s.options.upload.iter().any(|d| d == dest)).map(|s| s.name.clone()).collect()
    }

    /// Schedules that use a list or a CA bundle (names).
    /// (schedule name, source) of every schedule that collects from the list `input`.
    pub fn sources_for_input(&self, input: &str) -> Vec<(String, String)> {
        self.list
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.options.input == input)
            .map(|s| (s.name.clone(), super::store::source_name(&s.options.source).unwrap_or("vcenter").to_string()))
            .collect()
    }

    pub fn using_file(&self, input: Option<&str>, ca: Option<&str>) -> Vec<String> {
        self.list
            .lock()
            .unwrap()
            .iter()
            .filter(|s| input.map(|i| s.options.input == i).unwrap_or(false) || ca.map(|c| s.options.ca.iter().any(|x| x == c)).unwrap_or(false))
            .map(|s| s.name.clone())
            .collect()
    }

    fn record(&self, id: &str, f: Fired) {
        let mut list = self.list.lock().unwrap();
        if let Some(s) = list.iter_mut().find(|x| x.id == id) {
            s.history.insert(0, f);
            s.history.truncate(30);
        }
        drop(list);
        let _ = self.save();
    }

    /// Starts the schedule's collection now. `due`: the planned time (0 for "run now").
    pub fn fire(&self, id: &str, due: i64) -> Result<String> {
        let s = self.get(id).ok_or_else(|| anyhow!("no such schedule"))?;
        let opts = serde_json::to_value(&s.options)?;
        match self.runs.start_from("collect", opts, Some((s.id.clone(), s.name.clone()))) {
            Ok(run) => {
                self.record(id, Fired { at: Utc::now().timestamp(), due, run: Some(run.clone()), status: "started".into(), message: String::new() });
                Ok(run)
            }
            Err(e) => {
                if due == 0 {
                    return Err(e);
                }
                self.record(id, Fired { at: Utc::now().timestamp(), due, run: None, status: "error".into(), message: format!("{e:#}") });
                Err(e)
            }
        }
    }

    /// One pass: start what is due (or let it wait while another collection runs).
    fn tick(&self) {
        let now = Utc::now();
        let due: Vec<(String, DateTime<Utc>)> = self.next.lock().unwrap().iter().filter(|(_, t)| **t <= now).map(|(k, v)| (k.clone(), *v)).collect();
        for (id, when) in due {
            let Some(s) = self.get(&id) else { continue };
            if !s.enabled {
                continue;
            }
            let busy = self.runs.active_collect();
            if let Some(other) = busy {
                if now - when > CDuration::minutes(MAX_WAIT_MIN) {
                    self.record(&id, Fired { at: now.timestamp(), due: when.timestamp(), run: None, status: "skipped".into(), message: format!("collection {other} was still running after {MAX_WAIT_MIN} minutes") });
                } else {
                    continue; // try again on the next pass
                }
            } else {
                let _ = self.fire(&id, when.timestamp());
            }
            // plan the following run
            let mut next = self.next.lock().unwrap();
            match next_runs(&s, now.max(when), 1).first() {
                Some(t) => {
                    next.insert(id.clone(), *t);
                }
                None => {
                    next.remove(&id);
                }
            }
        }
    }

    pub fn spawn(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                // wake a little after each full minute boundary passes, every 15 s
                tokio::time::sleep(Duration::from_secs(15)).await;
                me.tick();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sched(freq: &str, time: &str, tz: &str) -> Schedule {
        Schedule {
            id: "s1".into(),
            name: "t".into(),
            enabled: true,
            frequency: freq.into(),
            time: time.into(),
            weekdays: vec![],
            monthday: 0,
            timezone: tz.into(),
            options: CollectOptions::default(),
            created: 0,
            history: vec![],
        }
    }

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn daily_weekly_monthly() {
        let s = sched("daily", "02:00", "Asia/Riyadh");
        let n = next_runs(&s, at("2026-12-06T18:00:00+03:00"), 3);
        assert_eq!(n, vec![at("2026-12-07T02:00:00+03:00"), at("2026-12-08T02:00:00+03:00"), at("2026-12-09T02:00:00+03:00")]);
        // exactly at the time: the next one
        assert_eq!(next_runs(&s, at("2026-12-07T02:00:00+03:00"), 1), vec![at("2026-12-08T02:00:00+03:00")]);
        let mut w = sched("weekly", "23:30", "UTC");
        w.weekdays = vec![7, 3];
        let n = next_runs(&w, at("2026-12-06T23:31:00Z"), 3); // Sunday after the time
        assert_eq!(n, vec![at("2026-12-09T23:30:00Z"), at("2026-12-13T23:30:00Z"), at("2026-12-16T23:30:00Z")]);
        let mut m = sched("monthly", "01:15", "UTC");
        m.monthday = 31;
        let n = next_runs(&m, at("2027-01-31T02:00:00Z"), 3);
        assert_eq!(n, vec![at("2027-02-28T01:15:00Z"), at("2027-03-31T01:15:00Z"), at("2027-04-30T01:15:00Z")]);
        m.monthday = -1;
        assert_eq!(next_runs(&m, at("2028-02-01T00:00:00Z"), 1), vec![at("2028-02-29T01:15:00Z")]);
        assert!(s.describe().contains("Every day at 02:00 (Asia/Riyadh)"));
        w.weekdays = vec![1, 2, 3, 4, 7];
        assert!(w.describe().starts_with("Sunday to Thursday"));
    }

    #[test]
    fn daylight_saving() {
        // Europe/Berlin springs forward 2027-03-28 02:00 -> 03:00 and falls back 2027-10-31 03:00 -> 02:00
        let s = sched("daily", "02:30", "Europe/Berlin");
        let n = next_runs(&s, at("2027-03-27T12:00:00Z"), 2);
        assert_eq!(n[0], at("2027-03-28T01:00:00Z")); // 02:30 does not exist: 03:00 CEST
        assert_eq!(n[1], at("2027-03-29T00:30:00Z"));
        let n = next_runs(&s, at("2027-10-30T12:00:00Z"), 1);
        assert_eq!(n[0], at("2027-10-31T00:30:00Z")); // the first 02:30 (CEST)
    }
}
