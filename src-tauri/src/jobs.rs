//! Scheduled jobs: prompts that run on a schedule inside a space.
//!
//! A job lives in its space's `space.json`. What happened when it last ran is
//! kept apart, in `jobs-state.json`, so saving the space from the UI never
//! overwrites it. Jobs run on this Mac while Hearth is open (closing the window
//! keeps it running). When a run was due while the Mac slept or Hearth was
//! closed, the most recent missed time runs once when Hearth next looks, unless
//! it's older than the job allows (`catchUpHours`); earlier misses are skipped.
//!
//! Each run is a conversation in the space's history, the same shape the UI
//! saves, so it shows up and streams like any task and can be replied to.

use crate::memory::write_atomic;
use crate::tasks::TaskEvent;
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveTime, TimeZone, Weekday};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "every", rename_all = "camelCase")]
pub enum Schedule {
    /// Every day at `time` ("08:00", local time).
    Day { time: String },
    /// Monday to Friday at `time`.
    Weekdays { time: String },
    /// One day a week: `day` 0 is Monday, 6 is Sunday.
    Week { day: u8, time: String },
    /// Every `hours` hours, on the hour, counted from midnight.
    Hours { hours: u32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub schedule: Schedule,
    /// "auto", "claude", "codex", "gemini", "muse" or "local"; None uses the space's default agent.
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub allow_edits: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// How late a missed run may still start. None: always catch up. Some(0): never.
    #[serde(default = "default_catch_up")]
    pub catch_up_hours: Option<u32>,
    #[serde(default)]
    pub created_at: u64,
}

fn yes() -> bool {
    true
}

fn default_catch_up() -> Option<u32> {
    Some(12)
}

fn parse_time(t: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(t.trim(), "%H:%M").ok()
}

fn valid_job_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Checks jobs that came from the UI or an agent's proposal before they're saved.
pub fn validate(jobs: &[Job]) -> Result<(), String> {
    let mut ids = HashSet::new();
    for j in jobs {
        if !valid_job_id(&j.id) || !ids.insert(&j.id) {
            return Err(format!("Not a job id: {}", j.id));
        }
        if j.name.trim().is_empty() {
            return Err("Give the job a name".into());
        }
        if j.prompt.trim().is_empty() {
            return Err(format!("“{}” needs a prompt: what should the agent do?", j.name));
        }
        let ok = match &j.schedule {
            Schedule::Day { time } | Schedule::Weekdays { time } => parse_time(time).is_some(),
            Schedule::Week { day, time } => *day <= 6 && parse_time(time).is_some(),
            Schedule::Hours { hours } => (1..=24).contains(hours),
        };
        if !ok {
            return Err(format!("“{}” has a schedule Hearth can't read", j.name));
        }
    }
    Ok(())
}

/* ---------- when jobs are due ---------- */

fn at(date: NaiveDate, time: NaiveTime) -> Option<DateTime<Local>> {
    // A time skipped by a daylight saving change doesn't exist that day.
    Local.from_local_datetime(&date.and_time(time)).earliest()
}

fn weekday(day: u8) -> Weekday {
    [
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
        Weekday::Sat,
        Weekday::Sun,
    ][day.min(6) as usize]
}

/// The times the schedule fires in the week either side of `now`.
fn slots_around(s: &Schedule, now: DateTime<Local>) -> Vec<DateTime<Local>> {
    let today = now.date_naive();
    let days = (-8..=8).filter_map(|d| today.checked_add_signed(Duration::days(d)));
    match s {
        Schedule::Day { time } => {
            let Some(t) = parse_time(time) else { return vec![] };
            days.filter_map(|d| at(d, t)).collect()
        }
        Schedule::Weekdays { time } => {
            let Some(t) = parse_time(time) else { return vec![] };
            days.filter(|d| d.weekday().num_days_from_monday() < 5)
                .filter_map(|d| at(d, t))
                .collect()
        }
        Schedule::Week { day, time } => {
            let Some(t) = parse_time(time) else { return vec![] };
            days.filter(|d| d.weekday() == weekday(*day))
                .filter_map(|d| at(d, t))
                .collect()
        }
        Schedule::Hours { hours } => {
            let step = (*hours).clamp(1, 24);
            let days: Vec<NaiveDate> = (-1..=1)
                .filter_map(|d| today.checked_add_signed(Duration::days(d)))
                .collect();
            days.iter()
                .flat_map(|d| {
                    (0..24)
                        .step_by(step as usize)
                        .filter_map(move |h| at(*d, NaiveTime::from_hms_opt(h, 0, 0)?))
                })
                .collect()
        }
    }
}

/// The last time the job was due, at or before `now`.
pub fn last_slot(s: &Schedule, now: DateTime<Local>) -> Option<DateTime<Local>> {
    slots_around(s, now).into_iter().filter(|t| *t <= now).max()
}

/// The next time the job is due, after `now`.
pub fn next_slot(s: &Schedule, now: DateTime<Local>) -> Option<DateTime<Local>> {
    slots_around(s, now).into_iter().filter(|t| *t > now).min()
}

#[derive(Debug, PartialEq)]
pub enum Decision {
    Wait,
    /// Run now for the time it was due (ms).
    Run(u64),
    /// It was due at this time (ms) but too long ago, or the job is paused.
    Skip(u64),
}

fn ms(t: DateTime<Local>) -> u64 {
    t.timestamp_millis().max(0) as u64
}

/// What to do about one job now. `handled` is the due time it last ran or
/// skipped for; a job that never ran counts from when it was made, so a new
/// job doesn't fire at once for a time that passed before it existed.
pub fn decide(job: &Job, handled: Option<u64>, now: DateTime<Local>) -> Decision {
    let Some(slot) = last_slot(&job.schedule, now) else {
        return Decision::Wait;
    };
    let slot_ms = ms(slot);
    if slot_ms <= handled.unwrap_or(job.created_at) {
        return Decision::Wait;
    }
    if !job.enabled {
        return Decision::Skip(slot_ms);
    }
    let late_ms = ms(now).saturating_sub(slot_ms);
    // A minute's grace, so a Mac that wakes a little late still counts as on time.
    let on_time = late_ms <= 60_000;
    match job.catch_up_hours {
        _ if on_time => Decision::Run(slot_ms),
        None => Decision::Run(slot_ms),
        Some(h) if late_ms <= u64::from(h) * 3_600_000 => Decision::Run(slot_ms),
        Some(_) => Decision::Skip(slot_ms),
    }
}

/* ---------- what happened last ---------- */

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobState {
    /// The due time (ms) last run or skipped for.
    #[serde(default)]
    pub handled: Option<u64>,
    /// "running", "done", "failed" or "skipped".
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub last_run_at: Option<u64>,
    #[serde(default)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

fn state_path(space_id: &str) -> Result<PathBuf, String> {
    Ok(crate::spaces::space_dir(space_id)?.join("jobs-state.json"))
}

/// One lock for every space's state file: the scheduler and "Run now" both write them.
static STATE_LOCK: Mutex<()> = Mutex::new(());

pub fn read_states(space_id: &str) -> BTreeMap<String, JobState> {
    state_path(space_id)
        .ok()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn update_state(space_id: &str, job_id: &str, f: impl FnOnce(&mut JobState)) {
    let _g = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = read_states(space_id);
    f(all.entry(job_id.to_string()).or_default());
    if let (Ok(path), Ok(text)) = (state_path(space_id), serde_json::to_string_pretty(&all)) {
        let _ = write_atomic(&path, &text);
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobView {
    pub id: String,
    #[serde(flatten)]
    pub state: JobState,
    /// The next time it's due (ms), if it's switched on.
    pub next_at: Option<u64>,
}

/// Each job's last run and next time, for the space page.
pub fn status(space_id: &str) -> Result<Vec<JobView>, String> {
    let space = crate::spaces::read(space_id)?;
    let states = read_states(space_id);
    let now = Local::now();
    Ok(space
        .jobs
        .iter()
        .map(|j| JobView {
            id: j.id.clone(),
            state: states.get(&j.id).cloned().unwrap_or_default(),
            next_at: j
                .enabled
                .then(|| next_slot(&j.schedule, now).map(ms))
                .flatten(),
        })
        .collect())
}

/* ---------- running a job ---------- */

const CODE_WORDS: &[&str] = &[
    "code", "coding", "bug", "fix", "refactor", "function", "class", "repo", "repository", "test",
    "tests", "compile", "build", "implement", "typescript", "javascript", "python", "rust",
    "swift", "sql", "script", "regex", "api", "endpoint", "commit", "diff", "lint",
];

/// Auto, as the UI does it: coding to Codex, everything else to Claude Code,
/// falling back to whichever is installed.
fn choose_auto(prompt: &str) -> String {
    let coding = prompt
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| CODE_WORDS.contains(&w.to_lowercase().as_str()));
    let (first, second) = if coding {
        ("codex", "claude")
    } else {
        ("claude", "codex")
    };
    if crate::agents::find_command(first).is_some() || crate::agents::find_command(second).is_none() {
        first.into()
    } else {
        second.into()
    }
}

fn pick_agent(job: &Job, space_default: Option<&str>) -> String {
    match job.agent.as_deref().or(space_default) {
        None | Some("auto") => choose_auto(&job.prompt),
        Some(a) => a.to_string(),
    }
}

fn now_ms() -> u64 {
    ms(Local::now())
}

/// Ids for conversations and runs, unique enough without a uuid dependency.
fn new_id(prefix: &str) -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    format!("{prefix}-{}-{:016x}", now_ms(), h.finish())
}

/// The jobs running now, by "space/job", so one job never runs twice at once.
static RUNNING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn claim(key: &str) -> bool {
    let mut g = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(HashSet::new).insert(key.to_string())
}

fn release(key: &str) {
    if let Some(set) = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        set.remove(key);
    }
}

fn schedule_label(s: &Schedule) -> String {
    let time = |t: &str| {
        parse_time(t)
            .map(|t| t.format("%-I:%M %p").to_string())
            .unwrap_or_else(|| t.to_string())
    };
    match s {
        Schedule::Day { time: t } => format!("every day at {}", time(t)),
        Schedule::Weekdays { time: t } => format!("weekdays at {}", time(t)),
        Schedule::Week { day, time: t } => format!("every {} at {}", weekday(*day), time(t)),
        Schedule::Hours { hours: 1 } => "every hour".into(),
        Schedule::Hours { hours } => format!("every {hours} hours"),
    }
}

/// The run as the UI's conversation holds it, kept up to date from the agent's events.
struct Live {
    conversation: Value,
    last_save: Instant,
}

impl Live {
    fn run(&mut self) -> &mut Value {
        &mut self.conversation["turns"][0]["runs"][0]
    }

    fn apply(&mut self, e: &TaskEvent) {
        let run = &self.conversation["turns"][0]["runs"][0];
        let session_key = format!(
            "{}|{}",
            run["agent"].as_str().unwrap_or(""),
            run["model"].as_str().unwrap_or("")
        );
        match e {
            TaskEvent::Session { id } => {
                self.conversation["sessions"][session_key] = json!(id);
            }
            TaskEvent::Text { delta } => {
                let text = format!("{}{delta}", self.run()["text"].as_str().unwrap_or(""));
                self.run()["text"] = json!(text);
            }
            TaskEvent::Message { text } => {
                let old = self.run()["text"].as_str().unwrap_or("").to_string();
                let joined = if old.is_empty() {
                    text.clone()
                } else {
                    format!("{old}\n\n{text}")
                };
                self.run()["text"] = json!(joined);
            }
            TaskEvent::Tool { label } => {
                if let Some(tools) = self.run()["tools"].as_array_mut() {
                    tools.push(json!(label));
                }
            }
            TaskEvent::Model { id } => self.run()["resolvedModel"] = json!(id),
            TaskEvent::Usage { label } => self.run()["usage"] = json!(label),
            TaskEvent::Done { cost_usd } => {
                let r = self.run();
                r["status"] = json!("done");
                r["costUsd"] = json!(cost_usd);
                r["endedAt"] = json!(now_ms());
            }
            TaskEvent::Failed { kind, message } => {
                let r = self.run();
                r["status"] = json!("failed");
                r["error"] = json!({ "kind": kind, "message": message });
                r["endedAt"] = json!(now_ms());
            }
        }
    }
}

/// Saves the conversation and tells the UI, which shows it as it streams.
fn publish(app: &AppHandle, space_id: &str, conversation: &Value) {
    let _ = crate::spaces::save_conversation(Some(space_id), conversation);
    let _ = app.emit("conversation-saved", conversation);
}

/// While an answer streams, save at most this often.
const SAVE_EVERY_MS: u128 = 1500;

/// Starts one run of a job. Returns the conversation's id.
pub fn start(app: &AppHandle, space_id: &str, job_id: &str, due: Option<u64>) -> Result<String, String> {
    let space = crate::spaces::read(space_id)?;
    let job = space
        .jobs
        .iter()
        .find(|j| j.id == job_id)
        .cloned()
        .ok_or("That job no longer exists")?;
    let key = format!("{space_id}/{job_id}");
    if !claim(&key) {
        return Err(format!("“{}” is already running", job.name));
    }
    let agent = pick_agent(&job, space.default_agent.as_deref());
    let files = crate::spaces::files_dir(space_id)?;
    let conv_id = new_id("job");
    let run_id = new_id("run");
    let started = now_ms();
    let conversation = json!({
        "id": conv_id,
        "title": job.name,
        "spaceId": space_id,
        "createdAt": started,
        "cwd": files.display().to_string(),
        "allowEdits": job.allow_edits,
        "sessions": {},
        "job": { "id": job.id, "name": job.name },
        "turns": [{
            "id": new_id("turn"),
            "prompt": job.prompt,
            "note": format!("Scheduled job: {}, {}", job.name, schedule_label(&job.schedule)),
            "runs": [{
                "id": run_id, "agent": agent, "model": job.model, "effort": null,
                "status": "running", "text": "", "tools": [], "usage": null, "error": null,
                "costUsd": null, "startedAt": started, "endedAt": null,
            }],
        }],
    });
    publish(app, space_id, &conversation);
    update_state(space_id, job_id, |s| {
        if let Some(d) = due {
            s.handled = Some(d);
        }
        s.status = Some("running".into());
        s.last_run_at = Some(started);
        s.conversation_id = Some(conv_id.clone());
        s.message = None;
    });

    let live = Arc::new(Mutex::new(Live {
        conversation,
        last_save: Instant::now(),
    }));
    let emit_live = live.clone();
    let emit_app = app.clone();
    let sid = space_id.to_string();
    let jid = job_id.to_string();
    let emit_key = key.clone();
    let emit = move |e: TaskEvent| {
        let finished = matches!(e, TaskEvent::Done { .. } | TaskEvent::Failed { .. });
        let mut l = emit_live.lock().unwrap_or_else(|p| p.into_inner());
        l.apply(&e);
        if finished || l.last_save.elapsed().as_millis() >= SAVE_EVERY_MS {
            l.last_save = Instant::now();
            publish(&emit_app, &sid, &l.conversation);
        }
        if finished {
            let (status, message) = match &e {
                TaskEvent::Failed { message, .. } => ("failed", Some(message.clone())),
                _ => ("done", None),
            };
            update_state(&sid, &jid, |s| {
                s.status = Some(status.into());
                s.message = message;
            });
            release(&emit_key);
        }
    };

    let runs = app.state::<crate::runner::Runs>();
    let backed_up = app.state::<crate::BackedUp>();
    let req = crate::StartRequest {
        run_id,
        agent,
        prompt: job.prompt.clone(),
        cwd: files,
        allow_edits: job.allow_edits,
        resume: None,
        model: job.model.clone(),
        effort: None,
        space_id: Some(space_id.to_string()),
        history: None,
        attachments: vec![],
    };
    if let Err(e) = crate::start_task(&runs, &backed_up, req, emit) {
        let mut l = live.lock().unwrap_or_else(|p| p.into_inner());
        l.apply(&TaskEvent::Failed {
            kind: "failed".into(),
            message: e.clone(),
        });
        publish(app, space_id, &l.conversation);
        update_state(space_id, job_id, |s| {
            s.status = Some("failed".into());
            s.message = Some(e.clone());
        });
        release(&key);
        return Err(e);
    }
    Ok(conv_id)
}

/// Looks at every job in every space and starts the ones that are due.
fn tick(app: &AppHandle) {
    let now = Local::now();
    for space in crate::spaces::list() {
        if space.jobs.is_empty() {
            continue;
        }
        let states = read_states(&space.id);
        for job in &space.jobs {
            let handled = states.get(&job.id).and_then(|s| s.handled);
            match decide(job, handled, now) {
                Decision::Wait => {}
                Decision::Skip(slot) => update_state(&space.id, &job.id, |s| {
                    s.handled = Some(slot);
                    // A paused job just moves on; a missed one says so.
                    if job.enabled {
                        s.status = Some("skipped".into());
                        s.message = Some("Missed while this Mac was asleep or Hearth was closed.".into());
                    }
                }),
                Decision::Run(slot) => {
                    if let Err(e) = start(app, &space.id, &job.id, Some(slot)) {
                        // Mark it handled anyway, so a broken job doesn't retry every tick.
                        update_state(&space.id, &job.id, |s| {
                            s.handled = Some(slot);
                            s.status = Some("failed".into());
                            s.message = Some(e);
                        });
                    }
                }
            }
        }
    }
}

const TICK_SECONDS: u64 = 20;

/// Starts the scheduler. Its first look, a moment after launch, is the catch-up.
pub fn start_scheduler(app: AppHandle) {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(3));
        loop {
            tick(&app);
            std::thread::sleep(std::time::Duration::from_secs(TICK_SECONDS));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(y: i32, m: u32, d: u32, h: u32, min: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(y, m, d, h, min, 0).earliest().unwrap()
    }

    fn job(schedule: Schedule) -> Job {
        Job {
            id: "j1".into(),
            name: "Draft posts".into(),
            prompt: "Draft three posts".into(),
            schedule,
            agent: None,
            model: None,
            allow_edits: false,
            enabled: true,
            catch_up_hours: Some(12),
            created_at: 0,
        }
    }

    fn day(time: &str) -> Schedule {
        Schedule::Day { time: time.into() }
    }

    #[test]
    fn slots_for_each_kind_of_schedule() {
        // Wednesday 16 December 2026, 10:30.
        let now = local(2026, 12, 16, 10, 30);
        assert_eq!(last_slot(&day("08:00"), now), Some(local(2026, 12, 16, 8, 0)));
        assert_eq!(next_slot(&day("08:00"), now), Some(local(2026, 12, 17, 8, 0)));
        assert_eq!(last_slot(&day("11:00"), now), Some(local(2026, 12, 15, 11, 0)));

        // Monday 9am, seen from Wednesday and from Sunday.
        let monday = Schedule::Week { day: 0, time: "09:00".into() };
        assert_eq!(last_slot(&monday, now), Some(local(2026, 12, 14, 9, 0)));
        assert_eq!(next_slot(&monday, now), Some(local(2026, 12, 21, 9, 0)));

        // Weekdays: from Saturday the last was Friday, the next is Monday.
        let saturday = local(2026, 12, 19, 12, 0);
        let weekdays = Schedule::Weekdays { time: "08:00".into() };
        assert_eq!(last_slot(&weekdays, saturday), Some(local(2026, 12, 18, 8, 0)));
        assert_eq!(next_slot(&weekdays, saturday), Some(local(2026, 12, 21, 8, 0)));

        let every3 = Schedule::Hours { hours: 3 };
        assert_eq!(last_slot(&every3, now), Some(local(2026, 12, 16, 9, 0)));
        assert_eq!(next_slot(&every3, now), Some(local(2026, 12, 16, 12, 0)));
        let late = local(2026, 12, 16, 22, 0);
        assert_eq!(next_slot(&every3, late), Some(local(2026, 12, 17, 0, 0)));
    }

    #[test]
    fn runs_once_per_due_time() {
        let j = job(day("08:00"));
        let eight = ms(local(2026, 12, 16, 8, 0));
        assert_eq!(decide(&j, None, local(2026, 12, 16, 8, 0)), Decision::Run(eight));
        assert_eq!(decide(&j, Some(eight), local(2026, 12, 16, 8, 0)), Decision::Wait);
        assert_eq!(decide(&j, Some(eight), local(2026, 12, 16, 23, 0)), Decision::Wait);
        let next = ms(local(2026, 12, 17, 8, 0));
        assert_eq!(decide(&j, Some(eight), local(2026, 12, 17, 8, 0)), Decision::Run(next));
    }

    #[test]
    fn a_new_job_waits_for_its_first_time() {
        let j = Job {
            created_at: ms(local(2026, 12, 16, 9, 0)),
            ..job(day("08:00"))
        };
        assert_eq!(decide(&j, None, local(2026, 12, 16, 9, 1)), Decision::Wait);
        assert!(matches!(decide(&j, None, local(2026, 12, 17, 8, 0)), Decision::Run(_)));
    }

    #[test]
    fn catch_up_runs_the_latest_missed_time_within_its_limit() {
        let j = job(day("08:00"));
        let monday = ms(local(2026, 12, 14, 8, 0));
        let wednesday = ms(local(2026, 12, 16, 8, 0));
        // Closed since Monday's run; opened Wednesday at 10: only Wednesday's runs.
        assert_eq!(decide(&j, Some(monday), local(2026, 12, 16, 10, 0)), Decision::Run(wednesday));
        // Opened Wednesday at 9pm, 13 hours late: skipped.
        assert_eq!(decide(&j, Some(monday), local(2026, 12, 16, 21, 0)), Decision::Skip(wednesday));
        let always = Job { catch_up_hours: None, ..j.clone() };
        assert_eq!(decide(&always, Some(monday), local(2026, 12, 16, 21, 0)), Decision::Run(wednesday));
        let never = Job { catch_up_hours: Some(0), ..j.clone() };
        assert_eq!(decide(&never, Some(monday), local(2026, 12, 16, 8, 5)), Decision::Skip(wednesday));
        // A minute late still counts as on time, even for "never".
        assert_eq!(decide(&never, Some(monday), local(2026, 12, 16, 8, 0)), Decision::Run(wednesday));
    }

    #[test]
    fn a_paused_job_skips_quietly() {
        let j = Job { enabled: false, ..job(day("08:00")) };
        assert!(matches!(decide(&j, None, local(2026, 12, 16, 8, 0)), Decision::Skip(_)));
    }

    #[test]
    fn validates_jobs() {
        assert!(validate(&[job(day("08:00"))]).is_ok());
        assert!(validate(&[job(day("25:00"))]).is_err());
        assert!(validate(&[job(Schedule::Hours { hours: 0 })]).is_err());
        assert!(validate(&[job(Schedule::Week { day: 7, time: "08:00".into() })]).is_err());
        assert!(validate(&[Job { prompt: " ".into(), ..job(day("08:00")) }]).is_err());
        assert!(validate(&[Job { id: "../x".into(), ..job(day("08:00")) }]).is_err());
        assert!(validate(&[job(day("08:00")), job(day("09:00"))]).is_err(), "ids must differ");
    }

    #[test]
    fn labels_and_auto() {
        assert_eq!(schedule_label(&day("08:00")), "every day at 8:00 AM");
        assert_eq!(
            schedule_label(&Schedule::Week { day: 4, time: "17:30".into() }),
            "every Fri at 5:30 PM"
        );
        let j = Job { agent: Some("gemini".into()), ..job(day("08:00")) };
        assert_eq!(pick_agent(&j, Some("codex")), "gemini");
        let j = job(day("08:00"));
        assert_eq!(pick_agent(&j, Some("codex")), "codex");
    }

    #[test]
    fn live_conversation_follows_events() {
        let mut l = Live {
            conversation: json!({"sessions": {}, "turns": [{"runs": [{"agent": "claude", "model": null, "text": "", "tools": [], "status": "running"}]}]}),
            last_save: Instant::now(),
        };
        l.apply(&TaskEvent::Session { id: "s1".into() });
        l.apply(&TaskEvent::Text { delta: "Hel".into() });
        l.apply(&TaskEvent::Text { delta: "lo".into() });
        l.apply(&TaskEvent::Tool { label: "Read files".into() });
        l.apply(&TaskEvent::Done { cost_usd: None });
        assert_eq!(l.conversation["sessions"]["claude|"], "s1");
        let run = &l.conversation["turns"][0]["runs"][0];
        assert_eq!(run["text"], "Hello");
        assert_eq!(run["tools"], json!(["Read files"]));
        assert_eq!(run["status"], "done");
    }
}
