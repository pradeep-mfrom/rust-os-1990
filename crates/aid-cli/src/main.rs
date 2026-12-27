//! `aid` — Unified CLI for the A1990 Rust-First Local-Only AI OS.

use std::env;
use std::fs;
use std::path::Path;
use std::process;

use aid_browser::MoliConfig;
use aid_cron::{write_unit_pair, CronQueue};
use aid_llm::{LlamaVulkanConfig, TOOL_CATALOG};
use aid_mail::Maildir;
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
        "mail" => cmd_mail(&args[2..]),
        "cron" => cmd_cron(&args[2..]),
        "cron-demo" => cmd_cron_demo(&args[2..]),
        _ => print_help(),
    }
}

fn cmd_status() {
    let sb = SandboxPolicy::ai_worker_default();
    let ocr = OcrConfig::default();
    let voice = VoiceConfig::default();
    let moli = MoliConfig::default();
    let llm = LlamaVulkanConfig::default();

    println!("A1990 Rust-First Local-Only AI OS — System Status");
    println!("--------------------------------------------------");
    println!("sandbox   : ok={} (net={}, tmpfs={})", sb.validate().is_ok(), sb.allow_network, sb.scratch_tmpfs.display());
    println!("rustguard : mode=Maximum (two-way PII mask + secret block)");
    println!("llm       : ok={} endpoint={} gpu=DRI_PRIME={} evict={}s", llm.validate().is_ok(), llm.endpoint, llm.dri_prime, llm.idle_evict_secs);
    println!("ocr       : ok={} engine=OCRia-nano-1 use_gpu={}", ocr.validate().is_ok(), ocr.use_gpu);
    println!("voice     : ok={} trigger={:?} tts={:?} use_gpu={}", voice.validate().is_ok(), voice.trigger, voice.tts, voice.use_gpu);
    println!("browser   : ok={} runtime={} shared_cookies={}", moli.validate().is_ok(), moli.container_runtime, moli.share_human_cookies);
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

fn cmd_mail(rest: &[String]) {
    let sub = rest.first().map(|s| s.as_str()).unwrap_or("");
    let root = rest.get(1).map(|s| s.as_str()).unwrap_or("");
    if sub.is_empty() || root.is_empty() {
        eprintln!("usage: aid mail <list|read|draft> <maildir> [...]");
        process::exit(1);
    }
    let md = Maildir::new(root);
    match sub {
        "list" => {
            let limit: usize = rest.get(2).and_then(|s| s.parse().ok()).unwrap_or(20);
            match md.list_unread(limit) {
                Ok(items) => {
                    for h in items {
                        println!("{} | {} | {}", h.id, h.from, h.subject);
                    }
                }
                Err(e) => {
                    eprintln!("mail list error: {e}");
                    process::exit(1);
                }
            }
        }
        "read" => {
            let Some(id) = rest.get(2) else {
                eprintln!("usage: aid mail read <maildir> <id>");
                process::exit(1);
            };
            match md.read_message(id) {
                Ok(m) => {
                    println!("From: {}\nSubject: {}\n\n{}", m.header.from, m.header.subject, m.body_text);
                }
                Err(e) => {
                    eprintln!("mail read error: {e}");
                    process::exit(1);
                }
            }
        }
        "draft" => {
            if rest.len() < 6 {
                eprintln!("usage: aid mail draft <maildir> <id> <to> <subject> <body>");
                process::exit(1);
            }
            match md.create_draft(&rest[2], &rest[3], &rest[4], &rest[5..].join(" ")) {
                Ok(path) => println!("draft saved: {}", path.display()),
                Err(e) => {
                    eprintln!("mail draft error: {e}");
                    process::exit(1);
                }
            }
        }
        _ => {
            eprintln!("unknown mail subcommand: {sub}");
            process::exit(1);
        }
    }
}

fn cmd_cron(rest: &[String]) {
    let sub = rest.first().map(|s| s.as_str()).unwrap_or("");
    let qpath = rest.get(1).map(|s| Path::new(s.as_str()));
    let Some(qpath) = qpath else {
        eprintln!("usage: aid cron <pending|propose|approve|reject> <queue.tsv> [...]");
        process::exit(1);
    };
    let mut q = match CronQueue::load_from(qpath) {
        Ok(q) => q,
        Err(e) => {
            eprintln!("cron load error: {e}");
            process::exit(1);
        }
    };
    match sub {
        "pending" => {
            for j in q.pending() {
                println!("#{} {} ({}) [{}]", j.id, j.name, j.on_calendar, j.template);
            }
        }
        "propose" => {
            if rest.len() < 5 {
                eprintln!("usage: aid cron propose <queue.tsv> <name> <on_calendar> <template> [arg]");
                process::exit(1);
            }
            let arg = rest.get(5).map(|s| s.as_str()).unwrap_or("");
            match q.propose(&rest[2], &rest[3], &rest[4], arg) {
                Ok(id) => {
                    if let Err(e) = q.save_to(qpath) {
                        eprintln!("cron save error: {e}");
                        process::exit(1);
                    }
                    println!("proposed pending job #{id}");
                }
                Err(e) => {
                    eprintln!("{e}");
                    process::exit(1);
                }
            }
        }
        "approve" => {
            let Some(id) = rest.get(2).and_then(|s| s.parse::<u64>().ok()) else {
                eprintln!("usage: aid cron approve <queue.tsv> <id> [units_dir]");
                process::exit(1);
            };
            match q.approve(id) {
                Ok(pair) => {
                    if let Some(dir) = rest.get(3) {
                        if let Err(e) = write_unit_pair(Path::new(dir), &pair) {
                            eprintln!("unit write error: {e}");
                            process::exit(1);
                        }
                        println!("approved #{id} -> wrote {} & {} to {dir}", pair.service_name, pair.timer_name);
                    } else {
                        println!("=== {} ===\n{}", pair.service_name, pair.service_content);
                        println!("=== {} ===\n{}", pair.timer_name, pair.timer_content);
                    }
                    if let Err(e) = q.save_to(qpath) {
                        eprintln!("cron save error: {e}");
                        process::exit(1);
                    }
                }
                Err(e) => {
                    eprintln!("{e}");
                    process::exit(1);
                }
            }
        }
        "reject" => {
            let Some(id) = rest.get(2).and_then(|s| s.parse::<u64>().ok()) else {
                eprintln!("usage: aid cron reject <queue.tsv> <id>");
                process::exit(1);
            };
            if let Err(e) = q.reject(id) {
                eprintln!("{e}");
                process::exit(1);
            }
            if let Err(e) = q.save_to(qpath) {
                eprintln!("cron save error: {e}");
                process::exit(1);
            }
            println!("rejected job #{id}");
        }
        _ => {
            eprintln!("unknown cron subcommand: {sub}");
            process::exit(1);
        }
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
    let [address, model_socket] = rest else {
        eprintln!("usage: aid chat-server <127.0.0.1:port> <model_socket>");
        process::exit(1);
    };
    if let Err(e) = aid_chat::serve(address, Path::new(model_socket)) {
        eprintln!("chat-server error: {e}");
        process::exit(1);
    }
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

fn cmd_cron_demo(rest: &[String]) {
    let tpl = rest.first().map(|s| s.as_str()).unwrap_or("daily_mail_digest");
    let mut q = CronQueue::new();
    match q.propose("demo-job", "*-*-* 08:30:00", tpl, "") {
        Ok(id) => {
            let pair = q.approve(id).expect("approve pending");
            println!("=== {} ===\n{}", pair.service_name, pair.service_content);
            println!("=== {} ===\n{}", pair.timer_name, pair.timer_content);
        }
        Err(e) => {
            eprintln!("{e}");
            process::exit(1);
        }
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
    println!("  mail <list|read|draft> <maildir> [...]");
    println!("  cron <pending|propose|approve|reject> <queue.tsv> [...]");
    println!("  tools                 List allowlisted typed LLM tools");
    println!("  models [list|verify]  Inspect or verify post-install models.toml");
    println!("  cron-demo [template]  Preview an approved systemd --user unit pair");
}
