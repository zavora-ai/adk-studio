//! Schedules: a project's agent, run on its own at set times.
//!
//! A schedule names an entrypoint, the message to send it and when (a
//! five-field cron pattern in a time zone). While a Studio server runs over
//! the workspace (the UI, the VS Code extension or `adk-studio serve`), the
//! scheduler starts each run on time, exactly as `adk-studio run` would, and
//! records how it went. A tool call that needs approval is not answered for
//! anyone: the run waits for a person, and the agent sidebar's Watch tab says
//! so. Times missed while no server was running are not made up for.
//!
//! Schedules are the workspace's own state, in `.studio/schedules.json` next to
//! run history: they say when this machine runs the agent, not what the agent
//! is. One server runs them at a time; a second one over the same folder
//! (an editor window and a terminal) leaves them to the first.

use crate::chat::{Chat, ChatOptions};
use crate::local_host::LocalHost;
use crate::store::{RevisionedProjectStore, WorkspaceScope};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use uuid::Uuid;

/// How often the scheduler looks for a run that is due.
const TICK: Duration = Duration::from_secs(15);
/// Scheduled runs going at once; more due at the same minute wait their turn.
const AT_ONCE: usize = 4;
/// A scheduler that has not touched its lock for this long has stopped.
const LOCK_STALE: Duration = Duration::from_secs(60);
/// At most this many schedules per workspace.
const MAX_SCHEDULES: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The agent answered and the run ended.
    Completed,
    /// A tool call is held for a person; the run stays open.
    Waiting,
    Failed,
}

/// The last time a schedule ran.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LastRun {
    pub at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<Uuid>,
    pub outcome: Outcome,
    /// The start of the reply, or why it failed.
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Schedule {
    pub id: Uuid,
    pub project_id: Uuid,
    /// The entrypoint's key.
    pub entrypoint: String,
    /// What the agent is asked each time.
    pub message: String,
    /// Five fields: minute, hour, day of month, month, day of week.
    pub cron: String,
    /// An IANA time zone such as `Africa/Nairobi`, or `UTC`.
    pub timezone: String,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run: Option<LastRun>,
    /// When the latest run was started, written before it starts: a second
    /// server that took over the schedules does not start the same slot again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_started: Option<DateTime<Utc>>,
}

/// What a person sends to create or change a schedule.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ScheduleRequest {
    pub project_id: Option<Uuid>,
    pub entrypoint: Option<String>,
    pub message: Option<String>,
    pub cron: Option<String>,
    pub timezone: Option<String>,
    pub enabled: Option<bool>,
}

/// A schedule as every surface shows it: with when it runs next and when,
/// in words.
#[derive(Debug, Clone, Serialize)]
pub struct ScheduleView {
    #[serde(flatten)]
    pub schedule: Schedule,
    pub when: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_run: Option<DateTime<Utc>>,
}

/// Parse a schedule's time: five cron fields and a time zone.
pub fn parse_when(cron: &str, timezone: &str) -> Result<(croner::Cron, chrono_tz::Tz), String> {
    let fields = cron.split_whitespace().count();
    if fields != 5 {
        return Err(format!(
            "`{cron}` has {fields} fields; a schedule takes five: minute hour day-of-month month day-of-week (for example `0 9 * * 1-5` for weekdays at 09:00)"
        ));
    }
    let parsed = croner::Cron::from_str(cron.trim()).map_err(|error| format!("`{cron}` is not a cron pattern: {error}"))?;
    let zone = chrono_tz::Tz::from_str(timezone.trim())
        .map_err(|_| format!("`{timezone}` is not a time zone; use a name such as Africa/Nairobi, Europe/London or UTC"))?;
    Ok((parsed, zone))
}

/// The first time strictly after `after` the schedule is due, in UTC.
///
/// The search runs in the zone's wall-clock time. When clocks go back, the
/// repeated hour can give a time that is already past in UTC; the search
/// then goes on from there until it is after `after`.
pub fn next_after(cron: &str, timezone: &str, after: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let (cron, zone) = parse_when(cron, timezone).ok()?;
    let mut from = after.with_timezone(&zone);
    for _ in 0..64 {
        let next = cron.find_next_occurrence(&from, false).ok()?;
        if next.with_timezone(&Utc) > after {
            return Some(next.with_timezone(&Utc));
        }
        from = next;
    }
    None
}

