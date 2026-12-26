//! Zero-Idle Pure-Rust Non-PTY Command & Parallel Batch Execution Engine.
//!
//! 100% wire-compatible port of Go `internal/web/exec.go` (`POST /api/exec`):
//! - Direct `execve` via `argv` (zero shell spawn) or `/bin/bash -c` fallback.
//! - Process-group isolation (`setpgid(0, 0)`) + hard timeout `SIGKILL(-pgid)` preventing orphan leaks.
//! - Capped concurrent stdout/stderr streaming (default 1 MiB, max 8 MiB per stream).
//! - Multi-core parallel batch execution (`commands: [...]`, up to 32 commands in one round-trip).

use crate::grants::resolve_allowed_path;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::sync::Semaphore;

pub const DEFAULT_EXEC_TIMEOUT_SEC: u64 = 120;
pub const MAX_EXEC_TIMEOUT_SEC: u64 = 1800;
pub const DEFAULT_EXEC_OUTPUT_BYTES: usize = 1 << 20; // 1 MiB
pub const MAX_EXEC_OUTPUT_BYTES: usize = 8 << 20; // 8 MiB
pub const MAX_EXEC_BATCH_ITEMS: usize = 32;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExecCommandItem {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cmd: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub argv: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dir: String,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub env: HashMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stdin: String,
    #[serde(default)]
    pub timeout_sec: u64,
    #[serde(default)]
    pub max_output_bytes: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExecAPIRequest {
    #[serde(flatten)]
    pub item: ExecCommandItem,
    #[serde(default)]
    pub commands: Vec<ExecCommandItem>,
    #[serde(default)]
    pub parallel: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExecItemResult {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub duration_us: i64,
    pub duration_ms: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub timed_out: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dir: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExecAPIResponse {
    #[serde(flatten)]
    pub item: ExecItemResult,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<ExecItemResult>,
    pub total_duration_us: i64,
}

fn default_shell_binary() -> &'static str {
    if Path::new("/bin/bash").is_file() {
        "/bin/bash"
    } else {
        "/bin/sh"
    }
}

async fn read_capped<R: AsyncRead + Unpin>(mut reader: R, limit: usize) -> (String, bool) {
    let mut buf = Vec::with_capacity(limit.min(8192));
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let rem = limit.saturating_sub(buf.len());
                if rem == 0 {
                    truncated = true;
                } else if n > rem {
                    buf.extend_from_slice(&chunk[..rem]);
                    truncated = true;
                } else {
                    buf.extend_from_slice(&chunk[..n]);
                }
            }
        }
    }
    (String::from_utf8_lossy(&buf).into_owned(), truncated)
}

fn resolve_exec_dir(home: &Path, raw: &str, allowed_dirs: Option<&[String]>) -> Result<std::path::PathBuf, (u16, String)> {
    let target = if raw.trim().is_empty() {
        if let Some(dirs) = allowed_dirs {
            if let Some(first) = dirs.first() {
                first.as_str()
            } else {
                "~"
            }
        } else {
            "~"
        }
    } else {
        raw.trim()
    };

    let resolved = if let Some(dirs) = allowed_dirs {
        resolve_allowed_path(home, target, dirs)
            .ok_or_else(|| (403u16, "path forbidden by access policy".to_string()))?
    } else {
        let p = if target == "~" {
            home.to_path_buf()
        } else if let Some(rest) = target.strip_prefix("~/") {
            home.join(rest)
        } else if Path::new(target).is_absolute() {
            std::path::PathBuf::from(target)
        } else {
            home.join(target)
        };
        p
    };

    if !resolved.is_dir() {
        return Err((404, "working directory does not exist".to_string()));
    }
    Ok(resolved)
}

