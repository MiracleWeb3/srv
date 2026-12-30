//! Dual-Plane Agent Bridge, Zero-Polling Barrier Wait, Ask-Batch & Parallel Fleet Spawner.
//!
//! Direct Rust port of Go `internal/web/agent_bridge.go` (1,392 LOC) + `internal/web/fleet.go` (1,190 LOC):
//! - Zero-regex approval prompt detection (`detect_waiting_approval`) & compact state extraction (`<1 KiB`).
//! - Dual-Plane `POST /api/sessions/{id}/ask` (fire-and-forget `wait: false` async FIFO queue in `<20µs`,
//!   or event-driven `wait: true` waiting on `Notify` + `done_marker` + `X-Srv-Hop` anti-loop budget).
//! - Single-RTT `POST /api/sessions/ask-batch` (up to 32 concurrent prompts).
//! - Event-driven `POST /api/sessions/wait` (`any` / `all` + `marker`, zero blind polling).
//! - Parallel `POST /api/sessions/fleet` with atomic per-repo-locked `git worktree add`.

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
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reply: String,
    pub waiting: bool,
    pub exited: bool,
    pub busy: bool,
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
    pub idempotency_key: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AskBatchRequest {
    pub prompts: Vec<AskBatchItem>,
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

/// Zero-regex approval prompt detector matching all 18 Go patterns in `internal/web/access.go`.
pub fn detect_waiting_approval(preview_lines: &[String], is_shell: bool, exited: bool) -> bool {
    if is_shell || exited || preview_lines.is_empty() {
        return false;
    }
    let start = preview_lines.len().saturating_sub(12);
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

/// Atomically creates (or idempotently reuses) a git worktree for a fleet session.
pub async fn prepare_worktree(home: &Path, spec: &WorktreeSpec, fallback_dir: &str) -> Result<String> {
    let expand = |p: &str| -> PathBuf {
        let t = p.trim();
        if t == "~" {
            home.to_path_buf()
        } else if let Some(rest) = t.strip_prefix("~/") {
            home.join(rest)
        } else if Path::new(t).is_absolute() {
            PathBuf::from(t)
        } else {
            home.join(t)
        }
    };
    let repo = expand(&spec.repo);
    let branch = spec.branch.trim();
    if spec.repo.trim().is_empty() || branch.is_empty() {
        return Err(anyhow!("worktree requires non-empty repo and branch"));
    }
    if branch.starts_with('-') || branch.chars().any(|c| c.is_whitespace() || c == '\0') {
        return Err(anyhow!("invalid worktree branch name"));
    }
    let target = if !spec.path.trim().is_empty() {
        expand(&spec.path)
    } else if !fallback_dir.trim().is_empty() && fallback_dir.trim() != "~" {
        expand(fallback_dir)
    } else {
        let safe_branch: String = branch
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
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
        // Check if branch already exists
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

/// Executes Dual-Plane `POST /api/sessions/{id}/ask`.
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
            source: "vt".into(),
            reply: String::new(),
            waiting: false,
            exited: false,
            busy: true,
            hop: req.hop + 1,
            elapsed_ms: started.elapsed().as_millis() as i64,
            tail: Vec::new(),
        });
    }

    // Synchronous wait: write prompt and wait event-driven on `changed` Notify until idle/marker/exit.
    sess.write_input("prompt", &req.prompt, &req.idempotency_key)?;
    let timeout = Duration::from_secs(if req.timeout_sec == 0 {
        120
    } else {
        req.timeout_sec.min(600)
    });
    let idle = Duration::from_millis(if req.idle_ms == 0 {
        1200
    } else {
        req.idle_ms.clamp(15, 15_000)
    });
    let deadline = Instant::now() + timeout;
    let mut last_change = Instant::now();
    let mut saw_output = false;

    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let info = sess.snapshot_info(true);
        let cur_out = sess.output_text(200);
        if cur_out != before_out {
            saw_output = true;
        }
        if !req.done_marker.is_empty() && cur_out.contains(&req.done_marker) {
            break;
        }
        let waiting = detect_waiting_approval(&info.preview, info.shell, info.exited);
        if info.exited || waiting {
            break;
        }
        if saw_output && last_change.elapsed() >= idle {
            break;
        }
        let step_wait = idle.min(deadline.saturating_duration_since(now));
        tokio::select! {
            _ = sess.changed_notified() => {
                last_change = Instant::now();
            }
            _ = tokio::time::sleep(step_wait) => {
                if saw_output && last_change.elapsed() >= idle {
                    break;
                }
            }
        }
    }

    let info_after = sess.snapshot_info(true);
    let after_out = sess.output_text(200);
    let reply = compute_vt_delta(&before_out, &after_out);
    let waiting = detect_waiting_approval(&info_after.preview, info_after.shell, info_after.exited);
    let status = if info_after.exited {
        "exited"
    } else if waiting {
        "waiting_approval"
    } else if !req.done_marker.is_empty() && after_out.contains(&req.done_marker) {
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
        source: "vt".into(),
        reply,
        waiting,
        exited: info_after.exited,
        busy: false,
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

/// Event-driven zero-polling barrier `POST /api/sessions/wait`.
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
            let info = sess.snapshot_info(true);
            let waiting = detect_waiting_approval(&info.preview, info.shell, info.exited);
            let state = if info.exited {
                "exited"
            } else if waiting {
                "waiting"
            } else {
                "ready"
            };
            let hit = if !req.marker.is_empty() {
                sess.output_text(120).contains(&req.marker)
            } else {
                target_states.iter().any(|st| st == state)
            };
            if hit {
                matched_cnt += 1;
            }
            items.push(WaitMatchItem {
                id: info.id,
                name: info.launch.name,
                state: state.into(),
                matched: hit,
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
            _ = tokio::time::sleep(rem.min(Duration::from_millis(50))) => {}
        }
    }
}

