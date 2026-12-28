//! aid-cron — Jobs the assistant suggests and the person approves.
//!
//! Security invariants:
//! - The model can only call `propose()`, and only with a template from a fixed list.
//! - Every proposal starts as pending. Nothing runs before `approve()`, which only
//!   the `aid approve` command and the button in the assistant's window call.
//! - A job runs `aid job <template> <params>`; no text ever reaches a shell.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use rusqlite::{params, Connection, OptionalExtension, Row};

/// The command that carries out approved jobs, where NixOS keeps it.
const AID: &str = "/run/current-system/sw/bin/aid";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobTemplate {
    DailyMailDigest,
    BackupHome,
    GitRepoStatus,
    ReminderNotify,
}

impl JobTemplate {
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "daily_mail_digest" => Some(Self::DailyMailDigest),
            "backup_home" => Some(Self::BackupHome),
            "git_repo_status" => Some(Self::GitRepoStatus),
            "reminder_notify" => Some(Self::ReminderNotify),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::DailyMailDigest => "daily_mail_digest",
            Self::BackupHome => "backup_home",
            Self::GitRepoStatus => "git_repo_status",
            Self::ReminderNotify => "reminder_notify",
        }
    }
}

impl fmt::Display for JobTemplate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: i64,
    pub name: String,
    pub schedule: String,
    pub template: JobTemplate,
    pub params: String,
}

impl Job {
    /// What the person is asked to approve, in plain words.
    pub fn describe(&self) -> String {
        match self.template {
            JobTemplate::ReminderNotify => format!("Remind you: {}", self.params),
            JobTemplate::DailyMailDigest => "Summarise your new mail".to_string(),
            JobTemplate::BackupHome => "Back up your files".to_string(),
            JobTemplate::GitRepoStatus => format!("Show unsaved changes in {}", self.params),
        }
    }

    pub fn unit_name(&self) -> String {
        format!("aid-job-{}-{}", self.id, self.name)
    }

    fn service(&self) -> String {
        format!(
            "[Unit]\nDescription=Approved job: {name}\n\n[Service]\nType=oneshot\nNoNewPrivileges=yes\n\
             ExecStart={AID} job {template} {params}\n",
            name = self.name,
            template = self.template,
            params = quote(&self.params),
        )
    }

    fn timer(&self) -> String {
        format!(
            "[Unit]\nDescription=Time for approved job: {}\n\n[Timer]\nOnCalendar={}\nPersistent=true\n\n\
             [Install]\nWantedBy=timers.target\n",
            self.name, self.schedule
        )
    }
}

/// One word on a systemd command line, with nothing left for systemd to expand.
fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' | '"' => out.extend(['\\', c]),
            '%' | '$' => out.extend([c, c]),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub struct CronQueue {
    db: Connection,
}

impl CronQueue {
    pub fn open(path: &Path) -> io::Result<Self> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        Self::with(Connection::open(path).map_err(io::Error::other)?)
    }

    /// Forgotten when dropped; for tests and demonstrations.
    pub fn in_memory() -> io::Result<Self> {
        Self::with(Connection::open_in_memory().map_err(io::Error::other)?)
    }

    fn with(db: Connection) -> io::Result<Self> {
        db.busy_timeout(std::time::Duration::from_secs(5)).map_err(io::Error::other)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS jobs (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 name TEXT NOT NULL,
                 schedule TEXT NOT NULL,
                 template TEXT NOT NULL,
                 params TEXT NOT NULL,
                 status TEXT NOT NULL DEFAULT 'pending'
                     CHECK (status IN ('pending', 'approved', 'rejected')),
                 created TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
             ) STRICT;",
        )
        .map_err(io::Error::other)?;
        Ok(Self { db })
    }

    /// The only thing the model can reach: adds a proposal that waits for the person.
    pub fn propose(&self, name: &str, schedule: &str, template_id: &str, params: &str) -> Result<Job, String> {
        let template = JobTemplate::from_id(template_id).ok_or("There is no such kind of job.")?;
        if name.is_empty() || name.len() > 40 || !name.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-')) {
            return Err("The name may only use a-z, 0-9 and -.".into());
        }
        if !is_calendar(schedule) {
            return Err("This is not a valid systemd calendar time.".into());
        }
        let params = params.trim();
        if params.chars().count() > 160 || params.chars().any(char::is_control) {
            return Err("The text must be one line of at most 160 characters.".into());
        }
        match template {
            JobTemplate::ReminderNotify if params.is_empty() => return Err("The reminder needs a text.".into()),
            JobTemplate::GitRepoStatus if !params.starts_with('/') => {
                return Err("The folder must start with /.".into())
            }
            _ => {}
        }
        self.db
            .execute(
                "INSERT INTO jobs (name, schedule, template, params) VALUES (?1, ?2, ?3, ?4)",
                params![name, schedule, template.id(), params],
            )
            .map_err(|error| error.to_string())?;
        Ok(Job {
            id: self.db.last_insert_rowid(),
            name: name.to_string(),
            schedule: schedule.to_string(),
            template,
            params: params.to_string(),
        })
    }

    pub fn pending(&self) -> io::Result<Vec<Job>> {
        let mut query = self
            .db
            .prepare("SELECT id, name, schedule, template, params FROM jobs WHERE status = 'pending' ORDER BY id")
            .map_err(io::Error::other)?;
        let jobs = query.query_map([], job).map_err(io::Error::other)?;
        jobs.collect::<Result<_, _>>().map_err(io::Error::other)
    }

    /// Only for the person: writes the job's timer into `units` and returns the job.
    pub fn approve(&self, id: i64, units: &Path) -> io::Result<Job> {
        let job = self
            .db
            .query_row(
                "SELECT id, name, schedule, template, params FROM jobs WHERE id = ?1 AND status = 'pending'",
                [id],
                job,
            )
            .optional()
            .map_err(io::Error::other)?
            .ok_or_else(not_waiting)?;
        fs::create_dir_all(units)?;
        fs::write(units.join(format!("{}.service", job.unit_name())), job.service())?;
        fs::write(units.join(format!("{}.timer", job.unit_name())), job.timer())?;
        self.set_status(id, "approved")?;
        Ok(job)
    }

    pub fn reject(&self, id: i64) -> io::Result<()> {
        self.set_status(id, "rejected")
    }

    fn set_status(&self, id: i64, status: &str) -> io::Result<()> {
        let changed = self
            .db
            .execute(
                "UPDATE jobs SET status = ?2 WHERE id = ?1 AND status = 'pending'",
                params![id, status],
            )
            .map_err(io::Error::other)?;
        if changed == 1 { Ok(()) } else { Err(not_waiting()) }
    }
}

