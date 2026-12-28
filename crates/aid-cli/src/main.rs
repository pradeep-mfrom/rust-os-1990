//! `aid` — Unified CLI for the A1990 Rust-First Local-Only AI OS.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::Mutex;

use aid_core::conversation;
use aid_core::tools::{update_documents, Toolbox};
use aid_cron::{CronQueue, JobTemplate};
use aid_llm::{LlamaVulkanConfig, Model, TOOL_CATALOG};
use aid_mail::account;
use aid_ocr::OcrConfig;
use aid_sandbox::SandboxPolicy;
use aid_voice::VoiceConfig;
use rustguard::{proxy, PrivacyGateway, PrivacyMode};

fn main() {
    let args: Vec<String> = env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("help");

    match cmd {
        "status" => cmd_status(),
        "guard" => cmd_guard(&args[2..]),
        "guard-proxy" => cmd_guard_proxy(&args[2..]),
        "chat-server" => cmd_chat_server(&args[2..]),
        "proxy-selftest" => cmd_proxy_selftest(),
        "pipeline-selftest" => cmd_pipeline_selftest(),
        "ipc-selftest" => cmd_ipc_selftest(),
        "serve-ipc" => cmd_serve_ipc(&args[2..]),
        "sandbox-selftest" => cmd_sandbox_selftest(),
        "tools" => cmd_tools(),
        "models" => cmd_models(&args[2..]),
        "mail" => finish(cmd_mail(&args[2..])),
        "documents" => finish(cmd_documents(&args[2..])),
        "pending" => finish(cmd_pending()),
        "approve" => finish(cmd_decide(&args[2..], true)),
        "reject" => finish(cmd_decide(&args[2..], false)),
        "job" => finish(cmd_job(&args[2..])),
        _ => print_help(),
    }
}

fn cmd_status() {
    let sb = SandboxPolicy::ai_worker_default();
    let ocr = OcrConfig::default();
    let voice = VoiceConfig::default();
    let llm = LlamaVulkanConfig::default();

    println!("A1990 Rust-First Local-Only AI OS — System Status");
    println!("--------------------------------------------------");
    println!("sandbox   : ok={} (net={}, tmpfs={})", sb.validate().is_ok(), sb.allow_network, sb.scratch_tmpfs.display());
    println!("rustguard : mode=Maximum (two-way PII mask + secret block)");
    println!("llm       : ok={} endpoint={} gpu=DRI_PRIME={} evict={}s", llm.validate().is_ok(), llm.endpoint, llm.dri_prime, llm.idle_evict_secs);
    println!("ocr       : ok={} engine=OCRia-nano-1 use_gpu={}", ocr.validate().is_ok(), ocr.use_gpu);
    println!("voice     : ok={} trigger={:?} tts={:?} use_gpu={}", voice.validate().is_ok(), voice.trigger, voice.tts, voice.use_gpu);
    println!("tools     : {} allowlisted typed tools (no raw bash)", TOOL_CATALOG.len());
}

fn cmd_guard(rest: &[String]) {
    if rest.is_empty() {
        eprintln!("usage: aid guard <text>");
        process::exit(1);
    }
    let input = rest.join(" ");
    let mut gw = PrivacyGateway::new(PrivacyMode::Maximum);
    let out = gw.inspect_outbound(&input);
    println!("blocked : {}", out.blocked);
    println!("masked  : {}", out.text);
    println!("events  : {}", out.events.len());
    for ev in &out.events {
        println!("audit   : {}", proxy::format_audit_jsonl(ev));
    }
}

fn cmd_serve_ipc(rest: &[String]) {
    if rest.len() < 2 {
        eprintln!("usage: aid serve-ipc <socket_path> <capability_token>");
        process::exit(1);
    }
    let sock = Path::new(&rest[0]);
    println!("aid IPC daemon listening on {} (mode 0600)", sock.display());
    if let Err(e) = aid_core::ipc::serve_socket(sock, &rest[1]) {
        eprintln!("serve-ipc error: {e}");
        process::exit(1);
    }
}