/// The common patterns in words; anything else as its pattern.
pub fn describe(cron: &str, timezone: &str) -> String {
    let fields: Vec<&str> = cron.split_whitespace().collect();
    let zone = if timezone == "UTC" { " UTC".to_string() } else { format!(" ({timezone})") };
    let at = |minute: &str, hour: &str| -> Option<String> {
        let minute: u32 = minute.parse().ok()?;
        let hour: u32 = hour.parse().ok()?;
        Some(format!("{hour:02}:{minute:02}"))
    };
    let days = |field: &str| -> Option<&'static str> {
        Some(match field {
            "*" => "Every day",
            "1-5" | "MON-FRI" | "mon-fri" => "Weekdays",
            "0,6" | "6,0" | "SAT,SUN" | "sat,sun" => "Weekends",
            "1" | "MON" | "mon" => "Every Monday",
            "2" | "TUE" | "tue" => "Every Tuesday",
            "3" | "WED" | "wed" => "Every Wednesday",
            "4" | "THU" | "thu" => "Every Thursday",
            "5" | "FRI" | "fri" => "Every Friday",
            "6" | "SAT" | "sat" => "Every Saturday",
            "0" | "7" | "SUN" | "sun" => "Every Sunday",
            _ => return None,
        })
    };
    match fields.as_slice() {
        ["*", "*", "*", "*", "*"] => "Every minute".into(),
        ["0", "*", "*", "*", "*"] => "Every hour, on the hour".into(),
        [minute, "*", "*", "*", "*"] if minute.starts_with("*/") => format!("Every {} minutes", &minute[2..]),
        ["0", hour, "*", "*", "*"] if hour.starts_with("*/") => format!("Every {} hours", &hour[2..]),
        [minute, hour, "*", "*", weekday] => match (at(minute, hour), days(weekday)) {
            (Some(time), Some(days)) => format!("{days} at {time}{zone}"),
            _ => format!("At `{cron}`{zone}"),
        },
        [minute, hour, day, "*", "*"] => match (at(minute, hour), day.parse::<u32>().ok()) {
            (Some(time), Some(day)) => format!("Monthly on day {day} at {time}{zone}"),
            _ => format!("At `{cron}`{zone}"),
        },
        _ => format!("At `{cron}`{zone}"),
    }
}

/// The workspace's schedules, kept in `.studio/schedules.json`. Every read
/// goes to the file, so a change made by another process (the CLI) is seen.
pub struct WorkspaceSchedules {
    path: PathBuf,
    lock: PathBuf,
    /// Writes in this process happen one at a time.
    writing: Mutex<()>,
    /// Schedules with a run in progress, so a slow run is not started twice.
    running: Mutex<std::collections::BTreeSet<Uuid>>,
    owner: Uuid,
}

impl WorkspaceSchedules {
    pub fn new(state_dir: &Path) -> Self {
        Self {
            path: state_dir.join("schedules.json"),
            lock: state_dir.join("scheduler.lock"),
            writing: Mutex::new(()),
            running: Mutex::new(Default::default()),
            owner: Uuid::now_v7(),
        }
    }

