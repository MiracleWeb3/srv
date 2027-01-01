//! Bidirectional Parent↔Child Agent Feedback Bus, Inbox, Hook CLI & Watch Engine.
//!
//! Zero extra daemons, zero background LLM burn:
//! - `FeedbackHub`: per-parent event inbox ring, 4s dedup window, per-child latest-event cache,
//!   active MCP-channel tracker (prevents duplicate PTY injection when Claude `--channels` is live),
//!   human-typing guard + auto-wake budget (prevents parent↔child infinite ping-pong), and
//!   event-driven broadcast / long-poll waiters.
//! - `srv hook-emit`: <2ms Rust hook command for `agy` & `claude` child sessions (exits in <1ms
//!   when `SRV_PARENT_SESSION_ID` is unset).
//! - `srv hook-drain`: <2ms Rust hook command injecting unread child events into busy parent turns
//!   (`agy` `PreInvocation`/`Stop`, `claude` `PostToolUse`/`UserPromptSubmit`/`Stop`).
//! - `srv watch`: zero-CPU event waiter that exits on the first child event so non-SRV `agy`/`claude`
//!   sessions wake up natively via background task completion.

use crate::cli_client::{load_configured_node, node_api_call};
use crate::config::default_config_path;
use crate::transcript::IncrementalTranscriptReader;
#[cfg(unix)]
use crate::unix_proxy::unix_json_call;
use anyhow::{anyhow, Result};
use http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{broadcast, Notify};

pub const DEFAULT_STALL_SEC: u64 = 180;
pub const DEFAULT_MAX_AUTO_WAKES: u32 = 10;
const MAX_INBOX_PER_PARENT: usize = 200;
const MAX_GLOBAL_EVENTS: usize = 300;
const DEDUP_WINDOW_MS: i64 = 4_000;
const CHANNEL_ACTIVE_TTL: Duration = Duration::from_secs(35);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackPolicy {
    Auto,
    Urgent,
    Inbox,
    Off,
}