fn cmd_ipc_selftest() {
    match aid_core::ipc::run_selftest() {
        Ok(msg) => println!("{msg}"),
        Err(e) => {
            eprintln!("IPC_SELFTEST=FAIL ({e})");
            process::exit(1);
        }
    }
}

fn cmd_pipeline_selftest() {
    match aid_core::pipeline::run_selftest() {
        Ok(msg) => println!("{msg}"),
        Err(e) => {
            eprintln!("PIPELINE_SELFTEST=FAIL ({e})");
            process::exit(1);
        }
    }
}

fn cmd_proxy_selftest() {
    match proxy::run_selftest() {
        Ok(msg) => println!("{msg}"),
        Err(e) => {
            eprintln!("PROXY_SELFTEST=FAIL ({e})");
            process::exit(1);
        }
    }
}

fn finish(result: io::Result<()>) {
    if let Err(error) = result {
        eprintln!("{error}");
        process::exit(1);
    }
}

fn home() -> io::Result<PathBuf> {
    env::var_os("HOME").map(PathBuf::from).ok_or_else(|| io::Error::other("HOME is not set"))
}

fn model() -> Model {
    Model::new(env::var_os("AID_MODEL_SOCKET").unwrap_or_else(|| "/run/a1990-model.sock".into()))
}

fn notify(title: &str, text: &str) -> io::Result<()> {
    let status = Command::new("notify-send").args(["--app-name=Assistant", "--icon=org.a1990.Assistant", "--", title, text]).status()?;
    if status.success() { Ok(()) } else { Err(io::Error::other("the notification could not be shown")) }
}

fn cmd_mail(rest: &[String]) -> io::Result<()> {
    let toolbox = Toolbox::in_home(&home()?);
    match rest.first().map(String::as_str) {
        Some("list") => {
            for mail in toolbox.maildir().list_unread(0, 50)? {
                println!("{} | {} | {} | {}", mail.id, mail.date, mail.from, mail.subject);
            }
            Ok(())
        }
        Some("sync") if !toolbox.mail.is_connected() => Ok(()),
        Some("sync") => {
            account::fetch(&toolbox.mail)?;
            mail_digest(&toolbox)
        }
        Some("digest") => mail_digest(&toolbox),
        _ => Err(io::Error::other("usage: aid mail <list|sync|digest>")),
    }
}

/// Without new mail this ends before the model is touched, so it stays unloaded.
fn mail_digest(toolbox: &Toolbox) -> io::Result<()> {
    let gateway = Mutex::new(PrivacyGateway::new(PrivacyMode::Maximum));
    match conversation::mail_digest(&model(), &gateway, toolbox)? {
        Some(summary) => {
            println!("{summary}");
            notify("New mail", &summary)
        }
        None => {
            println!("No new mail.");
            Ok(())
        }
    }
}

fn cmd_documents(rest: &[String]) -> io::Result<()> {
    let toolbox = Toolbox::in_home(&home()?);
    match rest {
        [action, folder] if action == "add" => toolbox.documents.choose(&Path::new(folder).canonicalize()?),
        [action, folder] if action == "remove" => toolbox.documents.forget(Path::new(folder)),
        [action] if action == "list" => {
            for folder in toolbox.documents.chosen() {
                println!("{}", folder.display());
            }
            Ok(())
        }
        [action] if action == "update" => {
            let changes = update_documents(&toolbox)?;
            println!("{} read, {} gone, {} unreadable", changes.added, changes.removed, changes.unreadable);
            Ok(())
        }
        _ => Err(io::Error::other("usage: aid documents <list|update|add <folder>|remove <folder>>")),
    }
}

fn cmd_pending() -> io::Result<()> {
    for job in CronQueue::open(&aid_cron::queue_file(&home()?))?.pending()? {
        println!("{} | {} | {}", job.id, job.schedule, job.describe());
    }
    Ok(())
}