    /// Every schedule. A file that cannot be read is an error, never an empty
    /// list: a write after an empty read would throw the schedules away.
    pub async fn list(&self) -> Result<Vec<Schedule>, String> {
        match tokio::fs::read(&self.path).await {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| {
                format!(
                    "{} could not be read ({error}). Fix it or move it away; nothing was changed",
                    self.path.display()
                )
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(format!("{} could not be read: {error}", self.path.display())),
        }
    }

    /// Whether a run of this schedule is going in this process.
    pub async fn is_running(&self, id: Uuid) -> bool {
        self.running.lock().await.contains(&id)
    }

    async fn save(&self, schedules: &[Schedule]) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            tokio::fs::create_dir_all(parent).await.map_err(|error| error.to_string())?;
        }
        let temp = self.path.with_extension(format!("json.{}", Uuid::now_v7().simple()));
        let bytes = serde_json::to_vec_pretty(schedules).map_err(|error| error.to_string())?;
        tokio::fs::write(&temp, bytes).await.map_err(|error| error.to_string())?;
        tokio::fs::rename(&temp, &self.path).await.map_err(|error| error.to_string())
    }

    /// Change the list under the write lock: read it, apply `change`, save it.
    /// The lock holds across processes (the server, the CLI, a coding
    /// agent's MCP server), so one's change is never lost to another's.
    async fn update<T>(&self, change: impl FnOnce(&mut Vec<Schedule>) -> Result<T, String>) -> Result<T, String> {
        let _writing = self.writing.lock().await;
        let _file = FileLock::take(self.path.with_extension("json.lock")).await?;
        let mut schedules = self.list().await?;
        let answer = change(&mut schedules)?;
        self.save(&schedules).await?;
        Ok(answer)
    }

    pub async fn create(&self, request: ScheduleRequest, now: DateTime<Utc>) -> Result<Schedule, String> {
        let project_id = request.project_id.ok_or("`project_id` is required")?;
        let entrypoint = request.entrypoint.unwrap_or_default().trim().to_string();
        let message = request.message.unwrap_or_default().trim().to_string();
        let cron = request.cron.unwrap_or_default().trim().to_string();
        let timezone = request.timezone.map(|zone| zone.trim().to_string()).filter(|zone| !zone.is_empty()).unwrap_or_else(|| "UTC".into());
        if entrypoint.is_empty() {
            return Err("`entrypoint` is required: the key of the entrypoint to run".into());
        }
        if message.is_empty() {
            return Err("`message` is required: what the agent is asked each time".into());
        }
        parse_when(&cron, &timezone)?;
        if next_after(&cron, &timezone, now).is_none() {
            return Err(format!("`{cron}` never comes round (a date that does not exist, such as 30 February)"));
        }
        let schedule = Schedule {
            id: Uuid::now_v7(),
            project_id,
            entrypoint,
            message,
            cron,
            timezone,
            enabled: request.enabled.unwrap_or(true),
            created_at: now,
            last_run: None,
            last_started: None,
        };
        let created = schedule.clone();
        self.update(move |schedules| {
            if schedules.len() >= MAX_SCHEDULES {
                return Err(format!("a workspace keeps at most {MAX_SCHEDULES} schedules"));
            }
            schedules.push(schedule);
            Ok(())
        })
        .await?;
        Ok(created)
    }

    pub async fn change(&self, id: Uuid, request: ScheduleRequest) -> Result<Schedule, String> {
        self.update(move |schedules| {
            let schedule = schedules.iter_mut().find(|schedule| schedule.id == id).ok_or("no such schedule")?;
            if let Some(message) = request.message {
                let message = message.trim().to_string();
                if message.is_empty() {
                    return Err("`message` cannot be empty".into());
                }
                schedule.message = message;
            }
            if let Some(entrypoint) = request.entrypoint {
                let entrypoint = entrypoint.trim().to_string();
                if entrypoint.is_empty() {
                    return Err("`entrypoint` cannot be empty".into());
                }
                schedule.entrypoint = entrypoint;
            }
            let cron = request.cron.map(|cron| cron.trim().to_string()).unwrap_or_else(|| schedule.cron.clone());
            let timezone = request.timezone.map(|zone| zone.trim().to_string()).unwrap_or_else(|| schedule.timezone.clone());
            parse_when(&cron, &timezone)?;
            if next_after(&cron, &timezone, Utc::now()).is_none() {
                return Err(format!("`{cron}` never comes round (a date that does not exist, such as 30 February)"));
            }
            schedule.cron = cron;
            schedule.timezone = timezone;
            if let Some(enabled) = request.enabled {
                schedule.enabled = enabled;
            }
            Ok(schedule.clone())
        })
        .await
    }

    pub async fn remove(&self, id: Uuid) -> Result<(), String> {
        self.update(move |schedules| {
            let before = schedules.len();
            schedules.retain(|schedule| schedule.id != id);
            if schedules.len() == before {
                return Err("no such schedule".into());
            }
            Ok(())
        })
        .await
    }

    async fn record_start(&self, id: Uuid, at: DateTime<Utc>) -> Result<(), String> {
        self.update(move |schedules| {
            if let Some(schedule) = schedules.iter_mut().find(|schedule| schedule.id == id) {
                schedule.last_started = Some(at);
            }
            Ok(())
        })
        .await
    }

    async fn record(&self, id: Uuid, last: LastRun) {
        let _ = self
            .update(move |schedules| {
                if let Some(schedule) = schedules.iter_mut().find(|schedule| schedule.id == id) {
                    schedule.last_run = Some(last);
                }
                Ok(())
            })
            .await;
    }

    pub fn view(schedule: Schedule, now: DateTime<Utc>) -> ScheduleView {
        let next_run = schedule.enabled.then(|| next_after(&schedule.cron, &schedule.timezone, now)).flatten();
        ScheduleView { when: describe(&schedule.cron, &schedule.timezone), next_run, schedule }
    }

    /// Whether this process runs the schedules: it holds the lock, or takes it
    /// because whoever held it has stopped touching it.
    async fn hold_lock(&self) -> bool {
        let mine = self.owner.to_string();
        if let Ok(text) = tokio::fs::read_to_string(&self.lock).await {
            let holder = text.trim();
            let fresh = tokio::fs::metadata(&self.lock)
                .await
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|modified| modified.elapsed().ok())
                .is_some_and(|age| age < LOCK_STALE);
            if holder != mine && fresh {
                return false;
            }
        }
        if let Some(parent) = self.lock.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        tokio::fs::write(&self.lock, &mine).await.is_ok()
    }

    async fn release_lock(&self) {
        if tokio::fs::read_to_string(&self.lock).await.is_ok_and(|text| text.trim() == self.owner.to_string()) {
            let _ = tokio::fs::remove_file(&self.lock).await;
        }
    }
}

