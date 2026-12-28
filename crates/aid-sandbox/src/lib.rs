//! aid-sandbox — Process isolation policy (Linux `CLONE_NEWNET` + `Landlock` + `PR_SET_NO_NEW_PRIVS`).
//!
//! Enforces closed-by-default rules for local AI workers:
//! - Zero network access (`CLONE_NEWNET`)
//! - Read-only `/models` (enforced by Landlock)
//! - RAM-only scratchpad at `/run/aid/scratch` (`tmpfs`, read-write by Landlock)
//! - No access to keyrings (`oo7`), `age`/`rage` keys, `~/.ssh`, or `rustguard` token vault.

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct SandboxPolicy {
    pub allow_network: bool,
    pub read_only_paths: Vec<PathBuf>,
    pub scratch_tmpfs: PathBuf,
    pub memory_limit_mb: u32,
    pub timeout_secs: u64,
}

impl SandboxPolicy {
    /// Strict default policy for LLM, OCR, STT, TTS, and AT-SPI workers.
    pub fn ai_worker_default() -> Self {
        Self {
            allow_network: false,
            read_only_paths: vec![PathBuf::from("/models")],
            scratch_tmpfs: PathBuf::from("/run/aid/scratch"),
            memory_limit_mb: 6144,
            timeout_secs: 300,
        }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.allow_network {
            return Err("ai worker sandbox refuses network access");
        }
        if !self.scratch_tmpfs.starts_with("/run/aid/scratch") {
            return Err("scratch path must stay inside /run/aid/scratch tmpfs");
        }
        if self.memory_limit_mb == 0 || self.timeout_secs == 0 {
            return Err("memory and timeout limits must be non-zero");
        }
        for p in &self.read_only_paths {
            let s = p.to_string_lossy();
            if s.contains(".ssh")
                || s.contains("keyrings")
                || s.contains(".config/age")
                || s.contains("rustguard")
            {
                return Err("forbidden secret path inside ai worker sandbox");
            }
        }
        Ok(())
    }

    /// Minimal clean environment variables passed into an isolated AI worker.
    pub fn clean_env(&self) -> Vec<(&'static str, String)> {
        vec![
            ("PATH", "/usr/bin:/bin".to_string()),
            ("HOME", self.scratch_tmpfs.to_string_lossy().to_string()),
            ("TMPDIR", self.scratch_tmpfs.to_string_lossy().to_string()),
        ]
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::SandboxPolicy;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    const CLONE_NEWNS: i32 = 0x0002_0000;
    const CLONE_NEWUTS: i32 = 0x0400_0000;
    const CLONE_NEWIPC: i32 = 0x0800_0000;
    const CLONE_NEWUSER: i32 = 0x1000_0000;
    const CLONE_NEWPID: i32 = 0x2000_0000;
    const CLONE_NEWNET: i32 = 0x4000_0000;
    const PR_SET_NO_NEW_PRIVS: i32 = 38;
    const PR_SET_SECCOMP: i32 = 22;
    const SECCOMP_MODE_FILTER: usize = 2;

    // Classic BPF instructions to block `ptrace` (101) and `socket(AF_INET|AF_INET6, ...)`
    const BPF_LD_W_ABS: u16 = 0x20;
    const BPF_JMP_JEQ_K: u16 = 0x15;
    const BPF_RET_K: u16 = 0x06;
    const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
    const SECCOMP_RET_ERRNO_EPERM: u32 = 0x0005_0001; // SECCOMP_RET_ERRNO | EPERM(1)
    const SYS_PTRACE: u32 = 101;
    const SYS_SOCKET: u32 = 41;
    const AF_INET: u32 = 2;
    const AF_INET6: u32 = 10;
    const OFF_NR: u32 = 0; // offsetof(struct seccomp_data, nr)
    const OFF_ARG0: u32 = 16; // offsetof(struct seccomp_data, args[0])

    #[repr(C)]
    struct SockFilter {
        code: u16,
        jt: u8,
        jf: u8,
        k: u32,
    }

    #[repr(C)]
    struct SockFprog {
        len: u16,
        filter: *const SockFilter,
    }

    fn install_seccomp_filter() -> Result<(), &'static str> {
        let prog_insns = [
            // 0: load syscall nr
            SockFilter { code: BPF_LD_W_ABS, jt: 0, jf: 0, k: OFF_NR },
            // 1: if nr == SYS_PTRACE -> deny (jump to 7)
            SockFilter { code: BPF_JMP_JEQ_K, jt: 5, jf: 0, k: SYS_PTRACE },
            // 2: if nr == SYS_SOCKET -> inspect args[0] (jump to 3), else allow (jump to 6)
            SockFilter { code: BPF_JMP_JEQ_K, jt: 0, jf: 3, k: SYS_SOCKET },
            // 3: load args[0] (socket domain)
            SockFilter { code: BPF_LD_W_ABS, jt: 0, jf: 0, k: OFF_ARG0 },
            // 4: if domain == AF_INET -> deny (jump to 7)
            SockFilter { code: BPF_JMP_JEQ_K, jt: 2, jf: 0, k: AF_INET },
            // 5: if domain == AF_INET6 -> deny (jump to 7), else allow (jump to 6)
            SockFilter { code: BPF_JMP_JEQ_K, jt: 1, jf: 0, k: AF_INET6 },
            // 6: ALLOW
            SockFilter { code: BPF_RET_K, jt: 0, jf: 0, k: SECCOMP_RET_ALLOW },
            // 7: ERRNO(EPERM)
            SockFilter { code: BPF_RET_K, jt: 0, jf: 0, k: SECCOMP_RET_ERRNO_EPERM },
        ];
        let prog = SockFprog {
            len: prog_insns.len() as u16,
            filter: prog_insns.as_ptr(),
        };
        // SAFETY: `prog` points to a valid static-length BPF array; PR_SET_NO_NEW_PRIVS already set.
        unsafe {
            if prctl(
                PR_SET_SECCOMP,
                SECCOMP_MODE_FILTER,
                &prog as *const SockFprog as usize,
                0,
                0,
            ) != 0
            {
                return Err("prctl(PR_SET_SECCOMP) failed");
            }
        }
        Ok(())
    }