pub async fn run_single_exec(
    home: &Path,
    item: &ExecCommandItem,
    allowed_dirs: Option<&[String]>,
) -> (ExecItemResult, u16) {
    let has_argv = !item.argv.is_empty() && !item.argv[0].trim().is_empty();
    let has_cmd = !item.cmd.trim().is_empty();
    if !has_argv && !has_cmd {
        return (
            ExecItemResult {
                exit_code: -1,
                error: "either cmd or argv is required".into(),
                ..Default::default()
            },
            400,
        );
    }

    let abs_dir = match resolve_exec_dir(home, &item.dir, allowed_dirs) {
        Ok(d) => d,
        Err((code, msg)) => {
            return (
                ExecItemResult {
                    exit_code: -1,
                    error: msg,
                    ..Default::default()
                },
                code,
            );
        }
    };

    let timeout_sec = if item.timeout_sec == 0 {
        DEFAULT_EXEC_TIMEOUT_SEC
    } else {
        item.timeout_sec.min(MAX_EXEC_TIMEOUT_SEC)
    };
    let max_out = if item.max_output_bytes == 0 {
        DEFAULT_EXEC_OUTPUT_BYTES
    } else {
        item.max_output_bytes.min(MAX_EXEC_OUTPUT_BYTES)
    };

    let mut cmd = if has_argv {
        let mut c = tokio::process::Command::new(&item.argv[0]);
        c.args(&item.argv[1..]);
        c
    } else {
        let mut c = tokio::process::Command::new(default_shell_binary());
        c.arg("-c").arg(&item.cmd);
        c
    };

    cmd.current_dir(&abs_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if item.stdin.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        });

    for (k, v) in &item.env {
        let k = k.trim();
        if !k.is_empty() && !k.contains('=') && !k.contains('\0') && !v.contains('\0') {
            cmd.env(k, v);
        }
    }

    #[cfg(unix)]
    unsafe {
        cmd.pre_exec(|| {
            libc::setpgid(0, 0);
            Ok(())
        });
    }

    let started = Instant::now();
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let dur_us = started.elapsed().as_micros() as i64;
            return (
                ExecItemResult {
                    exit_code: -1,
                    duration_us: dur_us,
                    duration_ms: dur_us as f64 / 1000.0,
                    dir: abs_dir.to_string_lossy().into_owned(),
                    error: e.to_string(),
                    ..Default::default()
                },
                200,
            );
        }
    };

    let _child_pid = child.id();
    if !item.stdin.is_empty() {
        if let Some(mut stdin) = child.stdin.take() {
            let payload = item.stdin.clone();
            tokio::spawn(async move {
                let _ = stdin.write_all(payload.as_bytes()).await;
                let _ = stdin.shutdown().await;
            });
        }
    }

    let stdout_pipe = child.stdout.take().unwrap();
    let stderr_pipe = child.stderr.take().unwrap();
    let out_task = tokio::spawn(read_capped(stdout_pipe, max_out));
    let err_task = tokio::spawn(read_capped(stderr_pipe, max_out));

    let wait_res = tokio::time::timeout(Duration::from_secs(timeout_sec), child.wait()).await;
    let mut timed_out = false;
    let exit_code: i32;
    let mut err_str = String::new();

    match wait_res {
        Ok(Ok(status)) => {
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                if let Some(sig) = status.signal() {
                    exit_code = 128 + sig;
                } else {
                    exit_code = status.code().unwrap_or(-1);
                }
            }
            #[cfg(not(unix))]
            {
                exit_code = status.code().unwrap_or(-1);
            }
        }
        Ok(Err(e)) => {
            exit_code = -1;
            err_str = e.to_string();
        }
        Err(_) => {
            timed_out = true;
            exit_code = 124;
            #[cfg(unix)]
            if let Some(pid) = _child_pid {
                unsafe {
                    libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
                }
            }
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
    }

    let (stdout, out_trunc) = out_task.await.unwrap_or_default();
    let (stderr, err_trunc) = err_task.await.unwrap_or_default();
    let dur_us = started.elapsed().as_micros() as i64;

    (
        ExecItemResult {
            exit_code,
            stdout,
            stderr,
            duration_us: dur_us,
            duration_ms: dur_us as f64 / 1000.0,
            timed_out,
            truncated: out_trunc || err_trunc,
            dir: abs_dir.to_string_lossy().into_owned(),
            error: err_str,
        },
        200,
    )
}