/// What happens to a run left waiting for a person's approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhenHeld {
    /// Leave it open, for the agent sidebar's Watch tab (a server).
    KeepWaiting,
    /// Stop it: nobody will be there to answer (a terminal that is closing).
    Stop,
}

/// Run one schedule now, the way the scheduler does, and record the outcome.
/// Returns the run's id when one started.
pub async fn run_now(
    host: &LocalHost,
    schedules: &Arc<WorkspaceSchedules>,
    schedule: &Schedule,
    held: WhenHeld,
) -> Result<Uuid, String> {
    {
        let mut running = schedules.running.lock().await;
        if !running.insert(schedule.id) {
            return Err("this schedule's last run is still going".into());
        }
    }
    let outcome = async {
        schedules.record_start(schedule.id, Utc::now()).await?;
        run_once(host, schedule, held).await
    }
    .await;
    schedules.running.lock().await.remove(&schedule.id);
    let (last, answer) = match outcome {
        Ok((run_id, report, stopped_while_held)) => {
            let note = match (&report.failure, &report.held) {
                (Some(failure), _) => failure.clone(),
                (None, Some(held)) if stopped_while_held => format!(
                    "It asked to use {} and nobody could answer, so the run was stopped. Run it from Studio to approve it.",
                    held.name
                ),
                (None, Some(held)) => format!("Waiting for a person to allow {}", held.name),
                (None, None) => report.reply.chars().take(240).collect(),
            };
            let outcome = if report.failure.is_some() || stopped_while_held {
                Outcome::Failed
            } else if report.held.is_some() {
                Outcome::Waiting
            } else {
                Outcome::Completed
            };
            (LastRun { at: Utc::now(), run_id: Some(run_id), outcome, note, tokens: report.tokens_used }, Ok(run_id))
        }
        Err(message) => (
            LastRun { at: Utc::now(), run_id: None, outcome: Outcome::Failed, note: message.clone(), tokens: 0 },
            Err(message),
        ),
    };
    schedules.record(schedule.id, last).await;
    answer
}