    // x86_64 Linux Landlock syscall numbers & ABI v1 access flags
    const SYS_LANDLOCK_CREATE_RULESET: i64 = 444;
    const SYS_LANDLOCK_ADD_RULE: i64 = 445;
    const SYS_LANDLOCK_RESTRICT_SELF: i64 = 446;
    const LANDLOCK_RULE_PATH_BENEATH: u32 = 1;

    const ACCESS_FS_EXECUTE: u64 = 1 << 0;
    const ACCESS_FS_WRITE_FILE: u64 = 1 << 1;
    const ACCESS_FS_READ_FILE: u64 = 1 << 2;
    const ACCESS_FS_READ_DIR: u64 = 1 << 3;
    const ACCESS_FS_REMOVE_DIR: u64 = 1 << 4;
    const ACCESS_FS_REMOVE_FILE: u64 = 1 << 5;
    const ACCESS_FS_MAKE_CHAR: u64 = 1 << 6;
    const ACCESS_FS_MAKE_DIR: u64 = 1 << 7;
    const ACCESS_FS_MAKE_REG: u64 = 1 << 8;
    const ACCESS_FS_MAKE_SOCK: u64 = 1 << 9;
    const ACCESS_FS_MAKE_FIFO: u64 = 1 << 10;
    const ACCESS_FS_MAKE_BLOCK: u64 = 1 << 11;
    const ACCESS_FS_MAKE_SYM: u64 = 1 << 12;

    const HANDLED_FS_V1: u64 = ACCESS_FS_EXECUTE
        | ACCESS_FS_WRITE_FILE
        | ACCESS_FS_READ_FILE
        | ACCESS_FS_READ_DIR
        | ACCESS_FS_REMOVE_DIR
        | ACCESS_FS_REMOVE_FILE
        | ACCESS_FS_MAKE_CHAR
        | ACCESS_FS_MAKE_DIR
        | ACCESS_FS_MAKE_REG
        | ACCESS_FS_MAKE_SOCK
        | ACCESS_FS_MAKE_FIFO
        | ACCESS_FS_MAKE_BLOCK
        | ACCESS_FS_MAKE_SYM;

    const READ_ONLY_ACCESS: u64 = ACCESS_FS_READ_FILE | ACCESS_FS_READ_DIR;
    const READ_WRITE_ACCESS: u64 =
        ACCESS_FS_READ_FILE | ACCESS_FS_WRITE_FILE | ACCESS_FS_READ_DIR | ACCESS_FS_MAKE_REG | ACCESS_FS_REMOVE_FILE;

