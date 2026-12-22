//! aid-cron — Approval-gated scheduled job proposals and `systemd --user` unit generator.
//!
//! Security invariants:
//! - The LLM can ONLY call `propose()` using a fixed allowlist of templates (no raw shell).
//! - Every proposal starts as `Status::Pending`.
//! - Only explicit `approve(id)` emits `systemd --user` `.service` and `.timer` unit files.

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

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

    fn exec_command(self, sanitized_arg: &str) -> String {
        match self {
            Self::DailyMailDigest => "/usr/bin/aid mail digest".to_string(),
            Self::BackupHome => "/usr/bin/restic backup --tag aid-auto $HOME".to_string(),
            Self::GitRepoStatus => format!("/usr/bin/git -C {sanitized_arg} status --short"),
            Self::ReminderNotify => format!("/usr/bin/notify-send \"Reminder\" \"{sanitized_arg}\""),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pending,
    Approved,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobProposal {
    pub id: u64,
    pub name: String,
    pub on_calendar: String,
    pub template: JobTemplate,
    pub arg: String,
    pub status: Status,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemdUnitPair {
    pub service_name: String,
    pub timer_name: String,
    pub service_content: String,
    pub timer_content: String,
}

impl fmt::Display for JobTemplate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

#[derive(Debug, Default)]
pub struct CronQueue {
    next_id: u64,
    jobs: Vec<JobProposal>,
}

impl CronQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// LLM-facing entry point: strictly allowlisted template + sanitized name/arg.
    pub fn propose(
        &mut self,
        name: &str,
        on_calendar: &str,
        template_id: &str,
        arg: &str,
    ) -> Result<u64, &'static str> {
        let template = JobTemplate::from_id(template_id)
            .ok_or("rejected: template_id is not in allowlist")?;
        if !is_safe_name(name) {
            return Err("rejected: invalid job name (use a-z, 0-9, '-')");
        }
        if !is_safe_calendar(on_calendar) {
            return Err("rejected: invalid OnCalendar expression");
        }
        let clean_arg = sanitize_arg(arg)?;
        self.next_id += 1;
        let id = self.next_id;
        self.jobs.push(JobProposal {
            id,
            name: name.to_string(),
            on_calendar: on_calendar.to_string(),
            template,
            arg: clean_arg,
            status: Status::Pending,
        });
        Ok(id)
    }

    pub fn pending(&self) -> Vec<&JobProposal> {
        self.jobs.iter().filter(|j| j.status == Status::Pending).collect()
    }

    pub fn reject(&mut self, id: u64) -> Result<(), &'static str> {
        let job = self.jobs.iter_mut().find(|j| j.id == id).ok_or("job not found")?;
        job.status = Status::Rejected;
        Ok(())
    }

    /// User-only approval gate: transitions Pending -> Approved and emits systemd units.
    pub fn approve(&mut self, id: u64) -> Result<SystemdUnitPair, &'static str> {
        let job = self.jobs.iter_mut().find(|j| j.id == id).ok_or("job not found")?;
        if job.status != Status::Pending {
            return Err("job is not pending");
        }
        job.status = Status::Approved;

        let service_name = format!("aid-job-{}.service", job.name);
        let timer_name = format!("aid-job-{}.timer", job.name);
        let exec = job.template.exec_command(&job.arg);
        let service_content = format!(
            "[Unit]\nDescription=AID Approved Job: {name} ({tpl})\n\n[Service]\nType=oneshot\nNoNewPrivileges=yes\nPrivateTmp=yes\nExecStart={exec}\n",
            name = job.name,
            tpl = job.template.id(),
            exec = exec,
        );
        let timer_content = format!(
            "[Unit]\nDescription=AID Timer: {name}\n\n[Timer]\nOnCalendar={cal}\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n",
            name = job.name,
            cal = job.on_calendar,
        );
        Ok(SystemdUnitPair {
            service_name,
            timer_name,
            service_content,
            timer_content,
        })
    }

    /// Saves queue state in a simple tab-separated file (no external dependencies).
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        let mut out = format!("{}\n", self.next_id);
        for j in &self.jobs {
            let st = match j.status {
                Status::Pending => "pending",
                Status::Approved => "approved",
                Status::Rejected => "rejected",
            };
            let arg = j.arg.replace('\t', " ").replace('\n', " ");
            out.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\n",
                j.id, j.name, j.on_calendar, j.template.id(), st, arg
            ));
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, out)?;
        fs::rename(&tmp, path)
    }

    /// Loads queue state from disk (returns empty queue if file does not exist).
    pub fn load_from(path: &Path) -> io::Result<Self> {
        if !path.exists() {
            return Ok(Self::new());
        }
        let text = fs::read_to_string(path)?;
        let mut lines = text.lines();
        let next_id: u64 = lines
            .next()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let mut jobs = Vec::new();
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let parts: Vec<&str> = line.splitn(6, '\t').collect();
            if parts.len() < 6 {
                continue;
            }
            let Some(template) = JobTemplate::from_id(parts[3]) else {
                continue;
            };
            let status = match parts[4] {
                "pending" => Status::Pending,
                "approved" => Status::Approved,
                "rejected" => Status::Rejected,
                _ => continue,
            };
            if let Ok(id) = parts[0].parse::<u64>() {
                jobs.push(JobProposal {
                    id,
                    name: parts[1].to_string(),
                    on_calendar: parts[2].to_string(),
                    template,
                    arg: parts[5].to_string(),
                    status,
                });
            }
        }
        Ok(Self { next_id, jobs })
    }
}

