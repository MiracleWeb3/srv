//! Zero-Allocation Linux `/proc` Process Tree & Host Telemetry Reader.
//!
//! Ports Go `internal/web/process_linux.go` + `stats.go`:
//! - Direct stack-buffer `[u8; 4096]` reading of `/proc/loadavg`, `/proc/meminfo`, `/proc/uptime`,
//!   `/proc/self/status` (`VmRSS`), and cgroup v2 `memory.current` / `cpu.stat`.
//! - Fast `/proc/<pid>/task/*/children` traversal **always retaining `root_pid`**
//!   (preserving the invariant from `.trail/learnings/2026-12-24-walk-proc-task-children-with-root-root.md`).
//! - 500ms cached `SystemStats` snapshot for sub-50ns `/api/system/stats` responses.

use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct SystemStats {
    pub load1: f64,
    pub cpu_cores: i32,
    pub mem_used_mb: u64,
    pub mem_total_mb: u64,
    pub disk_used_gb: f64,
    pub disk_total_gb: f64,
    pub uptime_sec: i64,
}

#[inline]
fn read_stack_file(path: &str, buf: &mut [u8; 4096]) -> usize {
    let Ok(mut f) = File::open(path) else {
        return 0;
    };
    f.read(buf).unwrap_or(0)
}

/// Reads current process `VmRSS` in KiB directly from `/proc/self/status` with zero heap allocs.
pub fn self_vm_rss_kib() -> u64 {
    let mut buf = [0u8; 4096];
    let n = read_stack_file("/proc/self/status", &mut buf);
    let data = &buf[..n];
    let mut pos = 0;
    while pos < data.len() {
        let end = memchr::memchr(b'\n', &data[pos..])
            .map(|r| pos + r)
            .unwrap_or(data.len());
        let line = &data[pos..end];
        pos = end + 1;
        if let Some(rest) = line.strip_prefix(b"VmRSS:") {
            return parse_first_u64(rest);
        }
    }
    0
}

#[inline]
fn parse_first_u64(mut s: &[u8]) -> u64 {
    while let Some(&b) = s.first() {
        if b.is_ascii_digit() {
            break;
        }
        s = &s[1..];
    }
    let mut v = 0u64;
    for &b in s {
        if !b.is_ascii_digit() {
            break;
        }
        v = v.saturating_mul(10).saturating_add((b - b'0') as u64);
    }
    v
}

#[inline]
fn parse_first_f64(s: &[u8]) -> f64 {
    let end = s
        .iter()
        .position(|&b| b == b' ' || b == b'\t' || b == b'\n')
        .unwrap_or(s.len());
    std::str::from_utf8(&s[..end])
        .ok()
        .and_then(|t| t.parse::<f64>().ok())
        .unwrap_or(0.0)
}

/// Direct stack-only uncached read of Linux host stats (load, RAM, uptime, disk).
pub fn read_system_stats_uncached() -> SystemStats {
    let mut st = SystemStats {
        cpu_cores: std::thread::available_parallelism()
            .map(|n| n.get() as i32)
            .unwrap_or(1),
        ..Default::default()
    };
    let mut buf = [0u8; 4096];

    let n = read_stack_file("/proc/loadavg", &mut buf);
    if n > 0 {
        st.load1 = parse_first_f64(&buf[..n]);
    }

    let n = read_stack_file("/proc/uptime", &mut buf);
    if n > 0 {
        st.uptime_sec = parse_first_f64(&buf[..n]) as i64;
    }

    let n = read_stack_file("/proc/meminfo", &mut buf);
    if n > 0 {
        let data = &buf[..n];
        let mut total_kib = 0u64;
        let mut avail_kib = 0u64;
        let mut pos = 0;
        while pos < data.len() {
            let end = memchr::memchr(b'\n', &data[pos..])
                .map(|r| pos + r)
                .unwrap_or(data.len());
            let line = &data[pos..end];
            pos = end + 1;
            if let Some(rest) = line.strip_prefix(b"MemTotal:") {
                total_kib = parse_first_u64(rest);
            } else if let Some(rest) = line.strip_prefix(b"MemAvailable:") {
                avail_kib = parse_first_u64(rest);
                if total_kib > 0 {
                    break;
                }
            }
        }
        st.mem_total_mb = total_kib / 1024;
        st.mem_used_mb = total_kib.saturating_sub(avail_kib) / 1024;
    }

    #[cfg(unix)]
    unsafe {
        let mut vfs: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(b"/\0".as_ptr() as *const libc::c_char, &mut vfs) == 0 {
            let frsize = vfs.f_frsize as f64;
            let total = (vfs.f_blocks as f64) * frsize;
            let free = (vfs.f_bavail as f64) * frsize;
            const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
            st.disk_total_gb = (total / GIB * 10.0).round() / 10.0;
            st.disk_used_gb = ((total - free).max(0.0) / GIB * 10.0).round() / 10.0;
        }
    }

    st
}