fn cmd_decide(rest: &[String], approve: bool) -> io::Result<()> {
    let id = rest
        .first()
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| io::Error::other("usage: aid <approve|reject> <number from aid pending>"))?;
    let home = home()?;
    let queue = CronQueue::open(&aid_cron::queue_file(&home))?;
    if !approve {
        return queue.reject(id);
    }
    let job = queue.approve(id, &aid_cron::units_folder(&home))?;
    aid_cron::start_timer(&job)?;
    println!("Approved: {} ({})", job.describe(), job.schedule);
    Ok(())
}

/// What an approved job's timer runs.
fn cmd_job(rest: &[String]) -> io::Result<()> {
    let [template, params] = rest else {
        return Err(io::Error::other("usage: aid job <template> <params>"));
    };
    match JobTemplate::from_id(template) {
        Some(JobTemplate::ReminderNotify) => notify("Reminder", params),
        Some(JobTemplate::DailyMailDigest) => mail_digest(&Toolbox::in_home(&home()?)),
        Some(JobTemplate::BackupHome) => {
            let status = Command::new("deja-dup").arg("--backup").status()?;
            if status.success() { Ok(()) } else { Err(io::Error::other("the backup did not finish")) }
        }
        Some(JobTemplate::GitRepoStatus) => {
            let output = Command::new("git").args(["-C", params, "status", "--short"]).output()?;
            if !output.status.success() {
                return notify("Unsaved changes", &format!("{params} could not be read."));
            }
            let changes = String::from_utf8_lossy(&output.stdout);
            match changes.lines().count() {
                0 => Ok(()),
                count => notify("Unsaved changes", &format!("{count} changed files in {params}")),
            }
        }
        None => Err(io::Error::other("there is no such kind of job")),
    }
}

fn cmd_sandbox_selftest() {
    match aid_sandbox::run_sandbox_selftest() {
        Ok(msg) => println!("{msg}"),
        Err(e) => {
            eprintln!("SANDBOX_SELFTEST=FAIL ({e})");
            process::exit(1);
        }
    }
}

fn cmd_guard_proxy(rest: &[String]) {
    let addr = rest.first().map(|s| s.as_str()).unwrap_or("127.0.0.1:7799");
    let mut gw = PrivacyGateway::new(PrivacyMode::Maximum);
    println!("rustguard loopback inspector listening on http://{addr}");
    if let Err(e) = proxy::serve_loopback_inspector(addr, &mut gw) {
        eprintln!("rustguard proxy error: {e}");
        process::exit(1);
    }
}

fn cmd_chat_server(rest: &[String]) {
    let [address, model_socket, key_file] = rest else {
        eprintln!("usage: aid chat-server <127.0.0.1:port> <model_socket> <key_file>");
        process::exit(1);
    };
    finish(home().and_then(|home| aid_chat::serve(address, Path::new(model_socket), &home, Path::new(key_file))));
}

fn cmd_tools() {
    println!("Allowlisted Typed Tools (NO raw bash):");
    for t in TOOL_CATALOG {
        println!("- {:20} | {}", t.name, t.side_effect);
    }
}

