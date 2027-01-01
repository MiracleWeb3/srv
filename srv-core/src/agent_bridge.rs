//! Dual-Plane Agent Bridge, 3-Signal State Detectors, Zero-Polling Barrier Wait,
//! Concurrent Ask-Batch, Worktree Lifecycle & Parallel Fleet Spawner.

use crate::ansi::clean;
use crate::pty_worker::{LaunchSpec, PtyHub, PtySession, SessionInfo};
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const MAX_FLEET_BATCH: usize = 32;
pub const MAX_ASK_BATCH_ITEMS: usize = 32;
pub const DEFAULT_MAX_HOPS: i32 = 3;
pub const HARD_MAX_HOPS: i32 = 10;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorktreeSpec {
    pub repo: String,
    pub branch: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub base: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AskRequest {
    pub prompt: String,
    #[serde(default)]
    pub wait: Option<bool>,
    #[serde(default)]
    pub timeout_sec: u64,
    #[serde(default)]
    pub idle_ms: u64,
    #[serde(default)]
    pub done_marker: String,
    #[serde(default)]
    pub idempotency_key: String,
    #[serde(default)]
    pub max_hops: i32,
    #[serde(default)]
    pub hop: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AskResponse {
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub agent: String,
    pub dir: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reply: String,
    pub waiting: bool,
    pub exited: bool,
    pub busy: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ctx_pct: Option<u8>,
    pub hop: i32,
    pub elapsed_ms: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tail: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AskBatchItem {
    pub session: String,
    pub prompt: String,
    #[serde(default)]
    pub wait: Option<bool>,
    #[serde(default)]
    pub timeout_sec: u64,
    #[serde(default)]
    pub idle_ms: u64,
    #[serde(default)]
    pub done_marker: String,
    #[serde(default)]
    pub idempotency_key: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AskBatchRequest {
    pub prompts: Vec<AskBatchItem>,
    #[serde(default)]
    pub wait: bool,
    #[serde(default)]
    pub timeout_sec: u64,
    #[serde(default)]
    pub idle_ms: u64,
    #[serde(default)]
    pub done_marker: String,
    #[serde(default)]
    pub hop: i32,
    #[serde(default)]
    pub max_hops: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AskBatchItemResult {
    pub session: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session_id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reply: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exited: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AskBatchResponse {
    pub results: Vec<AskBatchItemResult>,
    pub elapsed_ms: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WaitRequest {
    #[serde(default)]
    pub sessions: Vec<String>,
    #[serde(default)]
    pub mode: String, // "any" | "all"
    #[serde(default)]
    pub states: Vec<String>,
    #[serde(default)]
    pub marker: String,
    #[serde(default)]
    pub timeout_sec: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WaitMatchItem {
    pub id: String,
    pub name: String,
    pub state: String,
    pub matched: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ctx_pct: Option<u8>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_line: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WaitResponse {
    pub matched: bool,
    pub timed_out: bool,
    pub elapsed_ms: i64,
    pub sessions: Vec<WaitMatchItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FleetSessionSpec {
    #[serde(flatten)]
    pub launch: LaunchSpec,
    #[serde(default)]
    pub worktree: Option<WorktreeSpec>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FleetRequest {
    pub sessions: Vec<FleetSessionSpec>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub parent_session: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FleetItemResult {
    pub index: usize,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dir: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub worker: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FleetResponse {
    pub results: Vec<FleetItemResult>,
    pub elapsed_ms: i64,
}

/// Zero-regex approval prompt detector matching all standard CLI agent confirmation banners.
pub fn detect_waiting_approval(preview_lines: &[String], is_shell: bool, exited: bool) -> bool {
    if is_shell || exited || preview_lines.is_empty() {
        return false;
    }
    let start = preview_lines.len().saturating_sub(14);
    let mut lower = String::with_capacity(512);
    for l in &preview_lines[start..] {
        for ch in l.chars() {
            for lc in ch.to_lowercase() {
                lower.push(lc);
            }
        }
        lower.push('\n');
    }
    const NEEDLES: &[&str] = &[
        "(y/n)",
        "[y/n]",
        "[y/n/a]",
        "awaiting approval",
        "allow this action",
        "waiting for approval",
        "do you want to proceed",
        "do you trust the files",
        "trust this folder",
        "yes, i trust",
        "yes, allow",
        "allow once",
        "enter to select",
        "esc to cancel",
        "select an option",
        "choose an option",
        "proceed?",
        "continue?",
        "confirm?",
        "approve?",
        "login to openai?",
    ];
    NEEDLES.iter().any(|n| lower.contains(n))
}

/// Detects initial workspace/folder trust prompts (used by `auto_trust` on fresh sessions).
pub fn detect_trust_prompt(preview_lines: &[String]) -> bool {
    if preview_lines.is_empty() {
        return false;
    }
    let start = preview_lines.len().saturating_sub(14);
    let joined = preview_lines[start..].join("\n").to_ascii_lowercase();
    joined.contains("trust this folder")
        || joined.contains("do you trust the files")
        || joined.contains("yes, i trust")
        || joined.contains("quick safety check")
        || joined.contains("trust workspace")
}

/// Detects whether an AI coding agent's VT output indicates active thinking/tool execution.
pub fn detect_agent_working_vt(preview_lines: &[String]) -> bool {
    if preview_lines.is_empty() {
        return false;
    }
    let start = preview_lines.len().saturating_sub(10);
    for raw in &preview_lines[start..] {
        let low = raw.to_ascii_lowercase();
        if low.contains("esc to interrupt")
            || low.contains("ctrl+c to interrupt")
            || low.contains("ctrl-c to cancel")
            || low.contains("thinking...")
            || low.contains("thinking…")
            || low.contains("generating...")
            || low.contains("working...")
            || low.contains("running tool")
            || low.contains("executing ")
            || raw.contains('⠋')
            || raw.contains('⠙')
            || raw.contains('⠹')
            || raw.contains('⠸')
            || raw.contains('⠼')
            || raw.contains('⠴')
            || raw.contains('⠦')
            || raw.contains('⠧')
            || raw.contains('⠇')
            || raw.contains('⠏')
        {
            return true;
        }
    }
    false
}

/// Detects whether a freshly-spawned interactive agent has finished booting and shows an input prompt.
pub fn detect_agent_ready_vt(agent: &str, preview_lines: &[String]) -> bool {
    if preview_lines.is_empty() {
        return false;
    }
    let joined = preview_lines.join("\n");
    let low = joined.to_ascii_lowercase();
    let ag = agent.trim().to_ascii_lowercase();

    // Still showing startup splash/loading banner -> definitely booting
    if low.contains("initializing") || low.contains("starting up") || low.contains("connecting...") {
        return false;
    }
    if ag == "agy" || ag.contains("antigravity") {
        // Agy shows `Introducing ...` while loading plugins/MCPs, then `READY` or `❯` / `>` prompt.
        if joined.contains("Introducing") && !joined.contains("READY") {
            return false;
        }
        return joined.contains("READY")
            || preview_lines
                .iter()
                .rev()
                .take(6)
                .any(|l| {
                    let t = l.trim();
                    t.starts_with('❯') || t.starts_with("> ") || t == ">" || t.contains("Type a message")
                });
    }
    if ag == "claude" {
        return preview_lines.iter().rev().take(8).any(|l| {
            let t = l.trim();
            t.starts_with('❯')
                || t.starts_with("> ")
                || t == ">"
                || t.contains("Try \"")
                || t.contains("? for shortcuts")
                || t.contains("bypass permissions")
        });
    }
    if ag == "codex" || ag == "gemini" || ag == "opencode" || ag == "jcode" {
        return preview_lines.iter().rev().take(6).any(|l| {
            let t = l.trim();
            t.starts_with('❯')
                || t.starts_with('>')
                || t.starts_with("›")
                || t.contains("Type your message")
                || t.contains("READY")
        });
    }
    // Generic agent fallback: non-empty output that is not a spinner.
    !detect_agent_working_vt(preview_lines)
}

/// Extracts `ctx_pct` (0..=100) from terminal status lines with zero regex overhead.
pub fn extract_ctx_pct(lines: &[String]) -> Option<u8> {
    for l in lines.iter().rev().take(6) {
        let bytes = l.as_bytes();
        for (idx, &b) in bytes.iter().enumerate() {
            if b == b'%' && idx > 0 {
                let mut start = idx;
                while start > 0 && bytes[start - 1].is_ascii_digit() {
                    start -= 1;
                }
                if start < idx {
                    if let Ok(pct) = std::str::from_utf8(&bytes[start..idx])
                        .unwrap_or("")
                        .parse::<u16>()
                    {
                        if pct <= 100 {
                            let window_lo = start.saturating_sub(24);
                            let window_hi = (idx + 24).min(bytes.len());
                            let win = String::from_utf8_lossy(&bytes[window_lo..window_hi])
                                .to_ascii_lowercase();
                            if win.contains("ctx") || win.contains("context") || win.contains('(') {
                                return Some(pct as u8);
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

/// Resolves a session selector (exact 32-hex ID, unique ID prefix, exact name, or fuzzy match).
pub fn resolve_session_selector<'a>(
    sessions: &'a [SessionInfo],
    selector: &str,
) -> Result<&'a SessionInfo> {
    let sel = selector.trim();
    if sel.is_empty() {
        return Err(anyhow!("empty session selector"));
    }
    if let Some(exact) = sessions.iter().find(|s| s.id == sel) {
        return Ok(exact);
    }
    let low = sel.to_ascii_lowercase();
    let prefix: Vec<&SessionInfo> = sessions
        .iter()
        .filter(|s| s.id.to_ascii_lowercase().starts_with(&low))
        .collect();
    if prefix.len() == 1 {
        return Ok(prefix[0]);
    }
    let exact_name: Vec<&SessionInfo> = sessions
        .iter()
        .filter(|s| s.launch.name.trim().eq_ignore_ascii_case(sel))
        .collect();
    if exact_name.len() == 1 {
        return Ok(exact_name[0]);
    }
    let fuzzy: Vec<&SessionInfo> = sessions
        .iter()
        .filter(|s| {
            format!("{} {} {}", s.launch.name, s.launch.agent, s.launch.dir)
                .to_ascii_lowercase()
                .contains(&low)
        })
        .collect();
    if fuzzy.len() == 1 {
        return Ok(fuzzy[0]);
    }
    Err(anyhow!("session {sel:?} not found or ambiguous"))
}

fn repo_worktree_lock(repo: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut g = map.lock().unwrap();
    g.entry(repo.to_path_buf())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

fn expand_home(home: &Path, raw: &str) -> PathBuf {
    let t = raw.trim();
    if t == "~" {
        home.to_path_buf()
    } else if let Some(rest) = t.strip_prefix("~/") {
        home.join(rest)
    } else if Path::new(t).is_absolute() {
        PathBuf::from(t)
    } else {
        home.join(t)
    }
}

/// Atomically creates (or idempotently reuses) a git worktree for a session.
pub async fn prepare_worktree(home: &Path, spec: &WorktreeSpec, fallback_dir: &str) -> Result<String> {
    let repo = expand_home(home, &spec.repo);
    let branch = spec.branch.trim();
    if spec.repo.trim().is_empty() || branch.is_empty() {
        return Err(anyhow!("worktree requires non-empty repo and branch"));
    }
    if branch.starts_with('-') || branch.chars().any(|c| c.is_whitespace() || c == '\0') {
        return Err(anyhow!("invalid worktree branch name"));
    }
    let target = if !spec.path.trim().is_empty() {
        expand_home(home, &spec.path)
    } else if !fallback_dir.trim().is_empty() && fallback_dir.trim() != "~" {
        expand_home(home, fallback_dir)
    } else {
        let safe_branch: String = branch
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        repo.with_file_name(format!(
            "{}-wt-{}",
            repo.file_name().and_then(|s| s.to_str()).unwrap_or("repo"),
            safe_branch
        ))
    };

    let lock = repo_worktree_lock(&repo);
    let repo_c = repo.clone();
    let target_c = target.clone();
    let branch_c = branch.to_string();
    let base_c = spec.base.trim().to_string();

    tokio::task::spawn_blocking(move || -> Result<String> {
        let _guard = lock.lock().unwrap();
        if target_c.join(".git").exists() {
            return Ok(target_c.to_string_lossy().into_owned());
        }
        if let Some(parent) = target_c.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut cmd = std::process::Command::new("git");
        cmd.arg("-C").arg(&repo_c).arg("worktree").arg("add");
        let exists = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo_c)
            .args(["rev-parse", "--verify", &format!("refs/heads/{branch_c}")])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if exists {
            cmd.arg(&target_c).arg(&branch_c);
        } else {
            cmd.arg("-b").arg(&branch_c).arg(&target_c);
            if !base_c.is_empty() {
                cmd.arg(&base_c);
            }
        }
        let out = cmd.output()?;
        if !out.status.success() {
            return Err(anyhow!(
                "git worktree add failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(target_c.to_string_lossy().into_owned())
    })
    .await?
}

/// Safely removes a git worktree (refusing dirty worktrees unless `force` is true).
pub async fn remove_worktree(
    home: &Path,
    repo_raw: &str,
    wt_path_raw: &str,
    force: bool,
) -> Result<serde_json::Value> {
    let wt_path = expand_home(home, wt_path_raw);
    if !wt_path.exists() {
        return Ok(serde_json::json!({
            "removed": false,
            "path": wt_path.to_string_lossy(),
            "note": "worktree path already absent",
        }));
    }
    let repo = if !repo_raw.trim().is_empty() {
        expand_home(home, repo_raw)
    } else {
        // Discover common git dir from the worktree itself
        let common = std::process::Command::new("git")
            .arg("-C")
            .arg(&wt_path)
            .args(["rev-parse", "--git-common-dir"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        if common.is_empty() {
            return Err(anyhow!("could not determine parent git repository for {}", wt_path.display()));
        }
        let p = PathBuf::from(&common);
        let abs_common = if p.is_absolute() { p } else { wt_path.join(p) };
        abs_common.parent().unwrap_or(&wt_path).to_path_buf()
    };

    let lock = repo_worktree_lock(&repo);
    let repo_c = repo.clone();
    let wt_c = wt_path.clone();
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value> {
        let _guard = lock.lock().unwrap();
        let mut cmd = std::process::Command::new("git");
        cmd.arg("-C").arg(&repo_c).arg("worktree").arg("remove");
        if force {
            cmd.arg("--force");
        }
        cmd.arg(&wt_c);
        let out = cmd.output()?;
        if !out.status.success() {
            return Err(anyhow!(
                "git worktree remove failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(serde_json::json!({
            "removed": true,
            "repo": repo_c.to_string_lossy(),
            "path": wt_c.to_string_lossy(),
            "forced": force,
        }))
    })
    .await?
}

/// Fast non-blocking git status / branch / diff-stat snapshot for a session directory.
pub async fn collect_git_summary(dir: PathBuf) -> Option<serde_json::Value> {
    tokio::task::spawn_blocking(move || {
        if !dir.is_dir() {
            return None;
        }
        let branch_out = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .output()
            .ok()?;
        if !branch_out.status.success() {
            return None;
        }
        let branch = String::from_utf8_lossy(&branch_out.stdout).trim().to_string();
        let status_out = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["status", "--porcelain"])
            .output()
            .ok();
        let changed_files: Vec<String> = status_out
            .as_ref()
            .filter(|o| o.status.success())
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .take(40)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let diff_stat = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["diff", "--stat"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        Some(serde_json::json!({
            "branch": branch,
            "dirty": !changed_files.is_empty(),
            "changed_count": changed_files.len(),
            "status": changed_files,
            "diff_stat": diff_stat,
        }))
    })
    .await
    .ok()
    .flatten()
}

/// Executes Dual-Plane `POST /api/sessions/{id}/ask` using the 3-signal ground-truth state machine.
pub async fn ask_session(sess: &Arc<PtySession>, req: &AskRequest) -> Result<AskResponse> {
    let started = Instant::now();
    let max_hops = if req.max_hops <= 0 {
        DEFAULT_MAX_HOPS
    } else {
        req.max_hops.min(HARD_MAX_HOPS)
    };
    if req.hop >= max_hops {
        return Err(anyhow!("ask hop limit reached ({}/{max_hops})", req.hop));
    }
    if req.prompt.trim().is_empty() {
        return Err(anyhow!("prompt is required"));
    }

    let before_out = sess.output_text(200);
    let gt_before = sess.ground_truth(false);
    let before_tr_lines = gt_before.transcript_lines;
    let before_tr_reply = gt_before.last_reply.clone();
    let wait = req.wait.unwrap_or(true);
    let info_before = sess.snapshot_info(false);
    if info_before.exited {
        return Err(anyhow!("session has exited"));
    }

    if !wait {
        // Sub-20µs non-blocking fire-and-forget enqueue!
        sess.write_prompt_async(&req.prompt, &req.idempotency_key)?;
        return Ok(AskResponse {
            id: info_before.id,
            name: info_before.launch.name,
            agent: info_before.launch.agent,
            dir: info_before.launch.dir,
            status: "sent".into(),
            state: "working".into(),
            source: "vt".into(),
            reply: String::new(),
            waiting: false,
            exited: false,
            busy: true,
            ctx_pct: gt_before.ctx_pct,
            hop: req.hop + 1,
            elapsed_ms: started.elapsed().as_millis() as i64,
            tail: Vec::new(),
        });
    }

    // Deliver prompt safely (paste + Enter for TUIs, fast_cmd for shells).
    if info_before.shell {
        sess.write_input("fast_cmd", &req.prompt, &req.idempotency_key)?;
    } else {
        sess.write_input("paste", &req.prompt, &req.idempotency_key)?;
        tokio::time::sleep(Duration::from_millis(35)).await;
        sess.write_bytes(b"\r")?;
    }

    let timeout = Duration::from_secs(if req.timeout_sec == 0 {
        120
    } else {
        req.timeout_sec.min(600)
    });
    let idle = Duration::from_millis(if req.idle_ms == 0 {
        1200
    } else {
        req.idle_ms.clamp(50, 15_000)
    });
    let deadline = Instant::now() + timeout;
    let mut last_change = Instant::now();
    let mut saw_activity = false;
    let mut settled_since: Option<Instant> = None;

    // Small initial grace period so the child process / agent starts reacting before we check ready.
    let min_settle_grace = Duration::from_millis(if info_before.shell { 60 } else { 400 });

    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let gt = sess.ground_truth(false);
        let cur_out = sess.output_text(200);
        if cur_out != before_out || gt.transcript_lines > before_tr_lines || gt.busy {
            saw_activity = true;
        }
        if !req.done_marker.is_empty()
            && (cur_out.contains(&req.done_marker)
                || (!gt.last_reply.is_empty()
                    && gt.last_reply != before_tr_reply
                    && gt.last_reply.contains(&req.done_marker)))
        {
            break;
        }
        if gt.exited || gt.waiting {
            break;
        }

        // Ground-truth completion logic:
        // NEVER exit while kernel child process or transcript says `working`!
        let transcript_done_new_reply = gt.transcript_lines > before_tr_lines
            && !gt.transcript_in_progress
            && !gt.last_reply.is_empty()
            && gt.last_reply != before_tr_reply
            && !gt.has_active_child;

        if transcript_done_new_reply {
            break;
        }

        if gt.state == "working" || gt.state == "booting" || gt.has_active_child || gt.transcript_in_progress {
            settled_since = None;
        } else if saw_activity && started.elapsed() >= min_settle_grace {
            let s = settled_since.get_or_insert(now);
            let required_quiet = if info_before.shell {
                idle.min(Duration::from_millis(250))
            } else {
                idle
            };
            if now.duration_since(*s) >= required_quiet && last_change.elapsed() >= required_quiet {
                break;
            }
        }

        let poll_step = Duration::from_millis(120).min(deadline.saturating_duration_since(now));
        tokio::select! {
            _ = sess.changed_notified() => {
                last_change = Instant::now();
                saw_activity = true;
                settled_since = None;
            }
            _ = tokio::time::sleep(poll_step) => {}
        }
    }

    let gt_after = sess.ground_truth(false);
    let info_after = sess.snapshot_info(true);
    let after_out = sess.output_text(200);

    // Prefer structured transcript reply when the transcript recorded a fresh answer;
    // fall back to clean VT delta otherwise.
    let (source, reply) = if !gt_after.last_reply.is_empty()
        && (gt_after.last_reply != before_tr_reply || gt_after.transcript_lines > before_tr_lines)
    {
        ("transcript", gt_after.last_reply.clone())
    } else {
        ("vt", compute_vt_delta(&before_out, &after_out))
    };

    let status = if gt_after.exited {
        "exited"
    } else if gt_after.waiting {
        "waiting_approval"
    } else if !req.done_marker.is_empty()
        && (after_out.contains(&req.done_marker) || reply.contains(&req.done_marker))
    {
        "ok"
    } else if Instant::now() >= deadline {
        "timeout"
    } else {
        "ok"
    };
    let tail: Vec<String> = after_out
        .lines()
        .rev()
        .take(16)
        .map(|l| clean(l).into_owned())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();

    Ok(AskResponse {
        id: info_after.id,
        name: info_after.launch.name,
        agent: info_after.launch.agent,
        dir: info_after.launch.dir,
        status: status.into(),
        state: gt_after.state,
        source: source.into(),
        reply,
        waiting: gt_after.waiting,
        exited: gt_after.exited,
        busy: gt_after.busy,
        ctx_pct: gt_after.ctx_pct,
        hop: req.hop + 1,
        elapsed_ms: started.elapsed().as_millis() as i64,
        tail,
    })
}

fn compute_vt_delta(before: &str, after: &str) -> String {
    let b_lines: Vec<&str> = before.lines().collect();
    let a_lines: Vec<&str> = after.lines().collect();
    let mut common = 0usize;
    while common < b_lines.len() && common < a_lines.len() && b_lines[common] == a_lines[common] {
        common += 1;
    }
    a_lines[common..]
        .iter()
        .map(|l| clean(l).into_owned())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// Event-driven 3-signal barrier `POST /api/sessions/wait` (respects `booting`/`working`/`waiting`/`ready`/`exited`).
pub async fn wait_sessions(hub: &Arc<PtyHub>, req: &WaitRequest) -> WaitResponse {
    let started = Instant::now();
    let timeout = Duration::from_secs(if req.timeout_sec == 0 {
        120
    } else {
        req.timeout_sec.min(600)
    });
    let deadline = Instant::now() + timeout;
    let mode_all = req.mode.eq_ignore_ascii_case("all");
    let target_states: Vec<String> = if req.states.is_empty() {
        vec!["ready".into(), "waiting".into(), "exited".into()]
    } else {
        req.states.iter().map(|s| s.to_ascii_lowercase()).collect()
    };

    let all_infos = hub.list(false);
    let watch_ids: Vec<String> = if req.sessions.is_empty()
        || req.sessions.iter().any(|s| s.trim() == "*")
    {
        all_infos.iter().map(|s| s.id.clone()).collect()
    } else {
        req.sessions
            .iter()
            .filter_map(|sel| resolve_session_selector(&all_infos, sel).ok().map(|i| i.id.clone()))
            .collect()
    };

    loop {
        let mut items = Vec::with_capacity(watch_ids.len());
        let mut matched_cnt = 0usize;
        for id in &watch_ids {
            let Some(sess) = hub.get(id) else {
                continue;
            };
            let gt = sess.ground_truth(false);
            let info = sess.snapshot_info(true);
            let hit = if !req.marker.is_empty() {
                sess.output_text(120).contains(&req.marker)
                    || gt.last_reply.contains(&req.marker)
            } else {
                target_states.iter().any(|st| st == &gt.state)
            };
            if hit {
                matched_cnt += 1;
            }
            items.push(WaitMatchItem {
                id: info.id,
                name: info.launch.name,
                state: gt.state,
                matched: hit,
                ctx_pct: gt.ctx_pct,
                last_line: info.preview.last().cloned().unwrap_or_default(),
            });
        }

        let satisfied = if items.is_empty() {
            false
        } else if mode_all {
            matched_cnt == items.len()
        } else {
            matched_cnt > 0
        };
        if satisfied || Instant::now() >= deadline {
            return WaitResponse {
                matched: satisfied,
                timed_out: !satisfied,
                elapsed_ms: started.elapsed().as_millis() as i64,
                sessions: items,
            };
        }

        let rem = deadline.saturating_duration_since(Instant::now());
        tokio::select! {
            _ = hub.events_notify.notified() => {}
            _ = tokio::time::sleep(rem.min(Duration::from_millis(100))) => {}
        }
    }
}

/// Executes `POST /api/sessions/ask-batch` in parallel across sessions.
/// Honors both fire-and-forget (`wait: false`) AND concurrent blocking (`wait: true`).
pub async fn ask_batch(hub: &Arc<PtyHub>, req: &AskBatchRequest) -> AskBatchResponse {
    let started = Instant::now();
    let infos = hub.list(false);
    let mut handles = Vec::with_capacity(req.prompts.len().min(MAX_ASK_BATCH_ITEMS));

    for (idx, item) in req.prompts.iter().take(MAX_ASK_BATCH_ITEMS).enumerate() {
        let item = item.clone();
        let wait_item = item.wait.unwrap_or(req.wait);
        let timeout_sec = if item.timeout_sec > 0 {
            item.timeout_sec
        } else {
            req.timeout_sec
        };
        let idle_ms = if item.idle_ms > 0 {
            item.idle_ms
        } else {
            req.idle_ms
        };
        let done_marker = if !item.done_marker.is_empty() {
            item.done_marker.clone()
        } else {
            req.done_marker.clone()
        };
        let resolved = match resolve_session_selector(&infos, &item.session) {
            Ok(i) => Ok(i.id.clone()),
            Err(e) => Err(e.to_string()),
        };
        let hub_c = hub.clone();
        let hop = req.hop;
        let max_hops = req.max_hops;
        handles.push(tokio::spawn(async move {
            let sid = match resolved {
                Ok(id) => id,
                Err(err) => {
                    return (
                        idx,
                        AskBatchItemResult {
                            session: item.session,
                            session_id: String::new(),
                            ok: false,
                            status: "error".into(),
                            state: String::new(),
                            source: String::new(),
                            reply: String::new(),
                            waiting: false,
                            exited: false,
                            error: err,
                        },
                    );
                }
            };
            let Some(sess) = hub_c.get(&sid) else {
                return (
                    idx,
                    AskBatchItemResult {
                        session: item.session,
                        session_id: sid,
                        ok: false,
                        status: "error".into(),
                        state: String::new(),
                        source: String::new(),
                        reply: String::new(),
                        waiting: false,
                        exited: false,
                        error: "session vanished".into(),
                    },
                );
            };
            if !wait_item {
                let res = match sess.write_prompt_async(&item.prompt, &item.idempotency_key) {
                    Ok(()) => AskBatchItemResult {
                        session: item.session,
                        session_id: sid,
                        ok: true,
                        status: "sent".into(),
                        state: "working".into(),
                        source: "vt".into(),
                        reply: String::new(),
                        waiting: false,
                        exited: false,
                        error: String::new(),
                    },
                    Err(e) => AskBatchItemResult {
                        session: item.session,
                        session_id: sid,
                        ok: false,
                        status: "error".into(),
                        state: String::new(),
                        source: String::new(),
                        reply: String::new(),
                        waiting: false,
                        exited: false,
                        error: e.to_string(),
                    },
                };
                return (idx, res);
            }
            let areq = AskRequest {
                prompt: item.prompt,
                wait: Some(true),
                timeout_sec,
                idle_ms,
                done_marker,
                idempotency_key: item.idempotency_key,
                max_hops,
                hop,
            };
            let res = match ask_session(&sess, &areq).await {
                Ok(ar) => AskBatchItemResult {
                    session: item.session,
                    session_id: sid,
                    ok: true,
                    status: ar.status,
                    state: ar.state,
                    source: ar.source,
                    reply: ar.reply,
                    waiting: ar.waiting,
                    exited: ar.exited,
                    error: String::new(),
                },
                Err(e) => AskBatchItemResult {
                    session: item.session,
                    session_id: sid,
                    ok: false,
                    status: "error".into(),
                    state: String::new(),
                    source: String::new(),
                    reply: String::new(),
                    waiting: false,
                    exited: false,
                    error: e.to_string(),
                },
            };
            (idx, res)
        }));
    }

    let mut indexed = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(pair) = h.await {
            indexed.push(pair);
        }
    }
    indexed.sort_by_key(|(idx, _)| *idx);
    let results = indexed.into_iter().map(|(_, r)| r).collect();
    AskBatchResponse {
        results,
        elapsed_ms: started.elapsed().as_millis() as i64,
    }
}

/// Spawns up to 32 parallel agent sessions in ONE round-trip (`POST /api/sessions/fleet`).
pub async fn spawn_fleet(hub: &Arc<PtyHub>, req: &FleetRequest, owner: String) -> FleetResponse {
    let started = Instant::now();
    let count = req.sessions.len().min(MAX_FLEET_BATCH);
    let mut handles = Vec::with_capacity(count);
    for (idx, item) in req.sessions.iter().take(count).enumerate() {
        let hub_c = hub.clone();
        let spec_c = item.clone();
        let owner_c = owner.clone();
        handles.push(tokio::spawn(async move {
            let mut launch = spec_c.launch;
            if let Some(wt) = &spec_c.worktree {
                match prepare_worktree(&hub_c.home, wt, &launch.dir).await {
                    Ok(wt_dir) => {
                        launch.dir = wt_dir.clone();
                        launch.worktree_repo = expand_home(&hub_c.home, &wt.repo)
                            .to_string_lossy()
                            .into_owned();
                        launch.worktree_branch = wt.branch.clone();
                        launch.worktree_path = wt_dir;
                    }
                    Err(e) => {
                        return FleetItemResult {
                            index: idx,
                            ok: false,
                            session_id: String::new(),
                            name: launch.name,
                            dir: launch.dir,
                            worker: String::new(),
                            error: e.to_string(),
                        };
                    }
                }
            }
            match hub_c.spawn_session(launch.clone(), owner_c) {
                Ok(sess) => {
                    let info = sess.snapshot_info(false);
                    FleetItemResult {
                        index: idx,
                        ok: true,
                        session_id: info.id,
                        name: info.launch.name,
                        dir: info.launch.dir,
                        worker: info.worker,
                        error: String::new(),
                    }
                }
                Err(e) => FleetItemResult {
                    index: idx,
                    ok: false,
                    session_id: String::new(),
                    name: launch.name,
                    dir: launch.dir,
                    worker: String::new(),
                    error: e.to_string(),
                },
            }
        }));
    }
    let mut results = Vec::with_capacity(count);
    for h in handles {
        if let Ok(r) = h.await {
            results.push(r);
        }
    }
    results.sort_by_key(|r| r.index);
    FleetResponse {
        results,
        elapsed_ms: started.elapsed().as_millis() as i64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_detection_and_ctx_pct_extraction() {
        assert!(detect_waiting_approval(
            &["Run command?".into(), "Allow once [y/n]".into()],
            false,
            false
        ));
        assert!(!detect_waiting_approval(
            &["Allow once [y/n]".into()],
            true,
            false
        ));
        assert!(detect_trust_prompt(&["Do you trust the files in this folder?".into()]));
        assert!(detect_agent_working_vt(&["⠋ Thinking... (esc to interrupt)".into()]));
        assert!(!detect_agent_ready_vt("agy", &["Introducing Antigravity CLI".into()]));
        assert!(detect_agent_ready_vt("agy", &["READY | Gemini Neon".into(), "❯ ".into()]));
        assert_eq!(
            extract_ctx_pct(&["READY | Gemini Neon | ctx 42%".into()]),
            Some(42)
        );
        assert_eq!(
            extract_ctx_pct(&["model (78% context)".into()]),
            Some(78)
        );
    }

    #[tokio::test]
    async fn fleet_spawn_ask_batch_and_event_driven_wait_work_end_to_end() {
        let hub = PtyHub::new(std::env::temp_dir());
        let fleet = spawn_fleet(
            &hub,
            &FleetRequest {
                sessions: vec![
                    FleetSessionSpec {
                        launch: LaunchSpec {
                            agent: "shell".into(),
                            name: "alpha".into(),
                            ..Default::default()
                        },
                        worktree: None,
                    },
                    FleetSessionSpec {
                        launch: LaunchSpec {
                            agent: "shell".into(),
                            name: "beta".into(),
                            ..Default::default()
                        },
                        worktree: None,
                    },
                ],
                ..Default::default()
            },
            String::new(),
        )
        .await;
        assert_eq!(fleet.results.len(), 2);
        assert!(fleet.results.iter().all(|r| r.ok));

        // Concurrent blocking ask-batch (wait: true)
        let batch = ask_batch(
            &hub,
            &AskBatchRequest {
                prompts: vec![
                    AskBatchItem {
                        session: "alpha".into(),
                        prompt: "echo FLEET_ALPHA_DONE".into(),
                        done_marker: "FLEET_ALPHA_DONE".into(),
                        ..Default::default()
                    },
                    AskBatchItem {
                        session: "beta".into(),
                        prompt: "echo FLEET_BETA_DONE".into(),
                        done_marker: "FLEET_BETA_DONE".into(),
                        ..Default::default()
                    },
                ],
                wait: true,
                timeout_sec: 10,
                ..Default::default()
            },
        )
        .await;
        assert_eq!(batch.results.len(), 2);
        assert!(batch.results.iter().all(|r| r.ok && r.status == "ok"));
        assert!(batch.results[0].reply.contains("FLEET_ALPHA_DONE"));
        assert!(batch.results[1].reply.contains("FLEET_BETA_DONE"));

        // Verify 3-signal ground truth marks a silent `sleep 1` shell command as `working`, NOT `ready`!
        let alpha_id = &fleet.results[0].session_id;
        let alpha = hub.get(alpha_id).unwrap();
        alpha.write_input("fast_cmd", "sleep 1; echo AFTER_SLEEP_OK", "").unwrap();
        tokio::time::sleep(Duration::from_millis(180)).await;
        let gt_mid = alpha.ground_truth(true);
        assert_eq!(gt_mid.state, "working", "silent sleep must report state=working, got {gt_mid:?}");

        let w = wait_sessions(
            &hub,
            &WaitRequest {
                sessions: vec![alpha_id.clone()],
                mode: "all".into(),
                states: vec!["ready".into()],
                marker: "AFTER_SLEEP_OK".into(),
                timeout_sec: 10,
            },
        )
        .await;
        assert!(w.matched && !w.timed_out);

        for r in &fleet.results {
            hub.close(&r.session_id);
        }
    }
}
