//! Connects one mail account: writes the settings for `mbsync` and keeps the
//! password in the login keyring, never in a file.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Where the pieces live in a home folder.
#[derive(Debug, Clone)]
pub struct MailPaths {
    pub settings: PathBuf,
    pub mail: PathBuf,
    pub inbox: PathBuf,
    pub drafts: PathBuf,
}

impl MailPaths {
    pub fn in_home(home: &Path) -> Self {
        Self {
            settings: home.join(".config/aid/mbsyncrc"),
            mail: home.join(".local/share/aid/mail"),
            inbox: home.join(".local/share/aid/mail/INBOX"),
            drafts: home.join(".local/share/aid/drafts"),
        }
    }

    pub fn is_connected(&self) -> bool {
        self.settings.is_file()
    }
}

/// The mail server for common providers, by the part after the @.
pub fn guess_server(address: &str) -> Option<&'static str> {
    let domain = address.rsplit_once('@')?.1.to_ascii_lowercase();
    match domain.as_str() {
        "gmail.com" | "googlemail.com" => Some("imap.gmail.com"),
        "icloud.com" | "me.com" | "mac.com" => Some("imap.mail.me.com"),
        "fastmail.com" => Some("imap.fastmail.com"),
        "gmx.net" | "gmx.de" => Some("imap.gmx.net"),
        "yahoo.com" => Some("imap.mail.yahoo.com"),
        "zoho.com" | "zohomail.in" => Some("imap.zoho.com"),
        _ => None,
    }
}

fn is_plain(text: &str, extra: &str) -> bool {
    !text.is_empty()
        && text.len() < 200
        && text.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
}

/// The settings file. Mail is only copied from the server to here, never changed there.
pub fn settings(paths: &MailPaths, address: &str, server: &str) -> Result<String, &'static str> {
    if !is_plain(address, "@._%+-") || !address.contains('@') {
        return Err("This does not look like an email address.");
    }
    let (host, port) = server.split_once(':').unwrap_or((server, "993"));
    if !is_plain(host, ".-") || !port.chars().all(|c| c.is_ascii_digit()) {
        return Err("This does not look like a mail server.");
    }
    Ok(format!(
        "IMAPAccount mail\nHost {host}\nPort {port}\nUser {address}\n\
         PassCmd \"secret-tool lookup service aid-mail account {address}\"\n\
         TLSType IMAPS\nTimeout 60\n\n\
         IMAPStore server\nAccount mail\n\n\
         MaildirStore here\nPath {mail}/\nInbox {inbox}\n\n\
         Channel inbox\nFar :server:\nNear :here:\nSync Pull\nCreate Near\nExpunge Near\nExpireUnread yes\n\
         MaxMessages 500\nSyncState *\n",
        mail = paths.mail.display(),
        inbox = paths.inbox.display(),
    ))
}

/// Saves the account and fetches its mail once, so a wrong password shows at once.
pub fn connect(paths: &MailPaths, address: &str, server: &str, password: &str) -> io::Result<()> {
    let settings = settings(paths, address, server).map_err(io::Error::other)?;
    let mut keyring = Command::new("secret-tool")
        .args(["store", "--label=Mail for the assistant", "service", "aid-mail", "account", address])
        .stdin(Stdio::piped())
        .spawn()?;
    keyring.stdin.take().expect("piped").write_all(password.as_bytes())?;
    if !keyring.wait()?.success() {
        return Err(io::Error::other("The password could not be saved in the keyring."));
    }

    let previous = fs::read(&paths.settings).ok();
    fs::create_dir_all(paths.settings.parent().expect("has a folder"))?;
    fs::create_dir_all(&paths.mail)?;
    fs::write(&paths.settings, settings)?;
    fetch(paths).inspect_err(|_| {
        // Leave things as they were, so the timer does not keep trying.
        let _ = match previous {
            Some(previous) => fs::write(&paths.settings, previous),
            None => fs::remove_file(&paths.settings),
        };
    })
}

/// Copies new mail from the server to this computer.
pub fn fetch(paths: &MailPaths) -> io::Result<()> {
    let output = Command::new("mbsync")
        .arg("--config")
        .arg(&paths.settings)
        .arg("inbox")
        .output()?;
    if output.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&output.stderr);
    Err(io::Error::other(
        message.lines().last().unwrap_or("Mail could not be fetched.").to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_cannot_be_extended_through_the_form() {
        let paths = MailPaths::in_home(Path::new("/home/me"));
        let good = settings(&paths, "me@example.com", "mail.example.com").unwrap();
        assert!(good.contains("Host mail.example.com\nPort 993\n"));
        assert!(good.contains("Sync Pull\n"));
        assert!(settings(&paths, "me@example.com", "mail.example.com:1993").unwrap().contains("Port 1993\n"));
        assert!(settings(&paths, "me@example.com\nPassCmd evil", "mail.example.com").is_err());
        assert!(settings(&paths, "me@example.com", "a\nTunnel evil").is_err());
        assert!(settings(&paths, "me@$(evil).com", "mail.example.com").is_err());
    }

    #[test]
    fn knows_common_providers() {
        assert_eq!(guess_server("me@Gmail.com"), Some("imap.gmail.com"));
        assert_eq!(guess_server("me@example.com"), None);
        assert_eq!(guess_server("me"), None);
    }
}