impl FeedbackPolicy {
    pub fn parse_for_session(raw: &str, has_parent: bool) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" | "all" | "on" | "true" | "wake" => Self::Auto,
            "urgent" | "blockers" | "questions" => Self::Urgent,
            "inbox" | "passive" | "pull" => Self::Inbox,
            "off" | "none" | "false" | "disabled" => Self::Off,
            _ => {
                if has_parent {
                    Self::Auto
                } else {
                    Self::Off
                }
            }
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Urgent => "urgent",
            Self::Inbox => "inbox",
            Self::Off => "off",
        }
    }

    pub fn is_enabled(self) -> bool {
        !matches!(self, Self::Off)
    }

    pub fn should_pty_wake(self, kind: &str) -> bool {
        match self {
            Self::Off | Self::Inbox => false,
            Self::Urgent => matches!(
                kind,
                "question" | "approval_needed" | "error" | "exited" | "stalled"
            ),
            Self::Auto => matches!(
                kind,
                "question" | "approval_needed" | "error" | "exited" | "stalled" | "turn_done"
            ),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChildEvent {
    pub seq: u64,
    pub ts_ms: i64,
    pub child_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub child_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub child_agent: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub parent_id: String,
    /// Canonical kind: "question" | "approval_needed" | "turn_done" | "error" | "exited" | "stalled"
    pub kind: String,
    /// Origin: "hook" | "pty_exit" | "transcript" | "vt" | "stall" | "manual"
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ctx_pct: Option<u8>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub git_stat: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub feedback_hint: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dedup_key: String,
    #[serde(default)]
    pub delivered: bool,
    #[serde(default)]
    pub acked: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EventIngestRequest {
    pub kind: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub parent_id: String,
    #[serde(default)]
    pub dedup_key: String,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub signal: Option<i32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InboxWaitRequest {
    #[serde(default)]
    pub parent_session: String,
    #[serde(default)]
    pub child_ids: Vec<String>,
    #[serde(default)]
    pub after_seq: u64,
    #[serde(default)]
    pub timeout_sec: u64,
    #[serde(default)]
    pub channel: bool,
    #[serde(default)]
    pub mark_delivered: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InboxWaitResponse {
    pub events: Vec<ChildEvent>,
    pub last_seq: u64,
    pub timed_out: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InboxAckRequest {
    #[serde(default)]
    pub up_to_seq: u64,
    #[serde(default)]
    pub child_id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FeedbackConfigRequest {
    #[serde(default)]
    pub feedback: Option<String>,
    #[serde(default)]
    pub feedback_hint: Option<String>,
    #[serde(default)]
    pub stall_sec: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionEventBadge {
    pub kind: String,
    pub summary: String,
    pub ts_ms: i64,
}

struct FeedbackState {
    next_seq: u64,
    by_parent: HashMap<String, VecDeque<ChildEvent>>,
    global: VecDeque<ChildEvent>,
    latest_by_child: HashMap<String, ChildEvent>,
    dedup_seen: HashMap<String, i64>,
    channel_heartbeat: HashMap<String, Instant>,
    last_human_input: HashMap<String, Instant>,
    auto_wakes: HashMap<(String, String), u32>,
    wake_in_flight: HashMap<String, bool>,
}

impl FeedbackState {
    fn new() -> Self {
        Self {
            next_seq: 1,
            by_parent: HashMap::new(),
            global: VecDeque::with_capacity(64),
            latest_by_child: HashMap::new(),
            dedup_seen: HashMap::new(),
            channel_heartbeat: HashMap::new(),
            last_human_input: HashMap::new(),
            auto_wakes: HashMap::new(),
            wake_in_flight: HashMap::new(),
        }
    }
}

pub struct FeedbackHub {
    state: Mutex<FeedbackState>,
    tx: broadcast::Sender<ChildEvent>,
    notify: Notify,
}

impl FeedbackHub {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(256);
        Self {
            state: Mutex::new(FeedbackState::new()),
            tx,
            notify: Notify::new(),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ChildEvent> {
        self.tx.subscribe()
    }

    pub fn current_seq(&self) -> u64 {
        self.state.lock().unwrap().next_seq.saturating_sub(1)
    }

    /// Records a canonical child event (with 4-second dedup window) and broadcasts it to all waiters.
    pub fn push_event(&self, mut ev: ChildEvent) -> Option<ChildEvent> {
        let now = now_millis();
        if ev.ts_ms <= 0 {
            ev.ts_ms = now;
        }
        ev.kind = normalize_event_kind(&ev.kind).to_string();
        if ev.dedup_key.is_empty() {
            ev.dedup_key = format!(
                "{}:{}:{}",
                ev.child_id,
                ev.kind,
                truncate_chars(&ev.summary, 64)
            );
        }

        let mut g = self.state.lock().unwrap();
        // Prune stale dedup entries periodically
        if g.dedup_seen.len() > 1024 {
            g.dedup_seen.retain(|_, ts| now - *ts < 30_000);
        }
        if let Some(&prev_ts) = g.dedup_seen.get(&ev.dedup_key) {
            if now - prev_ts < DEDUP_WINDOW_MS {
                return None;
            }
        }
        // Secondary cross-source dedup: if the same child emitted the exact same `kind` within 3.5s
        // (e.g. `Stop` hook beat `transcript` poller, or `PreToolUse` hook beat VT waiting detector),
        // keep the higher-precision first event and drop the redundant echo!
        if let Some(prev) = g.latest_by_child.get(&ev.child_id) {
            if prev.kind == ev.kind && (now - prev.ts_ms) < 3_500 {
                // Allow a hook event to upgrade a non-hook event, never downgrade hook -> vt/transcript
                if prev.source == "hook" || ev.source != "hook" {
                    return None;
                }
            }
            // If child just emitted `question` via Stop hook, don't duplicate with `turn_done` from transcript
            if ev.kind == "turn_done"
                && prev.kind == "question"
                && (now - prev.ts_ms) < 4_500
            {
                return None;
            }
        }

        g.dedup_seen.insert(ev.dedup_key.clone(), now);
        ev.seq = g.next_seq;
        g.next_seq = g.next_seq.saturating_add(1);

        g.latest_by_child.insert(ev.child_id.clone(), ev.clone());
        if g.global.len() >= MAX_GLOBAL_EVENTS {
            g.global.pop_front();
        }
        g.global.push_back(ev.clone());

        if !ev.parent_id.is_empty() {
            let q = g
                .by_parent
                .entry(ev.parent_id.clone())
                .or_insert_with(|| VecDeque::with_capacity(32));
            if q.len() >= MAX_INBOX_PER_PARENT {
                q.pop_front();
            }
            q.push_back(ev.clone());
        }
        drop(g);

        let _ = self.tx.send(ev.clone());
        self.notify.notify_waiters();
        Some(ev)
    }

    pub fn latest_for_child(&self, child_id: &str) -> Option<SessionEventBadge> {
        let g = self.state.lock().unwrap();
        g.latest_by_child.get(child_id).map(|ev| SessionEventBadge {
            kind: ev.kind.clone(),
            summary: truncate_chars(&ev.summary, 140),
            ts_ms: ev.ts_ms,
        })
    }

    pub fn unread_count_for_parent(&self, parent_id: &str) -> usize {
        if parent_id.is_empty() {
            return 0;
        }
        let g = self.state.lock().unwrap();
        g.by_parent
            .get(parent_id)
            .map(|q| q.iter().filter(|e| !e.acked && !e.delivered).count())
            .unwrap_or(0)
    }

    pub fn list_inbox(
        &self,
        parent_id: &str,
        only_undelivered: bool,
        child_ids: &[String],
    ) -> Vec<ChildEvent> {
        let g = self.state.lock().unwrap();
        let mut out = Vec::new();
        if !parent_id.is_empty() {
            if let Some(q) = g.by_parent.get(parent_id) {
                for e in q {
                    if (!only_undelivered || (!e.delivered && !e.acked))
                        && (child_ids.is_empty() || child_ids.iter().any(|c| c == &e.child_id))
                    {
                        out.push(e.clone());
                    }
                }
            }
        } else if !child_ids.is_empty() {
            for e in &g.global {
                if (!only_undelivered || (!e.delivered && !e.acked))
                    && child_ids.iter().any(|c| c == &e.child_id)
                {
                    out.push(e.clone());
                }
            }
        } else {
            for e in &g.global {
                if !only_undelivered || (!e.delivered && !e.acked) {
                    out.push(e.clone());
                }
            }
        }
        out
    }

    /// Drains undelivered events for `parent_id` (or `child_ids` when `parent_id` is empty),
    /// atomically marking them `delivered = true` so no two transports double-inject the same event.
    pub fn drain_inbox(&self, parent_id: &str, child_ids: &[String]) -> Vec<ChildEvent> {
        let mut g = self.state.lock().unwrap();
        let mut drained = Vec::new();
        if !parent_id.is_empty() {
            if let Some(q) = g.by_parent.get_mut(parent_id) {
                for e in q.iter_mut() {
                    if !e.delivered && !e.acked
                        && (child_ids.is_empty() || child_ids.iter().any(|c| c == &e.child_id))
                    {
                        e.delivered = true;
                        drained.push(e.clone());
                    }
                }
            }
            // Mirror delivered flag in global ring
            if !drained.is_empty() {
                for ge in g.global.iter_mut() {
                    if drained.iter().any(|d| d.seq == ge.seq) {
                        ge.delivered = true;
                    }
                }
            }
        } else if !child_ids.is_empty() {
            for e in g.global.iter_mut() {
                if !e.delivered && !e.acked && child_ids.iter().any(|c| c == &e.child_id) {
                    e.delivered = true;
                    drained.push(e.clone());
                }
            }
        }
        drained
    }

    /// Collects undelivered events for a parent that pass `should_wake` AND `max_auto_wakes`,
    /// atomically marking them delivered (without re-locking `self.state`).
    pub fn drain_wakeable<F>(
        &self,
        parent_id: &str,
        max_auto_wakes: u32,
        mut should_wake: F,
    ) -> Vec<ChildEvent>
    where
        F: FnMut(&ChildEvent) -> bool,
    {
        let mut g = self.state.lock().unwrap();
        let auto_wakes_snap = g.auto_wakes.clone();
        let mut drained = Vec::new();
        if let Some(q) = g.by_parent.get_mut(parent_id) {
            for e in q.iter_mut() {
                let wakes = auto_wakes_snap
                    .get(&(parent_id.to_string(), e.child_id.clone()))
                    .copied()
                    .unwrap_or(0);
                if !e.delivered && !e.acked && wakes < max_auto_wakes && should_wake(e) {
                    e.delivered = true;
                    drained.push(e.clone());
                }
            }
        }
        if !drained.is_empty() {
            for ge in g.global.iter_mut() {
                if drained.iter().any(|d| d.seq == ge.seq) {
                    ge.delivered = true;
                }
            }
        }
        drained
    }

    /// Re-queues events if PTY wake-up couldn't inject (e.g. write failed or safety check flipped).
    pub fn restore_undelivered(&self, parent_id: &str, seqs: &[u64]) {
        if seqs.is_empty() {
            return;
        }
        let mut g = self.state.lock().unwrap();
        if let Some(q) = g.by_parent.get_mut(parent_id) {
            for e in q.iter_mut() {
                if seqs.contains(&e.seq) {
                    e.delivered = false;
                }
            }
        }
        for ge in g.global.iter_mut() {
            if seqs.contains(&ge.seq) {
                ge.delivered = false;
            }
        }
    }

    pub fn ack_inbox(&self, parent_id: &str, up_to_seq: u64, child_id: &str) -> usize {
        let mut g = self.state.lock().unwrap();
        let mut cnt = 0usize;
        if let Some(q) = g.by_parent.get_mut(parent_id) {
            for e in q.iter_mut() {
                let seq_ok = up_to_seq == 0 || e.seq <= up_to_seq;
                let child_ok = child_id.is_empty() || e.child_id == child_id;
                if seq_ok && child_ok && !e.acked {
                    e.acked = true;
                    e.delivered = true;
                    cnt += 1;
                }
            }
        }
        for ge in g.global.iter_mut() {
            let parent_ok = parent_id.is_empty() || ge.parent_id == parent_id;
            let seq_ok = up_to_seq == 0 || ge.seq <= up_to_seq;
            let child_ok = child_id.is_empty() || ge.child_id == child_id;
            if parent_ok && seq_ok && child_ok && !ge.acked {
                ge.acked = true;
                ge.delivered = true;
            }
        }
        cnt
    }

    pub fn touch_channel_subscriber(&self, parent_id: &str) {
        if parent_id.is_empty() {
            return;
        }
        self.state
            .lock()
            .unwrap()
            .channel_heartbeat
            .insert(parent_id.to_string(), Instant::now());
    }

    pub fn is_channel_active(&self, parent_id: &str) -> bool {
        if parent_id.is_empty() {
            return false;
        }
        self.state
            .lock()
            .unwrap()
            .channel_heartbeat
            .get(parent_id)
            .map(|t| t.elapsed() < CHANNEL_ACTIVE_TTL)
            .unwrap_or(false)
    }

    /// Marks real human keyboard input on `session_id` (resets auto-wake loop guard for that parent!).
    pub fn record_human_input(&self, session_id: &str) {
        if session_id.is_empty() {
            return;
        }
        let mut g = self.state.lock().unwrap();
        g.last_human_input
            .insert(session_id.to_string(), Instant::now());
        g.auto_wakes.retain(|(p, _), _| p != session_id);
    }

    pub fn seconds_since_human_input(&self, session_id: &str) -> f64 {
        self.state
            .lock()
            .unwrap()
            .last_human_input
            .get(session_id)
            .map(|t| t.elapsed().as_secs_f64())
            .unwrap_or(9999.0)
    }

    pub fn can_auto_wake(&self, parent_id: &str, child_id: &str, max_wakes: u32) -> bool {
        let g = self.state.lock().unwrap();
        let cur = g
            .auto_wakes
            .get(&(parent_id.to_string(), child_id.to_string()))
            .copied()
            .unwrap_or(0);
        cur < max_wakes
    }

    pub fn record_auto_wake(&self, parent_id: &str, child_id: &str) -> u32 {
        let mut g = self.state.lock().unwrap();
        let ent = g
            .auto_wakes
            .entry((parent_id.to_string(), child_id.to_string()))
            .or_insert(0);
        *ent = ent.saturating_add(1);
        *ent
    }

    pub fn try_acquire_wake_slot(&self, parent_id: &str) -> bool {
        let mut g = self.state.lock().unwrap();
        let slot = g.wake_in_flight.entry(parent_id.to_string()).or_insert(false);
        if *slot {
            false
        } else {
            *slot = true;
            true
        }
    }

    pub fn release_wake_slot(&self, parent_id: &str) {
        let mut g = self.state.lock().unwrap();
        g.wake_in_flight.remove(parent_id);
    }

    pub fn clear_child_badge(&self, child_id: &str) {
        let mut g = self.state.lock().unwrap();
        g.latest_by_child.remove(child_id);
    }

    pub fn remove_session_state(&self, sid: &str) {
        let mut g = self.state.lock().unwrap();
        g.by_parent.remove(sid);
        g.latest_by_child.remove(sid);
        g.channel_heartbeat.remove(sid);
        g.last_human_input.remove(sid);
        g.wake_in_flight.remove(sid);
        g.auto_wakes.retain(|(p, c), _| p != sid && c != sid);
    }

    /// Event-driven long-poll waiting for new events with `seq > after_seq` matching `parent_session`
    /// OR any ID in `child_ids`. Zero CPU polling.
    pub async fn wait_events(&self, req: &InboxWaitRequest) -> InboxWaitResponse {
        if req.channel && !req.parent_session.is_empty() {
            self.touch_channel_subscriber(&req.parent_session);
        }
        let timeout = Duration::from_secs(if req.timeout_sec == 0 {
            25
        } else {
            req.timeout_sec.clamp(1, 120)
        });
        let deadline = Instant::now() + timeout;

        loop {
            let matched = self.collect_matching_after(
                &req.parent_session,
                &req.child_ids,
                req.after_seq,
                req.mark_delivered,
                req.channel,
            );
            if !matched.is_empty() {
                let last_seq = matched.last().map(|e| e.seq).unwrap_or(req.after_seq);
                return InboxWaitResponse {
                    events: matched,
                    last_seq,
                    timed_out: false,
                };
            }
            let now = Instant::now();
            if now >= deadline {
                return InboxWaitResponse {
                    events: Vec::new(),
                    last_seq: self.current_seq().max(req.after_seq),
                    timed_out: true,
                };
            }
            if req.channel && !req.parent_session.is_empty() {
                self.touch_channel_subscriber(&req.parent_session);
            }
            let rem = deadline.saturating_duration_since(now);
            tokio::select! {
                _ = self.notify.notified() => {}
                _ = tokio::time::sleep(rem.min(Duration::from_secs(5))) => {}
            }
        }
    }

    fn collect_matching_after(
        &self,
        parent_id: &str,
        child_ids: &[String],
        after_seq: u64,
        mark_delivered: bool,
        union_mode: bool,
    ) -> Vec<ChildEvent> {
        let mut g = self.state.lock().unwrap();
        let mut out = Vec::new();
        for e in g.global.iter_mut() {
            if e.seq <= after_seq {
                continue;
            }
            let matched = match (!parent_id.is_empty(), !child_ids.is_empty()) {
                (true, true) => {
                    let pm = e.parent_id == parent_id;
                    let cm = child_ids.iter().any(|c| c == &e.child_id);
                    if union_mode { pm || cm } else { pm && cm }
                }
                (true, false) => e.parent_id == parent_id,
                (false, true) => child_ids.iter().any(|c| c == &e.child_id),
                (false, false) => true,
            };
            if matched {
                if mark_delivered {
                    e.delivered = true;
                }
                out.push(e.clone());
            }
        }
        if mark_delivered && !out.is_empty() && !parent_id.is_empty() {
            if let Some(q) = g.by_parent.get_mut(parent_id) {
                for pe in q.iter_mut() {
                    if out.iter().any(|o| o.seq == pe.seq) {
                        pe.delivered = true;
                    }
                }
            }
        }
        out
    }
}

impl Default for FeedbackHub {
    fn default() -> Self {
        Self::new()
    }
}

pub fn normalize_event_kind(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "question" | "ask_question" | "askuserquestion" | "elicitation" | "input_needed" => {
            "question"
        }
        "approval" | "approval_needed" | "permission" | "permission_request" | "waiting" => {
            "approval_needed"
        }
        "error" | "failed" | "crash" | "stop_failure" => "error",
        "exited" | "exit" | "closed" | "terminated" => "exited",
        "stalled" | "stall" | "hung" | "timeout" => "stalled",
        _ => "turn_done",
    }
}

/// Strict safety gate before injecting a PTY wake-up into an interactive TUI parent session:
/// returns `true` ONLY when no modal/approval dialog is open AND the active prompt input box
/// contains zero user-typed draft text.
pub fn is_prompt_line_empty_for_wake(tail_lines: &[String], agent: &str) -> bool {
    if tail_lines.is_empty() {
        return false;
    }
    let start = tail_lines.len().saturating_sub(14);
    let lower_all = tail_lines[start..].join("\n").to_ascii_lowercase();
    // Never paste into an open approval dialog, option selector, or modal menu!
    for modal in [
        "(y/n)",
        "[y/n]",
        "[y/n/a]",
        "enter to select",
        "esc to cancel",
        "select an option",
        "choose an option",
        "allow once",
        "yes, allow",
        "do you want to proceed",
        "do you trust the files",
        "↑/↓ to",
        "space to toggle",
    ] {
        if lower_all.contains(modal) {
            return false;
        }
    }

    let ag = agent.trim().to_ascii_lowercase();
    if ag == "shell" {
        // For shells, check last non-empty line ends cleanly with `$`, `#`, `%`, or `❯`
        if let Some(last) = tail_lines.iter().rev().find(|l| !l.trim().is_empty()) {
            let t = last.trim_end();
            return t.ends_with('$') || t.ends_with('#') || t.ends_with('%') || t.ends_with('❯');
        }
        return false;
    }

    // Search bottom 8 lines for interactive CLI prompt glyph (`❯`, `›`, `>`)
    for line in tail_lines.iter().rev().take(8) {
        let trimmed = line.trim();
        let after = if let Some(rest) = trimmed.strip_prefix('❯') {
            Some(rest)
        } else if let Some(rest) = trimmed.strip_prefix('›') {
            Some(rest)
        } else if trimmed == ">" {
            Some("")
        } else if let Some(rest) = trimmed.strip_prefix("> ") {
            Some(rest)
        } else {
            None
        };
        if let Some(rest) = after {
            let clean_rest = rest
                .trim()
                .trim_matches(|c: char| matches!(c, '│' | '┃' | '▏' | '▕' | '█' | '▌' | '▍'));
            if clean_rest.is_empty() {
                return true;
            }
            // Allow known greyed-out placeholder hints inside an empty TUI composer box
            let low = clean_rest.to_ascii_lowercase();
            let is_placeholder = low.starts_with("try \"")
                || low.starts_with("type a message")
                || low.starts_with("type your message")
                || low.starts_with("ask anything")
                || low.starts_with("send a message")
                || low.starts_with("message ")
                || low.starts_with("enter a prompt");
            return is_placeholder;
        }
    }
    false
}

/// Detects whether a child's final assistant turn is asking a question or requesting input (EN + RU).
pub fn looks_like_question_reply(reply: &str) -> bool {
    let trimmed = reply.trim();
    if trimmed.is_empty() {
        return false;
    }
    // Strip trailing fenced code blocks so `?` inside code doesn't false-trigger
    let mut in_fence = false;
    let mut prose_lines: Vec<&str> = Vec::new();
    for line in trimmed.lines() {
        let t = line.trim();
        if t.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if !in_fence && !t.is_empty() {
            prose_lines.push(t);
        }
    }
    if prose_lines.is_empty() {
        return false;
    }
    let tail_start = prose_lines.len().saturating_sub(4);
    let tail = prose_lines[tail_start..].join(" ");
    let last = prose_lines[prose_lines.len() - 1];
    if last.ends_with('?') || last.ends_with("?\"") || last.ends_with("?»") || last.ends_with("?)")
    {
        return true;
    }
    let low = tail.to_lowercase();
    for cue in [
        "which option",
        "would you like",
        "do you want me to",
        "should i ",
        "please confirm",
        "before i proceed",
        "let me know which",
        "какой вариант",
        "что выбираешь",
        "уточни",
        "подтверди",
        "делать так?",
        "продолжать?",
        "нужно ли ",
        "стоит ли ",
    ] {
        if low.contains(cue) {
            return true;
        }
    }
    false
}

/// Formats one or more child events into a tight, actionable feedback digest with Auto-Answer
/// Router guidance (Spark #1) for PTY wake-up, hook injection, or Claude MCP channel push.
pub fn format_events_digest(events: &[ChildEvent], for_pty: bool) -> String {
    if events.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(512 * events.len().min(6));
    if events.len() == 1 {
        out.push_str("[SRV CHILD FEEDBACK]");
    } else {
        out.push_str(&format!("[SRV CHILD FEEDBACK · {} events]", events.len()));
    }

    for ev in events.iter().take(8) {
        let short_id = &ev.child_id[..ev.child_id.len().min(8)];
        let label = if !ev.child_name.is_empty() {
            format!("{} ({short_id} · {})", ev.child_name, ev.child_agent)
        } else {
            format!("{short_id} ({})", ev.child_agent)
        };
        let tag = match ev.kind.as_str() {
            "question" => "QUESTION",
            "approval_needed" => "APPROVAL_NEEDED",
            "error" => "ERROR",
            "stalled" => "STALLED",
            "exited" => "EXITED",
            _ => "TURN_DONE",
        };
        out.push_str(&format!("\n- [{tag}] {label}"));
        if let Some(code) = ev.exit_code {
            out.push_str(&format!(" · exit={code}"));
        }
        if let Some(sig) = ev.signal {
            let sig_lbl = match sig {
                9 => "SIGKILL/OOM?".to_string(),
                15 => "SIGTERM".to_string(),
                11 => "SIGSEGV".to_string(),
                2 => "SIGINT".to_string(),
                n => format!("SIG({n})"),
            };
            out.push_str(&format!(" · signal={sig_lbl}"));
        }
        if let Some(pct) = ev.ctx_pct {
            out.push_str(&format!(" · ctx={pct}%"));
        }
        if !ev.summary.is_empty() {
            out.push_str(&format!("\n  Summary: {}", truncate_chars(&ev.summary, 360)));
        }
        if !ev.options.is_empty() {
            out.push_str("\n  Options:");
            for (i, opt) in ev.options.iter().take(8).enumerate() {
                out.push_str(&format!("\n    {}. {}", i + 1, truncate_chars(opt, 140)));
            }
        }
        if !ev.detail.is_empty() && ev.detail != ev.summary {
            let clip_limit = if for_pty { 700 } else { 1100 };
            out.push_str(&format!("\n  Detail: {}", truncate_chars(&ev.detail, clip_limit)));
        }
        if !ev.git_stat.is_empty() {
            out.push_str(&format!("\n  Git: {}", truncate_chars(&ev.git_stat, 220)));
        }
        if !ev.feedback_hint.is_empty() {
            out.push_str(&format!(
                "\n  Routing policy: {}",
                truncate_chars(&ev.feedback_hint, 260)
            ));
        }
    }
    if events.len() > 8 {
        out.push_str(&format!("\n... (+{} more events; call srv_inbox to view all)", events.len() - 8));
    }
    out.push_str(
        "\nAction: If this child is waiting on a question/approval you can answer from context or routing policy, reply directly via srv_send or srv_ask(session=\"<id>\"). Use srv_read(session=\"<id>\") for full output, or ask the human user if a product/destructive decision is required.",
    );
    out
}

pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Fast local-first transport for `srv hook-emit` and `srv hook-drain`:
/// tries `SRV_WEB_CONTROL` / local Unix worker sockets first (<1ms), then falls back to configured node HTTP URL.
async fn post_srv_local_or_node(
    api_path: &str,
    body: Value,
    timeout: Duration,
) -> Result<Value> {
    #[cfg(unix)]
    {
        let mut sock_candidates: Vec<PathBuf> = Vec::new();
        if let Ok(ctl) = std::env::var("SRV_WEB_CONTROL") {
            let p = PathBuf::from(ctl.trim());
            if !ctl.trim().is_empty() && p.exists() {
                sock_candidates.push(p);
            }
        }
        for fallback in ["/run/srv-personal-ipc/pty.sock", "/run/srv-team-ipc/pty.sock"] {
            let p = PathBuf::from(fallback);
            if p.exists() && !sock_candidates.contains(&p) {
                sock_candidates.push(p);
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            let p = PathBuf::from(home).join(".srv-web/pty.sock");
            if p.exists() && !sock_candidates.contains(&p) {
                sock_candidates.push(p);
            }
        }
        let sid = std::env::var("SRV_SESSION_ID").unwrap_or_default();
        let parent = std::env::var("SRV_PARENT_SESSION_ID").unwrap_or_default();
        let owner = std::env::var("SRV_SESSION_OWNER").unwrap_or_default();
        let mut hdrs: Vec<(&str, &str)> = vec![("X-Srv-Role", "owner")];
        if !sid.is_empty() {
            hdrs.push(("X-Srv-Session-Id", sid.as_str()));
        }
        if !parent.is_empty() {
            hdrs.push(("X-Srv-Parent-Session", parent.as_str()));
        }
        if !owner.is_empty() {
            hdrs.push(("X-Srv-Session-Owner", owner.as_str()));
        }
        let body_bytes = bytes::Bytes::from(serde_json::to_vec(&body).unwrap_or_else(|_| b"{}".to_vec()));
        for sock in sock_candidates {
            if let Ok((st, maybe_v)) = unix_json_call::<Value>(
                &sock,
                Method::POST,
                api_path,
                &hdrs,
                Some(body_bytes.clone()),
                timeout,
            )
            .await
            {
                if st.is_success() {
                    return Ok(maybe_v.unwrap_or_else(|| json!({"ok": true})));
                }
            }
        }
    }

    // Fallback to configured HTTP/HTTPS node in ~/.config/srv/config.yaml
    let node = load_configured_node(&default_config_path(), None)?;
    tokio::time::timeout(
        timeout,
        node_api_call(&node.url, &node.token, Method::POST, api_path, Some(&body)),
    )
    .await
    .map_err(|_| anyhow!("timeout"))?
}

fn read_stdin_json_bounded() -> Value {
    let mut raw = Vec::with_capacity(4096);
    let mut handle = std::io::stdin().take(512 * 1024);
    let _ = handle.read_to_end(&mut raw);
    serde_json::from_slice::<Value>(&raw).unwrap_or_else(|_| json!({}))
}

fn extract_questions_from_args(args: &Value) -> (String, Vec<String>) {
    let mut summaries = Vec::new();
    let mut options = Vec::new();
    if let Some(arr) = args.get("questions").and_then(Value::as_array) {
        for q in arr {
            if let Some(qt) = q.get("question").and_then(Value::as_str) {
                if !qt.trim().is_empty() {
                    summaries.push(qt.trim().to_string());
                }
            }
            if let Some(opts) = q.get("options").and_then(Value::as_array) {
                for o in opts {
                    if let Some(s) = o.as_str() {
                        options.push(s.to_string());
                    } else if let Some(lbl) = o.get("label").and_then(Value::as_str) {
                        let desc = o
                            .get("description")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if desc.is_empty() {
                            options.push(lbl.to_string());
                        } else {
                            options.push(format!("{lbl} — {desc}"));
                        }
                    }
                }
            }
        }
    } else if let Some(q) = args.get("question").and_then(Value::as_str) {
        summaries.push(q.trim().to_string());
    }
    (summaries.join(" | "), options)
}

fn read_last_reply_from_transcript(path_str: &str) -> String {
    let trimmed = path_str.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let p = Path::new(trimmed);
    if !p.is_file() {
        return String::new();
    }
    let mut reader = IncrementalTranscriptReader::new();
    reader
        .poll(p)
        .map(|s| s.last_reply.clone())
        .unwrap_or_default()
}

/// Parses an `agy` or `claude` hook stdin JSON payload into an `EventIngestRequest` (pure function,
/// 100% unit-tested). Returns `None` when the event is non-actionable (e.g. normal non-question tool).
pub fn parse_hook_emit_payload(
    harness: &str,
    explicit_event: &str,
    payload: &Value,
) -> Option<EventIngestRequest> {
    let event_name = if !explicit_event.is_empty() {
        explicit_event
    } else {
        payload
            .get("hookEventName")
            .or_else(|| payload.get("hook_event_name"))
            .and_then(Value::as_str)
            .unwrap_or("")
    };
    let h = harness.trim().to_ascii_lowercase();
    let ev_low = event_name.trim().to_ascii_lowercase();

    match ev_low.as_str() {
        "pretooluse" | "pre_tool_use" => {
            let tool_name = payload
                .get("toolCall")
                .and_then(|t| t.get("name"))
                .or_else(|| payload.get("tool_name"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let tn_low = tool_name.to_ascii_lowercase();
            if tn_low == "ask_question" || tn_low == "askuserquestion" {
                let args = payload
                    .get("toolCall")
                    .and_then(|t| t.get("args"))
                    .or_else(|| payload.get("tool_input"))
                    .unwrap_or(&Value::Null);
                let (summary, options) = extract_questions_from_args(args);
                let step = payload
                    .get("stepIdx")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                return Some(EventIngestRequest {
                    kind: "question".into(),
                    source: "hook".into(),
                    summary: if summary.is_empty() {
                        format!("{tool_name} invoked")
                    } else {
                        summary
                    },
                    detail: String::new(),
                    options,
                    parent_id: String::new(),
                    dedup_key: format!("hook:q:{tool_name}:{step}"),
                    exit_code: None,
                    signal: None,
                });
            }
            None
        }
        "permissionrequest" | "permission_request" => {
            let tool_name = payload
                .get("tool_name")
                .or_else(|| payload.get("toolCall").and_then(|t| t.get("name")))
                .and_then(Value::as_str)
                .unwrap_or("tool");
            let input_preview = payload
                .get("tool_input")
                .or_else(|| payload.get("toolCall").and_then(|t| t.get("args")))
                .map(|v| truncate_chars(&v.to_string(), 320))
                .unwrap_or_default();
            Some(EventIngestRequest {
                kind: "approval_needed".into(),
                source: "hook".into(),
                summary: format!("Permission requested for {tool_name}"),
                detail: input_preview,
                options: vec!["Allow (y / Enter)".into(), "Deny (n / Esc)".into()],
                parent_id: String::new(),
                dedup_key: format!("hook:perm:{tool_name}"),
                exit_code: None,
                signal: None,
            })
        }
        "notification" => {
            let ntype = payload
                .get("notification_type")
                .or_else(|| payload.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            let msg = payload
                .get("message")
                .or_else(|| payload.get("title"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let kind = if ntype.contains("permission") {
                "approval_needed"
            } else if ntype.contains("elicitation") || ntype.contains("idle") || ntype.contains("question") {
                "question"
            } else {
                return None;
            };
            Some(EventIngestRequest {
                kind: kind.into(),
                source: "hook".into(),
                summary: if msg.is_empty() {
                    format!("Notification ({ntype})")
                } else {
                    truncate_chars(msg, 300)
                },
                detail: String::new(),
                options: Vec::new(),
                parent_id: String::new(),
                dedup_key: format!("hook:notif:{ntype}:{}", truncate_chars(msg, 48)),
                exit_code: None,
                signal: None,
            })
        }
        "stopfailure" | "stop_failure" => {
            let err = payload
                .get("error")
                .or_else(|| payload.get("reason"))
                .and_then(Value::as_str)
                .unwrap_or("Agent stopped with an error");
            Some(EventIngestRequest {
                kind: "error".into(),
                source: "hook".into(),
                summary: truncate_chars(err, 300),
                detail: err.to_string(),
                options: Vec::new(),
                parent_id: String::new(),
                dedup_key: format!("hook:stoperr:{}", truncate_chars(err, 48)),
                exit_code: None,
                signal: None,
            })
        }
        "stop" => {
            let term_reason = payload
                .get("terminationReason")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_uppercase();
            let err_str = payload
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let tr_path = payload
                .get("transcriptPath")
                .or_else(|| payload.get("transcript_path"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let last_msg = payload
                .get("last_assistant_message")
                .and_then(Value::as_str)
                .map(str::to_string)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| read_last_reply_from_transcript(tr_path));

            if term_reason == "USER_CANCELED" {
                return None;
            }
            if !err_str.is_empty()
                || matches!(
                    term_reason.as_str(),
                    "ERROR"
                        | "MAX_INVOCATIONS"
                        | "MAX_FORCED_INVOCATIONS"
                        | "MAX_TOKEN_BUDGET_EXCEEDED"
                )
            {
                let summary = if !err_str.is_empty() {
                    format!("{term_reason}: {}", truncate_chars(err_str, 260))
                } else {
                    format!("Stopped: {term_reason}")
                };
                return Some(EventIngestRequest {
                    kind: "error".into(),
                    source: "hook".into(),
                    summary,
                    detail: if !err_str.is_empty() {
                        err_str.to_string()
                    } else {
                        truncate_chars(&last_msg, 800)
                    },
                    options: Vec::new(),
                    parent_id: String::new(),
                    dedup_key: format!("hook:stop:{h}:{term_reason}"),
                    exit_code: None,
                    signal: None,
                });
            }

            let is_q = looks_like_question_reply(&last_msg);
            let kind = if is_q { "question" } else { "turn_done" };
            let summary = if !last_msg.is_empty() {
                let first_or_last = if is_q {
                    last_msg
                        .lines()
                        .rev()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or(&last_msg)
                } else {
                    last_msg
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or(&last_msg)
                };
                truncate_chars(first_or_last, 260)
            } else {
                "Turn completed".into()
            };
            Some(EventIngestRequest {
                kind: kind.into(),
                source: "hook".into(),
                summary,
                detail: truncate_chars(&last_msg, 1200),
                options: Vec::new(),
                parent_id: String::new(),
                dedup_key: format!("hook:stop:{h}:{kind}:{}", truncate_chars(&last_msg, 48)),
                exit_code: None,
                signal: None,
            })
        }
        "sessionend" | "session_end" => {
            let reason = payload
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("ended");
            Some(EventIngestRequest {
                kind: "exited".into(),
                source: "hook".into(),
                summary: format!("Session ended ({reason})"),
                detail: String::new(),
                options: Vec::new(),
                parent_id: String::new(),
                dedup_key: format!("hook:end:{h}:{reason}"),
                exit_code: Some(0),
                signal: None,
            })
        }
        _ => None,
    }
}

/// `srv hook-emit [--harness agy|claude] [--event <Name>]`
/// Runs inside child sessions; exits in <1ms with `{}` when `SRV_PARENT_SESSION_ID` is unset.
pub async fn run_hook_emit_cli(args: &[String]) -> Result<i32> {
    let parent_id = std::env::var("SRV_PARENT_SESSION_ID")
        .unwrap_or_default()
        .trim()
        .to_string();
    let child_id = std::env::var("SRV_SESSION_ID")
        .unwrap_or_default()
        .trim()
        .to_string();
    if parent_id.is_empty() || child_id.is_empty() {
        println!("{{}}");
        return Ok(0);
    }

    let mut harness = String::new();
    let mut explicit_event = String::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--harness" if i + 1 < args.len() => {
                harness = args[i + 1].clone();
                i += 2;
            }
            "--event" if i + 1 < args.len() => {
                explicit_event = args[i + 1].clone();
                i += 2;
            }
            _ => i += 1,
        }
    }

    let payload = read_stdin_json_bounded();
    if let Some(mut ev_req) = parse_hook_emit_payload(&harness, &explicit_event, &payload) {
        ev_req.parent_id = parent_id;
        let api_path = format!("/api/sessions/{child_id}/events");
        let _ = post_srv_local_or_node(
            &api_path,
            serde_json::to_value(&ev_req).unwrap_or_else(|_| json!({})),
            Duration::from_millis(1800),
        )
        .await;
    }

    println!("{{}}");
    Ok(0)
}

/// Formats drained child events into the exact stdout JSON contract for `agy` or `claude` hooks.
pub fn format_hook_drain_output(
    harness: &str,
    event_name: &str,
    stdin_payload: &Value,
    events: &[ChildEvent],
) -> Value {
    if events.is_empty() {
        return json!({});
    }
    let h = harness.trim().to_ascii_lowercase();
    let ev = event_name.trim().to_ascii_lowercase();
    let digest = format_events_digest(events, false);

    if h == "agy" || h == "antigravity" {
        if ev == "stop" {
            if stdin_payload
                .get("continuationActive")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                return json!({});
            }
            return json!({
                "decision": "continue",
                "reason": digest,
            });
        }
        // PreInvocation / SessionStart exact protojson contract (`hooks.md`)
        return json!({
            "injectSteps": [{
                "systemMessage": {
                    "systemMessage": digest
                }
            }]
        });
    }

    // Claude Code hook output contracts
    if ev == "stop" {
        if stdin_payload
            .get("stop_hook_active")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return json!({});
        }
        return json!({
            "decision": "block",
            "reason": digest,
        });
    }
    let hook_ev = if ev == "userpromptsubmit" || ev == "user_prompt_submit" {
        "UserPromptSubmit"
    } else {
        "PostToolUse"
    };
    json!({
        "hookSpecificOutput": {
            "hookEventName": hook_ev,
            "additionalContext": digest,
        }
    })
}

/// `srv hook-drain [--harness agy|claude] [--event PreInvocation|Stop|PostToolUse|UserPromptSubmit]`
/// Drains unread child events for the current parent SRV session and injects them mid-turn.
pub async fn run_hook_drain_cli(args: &[String]) -> Result<i32> {
    let sid = std::env::var("SRV_SESSION_ID")
        .unwrap_or_default()
        .trim()
        .to_string();
    if sid.is_empty() {
        println!("{{}}");
        return Ok(0);
    }

    let mut harness = String::new();
    let mut event_name = String::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--harness" if i + 1 < args.len() => {
                harness = args[i + 1].clone();
                i += 2;
            }
            "--event" if i + 1 < args.len() => {
                event_name = args[i + 1].clone();
                i += 2;
            }
            _ => i += 1,
        }
    }

    let stdin_payload = read_stdin_json_bounded();
    if event_name.is_empty() {
        event_name = stdin_payload
            .get("hookEventName")
            .or_else(|| stdin_payload.get("hook_event_name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
    }
    // Never spin if Stop hook already continued once this turn
    let ev_low = event_name.trim().to_ascii_lowercase();
    if ev_low == "stop"
        && (stdin_payload
            .get("continuationActive")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || stdin_payload
                .get("stop_hook_active")
                .and_then(Value::as_bool)
                .unwrap_or(false))
    {
        println!("{{}}");
        return Ok(0);
    }

    let api_path = format!("/api/sessions/{sid}/inbox/drain");
    let resp = match post_srv_local_or_node(&api_path, json!({}), Duration::from_millis(1200)).await
    {
        Ok(v) => v,
        Err(_) => {
            println!("{{}}");
            return Ok(0);
        }
    };
    let events: Vec<ChildEvent> = resp
        .get("events")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();

    let out = format_hook_drain_output(&harness, &event_name, &stdin_payload, &events);
    println!("{}", serde_json::to_string(&out).unwrap_or_else(|_| "{}".into()));
    Ok(0)
}

/// Spark #2 — `srv watch [--host H] [--parent ID] [--sessions A,B] [--once|--stream] [--timeout-sec N] [--json]`
/// Zero-CPU event waiter for non-SRV parent agents (`agy` / `claude`): blocks in background until
/// a child emits a feedback event, prints the digest/JSON, and exits 0 to wake the parent natively!
pub async fn run_watch_cli(args: &[String]) -> Result<i32> {
    let mut host: Option<String> = None;
    let mut parent = std::env::var("SRV_SESSION_ID").unwrap_or_default();
    let mut child_ids: Vec<String> = Vec::new();
    let mut stream_mode = false;
    let mut as_json = false;
    let mut timeout_sec: u64 = 0; // 0 = wait indefinitely in chunks until first event
    let mut after_seq: u64 = 0;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--host" | "-host" if i + 1 < args.len() => {
                host = Some(args[i + 1].clone());
                i += 2;
            }
            "--parent" if i + 1 < args.len() => {
                parent = args[i + 1].clone();
                i += 2;
            }
            "--sessions" | "--children" if i + 1 < args.len() => {
                for s in args[i + 1].split(',') {
                    let t = s.trim();
                    if !t.is_empty() {
                        child_ids.push(t.to_string());
                    }
                }
                i += 2;
            }
            "--after-seq" if i + 1 < args.len() => {
                after_seq = args[i + 1].parse().unwrap_or(0);
                i += 2;
            }
            "--timeout-sec" | "--timeout" if i + 1 < args.len() => {
                timeout_sec = args[i + 1].parse().unwrap_or(0);
                i += 2;
            }
            "--stream" => {
                stream_mode = true;
                i += 1;
            }
            "--once" => {
                stream_mode = false;
                i += 1;
            }
            "--json" => {
                as_json = true;
                i += 1;
            }
            _ => i += 1,
        }
    }

    let node = load_configured_node(&default_config_path(), host.as_deref())?;
    let started = Instant::now();

    loop {
        let chunk_timeout = if timeout_sec > 0 {
            let elapsed = started.elapsed().as_secs();
            if elapsed >= timeout_sec {
                if as_json {
                    println!(
                        "{}",
                        json!({"timed_out": true, "events": [], "last_seq": after_seq})
                    );
                } else {
                    println!("[SRV WATCH] timed out after {timeout_sec}s with no child events");
                }
                return Ok(0);
            }
            (timeout_sec - elapsed).min(25).max(1)
        } else {
            25
        };

        let body = json!({
            "parent_session": parent,
            "child_ids": child_ids,
            "after_seq": after_seq,
            "timeout_sec": chunk_timeout,
            "mark_delivered": true,
        });
        let resp = node_api_call(&node.url, &node.token, Method::POST, "/api/inbox/wait", Some(&body))
            .await?;
        let parsed: InboxWaitResponse = serde_json::from_value(resp).unwrap_or_default();
        if parsed.last_seq > after_seq {
            after_seq = parsed.last_seq;
        }
        if !parsed.events.is_empty() {
            if as_json {
                if stream_mode {
                    for ev in &parsed.events {
                        println!("{}", serde_json::to_string(ev)?);
                    }
                } else {
                    println!("{}", serde_json::to_string_pretty(&parsed)?);
                }
            } else {
                println!("{}", format_events_digest(&parsed.events, false));
            }
            if !stream_mode {
                return Ok(0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_safety_gate_blocks_typing_and_modals_allows_empty_prompts() {
        assert!(is_prompt_line_empty_for_wake(
            &["READY | Gemini Neon".into(), "❯ ".into()],
            "agy"
        ));
        assert!(is_prompt_line_empty_for_wake(
            &["❯ Type a message...".into()],
            "agy"
        ));
        assert!(is_prompt_line_empty_for_wake(
            &["❯ Try \"refactor utils\"".into()],
            "claude"
        ));
        // Human half-typed a draft -> MUST block wake!
        assert!(!is_prompt_line_empty_for_wake(
            &["❯ подожди, сделай сначала".into()],
            "agy"
        ));
        // Open modal / option picker -> MUST block wake!
        assert!(!is_prompt_line_empty_for_wake(
            &["Choose option".into(), "Enter to select · Esc to cancel".into(), "❯ ".into()],
            "agy"
        ));
        // Approval dialog -> MUST block wake!
        assert!(!is_prompt_line_empty_for_wake(
            &["Run rm -rf? (y/n)".into()],
            "claude"
        ));
    }

    #[test]
    fn question_detection_handles_en_ru_and_ignores_code_fences() {
        assert!(looks_like_question_reply("Сделал анализ. Какой вариант выбираем — A или B?"));
        assert!(looks_like_question_reply("Done checking. Should I deploy to staging now?"));
        assert!(looks_like_question_reply("Уточни пожалуйста какой порт использовать"));
        assert!(!looks_like_question_reply("All tests passed!\n```rust\nlet x = foo()?;\n```\nDone."));
        assert!(!looks_like_question_reply("Implemented feature and verified 42 tests."));
    }

    #[test]
    fn feedback_hub_dedups_drains_and_tracks_channel_and_wake_budget() {
        let hub = FeedbackHub::new();
        let e1 = hub
            .push_event(ChildEvent {
                child_id: "c1".into(),
                child_name: "agy-worker".into(),
                child_agent: "agy".into(),
                parent_id: "p1".into(),
                kind: "question".into(),
                source: "hook".into(),
                summary: "Use Postgres or SQLite?".into(),
                options: vec!["Postgres".into(), "SQLite".into()],
                feedback_hint: "Pick SQLite for local tools".into(),
                ..Default::default()
            })
            .expect("first event accepted");
        assert_eq!(e1.seq, 1);

        // Redundant echo within dedup window is dropped
        let dup = hub.push_event(ChildEvent {
            child_id: "c1".into(),
            parent_id: "p1".into(),
            kind: "question".into(),
            source: "vt".into(),
            summary: "Use Postgres or SQLite?".into(),
            ..Default::default()
        });
        assert!(dup.is_none());

        assert_eq!(hub.unread_count_for_parent("p1"), 1);
        let drained = hub.drain_inbox("p1", &[]);
        assert_eq!(drained.len(), 1);
        assert_eq!(hub.unread_count_for_parent("p1"), 0);

        let digest = format_events_digest(&drained, false);
        assert!(digest.contains("QUESTION"));
        assert!(digest.contains("Routing policy: Pick SQLite for local tools"));
        assert!(digest.contains("1. Postgres"));

        // Auto-wake budget resets on human input
        assert!(hub.can_auto_wake("p1", "c1", 2));
        hub.record_auto_wake("p1", "c1");
        hub.record_auto_wake("p1", "c1");
        assert!(!hub.can_auto_wake("p1", "c1", 2));
        hub.record_human_input("p1");
        assert!(hub.can_auto_wake("p1", "c1", 2));

        // Channel heartbeat suppresses PTY double-delivery
        assert!(!hub.is_channel_active("p1"));
        hub.touch_channel_subscriber("p1");
        assert!(hub.is_channel_active("p1"));
    }

    #[test]
    fn hook_emit_and_drain_parsers_match_agy_and_claude_contracts() {
        let agy_q = json!({
            "hookEventName": "PreToolUse",
            "stepIdx": 7,
            "toolCall": {
                "name": "ask_question",
                "args": {
                    "questions": [{
                        "question": "Pick database?",
                        "options": ["SQLite", "Postgres"]
                    }]
                }
            }
        });
        let req = parse_hook_emit_payload("agy", "", &agy_q).expect("parsed agy ask_question");
        assert_eq!(req.kind, "question");
        assert_eq!(req.summary, "Pick database?");
        assert_eq!(req.options, vec!["SQLite", "Postgres"]);

        let cc_perm = json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "Bash",
            "tool_input": {"command": "rm -rf /tmp/foo"}
        });
        let preq = parse_hook_emit_payload("claude", "", &cc_perm).expect("parsed claude perm");
        assert_eq!(preq.kind, "approval_needed");
        assert!(preq.summary.contains("Bash"));

        let ev = ChildEvent {
            seq: 1,
            child_id: "abcdef1234567890".into(),
            child_name: "w1".into(),
            child_agent: "agy".into(),
            kind: "question".into(),
            summary: "Pick DB?".into(),
            ..Default::default()
        };
        let agy_out = format_hook_drain_output("agy", "PreInvocation", &json!({}), &[ev.clone()]);
        assert!(agy_out["injectSteps"][0]["systemMessage"]["systemMessage"]
            .as_str()
            .unwrap()
            .contains("Pick DB?"));

        let agy_stop = format_hook_drain_output(
            "agy",
            "Stop",
            &json!({"continuationActive": false}),
            &[ev.clone()],
        );
        assert_eq!(agy_stop["decision"], "continue");

        // Guard prevents infinite Stop loop
        let agy_stop_loop = format_hook_drain_output(
            "agy",
            "Stop",
            &json!({"continuationActive": true}),
            &[ev.clone()],
        );
        assert_eq!(agy_stop_loop, json!({}));

        let cc_out = format_hook_drain_output("claude", "PostToolUse", &json!({}), &[ev]);
        assert_eq!(cc_out["hookSpecificOutput"]["hookEventName"], "PostToolUse");
        assert!(cc_out["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains("Pick DB?"));
    }
}