async fn run_once(
    host: &LocalHost,
    schedule: &Schedule,
    held: WhenHeld,
) -> Result<(Uuid, crate::chat::TurnReport, bool), String> {
    let loaded = host
        .files
        .load_revisioned(WorkspaceScope::local(), schedule.project_id)
        .await
        .map_err(|_| "the schedule's project is no longer in this workspace".to_string())?;
    let options = ChatOptions { entrypoint: Some(schedule.entrypoint.clone()), ..ChatOptions::default() };
    let mut chat = Chat::start(host, &loaded, &options).await?;
    let run_id = chat.run_id;
    let report = match chat.send(&schedule.message, |_| {}).await {
        Ok(report) => report,
        Err(error) => {
            // The run started: it must not be left behind.
            chat.stop().await;
            return Err(error);
        }
    };
    // A held call waits for a person, when there is one to ask.
    let stop = report.held.is_none() || held == WhenHeld::Stop;
    if stop {
        chat.stop().await;
    }
    let stopped_while_held = report.held.is_some() && held == WhenHeld::Stop;
    Ok((run_id, report, stopped_while_held))
}

/// Whether a schedule's last run is still open, waiting for a person: then
/// the next one is not started, so held runs do not pile up.
async fn still_waiting(host: &LocalHost, schedule: &Schedule) -> bool {
    use crate::local_run::LocalRunStatus;
    let Some(LastRun { outcome: Outcome::Waiting, run_id: Some(run_id), .. }) = &schedule.last_run else {
        return false;
    };
    match host.studio.runs.record(WorkspaceScope::local(), *run_id).await {
        Ok(record) => {
            record.stop_reason.is_none()
                && matches!(record.status, LocalRunStatus::Starting | LocalRunStatus::Ready | LocalRunStatus::Running)
        }
        Err(_) => false,
    }
}

/// Run the workspace's schedules while the server runs. Only one server runs
/// them; the others check now and then whether it has stopped.
pub fn spawn(host: LocalHost, schedules: Arc<WorkspaceSchedules>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        // When each schedule is due next, with the pattern it was worked out
        // from: a changed pattern is worked out again.
        let mut due: std::collections::BTreeMap<Uuid, (String, String, DateTime<Utc>)> = Default::default();
        let slots = Arc::new(tokio::sync::Semaphore::new(AT_ONCE));
        loop {
            if !schedules.hold_lock().await {
                // Another server runs them. If this one takes over later it
                // starts from then, not from times it saw before.
                due.clear();
                tokio::time::sleep(TICK).await;
                continue;
            }
            let now = Utc::now();
            let Ok(list) = schedules.list().await else {
                tokio::time::sleep(TICK).await;
                continue;
            };
            for schedule in list {
                if !schedule.enabled {
                    due.remove(&schedule.id);
                    continue;
                }
                let pattern = (schedule.cron.clone(), schedule.timezone.clone());
                let next = match due.get(&schedule.id) {
                    Some((cron, zone, next)) if (cron, zone) == (&pattern.0, &pattern.1) => *next,
                    // Counted from when this server first saw the schedule (or
                    // its pattern), so a missed time is not made up for.
                    _ => {
                        let Some(next) = next_after(&schedule.cron, &schedule.timezone, now) else {
                            continue;
                        };
                        due.insert(schedule.id, (pattern.0.clone(), pattern.1.clone(), next));
                        next
                    }
                };
                if next > now {
                    continue;
                }
                if let Some(following) = next_after(&schedule.cron, &schedule.timezone, now) {
                    due.insert(schedule.id, (pattern.0, pattern.1, following));
                }
                // Another server started this slot already.
                if schedule.last_started.is_some_and(|started| started >= next) {
                    continue;
                }
                if schedules.is_running(schedule.id).await || still_waiting(&host, &schedule).await {
                    continue;
                }
                let host = host.clone();
                let schedules = schedules.clone();
                let slots = slots.clone();
                tokio::spawn(async move {
                    let Ok(_slot) = slots.acquire_owned().await else {
                        return;
                    };
                    // The outcome, failures included, is recorded on the schedule.
                    let _ = run_now(&host, &schedules, &schedule, WhenHeld::KeepWaiting).await;
                });
            }
            tokio::time::sleep(TICK).await;
        }
    })
}