/// Runs a single command or a parallel/sequential batch of up to 32 commands.
pub async fn run_exec_request(
    home: &Path,
    req: &ExecAPIRequest,
    allowed_dirs: Option<&[String]>,
) -> Result<ExecAPIResponse, (u16, String)> {
    let total_start = Instant::now();
    if req.commands.is_empty() {
        let (res, status) = run_single_exec(home, &req.item, allowed_dirs).await;
        if status != 200 && !res.error.is_empty() && res.duration_us == 0 {
            return Err((status, res.error));
        }
        return Ok(ExecAPIResponse {
            item: res,
            results: Vec::new(),
            total_duration_us: total_start.elapsed().as_micros() as i64,
        });
    }

    if req.commands.len() > MAX_EXEC_BATCH_ITEMS {
        return Err((400, "batch exceeds 32 commands limit".into()));
    }

    let mut items = Vec::with_capacity(req.commands.len());
    for c in &req.commands {
        let mut merged = c.clone();
        if merged.dir.is_empty() {
            merged.dir = req.item.dir.clone();
        }
        if merged.timeout_sec == 0 {
            merged.timeout_sec = req.item.timeout_sec;
        }
        if merged.max_output_bytes == 0 {
            merged.max_output_bytes = req.item.max_output_bytes;
        }
        if !req.item.env.is_empty() {
            let mut env = req.item.env.clone();
            env.extend(merged.env.into_iter());
            merged.env = env;
        }
        items.push(merged);
    }

    let parallel = req.parallel.unwrap_or(true);
    let results = if !parallel || items.len() == 1 {
        let mut out = Vec::with_capacity(items.len());
        for it in &items {
            let (r, _) = run_single_exec(home, it, allowed_dirs).await;
            out.push(r);
        }
        out
    } else {
        let concurrency = items.len().min(
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
                .max(2),
        );
        let sem = Arc::new(Semaphore::new(concurrency));
        let home_owned = home.to_path_buf();
        let allowed_owned = allowed_dirs.map(|s| s.to_vec());
        let mut handles = Vec::with_capacity(items.len());
        for it in items {
            let sem_c = sem.clone();
            let h_c = home_owned.clone();
            let a_c = allowed_owned.clone();
            handles.push(tokio::spawn(async move {
                let _permit = sem_c.acquire().await.unwrap();
                let (r, _) = run_single_exec(&h_c, &it, a_c.as_deref()).await;
                r
            }));
        }
        let mut out = Vec::with_capacity(handles.len());
        for h in handles {
            out.push(h.await.unwrap_or_else(|e| ExecItemResult {
                exit_code: -1,
                error: e.to_string(),
                ..Default::default()
            }));
        }
        out
    };

    let agg_exit = results
        .iter()
        .find(|r| r.exit_code != 0)
        .map(|r| r.exit_code)
        .unwrap_or(0);
    let total_us = total_start.elapsed().as_micros() as i64;
    Ok(ExecAPIResponse {
        item: ExecItemResult {
            exit_code: agg_exit,
            duration_us: total_us,
            duration_ms: total_us as f64 / 1000.0,
            ..Default::default()
        },
        results,
        total_duration_us: total_us,
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn exec_engine_direct_argv_parallel_batch_and_timeout_kill() {
        let home = std::env::temp_dir();
        let req = ExecAPIRequest {
            commands: vec![
                ExecCommandItem {
                    argv: vec!["/bin/echo".into(), "alpha".into()],
                    ..Default::default()
                },
                ExecCommandItem {
                    cmd: "printf beta".into(),
                    ..Default::default()
                },
            ],
            parallel: Some(true),
            ..Default::default()
        };
        let resp = run_exec_request(&home, &req, None).await.unwrap();
        assert_eq!(resp.item.exit_code, 0);
        assert_eq!(resp.results.len(), 2);
        assert_eq!(resp.results[0].stdout.trim(), "alpha");
        assert_eq!(resp.results[1].stdout, "beta");

        // Timeout test: kill orphan sleep group cleanly in 1s
        let timeout_req = ExecAPIRequest {
            item: ExecCommandItem {
                cmd: "sleep 30".into(),
                timeout_sec: 1,
                ..Default::default()
            },
            ..Default::default()
        };
        let tres = run_exec_request(&home, &timeout_req, None).await.unwrap();
        assert!(tres.item.timed_out);
        assert_eq!(tres.item.exit_code, 124);
    }
}
