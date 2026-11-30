//! Running untrusted-ish external binaries.
//!
//! On Linux every external tool runs under bubblewrap:
//! read-only `/usr`, `/lib`, `/etc/ssl`, the tool's own install dir read-only,
//! the job dir as the **only** writable path, private `/tmp`, new PID/IPC/UTS
//! namespaces, no network unless the lock file says `network = true`, and
//! `--die-with-parent`. The service unit adds cgroup MemoryMax / CPUQuota.
//!
//! The isolation profile is set once at startup (`set_isolation`):
//! * `Strict` (production servers, and the default if nothing is set): bubblewrap
//!   is required. Without it a tool refuses to start (fail closed).
//! * `Local` (development and the desktop app, chosen explicitly and logged once):
//!   bubblewrap when it's there, otherwise a plain child process with a cleared
//!   environment (only PATH, HOME and the tool's own declared variables).
//!
//! Either way: a time limit, at most 2 MB of output kept (and read), and the
//! child is killed if the caller goes away.

use crate::ToolError;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;

#[derive(Debug, Clone)]
pub struct SandboxSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub tool_root: PathBuf,
    pub job_dir: PathBuf,
    pub network: bool,
    pub timeout: Duration,
    pub env: Vec<(String, String)>,
}

pub struct RunResult {
    pub status: i32,
    pub stdout: String,
    pub stderr_tail: String,
}

const MAX_CAPTURE: usize = 2 * 1024 * 1024;
const MAX_STDERR: usize = 64 * 1024;

/// How external programs are isolated in this process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Isolation {
    /// bubblewrap required (production servers).
    Strict,
    /// bubblewrap when available, otherwise a cleared-environment child (development, desktop).
    Local,
}

static PROFILE: std::sync::OnceLock<Isolation> = std::sync::OnceLock::new();

/// Choose the profile once, at startup. Later calls are ignored.
pub fn set_isolation(p: Isolation) {
    if PROFILE.set(p).is_ok() && p == Isolation::Local && !bwrap_available() {
        tracing::warn!("tool isolation: local profile without bubblewrap (development or desktop): tools run as plain processes with a cleared environment");
    }
}

/// The profile in force: `Strict` unless `Local` was chosen.
pub fn isolation() -> Isolation {
    PROFILE.get().copied().unwrap_or(Isolation::Strict)
}

pub fn bwrap_available() -> bool {
    cfg!(target_os = "linux") && which("bwrap").is_some()
}

/// Fail closed: under the strict profile, no bubblewrap means nothing runs.
pub fn ensure_isolation() -> Result<(), ToolError> {
    if isolation() == Isolation::Strict && !bwrap_available() {
        return Err(ToolError::Failed("tool isolation unavailable: bubblewrap (bwrap) is required on this server; install it (apt install bubblewrap) and restart".into()));
    }
    Ok(())
}

pub fn build_command(spec: &SandboxSpec) -> Command {
    let use_bwrap = bwrap_available();
    let mut cmd = if use_bwrap {
        let mut c = Command::new("bwrap");
        for ro in ["/usr", "/lib", "/lib64", "/bin", "/etc/ssl", "/etc/fonts", "/etc/resolv.conf"] {
            if Path::new(ro).exists() {
                c.args(["--ro-bind", ro, ro]);
            }
        }
        let root = spec.tool_root.to_string_lossy().to_string();
        let job = spec.job_dir.to_string_lossy().to_string();
        c.args(["--ro-bind", &root, &root, "--bind", &job, "/work", "--chdir", "/work"]);
        c.args(["--tmpfs", "/tmp", "--proc", "/proc", "--dev", "/dev"]);
        c.args(["--unshare-pid", "--unshare-ipc", "--unshare-uts", "--unshare-cgroup-try", "--die-with-parent", "--new-session"]);
        if !spec.network {
            c.arg("--unshare-net");
        }
        // `--clearenv` empties the tool's environment, so its variables are set
        // with `--setenv` (setting them on bwrap itself wouldn't reach the tool).
        c.arg("--clearenv");
        for (k, v) in tool_env(spec, true) {
            c.args(["--setenv", &k, &v]);
        }
        c.arg(&spec.program);
        c
    } else {
        let mut c = Command::new(&spec.program);
        c.current_dir(&spec.job_dir);
        c.env_clear();
        c.envs(tool_env(spec, false));
        c
    };
    cmd.args(&spec.args);
    cmd.kill_on_drop(true);
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    cmd
}

/// The tool's whole environment: PATH, HOME and its own declared variables.
fn tool_env(spec: &SandboxSpec, in_bwrap: bool) -> Vec<(String, String)> {
    // Inside bubblewrap the system dirs are all there is; outside it (development
    // on a Mac), add wherever Node lives so npm tools like HyperFrames can start.
    let mut env = vec![
        ("PATH".to_string(), if in_bwrap { "/usr/local/bin:/usr/bin:/bin".to_string() } else { crate::install::tool_path() }),
        ("HOME".to_string(), if in_bwrap { "/work".to_string() } else { spec.job_dir.to_string_lossy().to_string() }),
    ];
    env.extend(spec.env.iter().cloned());
    env
}