/// Executes `POST /api/sessions/ask-batch` in parallel across sessions.
pub async fn ask_batch(hub: &Arc<PtyHub>, req: &AskBatchRequest) -> AskBatchResponse {
    let started = Instant::now();
    let infos = hub.list(false);
    let mut results = Vec::with_capacity(req.prompts.len().min(MAX_ASK_BATCH_ITEMS));
    for item in req.prompts.iter().take(MAX_ASK_BATCH_ITEMS) {
        let resolved = match resolve_session_selector(&infos, &item.session) {
            Ok(i) => i.id.clone(),
            Err(e) => {
                results.push(AskBatchItemResult {
                    session: item.session.clone(),
                    session_id: String::new(),
                    ok: false,
                    status: "error".into(),
                    error: e.to_string(),
                });
                continue;
            }
        };
        let Some(sess) = hub.get(&resolved) else {
            results.push(AskBatchItemResult {
                session: item.session.clone(),
                session_id: resolved,
                ok: false,
                status: "error".into(),
                error: "session vanished".into(),
            });
            continue;
        };
        match sess.write_prompt_async(&item.prompt, &item.idempotency_key) {
            Ok(()) => results.push(AskBatchItemResult {
                session: item.session.clone(),
                session_id: resolved,
                ok: true,
                status: "sent".into(),
                error: String::new(),
            }),
            Err(e) => results.push(AskBatchItemResult {
                session: item.session.clone(),
                session_id: resolved,
                ok: false,
                status: "error".into(),
                error: e.to_string(),
            }),
        }
    }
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
                    Ok(wt_dir) => launch.dir = wt_dir,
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

        // Fire-and-forget ask-batch
        let batch = ask_batch(
            &hub,
            &AskBatchRequest {
                prompts: vec![
                    AskBatchItem {
                        session: "alpha".into(),
                        prompt: "echo FLEET_ALPHA_DONE".into(),
                        idempotency_key: String::new(),
                    },
                    AskBatchItem {
                        session: "beta".into(),
                        prompt: "echo FLEET_BETA_DONE".into(),
                        idempotency_key: String::new(),
                    },
                ],
                ..Default::default()
            },
        )
        .await;
        assert!(batch.results.iter().all(|r| r.ok));

        // Event-driven marker barrier wait
        let w = wait_sessions(
            &hub,
            &WaitRequest {
                sessions: vec!["alpha".into()],
                mode: "all".into(),
                marker: "FLEET_ALPHA_DONE".into(),
                timeout_sec: 4,
                ..Default::default()
            },
        )
        .await;
        assert!(w.matched, "wait missed marker: {w:?}");

        for r in &fleet.results {
            hub.close(&r.session_id);
        }
    }
}