fn not_waiting() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "No job with this number is waiting for approval.")
}

fn job(row: &Row) -> rusqlite::Result<Job> {
    let template: String = row.get(3)?;
    Ok(Job {
        id: row.get(0)?,
        name: row.get(1)?,
        schedule: row.get(2)?,
        template: JobTemplate::from_id(&template).ok_or(rusqlite::Error::InvalidQuery)?,
        params: row.get(4)?,
    })
}

/// Turns on an approved job's timer in the person's own session.
pub fn start_timer(job: &Job) -> io::Result<()> {
    for arguments in [
        vec!["--user".to_string(), "daemon-reload".into()],
        vec!["--user".into(), "enable".into(), "--now".into(), format!("{}.timer", job.unit_name())],
    ] {
        let output = Command::new("systemctl").args(&arguments).output()?;
        if !output.status.success() {
            return Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim().to_string()));
        }
    }
    Ok(())
}

pub fn units_folder(home: &Path) -> PathBuf {
    home.join(".config/systemd/user")
}

pub fn queue_file(home: &Path) -> PathBuf {
    home.join(".local/share/aid/jobs.db")
}

/// Asks systemd itself, after refusing anything that could end the line.
fn is_calendar(schedule: &str) -> bool {
    let plain = !schedule.is_empty()
        && schedule.len() <= 60
        && !schedule.starts_with('-')
        && schedule.bytes().all(|b| b.is_ascii_alphanumeric() || b" :-*,/.~_".contains(&b));
    plain
        && match Command::new("systemd-analyze").args(["calendar", schedule]).output() {
            Ok(output) => output.status.success(),
            // Not on this system, such as while building; the timer would be refused later.
            Err(_) => true,
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_templates_and_harmless_text_are_accepted() {
        let queue = CronQueue::in_memory().unwrap();
        assert!(queue.propose("evil", "daily", "run_bash", "rm -rf /").is_err());
        assert!(queue.propose("../evil", "daily", "reminder_notify", "hi").is_err());
        assert!(queue.propose("evil", "daily\nExecStart=evil", "reminder_notify", "hi").is_err());
        assert!(queue.propose("evil", "daily", "reminder_notify", "hi\nExecStart=evil").is_err());
        assert!(queue.propose("empty", "daily", "reminder_notify", " ").is_err());
        assert!(queue.pending().unwrap().is_empty());
    }

    #[test]
    fn nothing_is_written_before_approval_and_only_once() {
        let folder = std::env::temp_dir().join(format!("aid-cron-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let (file, units) = (folder.join("jobs.db"), folder.join("units"));

        let job = CronQueue::open(&file)
            .unwrap()
            .propose("pay-rent", "*-*-01 09:00:00", "reminder_notify", r#"Pay $900 "rent" 100%"#)
            .unwrap();
        assert!(!units.exists());

        // Another process sees it and approves it.
        let queue = CronQueue::open(&file).unwrap();
        assert_eq!(queue.pending().unwrap(), [job.clone()]);
        queue.approve(job.id, &units).unwrap();
        let name = job.unit_name();
        let service = fs::read_to_string(units.join(format!("{name}.service"))).unwrap();
        assert!(service.contains(r#"/bin/aid job reminder_notify "Pay $$900 \"rent\" 100%%""#), "{service}");
        let timer = fs::read_to_string(units.join(format!("{name}.timer"))).unwrap();
        assert!(timer.contains("OnCalendar=*-*-01 09:00:00\n"));

        assert!(queue.pending().unwrap().is_empty());
        assert!(queue.approve(job.id, &units).is_err());
        assert!(queue.reject(job.id).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn rejected_jobs_never_run() {
        let queue = CronQueue::in_memory().unwrap();
        let job = queue.propose("backup", "daily", "backup_home", "").unwrap();
        queue.reject(job.id).unwrap();
        assert!(queue.approve(job.id, Path::new("/nonexistent")).is_err());
    }
}