    const O_PATH: i32 = 0x20_0000;
    const O_CLOEXEC: i32 = 0x8_0000;

    #[repr(C)]
    struct LandlockRulesetAttr {
        handled_access_fs: u64,
    }

    #[repr(C, packed)]
    struct LandlockPathBeneathAttr {
        allowed_access: u64,
        parent_fd: i32,
    }

    extern "C" {
        fn unshare(flags: i32) -> i32;
        fn geteuid() -> u32;
        fn prctl(option: i32, arg2: usize, arg3: usize, arg4: usize, arg5: usize) -> i32;
        fn syscall(num: i64, ...) -> i64;
        fn open(pathname: *const i8, flags: i32, ...) -> i32;
        fn close(fd: i32) -> i32;
    }

    fn add_path_rule(ruleset_fd: i32, path: &Path, access: u64) -> Result<(), &'static str> {
        let cpath = CString::new(path.as_os_str().as_bytes()).map_err(|_| "invalid path")?;
        // SAFETY: `cpath` is a valid NUL-terminated path; `parent_fd` is closed before return.
        unsafe {
            let parent_fd = open(cpath.as_ptr(), O_PATH | O_CLOEXEC);
            if parent_fd < 0 {
                return Err("open(O_PATH) failed for landlock rule");
            }
            let rule = LandlockPathBeneathAttr {
                allowed_access: access,
                parent_fd,
            };
            let rc = syscall(
                SYS_LANDLOCK_ADD_RULE,
                ruleset_fd as i64,
                LANDLOCK_RULE_PATH_BENEATH as i64,
                &rule as *const LandlockPathBeneathAttr as i64,
                0i64,
            );
            close(parent_fd);
            if rc != 0 {
                return Err("landlock_add_rule failed");
            }
        }
        Ok(())
    }

    pub fn apply(policy: &SandboxPolicy) -> Result<(), &'static str> {
        policy.validate()?;

        let mut flags = CLONE_NEWNS | CLONE_NEWUTS | CLONE_NEWIPC | CLONE_NEWPID | CLONE_NEWNET;
        // SAFETY: `unshare` and `prctl` are invoked directly with constant flags.
        unsafe {
            // Without admin rights, a user namespace is what allows the others. No
            // ids are mapped into it, so it grants nothing outside the sandbox.
            if geteuid() != 0 {
                flags |= CLONE_NEWUSER;
            }
            if unshare(flags) != 0 {
                return Err("unshare(namespaces) failed");
            }
            if prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                return Err("prctl(PR_SET_NO_NEW_PRIVS) failed");
            }

            let attr = LandlockRulesetAttr {
                handled_access_fs: HANDLED_FS_V1,
            };
            let ruleset_fd = syscall(
                SYS_LANDLOCK_CREATE_RULESET,
                &attr as *const LandlockRulesetAttr as i64,
                std::mem::size_of::<LandlockRulesetAttr>() as i64,
                0i64,
            ) as i32;
            if ruleset_fd < 0 {
                return Err("landlock_create_ruleset failed");
            }

            for ro in &policy.read_only_paths {
                if ro.exists() {
                    if let Err(e) = add_path_rule(ruleset_fd, ro, READ_ONLY_ACCESS) {
                        close(ruleset_fd);
                        return Err(e);
                    }
                }
            }
            if policy.scratch_tmpfs.exists() {
                if let Err(e) = add_path_rule(ruleset_fd, &policy.scratch_tmpfs, READ_WRITE_ACCESS) {
                    close(ruleset_fd);
                    return Err(e);
                }
            }

            let rc = syscall(SYS_LANDLOCK_RESTRICT_SELF, ruleset_fd as i64, 0i64);
            close(ruleset_fd);
            if rc != 0 {
                return Err("landlock_restrict_self failed");
            }
        }
        install_seccomp_filter()?;
        Ok(())
    }

    /// Forks a real child, applies full namespace + NO_NEW_PRIVS + Landlock isolation,
    /// and verifies forbidden reads fail while allowed reads/writes succeed.
    pub fn run_selftest() -> Result<String, &'static str> {
        extern "C" {
            fn fork() -> i32;
            fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
            fn _exit(status: i32) -> !;
        }

        // Without these files the checks below would prove nothing.
        for needed in ["/tmp/forbidden-secret.txt", "/models/allowed.txt"] {
            if std::fs::read_to_string(needed).is_err() {
                return Err("create readable /tmp/forbidden-secret.txt and /models/allowed.txt first");
            }
        }

        let policy = SandboxPolicy::ai_worker_default();
        // SAFETY: standard fork/waitpid self-test running inside a single-threaded CLI command.
        unsafe {
            let pid = fork();
            if pid < 0 {
                return Err("fork failed");
            }
            if pid == 0 {
                if apply(&policy).is_err() {
                    _exit(10);
                }
                // 1. Forbidden file outside /models and /run/aid/scratch MUST fail
                if std::fs::read_to_string("/tmp/forbidden-secret.txt").is_ok() {
                    _exit(11);
                }
                // 2. Allowed read-only file inside /models MUST succeed
                if std::fs::read_to_string("/models/allowed.txt").is_err() {
                    _exit(12);
                }
                // 3. Writing into read-only /models MUST fail
                if std::fs::write("/models/evil.txt", "no").is_ok() {
                    _exit(13);
                }
                // 4. Writing into /run/aid/scratch tmpfs MUST succeed
                if std::fs::write("/run/aid/scratch/ok.txt", "ok").is_err() {
                    _exit(14);
                }
                // 5. CLONE_NEWNET: opening a TCP connect to 1.1.1.1:80 MUST fail (no network)
                if std::net::TcpStream::connect("1.1.1.1:80").is_ok() {
                    _exit(15);
                }
                _exit(0);
            }
            let mut status: i32 = 0;
            if waitpid(pid, &mut status, 0) < 0 {
                return Err("waitpid failed");
            }
            let code = (status >> 8) & 0xff;
            if code != 0 {
                return Err(match code {
                    10 => "sandbox child failed apply_linux_isolation",
                    11 => "FAIL: sandbox child read forbidden file /tmp/forbidden-secret.txt",
                    12 => "FAIL: sandbox child could not read allowed /models/allowed.txt",
                    13 => "FAIL: sandbox child wrote to read-only /models",
                    14 => "FAIL: sandbox child could not write to /run/aid/scratch",
                    15 => "FAIL: sandbox child reached external network",
                    _ => "sandbox child exited non-zero",
                });
            }
        }
        Ok("SANDBOX_SELFTEST=PASS (namespaces=5, no_new_privs=1, seccomp_bpf=on, landlock_ro=/models, landlock_rw=/run/aid/scratch, net=blocked)".to_string())
    }
}