pub async fn run(spec: &SandboxSpec) -> Result<RunResult, ToolError> {
    if !spec.program.exists() {
        return Err(ToolError::NotInstalled(spec.program.display().to_string()));
    }
    ensure_isolation()?;
    let mut child = build_command(spec).spawn().map_err(|e| ToolError::Failed(e.to_string()))?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    // Read at most the cap (the rest is drained, never kept), so a runaway tool
    // can't fill memory.
    let capped = |pipe: Option<tokio::process::ChildStdout>, cap: usize| async move {
        let Some(mut pipe) = pipe else { return (Vec::new(), false) };
        bounded(&mut pipe, cap).await
    };
    let capped_err = |pipe: Option<tokio::process::ChildStderr>, cap: usize| async move {
        let Some(mut pipe) = pipe else { return (Vec::new(), false) };
        bounded(&mut pipe, cap).await
    };
    let work = async {
        let ((stdout, cut), (stderr, _), status) = tokio::join!(capped(out, MAX_CAPTURE), capped_err(err, MAX_STDERR), child.wait());
        (stdout, cut, stderr, status)
    };
    let (stdout, cut, stderr, status) = tokio::time::timeout(spec.timeout, work).await.map_err(|_| ToolError::Timeout(spec.timeout.as_secs()))?;
    let status = status.map_err(|e| ToolError::Failed(e.to_string()))?;
    let mut stdout = String::from_utf8_lossy(&stdout).to_string();
    if cut {
        stdout.push_str("\n…[truncated]");
    }
    let err = String::from_utf8_lossy(&stderr);
    let tail: String = err.chars().rev().take(4000).collect::<Vec<_>>().into_iter().rev().collect();
    Ok(RunResult { status: status.code().unwrap_or(-1), stdout, stderr_tail: tail })
}

/// Read up to `cap` bytes, then drain the rest without keeping it. (bytes, was cut)
async fn bounded<R: tokio::io::AsyncRead + Unpin>(r: &mut R, cap: usize) -> (Vec<u8>, bool) {
    use tokio::io::AsyncReadExt;
    let mut kept = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    let mut cut = false;
    loop {
        match r.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let room = cap.saturating_sub(kept.len());
                kept.extend_from_slice(&buf[..n.min(room)]);
                cut |= n > room;
            }
        }
    }
    (kept, cut)
}

fn which(bin: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| std::env::split_paths(&paths).map(|p| p.join(bin)).find(|p| p.exists()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(dir: &Path, program: &str, args: &[&str]) -> SandboxSpec {
        SandboxSpec {
            program: program.into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            tool_root: dir.into(),
            job_dir: dir.into(),
            network: false,
            timeout: Duration::from_secs(5),
            env: vec![("TOOL_SETTING".into(), "1".into())],
        }
    }

    /// One test, because the profile is process-wide: strict without bubblewrap
    /// refuses; local runs with only allowlisted variables, bounded output and a time limit.
    #[tokio::test]
    async fn isolation_profiles_and_bounds() {
        let dir = tempfile::tempdir().unwrap();
        // Default (nothing chosen) is strict.
        assert_eq!(isolation(), Isolation::Strict);
        if !bwrap_available() {
            let e = run(&spec(dir.path(), "/bin/sh", &["-c", "echo hi"])).await.err().expect("strict refuses without bubblewrap");
            assert!(e.to_string().contains("bubblewrap"), "{e}");
        }
        set_isolation(Isolation::Local);
        assert_eq!(isolation(), Isolation::Local);
        set_isolation(Isolation::Strict);
        assert_eq!(isolation(), Isolation::Local, "chosen once");
        // Only PATH, HOME and the tool's own variables reach it; no provider keys.
        std::env::set_var("ANTHROPIC_API_KEY", "secret-should-not-leak");
        let out = run(&spec(dir.path(), "/usr/bin/env", &[])).await.unwrap();
        assert!(out.stdout.contains("TOOL_SETTING=1"), "status {} stdout {:?} stderr {:?}", out.status, out.stdout, out.stderr_tail);
        assert!(!out.stdout.contains("ANTHROPIC_API_KEY"), "{}", out.stdout);
        // Output is capped while it's read.
        let big = run(&spec(dir.path(), "/bin/sh", &["-c", "head -c 5000000 /dev/zero | tr '\\\\0' a"])).await.unwrap();
        assert!(big.stdout.len() <= MAX_CAPTURE + 32 && big.stdout.ends_with("[truncated]"));
        // And time-limited.
        let mut slow = spec(dir.path(), "/bin/sh", &["-c", "sleep 10"]);
        slow.timeout = Duration::from_millis(300);
        assert!(matches!(run(&slow).await, Err(ToolError::Timeout(_))));
    }
}