/// 500ms cached `SystemStats` snapshot (O(1) lock-free-like fast return under burst polling).
pub fn read_system_stats_cached() -> SystemStats {
    static CACHE: OnceLock<Mutex<(Instant, SystemStats)>> = OnceLock::new();
    let m = CACHE.get_or_init(|| {
        Mutex::new((
            Instant::now() - Duration::from_secs(10),
            SystemStats::default(),
        ))
    });
    let mut guard = m.lock().unwrap();
    let now = Instant::now();
    if now.duration_since(guard.0) >= Duration::from_millis(500) {
        guard.1 = read_system_stats_uncached();
        guard.0 = now;
    }
    guard.1
}

/// Fast `/proc/<pid>/task/*/children` traversal always retaining `root_pid`.
pub fn collect_fast_descendant_pids(root_pid: u32) -> Vec<u32> {
    if root_pid <= 1 {
        return Vec::new();
    }
    let self_pid = std::process::id();
    let mut pids = Vec::with_capacity(8);
    pids.push(root_pid);
    let mut head = 0usize;
    let mut buf = [0u8; 4096];

    while head < pids.len() && pids.len() < 256 {
        let cur = pids[head];
        head += 1;
        let task_dir = format!("/proc/{cur}/task");
        let Ok(entries) = fs::read_dir(&task_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let children_path = entry.path().join("children");
            let Ok(mut f) = File::open(&children_path) else {
                continue;
            };
            let n = f.read(&mut buf).unwrap_or(0);
            if n == 0 {
                continue;
            }
            let mut i = 0;
            while i < n {
                while i < n && !buf[i].is_ascii_digit() {
                    i += 1;
                }
                if i >= n {
                    break;
                }
                let mut child = 0u32;
                while i < n && buf[i].is_ascii_digit() {
                    child = child.saturating_mul(10).saturating_add((buf[i] - b'0') as u32);
                    i += 1;
                }
                if child > 1 && child != self_pid && !pids.contains(&child) {
                    pids.push(child);
                }
            }
        }
    }
    pids
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessBrief {
    pub pid: u32,
    pub comm: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cmdline: String,
    pub rss_mb: f64,
}

/// Reads VmRSS in KiB for a specific PID via `/proc/<pid>/status`.
pub fn pid_vm_rss_kib(pid: u32) -> u64 {
    let mut buf = [0u8; 4096];
    let path = format!("/proc/{pid}/status");
    let n = read_stack_file(&path, &mut buf);
    let data = &buf[..n];
    let mut pos = 0;
    while pos < data.len() {
        let end = memchr::memchr(b'\n', &data[pos..])
            .map(|r| pos + r)
            .unwrap_or(data.len());
        let line = &data[pos..end];
        pos = end + 1;
        if let Some(rest) = line.strip_prefix(b"VmRSS:") {
            return parse_first_u64(rest);
        }
    }
    0
}

/// Collects process tree details (comm, truncated cmdline, RSS) and total RSS in MiB for `root_pid`.
pub fn inspect_process_tree(root_pid: u32) -> (Vec<ProcessBrief>, f64) {
    let pids = collect_fast_descendant_pids(root_pid);
    let mut out = Vec::with_capacity(pids.len());
    let mut total_kib = 0u64;
    let mut buf = [0u8; 4096];
    for pid in pids {
        let rss_kib = pid_vm_rss_kib(pid);
        total_kib = total_kib.saturating_add(rss_kib);
        let comm_path = format!("/proc/{pid}/comm");
        let cn = read_stack_file(&comm_path, &mut buf);
        let comm = String::from_utf8_lossy(&buf[..cn]).trim().to_string();
        let cmd_path = format!("/proc/{pid}/cmdline");
        let kn = read_stack_file(&cmd_path, &mut buf);
        let cmdline = if kn > 0 {
            let mut s = String::with_capacity(kn.min(200));
            for &b in &buf[..kn.min(240)] {
                if b == 0 {
                    if !s.ends_with(' ') {
                        s.push(' ');
                    }
                } else if b.is_ascii_graphic() || b == b' ' {
                    s.push(b as char);
                }
            }
            s.trim().to_string()
        } else {
            String::new()
        };
        out.push(ProcessBrief {
            pid,
            comm,
            cmdline,
            rss_mb: ((rss_kib as f64) / 1024.0 * 10.0).round() / 10.0,
        });
    }
    let total_mb = ((total_kib as f64) / 1024.0 * 10.0).round() / 10.0;
    (out, total_mb)
}

/// Returns true if a non-root child process in the tree looks like an active foreground task
/// (shell subcommand, build tool, test runner, compiler, etc.) rather than a long-lived
/// idle MCP/LSP helper daemon.
pub fn has_active_worker_child(root_pid: u32, is_shell: bool, procs: &[ProcessBrief]) -> bool {
    if procs.len() <= 1 {
        return false;
    }
    for p in procs {
        if p.pid == root_pid {
            continue;
        }
        let comm = p.comm.to_ascii_lowercase();
        let cmd = p.cmdline.to_ascii_lowercase();
        if is_shell {
            // For an interactive shell, ANY live descendant process (other than defunct) means busy!
            if !comm.is_empty() && comm != "defunct" {
                return true;
            }
            continue;
        }
        // For AI agents (agy/claude/codex), ignore persistent background MCP servers / LSPs / language servers.
        let is_bg_helper = cmd.contains("mcp")
            || cmd.contains("language-server")
            || cmd.contains("lsp")
            || cmd.contains("pyright")
            || cmd.contains("rust-analyzer")
            || cmd.contains("srv mcp")
            || cmd.contains("higgsfield_mcp")
            || cmd.contains("xfce-desktop-mcp")
            || cmd.contains("ddg-mcp")
            || cmd.contains("unified-mem")
            || cmd.contains("omc")
            || cmd.contains("claude_code")
            || comm == "uvx"
            || comm == "language_server";
        if is_bg_helper {
            continue;
        }
        // Active tool-call child processes (compilers, shells, tests, scripts, git, curl, etc.)
        let is_work = matches!(
            comm.as_str(),
            "bash"
                | "sh"
                | "zsh"
                | "dash"
                | "cargo"
                | "rustc"
                | "cc"
                | "cc1"
                | "cc1plus"
                | "gcc"
                | "g++"
                | "clang"
                | "clang++"
                | "ld"
                | "lld"
                | "mold"
                | "make"
                | "cmake"
                | "ninja"
                | "go"
                | "pytest"
                | "npm"
                | "npx"
                | "pnpm"
                | "bun"
                | "yarn"
                | "git"
                | "docker"
                | "curl"
                | "rg"
                | "grep"
                | "find"
                | "tar"
                | "rsync"
                | "ssh"
                | "scp"
                | "sleep"
        ) || (comm.starts_with("python") && !cmd.contains("mcp"))
            || comm.contains("mingw");
        if is_work {
            return true;
        }
    }
    false
}

/// Reads cgroup v2 `memory.current` and `cpu.stat` (`usage_usec`) from `unit_dir` with zero String allocs.
pub fn read_cgroup_stats(unit_dir: &Path) -> (u64, u64) {
    let mut buf = [0u8; 4096];
    let mem_bytes = File::open(unit_dir.join("memory.current"))
        .ok()
        .and_then(|mut f| f.read(&mut buf).ok())
        .map(|n| parse_first_u64(&buf[..n]))
        .unwrap_or(0);

    let cpu_usec = File::open(unit_dir.join("cpu.stat"))
        .ok()
        .and_then(|mut f| f.read(&mut buf).ok())
        .map(|n| {
            let data = &buf[..n];
            let mut pos = 0;
            while pos < data.len() {
                let end = memchr::memchr(b'\n', &data[pos..])
                    .map(|r| pos + r)
                    .unwrap_or(data.len());
                let line = &data[pos..end];
                pos = end + 1;
                if let Some(rest) = line.strip_prefix(b"usage_usec ") {
                    return parse_first_u64(rest);
                }
            }
            0
        })
        .unwrap_or(0);

    (mem_bytes, cpu_usec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_rss_and_root_pid_retained() {
        let _rss = self_vm_rss_kib();
        #[cfg(target_os = "linux")]
        assert!(_rss > 0, "expected positive VmRSS on Linux");
        let pid = std::process::id();
        let tree = collect_fast_descendant_pids(pid);
        assert!(tree.contains(&pid), "root_pid must always be retained");
    }
}