fn cmd_models(rest: &[String]) {
    let sub = rest.first().map(|s| s.as_str()).unwrap_or("list");
    let (profile_filter, manifest_path) = match sub {
        "verify" => (
            rest.get(1).map(|s| s.as_str()).unwrap_or("lean"),
            rest.get(2).map(|s| s.as_str()).unwrap_or("models.toml"),
        ),
        "list" => ("all", rest.get(1).map(|s| s.as_str()).unwrap_or("models.toml")),
        other => ("all", other),
    };
    let contents = match fs::read_to_string(manifest_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("failed to read {manifest_path}: {e}");
            process::exit(1);
        }
    };

    let mut cur_name = String::new();
    let mut cur_profile = String::new();
    let mut cur_mb: u64 = 0;
    let mut cur_url = String::new();
    let mut cur_sha = String::new();
    let mut total_mb: u64 = 0;
    let mut unpinned: usize = 0;
    let mut count: usize = 0;

    let flush = |name: &str,
                 profile: &str,
                 mb: u64,
                 url: &str,
                 sha: &str,
                 total_mb: &mut u64,
                 unpinned: &mut usize,
                 count: &mut usize| {
        if name.is_empty() {
            return;
        }
        let include = profile_filter == "all"
            || profile == profile_filter
            || (profile_filter == "full" && profile == "lean");
        if !include {
            return;
        }
        let pinned = !url.is_empty() && url != "TBD" && !sha.is_empty() && sha != "TBD";
        if !pinned {
            *unpinned += 1;
        }
        *total_mb += mb;
        *count += 1;
        println!(
            "  - {:28} profile={:<5} {:>5} MB  {}",
            name,
            profile,
            mb,
            if pinned { "pinned" } else { "UNPINNED (TBD)" }
        );
    };

    println!("Model manifest ({manifest_path}, filter={profile_filter}):");
    for line in contents.lines() {
        let l = line.trim();
        if l == "[[models]]" {
            flush(&cur_name, &cur_profile, cur_mb, &cur_url, &cur_sha, &mut total_mb, &mut unpinned, &mut count);
            cur_name.clear();
            cur_profile.clear();
            cur_mb = 0;
            cur_url.clear();
            cur_sha.clear();
        } else if let Some(v) = l.strip_prefix("name = ") {
            cur_name = v.trim_matches('"').to_string();
        } else if let Some(v) = l.strip_prefix("profile = ") {
            cur_profile = v.trim_matches('"').to_string();
        } else if let Some(v) = l.strip_prefix("est_size_mb = ") {
            cur_mb = v.parse().unwrap_or(0);
        } else if let Some(v) = l.strip_prefix("url = ") {
            cur_url = v.trim_matches('"').to_string();
        } else if let Some(v) = l.strip_prefix("sha256 = ") {
            cur_sha = v.trim_matches('"').to_string();
        }
    }
    flush(&cur_name, &cur_profile, cur_mb, &cur_url, &cur_sha, &mut total_mb, &mut unpinned, &mut count);
    println!("Total: {count} models, ~{total_mb} MB ({unpinned} unpinned)");
    if sub == "verify" && unpinned > 0 {
        eprintln!("verify failed: refusing unpinned models without URL and SHA-256");
        process::exit(1);
    }
}

fn print_help() {
    println!("aid — A1990 Rust-First Local-Only AI OS CLI");
    println!("Commands:");
    println!("  status                Verify invariants across all subsystems");
    println!("  guard <text>          Run rustguard outbound masking & secret check");
    println!("  guard-proxy [addr]    Start loopback-only rustguard HTTP proxy (default 127.0.0.1:7799)");
    println!("  proxy-selftest        Run live loopback HTTP masking (200) & secret block (403) test");
    println!("  pipeline-selftest     Run end-to-end mail + rustguard + tool + cron + SSRF + AT-SPI test");
    println!("  ipc-selftest          Run 0600 Unix-socket capability token & rustguard IPC test");
    println!("  serve-ipc <sock> <tk> Start capability-gated 0600 Unix-socket IPC daemon");
    println!("  sandbox-selftest      Run live namespace + NO_NEW_PRIVS + seccomp + Landlock test");
    println!("  mail <list|sync|digest>  Show unread mail, fetch it, or summarise what is new");
    println!("  documents <list|add|remove|update>  Choose the folders the assistant may search");
    println!("  pending               List jobs the assistant suggested");
    println!("  approve|reject <n>    Decide about one of them");
    println!("  tools                 List allowlisted typed LLM tools");
    println!("  models [list|verify]  Inspect or verify post-install models.toml");
}