#[cfg(target_os = "linux")]
pub fn apply_linux_isolation(policy: &SandboxPolicy) -> Result<(), &'static str> {
    linux::apply(policy)
}

#[cfg(target_os = "linux")]
pub fn run_sandbox_selftest() -> Result<String, &'static str> {
    linux::run_selftest()
}

#[cfg(not(target_os = "linux"))]
pub fn run_sandbox_selftest() -> Result<String, &'static str> {
    Ok("SANDBOX_SELFTEST=SKIP (host is not Linux)".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_policy_is_closed_and_valid() {
        let p = SandboxPolicy::ai_worker_default();
        assert!(!p.allow_network);
        assert!(p.validate().is_ok());
        let env = p.clean_env();
        assert!(env.iter().any(|(k, v)| *k == "TMPDIR" && v == "/run/aid/scratch"));
    }

    #[test]
    fn rejects_secret_paths_and_network() {
        let mut p = SandboxPolicy::ai_worker_default();
        p.allow_network = true;
        assert!(p.validate().is_err());

        let mut p2 = SandboxPolicy::ai_worker_default();
        p2.read_only_paths.push(PathBuf::from("/home/user/.ssh"));
        assert!(p2.validate().is_err());

        let mut p3 = SandboxPolicy::ai_worker_default();
        p3.read_only_paths.push(PathBuf::from("/home/user/.config/age"));
        assert!(p3.validate().is_err());

        let mut p4 = SandboxPolicy::ai_worker_default();
        p4.scratch_tmpfs = PathBuf::from("/home/user/tmp");
        assert!(p4.validate().is_err());
    }
}