/// Writes an approved unit pair to `dir/<service>` and `dir/<timer>`.
pub fn write_unit_pair(dir: &Path, pair: &SystemdUnitPair) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    fs::write(dir.join(&pair.service_name), &pair.service_content)?;
    fs::write(dir.join(&pair.timer_name), &pair.timer_content)?;
    Ok(())
}

fn is_safe_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 48
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_safe_calendar(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b':' | b'-' | b'*' | b',' | b'/' | b'.'))
}

fn sanitize_arg(arg: &str) -> Result<String, &'static str> {
    if arg.len() > 160 {
        return Err("rejected: argument too long");
    }
    if arg.bytes().any(|b| matches!(b, b'\n' | b'\r' | b';' | b'|' | b'&' | b'`' | b'$' | b'"')) {
        return Err("rejected: unsafe shell metacharacters in argument");
    }
    Ok(arg.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unknown_template_and_shell_injection() {
        let mut q = CronQueue::new();
        assert!(q.propose("evil", "daily", "run_bash", "rm -rf /").is_err());
        assert!(q.propose("evil", "daily", "reminder_notify", "hi; rm -rf /").is_err());
        assert!(q.pending().is_empty());
    }

    #[test]
    fn proposes_approves_and_generates_systemd_units() {
        let mut q = CronQueue::new();
        let id = q
            .propose("morning-digest", "*-*-* 08:30:00", "daily_mail_digest", "")
            .unwrap();
        assert_eq!(q.pending().len(), 1);

        let pair = q.approve(id).unwrap();
        assert!(q.pending().is_empty());
        assert_eq!(pair.service_name, "aid-job-morning-digest.service");
        assert!(pair.service_content.contains("NoNewPrivileges=yes"));
        assert!(pair.timer_content.contains("OnCalendar=*-*-* 08:30:00"));
        assert!(pair.timer_content.contains("Persistent=true"));
    }

    #[test]
    fn reject_marks_job_rejected_and_blocks_approve() {
        let mut q = CronQueue::new();
        let id = q.propose("backup", "daily", "backup_home", "").unwrap();
        q.reject(id).unwrap();
        assert!(q.approve(id).is_err());
    }

    #[test]
    fn persists_queue_and_writes_systemd_unit_files() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("aid-cron-test-{nanos}"));
        let qpath = dir.join("queue.tsv");
        let mut q = CronQueue::new();
        let id = q.propose("status-check", "daily", "git_repo_status", "/home/u/repo").unwrap();
        q.save_to(&qpath).unwrap();

        let mut loaded = CronQueue::load_from(&qpath).unwrap();
        assert_eq!(loaded.pending().len(), 1);
        let pair = loaded.approve(id).unwrap();
        write_unit_pair(&dir.join("units"), &pair).unwrap();
        assert!(dir.join("units").join(&pair.service_name).is_file());
        assert!(dir.join("units").join(&pair.timer_name).is_file());
        let _ = fs::remove_dir_all(&dir);
    }
}