/// A lock file held across processes for the time of one read-change-write.
struct FileLock(PathBuf);

impl FileLock {
    async fn take(path: PathBuf) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        for _ in 0..100 {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => return Ok(Self(path)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    // A holder that died leaves the file: a write takes
                    // milliseconds, so ten seconds is plenty.
                    let stale = std::fs::metadata(&path)
                        .and_then(|meta| meta.modified())
                        .ok()
                        .and_then(|modified| modified.elapsed().ok())
                        .is_some_and(|age| age > Duration::from_secs(10));
                    if stale {
                        let _ = std::fs::remove_file(&path);
                        continue;
                    }
                    tokio::time::sleep(Duration::from_millis(30)).await;
                }
                Err(error) => return Err(format!("could not lock {}: {error}", path.display())),
            }
        }
        Err(format!("{} stayed locked; try again", path.display()))
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Let another server take over the schedules when this one stops.
pub async fn release(schedules: &WorkspaceSchedules) {
    schedules.release_lock().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn a_schedule_takes_five_fields_and_a_real_time_zone() {
        assert!(parse_when("0 9 * * 1-5", "Africa/Nairobi").is_ok());
        assert!(parse_when("0 0 9 * * 1-5", "UTC").unwrap_err().contains("has 6 fields"));
        assert!(parse_when("0 9 * * 1-5", "Mars/Olympus").unwrap_err().contains("not a time zone"));
        assert!(parse_when("0 25 * * *", "UTC").unwrap_err().contains("not a cron pattern"));
    }

    #[test]
    fn the_next_run_is_in_the_schedules_own_time_zone() {
        // 05:30 UTC on Monday 23 November 2026 is 08:30 in Nairobi (UTC+3).
        let now = Utc.with_ymd_and_hms(2026, 11, 23, 5, 30, 0).unwrap();
        let next = next_after("0 9 * * 1-5", "Africa/Nairobi", now).unwrap();
        assert_eq!(next, Utc.with_ymd_and_hms(2026, 11, 23, 6, 0, 0).unwrap());
        // Saturday morning: the next weekday run is Monday.
        let saturday = Utc.with_ymd_and_hms(2026, 11, 28, 5, 30, 0).unwrap();
        assert_eq!(next_after("0 9 * * 1-5", "Africa/Nairobi", saturday).unwrap(), Utc.with_ymd_and_hms(2026, 11, 30, 6, 0, 0).unwrap());
    }

    #[test]
    fn the_repeated_hour_never_gives_a_time_already_past() {
        // New York goes back an hour at 02:00 EDT on 1 November 2026. 01:05
        // EST is 06:05 UTC; the wall clock has already shown 01:15 once.
        let after = Utc.with_ymd_and_hms(2026, 11, 1, 6, 5, 0).unwrap();
        let next = next_after("*/15 * * * *", "America/New_York", after).unwrap();
        assert!(next > after, "{next} is not after {after}");
        // Each wall-clock time runs once: the repeated hour is not run twice,
        // so after 01:45 EDT the next is 02:00 EST.
        assert_eq!(next, Utc.with_ymd_and_hms(2026, 11, 1, 7, 0, 0).unwrap());
        // Ticking through the change fires once per slot, never in a burst.
        let mut at = Utc.with_ymd_and_hms(2026, 11, 1, 5, 0, 0).unwrap();
        let mut fired = 0;
        let mut due = next_after("*/15 * * * *", "America/New_York", at).unwrap();
        while at < Utc.with_ymd_and_hms(2026, 11, 1, 7, 0, 0).unwrap() {
            if due <= at {
                fired += 1;
                due = next_after("*/15 * * * *", "America/New_York", at).unwrap();
            }
            at += chrono::Duration::seconds(15);
        }
        assert_eq!(fired, 3, "01:15, 01:30 and 01:45 EDT; the repeated hour once");
    }

    #[test]
    fn common_patterns_read_as_words() {
        assert_eq!(describe("0 9 * * 1-5", "Africa/Nairobi"), "Weekdays at 09:00 (Africa/Nairobi)");
        assert_eq!(describe("30 7 * * *", "UTC"), "Every day at 07:30 UTC");
        assert_eq!(describe("0 8 * * 1", "UTC"), "Every Monday at 08:00 UTC");
        assert_eq!(describe("0 * * * *", "UTC"), "Every hour, on the hour");
        assert_eq!(describe("* * * * *", "UTC"), "Every minute");
        assert_eq!(describe("*/15 * * * *", "UTC"), "Every 15 minutes");
        assert_eq!(describe("0 6 1 * *", "UTC"), "Monthly on day 1 at 06:00 UTC");
        assert_eq!(describe("5 4 * 2 *", "UTC"), "At `5 4 * 2 *` UTC");
    }

    #[tokio::test]
    async fn schedules_are_kept_in_the_workspace_and_checked_on_the_way_in() {
        let dir = std::env::temp_dir().join(format!("adk-studio-schedules-{}", Uuid::now_v7().simple()));
        let schedules = WorkspaceSchedules::new(&dir);
        let now = Utc::now();
        let request = |cron: &str| ScheduleRequest {
            project_id: Some(Uuid::nil()),
            entrypoint: Some("chat".into()),
            message: Some("Write today's brief.".into()),
            cron: Some(cron.into()),
            timezone: Some("Africa/Nairobi".into()),
            enabled: None,
        };
        assert!(schedules.create(request("every morning"), now).await.unwrap_err().contains("fields"));
        let created = schedules.create(request("0 9 * * 1-5"), now).await.unwrap();
        assert!(created.enabled);
        // Another process (the CLI) sees it in the file.
        let again = WorkspaceSchedules::new(&dir);
        assert_eq!(again.list().await.unwrap(), vec![created.clone()]);
        let paused = again
            .change(created.id, ScheduleRequest { enabled: Some(false), ..ScheduleRequest::default() })
            .await
            .unwrap();
        assert!(!paused.enabled);
        assert!(WorkspaceSchedules::view(paused, now).next_run.is_none());
        again.remove(created.id).await.unwrap();
        assert!(schedules.list().await.unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_file_that_cannot_be_read_is_never_overwritten() {
        let dir = std::env::temp_dir().join(format!("adk-studio-schedules-bad-{}", Uuid::now_v7().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("schedules.json"), b"[{\"id\": 1,}]").unwrap();
        let schedules = WorkspaceSchedules::new(&dir);
        assert!(schedules.list().await.unwrap_err().contains("could not be read"));
        let request = ScheduleRequest {
            project_id: Some(Uuid::nil()),
            entrypoint: Some("chat".into()),
            message: Some("Hello".into()),
            cron: Some("0 9 * * *".into()),
            timezone: Some("UTC".into()),
            enabled: None,
        };
        assert!(schedules.create(request, Utc::now()).await.is_err());
        assert_eq!(std::fs::read(dir.join("schedules.json")).unwrap(), b"[{\"id\": 1,}]");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_date_that_never_comes_is_refused() {
        let dir = std::env::temp_dir().join(format!("adk-studio-schedules-never-{}", Uuid::now_v7().simple()));
        let schedules = WorkspaceSchedules::new(&dir);
        let request = ScheduleRequest {
            project_id: Some(Uuid::nil()),
            entrypoint: Some("chat".into()),
            message: Some("Hello".into()),
            cron: Some("0 0 30 2 *".into()),
            timezone: Some("UTC".into()),
            enabled: None,
        };
        assert!(schedules.create(request, Utc::now()).await.unwrap_err().contains("never comes round"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn one_server_runs_the_schedules() {
        let dir = std::env::temp_dir().join(format!("adk-studio-scheduler-lock-{}", Uuid::now_v7().simple()));
        let first = WorkspaceSchedules::new(&dir);
        let second = WorkspaceSchedules::new(&dir);
        assert!(first.hold_lock().await);
        assert!(!second.hold_lock().await, "a live holder keeps the schedules");
        assert!(first.hold_lock().await, "the holder keeps renewing");
        first.release_lock().await;
        assert!(second.hold_lock().await, "a released lock is taken");
        let _ = std::fs::remove_dir_all(dir);
    }
}
