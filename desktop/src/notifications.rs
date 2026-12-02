use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::client::SessionInfo;

const BUSY_MIN_CHANGES: u32 = 2;
const BUSY_MIN_DURATION: Duration = Duration::from_secs(2);
const BUSY_BURST_CHANGES: u32 = 4;
const BUSY_BURST_DURATION: Duration = Duration::from_millis(1200);
const IDLE_DONE_QUIET: Duration = Duration::from_millis(3000);
const SHELL_BUSY_GAP: Duration = Duration::from_secs(6);
const USER_TYPING_ECHO_WINDOW: Duration = Duration::from_secs(4);
const SESSION_ALERT_COOLDOWN: Duration = Duration::from_secs(6);
const TERMINAL_ALERT_COOLDOWN: Duration = Duration::from_secs(4);
const DONE_EXIT_DEDUP: Duration = Duration::from_secs(15);
const GLOBAL_SOUND_COOLDOWN_MS: u64 = 700;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationKind {
    /// Agent is asking a question, requesting approval, or waiting for a choice (SOUND + VISUAL).
    Question,
    /// Session finished an active run of work and settled back to idle/ready (SOUND + VISUAL).
    Completed,
    /// Agent stalled / hit an error, rate limit, crash, or unexpected stop (SOUND + VISUAL).
    Stalled,
    /// Session process exited / ended unexpectedly (SOUND + VISUAL).
    Exited,
    /// Mid-work checkpoint or generic terminal ping (VISUAL ONLY — no sound).
    Bell,
}

impl NotificationKind {
    /// Only truly important lifecycle events play an audible chime:
    /// task finished, agent waiting on user input, or agent stalled/stopped.
    /// Intermediate checkpoints (`Bell`) remain visual-only.
    pub fn should_play_sound(self) -> bool {
        !matches!(self, Self::Bell)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionNotification {
    pub session_id: String,
    pub server_host: String,
    pub title: String,
    pub agent: String,
    pub kind: NotificationKind,
    pub detail: Option<String>,
}

#[derive(Debug, Clone)]
struct TrackedSession {
    server_host: String,
    session_id: String,
    title: String,
    agent: String,
    waiting: bool,
    working: bool,
    question_sig: u64,
    error_sig: u64,
    exited: bool,
    last_updated_ms: i64,
    last_preview_hash: u64,
    last_preview_line: String,
    active_started_at: Option<Instant>,
    last_activity_at: Instant,
    busy_changes: u32,
    was_busy: bool,
    notified_idle: bool,
    last_alert_at: Option<Instant>,
    last_bell_at: Option<Instant>,
    last_done_or_exit_at: Option<Instant>,
    last_typing_at: Option<Instant>,
}

/// Tracks per-server, per-session lifecycle transitions across all connected nodes:
/// - Question / approval / interactive prompt detection (server flag + client preview heuristics)
/// - Active work / mid-step checkpoint suppression (never fires false Done while agent spins/steps)
/// - Task completion (sustained activity followed by quiet settle with no active spinner)
/// - Stalled / error / crash & process exit (deduplicated against Completed)
/// - Live terminal BEL & OSC 9/777/99 alerts (silent visual checkpoints vs sound-worthy events)
#[derive(Debug, Default)]
pub struct SessionNotifier {
    initialized_servers: HashSet<String>,
    sessions: HashMap<String, TrackedSession>,
}

impl SessionNotifier {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(
        &mut self,
        server_host: &str,
        list: &[SessionInfo],
        now: Instant,
    ) -> Vec<SessionNotification> {
        let mut events = Vec::new();
        let is_initialized = self.initialized_servers.contains(server_host);
        let mut seen_keys = HashSet::with_capacity(list.len());

        for s in list {
            let key = format!("{server_host}:{}", s.id);
            seen_keys.insert(key.clone());

            let title = s.display_title();
            let agent = s.agent.clone();
            let is_shell = s.shell || agent.eq_ignore_ascii_case("shell");
            let preview_hash = hash_preview(&s.preview);
            let last_line = last_meaningful_line(&s.preview).unwrap_or_default();
            let detected_question = if s.exited {
                None
            } else {
                detect_question_prompt(&s.preview)
            };
            let is_waiting = !s.exited && (s.waiting || detected_question.is_some());
            let actively_working = !s.exited && !is_waiting && is_actively_working(&s.preview);
            let detected_error = if s.exited || is_waiting || actively_working {
                None
            } else {
                detect_stalled_error(&s.preview)
            };
            let q_sig = detected_question
                .as_deref()
                .map(hash_str)
                .unwrap_or(if s.waiting { 1 } else { 0 });
            let err_sig = detected_error.as_deref().map(hash_str).unwrap_or(0);

            if let Some(prev) = self.sessions.get_mut(&key) {
                let was_waiting = prev.waiting;
                let was_working = prev.working;
                let was_exited = prev.exited;
                let prev_q_sig = prev.question_sig;
                let prev_err_sig = prev.error_sig;
                let content_changed =
                    s.updated > prev.last_updated_ms && preview_hash != prev.last_preview_hash;

                prev.title = title.clone();
                prev.agent = agent.clone();
                prev.waiting = is_waiting;
                prev.working = actively_working;
                prev.question_sig = q_sig;
                prev.error_sig = err_sig;
                prev.exited = s.exited;
                prev.last_updated_ms = s.updated;
                prev.last_preview_hash = preview_hash;
                if !last_line.is_empty() {
                    prev.last_preview_line = last_line.clone();
                }

                if is_initialized {
                    if !was_exited && s.exited {
                        prev.was_busy = false;
                        prev.notified_idle = true;
                        prev.active_started_at = None;
                        prev.busy_changes = 0;
                        // Done & Exited right next to each other are the same ending — don't double-alert.
                        let recently_finished = prev
                            .last_done_or_exit_at
                            .map(|t| now.duration_since(t) < DONE_EXIT_DEDUP)
                            .unwrap_or(false);
                        if !recently_finished {
                            prev.last_alert_at = Some(now);
                            prev.last_done_or_exit_at = Some(now);
                            events.push(SessionNotification {
                                session_id: s.id.clone(),
                                server_host: server_host.to_string(),
                                title,
                                agent,
                                kind: NotificationKind::Exited,
                                detail: non_empty(prev.last_preview_line.as_str()),
                            });
                        }
                    } else if is_waiting {
                        let new_question = !was_waiting
                            || (q_sig != 0
                                && q_sig != prev_q_sig
                                && prev
                                    .last_alert_at
                                    .map(|t| now.duration_since(t) >= SESSION_ALERT_COOLDOWN)
                                    .unwrap_or(true));
                        prev.was_busy = false;
                        prev.notified_idle = true;
                        prev.active_started_at = None;
                        prev.busy_changes = 0;
                        if new_question {
                            prev.last_alert_at = Some(now);
                            events.push(SessionNotification {
                                session_id: s.id.clone(),
                                server_host: server_host.to_string(),
                                title,
                                agent,
                                kind: NotificationKind::Question,
                                detail: detected_question.or_else(|| non_empty(&last_line)),
                            });
                        }
                    } else if actively_working {
                        // Agent is mid-task (spinner, X/Y steps, ▸ WORK): keep busy and suppress false Done.
                        if prev.active_started_at.is_none() {
                            prev.active_started_at = Some(now);
                        }
                        prev.last_activity_at = now;
                        prev.was_busy = true;
                        prev.notified_idle = false;
                    } else if let Some(err_detail) = detected_error {
                        let new_error = err_sig != 0
                            && err_sig != prev_err_sig
                            && prev
                                .last_alert_at
                                .map(|t| now.duration_since(t) >= SESSION_ALERT_COOLDOWN)
                                .unwrap_or(true);
                        prev.was_busy = false;
                        prev.notified_idle = true;
                        prev.active_started_at = None;
                        prev.busy_changes = 0;
                        if new_error {
                            prev.last_alert_at = Some(now);
                            prev.last_done_or_exit_at = Some(now);
                            events.push(SessionNotification {
                                session_id: s.id.clone(),
                                server_host: server_host.to_string(),
                                title,
                                agent,
                                kind: NotificationKind::Stalled,
                                detail: Some(err_detail),
                            });
                        }
                    } else if !s.exited && content_changed {
                        let from_user_typing = prev
                            .last_typing_at
                            .map(|t| now.duration_since(t) < USER_TYPING_ECHO_WINDOW)
                            .unwrap_or(false);
                        if !from_user_typing {
                            if is_shell {
                                // Shell sessions have no standardized spinner: detect sustained output runs.
                                let started = match prev.active_started_at {
                                    Some(t)
                                        if now.duration_since(prev.last_activity_at)
                                            < SHELL_BUSY_GAP =>
                                    {
                                        prev.busy_changes = prev.busy_changes.saturating_add(1);
                                        t
                                    }
                                    _ => {
                                        prev.busy_changes = 1;
                                        prev.active_started_at = Some(now);
                                        now
                                    }
                                };
                                prev.last_activity_at = now;
                                let span = now.duration_since(started);
                                if (prev.busy_changes >= BUSY_MIN_CHANGES
                                    && span >= BUSY_MIN_DURATION)
                                    || (prev.busy_changes >= BUSY_BURST_CHANGES
                                        && span >= BUSY_BURST_DURATION)
                                {
                                    prev.was_busy = true;
                                    prev.notified_idle = false;
                                }
                            } else if prev.was_busy {
                                // AI agent already entered active work and is streaming its final lines:
                                // keep the settle timer anchored until real non-chrome output stops.
                                prev.last_activity_at = now;
                            }
                        }
                    } else if was_working && !actively_working {
                        // Just transitioned out of active work: anchor settle timer at `now`.
                        prev.last_activity_at = now;
                    }
                }
            } else {
                let mut tr = TrackedSession {
                    server_host: server_host.to_string(),
                    session_id: s.id.clone(),
                    title: title.clone(),
                    agent: agent.clone(),
                    waiting: is_waiting,
                    working: actively_working,
                    question_sig: q_sig,
                    error_sig: err_sig,
                    exited: s.exited,
                    last_updated_ms: s.updated,
                    last_preview_hash: preview_hash,
                    last_preview_line: last_line.clone(),
                    active_started_at: if actively_working { Some(now) } else { None },
                    last_activity_at: now,
                    busy_changes: 0,
                    was_busy: actively_working,
                    notified_idle: !actively_working,
                    last_alert_at: None,
                    last_bell_at: None,
                    last_done_or_exit_at: None,
                    last_typing_at: None,
                };
                if is_initialized && is_waiting {
                    tr.last_alert_at = Some(now);
                    events.push(SessionNotification {
                        session_id: s.id.clone(),
                        server_host: server_host.to_string(),
                        title,
                        agent,
                        kind: NotificationKind::Question,
                        detail: detected_question.or_else(|| non_empty(&last_line)),
                    });
                }
                self.sessions.insert(key, tr);
            }
        }

        let prefix = format!("{server_host}:");
        self.sessions
            .retain(|k, _| !k.starts_with(&prefix) || seen_keys.contains(k));
        self.initialized_servers.insert(server_host.to_string());
        events
    }

    pub fn poll_completed(&mut self, now: Instant) -> Vec<SessionNotification> {
        let mut events = Vec::new();
        for tr in self.sessions.values_mut() {
            if tr.exited || tr.waiting || tr.working || !tr.was_busy || tr.notified_idle {
                continue;
            }
            if now.duration_since(tr.last_activity_at) < IDLE_DONE_QUIET {
                continue;
            }
            tr.was_busy = false;
            tr.notified_idle = true;
            tr.active_started_at = None;
            tr.busy_changes = 0;

            let cooled = tr
                .last_alert_at
                .map(|t| now.duration_since(t) >= SESSION_ALERT_COOLDOWN)
                .unwrap_or(true);
            if !cooled {
                continue;
            }
            tr.last_alert_at = Some(now);
            tr.last_done_or_exit_at = Some(now);
            events.push(SessionNotification {
                session_id: tr.session_id.clone(),
                server_host: tr.server_host.clone(),
                title: tr.title.clone(),
                agent: tr.agent.clone(),
                kind: NotificationKind::Completed,
                detail: non_empty(tr.last_preview_line.as_str()),
            });
        }
        events
    }

    /// Records local user keyboard/paste/scroll input so composing a prompt (without Enter)
    /// never makes preview echoes look like an active agent run that fires a false `DONE` alert.
    pub fn record_user_input(
        &mut self,
        server_host: &str,
        session_id: &str,
        submitted: bool,
        now: Instant,
    ) {
        let key = format!("{server_host}:{session_id}");
        if let Some(tr) = self.sessions.get_mut(&key) {
            if submitted {
                tr.last_typing_at = None;
            } else {
                tr.last_typing_at = Some(now);
                if !tr.working {
                    tr.was_busy = false;
                    tr.notified_idle = true;
                    tr.active_started_at = None;
                    tr.busy_changes = 0;
                }
            }
        }
    }

    pub fn record_terminal_alert(
        &mut self,
        server_host: &str,
        session_id: &str,
        title: &str,
        agent: &str,
        custom_body: Option<String>,
        now: Instant,
    ) -> Option<SessionNotification> {
        let key = format!("{server_host}:{session_id}");
        let cleaned = custom_body.as_deref().and_then(clean_excerpt);
        let mut kind = classify_terminal_alert(cleaned.as_deref());

        if let Some(tr) = self.sessions.get_mut(&key) {
            // If the agent is still mid-task (e.g. step 4/6), downgrade non-urgent alerts to
            // a silent visual checkpoint (`Bell`) and preserve `was_busy` so real completion still alerts!
            if tr.working && matches!(kind, NotificationKind::Completed | NotificationKind::Bell) {
                kind = NotificationKind::Bell;
            }
            if matches!(kind, NotificationKind::Bell) {
                // If an agent just stopped spinning and is settling toward real `Completed`,
                // suppress bare BEL so it doesn't flash a redundant checkpoint before `DONE`.
                if cleaned.is_none() && tr.was_busy && !tr.working {
                    return None;
                }
                if tr
                    .last_bell_at
                    .map(|t| now.duration_since(t) < TERMINAL_ALERT_COOLDOWN)
                    .unwrap_or(false)
                {
                    return None;
                }
                // Silent bells use their own cooldown so they NEVER swallow a real Done/Question alert.
                tr.last_bell_at = Some(now);
            } else {
                if tr
                    .last_alert_at
                    .map(|t| now.duration_since(t) < TERMINAL_ALERT_COOLDOWN)
                    .unwrap_or(false)
                {
                    return None;
                }
                tr.was_busy = false;
                tr.notified_idle = true;
                tr.active_started_at = None;
                tr.busy_changes = 0;
                if matches!(kind, NotificationKind::Completed | NotificationKind::Stalled) {
                    tr.last_done_or_exit_at = Some(now);
                }
                tr.last_alert_at = Some(now);
            }
        }

        let fallback_detail = self
            .sessions
            .get(&key)
            .and_then(|tr| non_empty(tr.last_preview_line.as_str()));

        Some(SessionNotification {
            session_id: session_id.to_string(),
            server_host: server_host.to_string(),
            title: title.to_string(),
            agent: agent.to_string(),
            kind,
            detail: cleaned.or(fallback_detail),
        })
    }
}

fn classify_terminal_alert(body: Option<&str>) -> NotificationKind {
    let Some(text) = body else {
        return NotificationKind::Bell;
    };
    let low = text.to_lowercase();
    if low.contains('?')
        || low.contains("approv")
        || low.contains("permission")
        || low.contains("waiting")
        || low.contains("input")
        || low.contains("confirm")
        || low.contains("question")
        || low.contains("вопрос")
        || low.contains("подтверд")
    {
        NotificationKind::Question
    } else if low.contains("error")
        || low.contains("failed")
        || low.contains("rate limit")
        || low.contains("quota")
        || low.contains("stalled")
        || low.contains("stopped")
        || low.contains("crash")
        || low.contains("ошибк")
        || low.contains("встал")
    {
        NotificationKind::Stalled
    } else if low.contains("done")
        || low.contains("finish")
        || low.contains("complet")
        || low.contains("ready")
        || low.contains("готов")
        || low.contains("заверш")
    {
        NotificationKind::Completed
    } else {
        NotificationKind::Bell
    }
}

/// Identifies TUI footer / status-bar chrome lines (e.g. `CTX 41% | Gem 5h...`, `▸ WORK | ...`)
/// so status clock ticks don't trigger fake busy transitions or pollute notification details.
pub fn is_status_chrome_line(line: &str) -> bool {
    let t = line.trim();
    if t.len() < 2 {
        return true;
    }
    if t.chars().all(|c| {
        matches!(
            c,
            '─' | '═' | '━' | '-' | '_' | '│' | '╭' | '╮' | '╰' | '╯' | ' ' | '█' | '▌' | '▏'
        )
    }) {
        return true;
    }
    // Bare shell / agent prompt line (`>`, `❯`, `> █`, `$ `)
    let stripped_prompt = t.trim_start_matches(['>', '❯', '$', '%', ' ']);
    if stripped_prompt.is_empty()
        || stripped_prompt
            .chars()
            .all(|c| matches!(c, '█' | '▌' | '▏' | '▯' | ' ' | '|'))
    {
        return true;
    }

    let low = t.to_lowercase();
    let is_pipe_hud = t.matches('|').count() >= 2
        && (low.contains("model:")
            || low.contains("ctx")
            || low.contains("tokens")
            || low.contains("elapsed")
            || low.contains("cost")
            || low.contains('%')
            || low.contains("session:")
            || low.contains("mode:"));
    is_pipe_hud
        || low.contains("[omc#")
        || low.starts_with("└ tip:")
        || low.starts_with("tip:")
        || low.contains("? for shortcuts")
        || low.contains("ctrl+b to run")
        || (low.starts_with("ctx ") && (low.contains('%') || low.contains('|')))
        || low.contains("gem 5h")
        || low.contains("gem wk")
        || low.contains("claude/gpt")
        || low.starts_with("▸ work")
        || low.starts_with("▸ plan")
        || low.starts_with("▸ chat")
        || low.starts_with("▸ auto")
        || low.contains("esc to interrupt")
        || low.contains("ctrl+o to expand")
        || low.contains("ctrl+c to stop")
        || low.contains("ctrl+c to interrupt")
        || low.contains("shift+tab to")
        || low.contains("bypass permissions")
        || low.contains("auto-compact")
        || (low.starts_with("[!] claude ") && low.contains("update"))
}

/// Detects whether an agent CLI (`agy`, `claude`, `codex`, `gemini`, etc.) is still actively
/// running a task / step / tool call, preventing premature "Done" alerts on mid-work pauses.
pub fn is_actively_working(preview: &[String]) -> bool {
    let tail_start = preview.len().saturating_sub(14);
    let tail = &preview[tail_start..];
    let mut has_steps_checklist = false;
    let mut has_pending_step = false;

    for raw in tail {
        let t = raw.trim();
        if t.is_empty() {
            continue;
        }
        // Any Braille spinner glyph (⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏⣾⣽⣻⢿⡿⣟⣯⣷⣿) = active spinner!
        if t.chars().any(|c| ('\u{2800}'..='\u{28ff}').contains(&c)) {
            return true;
        }
        let low = t.to_lowercase();
        // Claude Code / CLI starburst & quarter-circle active spinners (`✽ Simmering…`, `✻ Reading…`).
        // Finished summaries (`✻ Baked for 1m 2s`) have no ellipsis and must NOT match as active.
        if let Some(first) = t.chars().next() {
            if matches!(
                first,
                '✢' | '✳' | '✶' | '✻' | '✽' | '◐' | '◓' | '◑' | '◒'
            ) && (t.contains('…')
                || t.contains("...")
                || low.contains("esc to interrupt")
                || low.contains("ctrl+b to run"))
            {
                return true;
            }
        }
        if low.starts_with("▸ work")
            || low.contains("▸ work |")
            || low.contains("esc to interrupt")
            || low.contains("ctrl+b to run in background")
            || low.contains("ctrl+c to stop")
            || low.contains("ctrl+c to interrupt")
        {
            return true;
        }
        if low.contains(" steps") && low.contains('/') {
            has_steps_checklist = true;
            // Check for `N/M steps` where N < M (e.g., `4/6 steps · Reading file...`)
            if let Some(slash_idx) = low.find('/') {
                let left: String = low[..slash_idx]
                    .chars()
                    .rev()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                let right: String = low[slash_idx + 1..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let (Ok(cur), Ok(tot)) = (left.parse::<u32>(), right.parse::<u32>()) {
                    if tot > 0 && cur < tot {
                        return true;
                    }
                }
            }
        }
        if t.starts_with("● ")
            || t.starts_with("○ ")
            || t.starts_with("└ ●")
            || t.starts_with("└ ○")
        {
            has_pending_step = true;
        }
        const ACTIVE_GERUNDS: &[&str] = &[
            "reading file...",
            "writing file...",
            "editing file...",
            "searching...",
            "thinking...",
            "reasoning...",
            "working...",
            "generating...",
            "executing...",
            "running command",
            "compiling...",
            "building...",
            "testing...",
            "analyzing...",
            "exploring...",
            "installing...",
        ];
        if ACTIVE_GERUNDS.iter().any(|g| low.contains(g)) {
            return true;
        }
    }

    has_steps_checklist && has_pending_step
}

/// Detects unexpected agent errors / rate limits / crashes when the agent has stopped working.
pub fn detect_stalled_error(preview: &[String]) -> Option<String> {
    let lines: Vec<&str> = preview
        .iter()
        .map(|s| s.trim())
        .filter(|s| !is_status_chrome_line(s))
        .collect();
    if lines.is_empty() {
        return None;
    }
    let tail_start = lines.len().saturating_sub(8);
    let tail = &lines[tail_start..];

    const ERROR_PATTERNS: &[&str] = &[
        "rate limit",
        "quota exceeded",
        "insufficient_quota",
        "exceeded your current quota",
        "too many requests",
        "429 ",
        "api error",
        "overloaded_error",
        "internal server error",
        "502 bad gateway",
        "503 service unavailable",
        "authentication failed",
        "fatal:",
        "unhandled exception",
        "traceback (most recent",
        "panic:",
        "request failed",
        "connection refused",
        "connection lost",
        "stopped unexpectedly",
    ];

    for &line in tail.iter().rev() {
        let low = line.to_lowercase();
        if ERROR_PATTERNS.iter().any(|p| low.contains(p)) {
            if let Some(ex) = clean_excerpt(line) {
                return Some(ex);
            }
        }
    }
    None
}

pub fn detect_question_prompt(preview: &[String]) -> Option<String> {
    let lines: Vec<&str> = preview
        .iter()
        .map(|s| s.trim())
        .filter(|s| !is_status_chrome_line(s))
        .collect();
    if lines.is_empty() {
        return None;
    }
    let tail_start = lines.len().saturating_sub(8);
    let tail = &lines[tail_start..];
    let joined_low = tail.join("\n").to_lowercase();

    const DIRECT_PATTERNS: &[&str] = &[
        "(y/n)",
        "[y/n]",
        "[y/n/a]",
        "awaiting approval",
        "waiting for approval",
        "allow this action",
        "do you want to proceed",
        "do you want to ",
        "would you like to ",
        "yes, allow",
        "allow once",
        "allow always",
        "proceed?",
        "continue?",
        "confirm?",
        "approve?",
        "login to openai?",
        "enter passphrase",
        "password for ",
        "press enter to continue",
        "enter to select",
        "esc to cancel",
        "select an option",
        "choose an option",
        "use arrow keys",
        "↑/↓ to navigate",
        "tab to toggle",
        "подтвердите",
        "продолжить?",
        "выберите вариант",
        "разрешить?",
    ];

    if !DIRECT_PATTERNS.iter().any(|p| joined_low.contains(p)) {
        return None;
    }

    for &line in tail.iter().rev() {
        let low = line.to_lowercase();
        let is_footer_hint = low.contains("enter to select")
            || low.contains("esc to cancel")
            || low.contains("↑/↓ to navigate")
            || low.contains("use arrow keys")
            || low.contains("tab to toggle");
        if !is_footer_hint {
            if let Some(ex) = clean_excerpt(line) {
                return Some(ex);
            }
        }
    }
    tail.last().and_then(|l| clean_excerpt(l))
}

pub fn extract_osc_notification(data: &str) -> Option<String> {
    let bytes = data.as_bytes();
    let mut i = 0;
    let mut last_msg: Option<String> = None;

    while i + 3 < bytes.len() {
        if bytes[i] == 0x1b && bytes[i + 1] == b']' {
            let start = i + 2;
            let mut end = start;
            let mut next_i = bytes.len();
            while end < bytes.len() {
                if bytes[end] == 0x07 {
                    next_i = end + 1;
                    break;
                }
                if bytes[end] == 0x1b && end + 1 < bytes.len() && bytes[end + 1] == b'\\' {
                    next_i = end + 2;
                    break;
                }
                end += 1;
            }
            if end < bytes.len() {
                if let Ok(payload) = std::str::from_utf8(&bytes[start..end]) {
                    if let Some(rest) = payload.strip_prefix("9;") {
                        if !rest.starts_with("4;") && !rest.trim().is_empty() {
                            if let Some(ex) = clean_excerpt(rest) {
                                last_msg = Some(ex);
                            }
                        }
                    } else if let Some(rest) = payload.strip_prefix("777;notify;") {
                        let mut parts = rest.splitn(2, ';');
                        let title = parts.next().unwrap_or("").trim();
                        let body = parts.next().unwrap_or("").trim();
                        let combined = match (title.is_empty(), body.is_empty()) {
                            (false, false) => format!("{title}: {body}"),
                            (false, true) => title.to_string(),
                            (true, false) => body.to_string(),
                            (true, true) => String::new(),
                        };
                        if let Some(ex) = clean_excerpt(&combined) {
                            last_msg = Some(ex);
                        }
                    } else if let Some(rest) = payload.strip_prefix("99;") {
                        if let Some((_, body)) = rest.split_once(';') {
                            if let Some(ex) = clean_excerpt(body) {
                                last_msg = Some(ex);
                            }
                        }
                    }
                }
                i = next_i;
                continue;
            }
        }
        i += 1;
    }

    last_msg
}

fn last_meaningful_line(preview: &[String]) -> Option<String> {
    preview.iter().rev().find_map(|line| {
        if is_status_chrome_line(line) {
            return None;
        }
        clean_excerpt(line.trim())
    })
}

fn clean_excerpt(s: &str) -> Option<String> {
    let compact: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.is_empty() {
        return None;
    }
    let truncated: String = compact.chars().take(120).collect();
    if compact.chars().count() > 120 {
        Some(format!("{truncated}…"))
    } else {
        Some(truncated)
    }
}

fn non_empty(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn hash_preview(preview: &[String]) -> u64 {
    let mut h = DefaultHasher::new();
    for line in preview {
        if !is_status_chrome_line(line) {
            line.trim().hash(&mut h);
        }
    }
    h.finish()
}

fn hash_str(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundPreset {
    Chime,
    Bell,
    Ping,
    Retro,
    Subtle,
}

impl SoundPreset {
    pub fn from_key(key: &str) -> Self {
        match key.trim().to_ascii_lowercase().as_str() {
            "bell" => Self::Bell,
            "ping" => Self::Ping,
            "retro" => Self::Retro,
            "subtle" => Self::Subtle,
            _ => Self::Chime,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Chime => "chime",
            Self::Bell => "bell",
            Self::Ping => "ping",
            Self::Retro => "retro",
            Self::Subtle => "subtle",
        }
    }
}

/// Synthesizes a clean 16-bit PCM mono WAV (44.1 kHz) alert in the chosen preset & volume.
/// Zero audio crate dependencies required.
pub fn synthesize_chime_wav(kind: NotificationKind) -> Vec<u8> {
    synthesize_chime_wav_with(kind, SoundPreset::Chime, 0.75)
}

pub fn synthesize_chime_wav_with(
    kind: NotificationKind,
    preset: SoundPreset,
    volume: f32,
) -> Vec<u8> {
    const SAMPLE_RATE: u32 = 44_100;
    let gain = volume.clamp(0.0, 1.0);
    // (start_sec, duration_sec, freq_hz, rel_vol)
    let notes: &[(f32, f32, f32, f32)] = match (preset, kind) {
        (SoundPreset::Chime, NotificationKind::Question) => &[
            (0.00, 0.16, 659.25, 0.50),
            (0.12, 0.30, 987.77, 0.56),
        ],
        (SoundPreset::Chime, NotificationKind::Completed) => &[
            (0.00, 0.16, 523.25, 0.44),
            (0.09, 0.18, 659.25, 0.46),
            (0.18, 0.34, 783.99, 0.52),
        ],
        (SoundPreset::Chime, NotificationKind::Stalled | NotificationKind::Exited) => &[
            (0.00, 0.18, 392.00, 0.48),
            (0.14, 0.30, 293.66, 0.50),
        ],
        (SoundPreset::Chime, NotificationKind::Bell) => &[
            (0.00, 0.22, 880.00, 0.42),
            (0.02, 0.18, 1318.51, 0.18),
        ],
        (SoundPreset::Bell, NotificationKind::Question) => &[
            (0.00, 0.34, 1046.50, 0.48),
            (0.06, 0.36, 1318.51, 0.38),
        ],
        (SoundPreset::Bell, NotificationKind::Completed) => &[
            (0.00, 0.38, 880.00, 0.46),
            (0.08, 0.42, 1318.51, 0.44),
        ],
        (SoundPreset::Bell, _) => &[
            (0.00, 0.28, 587.33, 0.46),
            (0.12, 0.32, 440.00, 0.42),
        ],
        (SoundPreset::Ping, NotificationKind::Question) => &[(0.00, 0.18, 1174.66, 0.50)],
        (SoundPreset::Ping, NotificationKind::Completed) => &[
            (0.00, 0.12, 987.77, 0.44),
            (0.08, 0.20, 1479.98, 0.46),
        ],
        (SoundPreset::Ping, _) => &[
            (0.00, 0.12, 523.25, 0.46),
            (0.10, 0.18, 392.00, 0.46),
        ],
        (SoundPreset::Retro, NotificationKind::Question) => &[
            (0.00, 0.08, 587.33, 0.42),
            (0.08, 0.08, 880.00, 0.44),
            (0.16, 0.14, 1174.66, 0.46),
        ],
        (SoundPreset::Retro, NotificationKind::Completed) => &[
            (0.00, 0.07, 523.25, 0.40),
            (0.07, 0.07, 659.25, 0.42),
            (0.14, 0.07, 783.99, 0.44),
            (0.21, 0.16, 1046.50, 0.46),
        ],
        (SoundPreset::Retro, _) => &[
            (0.00, 0.09, 392.00, 0.44),
            (0.09, 0.18, 261.63, 0.44),
        ],
        (SoundPreset::Subtle, NotificationKind::Question) => &[
            (0.00, 0.07, 740.00, 0.30),
            (0.07, 0.09, 987.77, 0.28),
        ],
        (SoundPreset::Subtle, NotificationKind::Completed) => &[
            (0.00, 0.08, 660.00, 0.28),
        ],
        (SoundPreset::Subtle, _) => &[
            (0.00, 0.08, 440.00, 0.30),
            (0.08, 0.10, 349.23, 0.28),
        ],
    };

    let total_sec = notes
        .iter()
        .map(|(s, d, _, _)| s + d)
        .fold(0.0f32, f32::max)
        + 0.04;
    let num_samples = (total_sec * SAMPLE_RATE as f32) as usize;
    let mut mix = vec![0.0f32; num_samples];
    let decay_k = match preset {
        SoundPreset::Bell => 3.0,
        SoundPreset::Ping => 6.8,
        SoundPreset::Subtle => 9.5,
        _ => 4.2,
    };

    for &(start, dur, freq, vol) in notes {
        let start_idx = (start * SAMPLE_RATE as f32) as usize;
        let len = (dur * SAMPLE_RATE as f32) as usize;
        let attack = (0.005 * SAMPLE_RATE as f32).max(1.0);
        for i in 0..len {
            let idx = start_idx + i;
            if idx >= num_samples {
                break;
            }
            let t = i as f32 / SAMPLE_RATE as f32;
            let env = if (i as f32) < attack {
                (i as f32) / attack
            } else {
                let p = (i as f32 - attack) / (len as f32 - attack).max(1.0);
                (-decay_k * p).exp() * (1.0 - p * 0.15)
            };
            let w = 2.0 * std::f32::consts::PI * freq * t;
            let wave = match preset {
                SoundPreset::Retro => {
                    let sq = if w.sin() >= 0.0 { 0.65 } else { -0.65 };
                    0.55 * sq + 0.45 * w.sin()
                }
                SoundPreset::Bell => w.sin() + 0.35 * (2.76 * w).sin() + 0.14 * (5.40 * w).sin(),
                SoundPreset::Ping => w.sin() + 0.12 * (2.0 * w).sin(),
                SoundPreset::Subtle => w.sin(),
                SoundPreset::Chime => w.sin() + 0.28 * (2.0 * w).sin() + 0.10 * (3.0 * w).sin(),
            };
            mix[idx] += wave * env * vol * gain * 0.85;
        }
    }

    let data_bytes = (num_samples * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    for s in mix {
        let clamped = s.clamp(-0.98, 0.98);
        let pcm = (clamped * i16::MAX as f32) as i16;
        wav.extend_from_slice(&pcm.to_le_bytes());
    }
    wav
}

fn cached_chime_path(kind: NotificationKind, preset: SoundPreset, volume: f32) -> Option<PathBuf> {
    let slug = match kind {
        NotificationKind::Question => "question",
        NotificationKind::Completed => "completed",
        NotificationKind::Stalled | NotificationKind::Exited => "exited",
        NotificationKind::Bell => "bell",
    };
    let vol_pct = (volume.clamp(0.0, 1.0) * 100.0).round() as u8;
    let path = std::env::temp_dir().join(format!(
        "srv-sfx-{slug}-{}-{vol_pct}-v2.wav",
        preset.key()
    ));
    if path.is_file() {
        return Some(path);
    }
    let wav = synthesize_chime_wav_with(kind, preset, volume);
    let tmp = std::env::temp_dir().join(format!(
        "srv-sfx-{slug}-{}-{vol_pct}-{}.tmp",
        preset.key(),
        std::process::id()
    ));
    if std::fs::write(&tmp, &wav).is_ok() {
        if std::fs::rename(&tmp, &path).is_ok() {
            return Some(path);
        }
        let _ = std::fs::remove_file(&tmp);
    }
    if std::fs::write(&path, &wav).is_ok() {
        Some(path)
    } else {
        None
    }
}

fn should_play_sound_now() -> bool {
    static LAST_PLAYED_MS: AtomicU64 = AtomicU64::new(0);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let prev = LAST_PLAYED_MS.load(Ordering::Relaxed);
    if now_ms.saturating_sub(prev) < GLOBAL_SOUND_COOLDOWN_MS {
        return false;
    }
    LAST_PLAYED_MS
        .compare_exchange(prev, now_ms, Ordering::Relaxed, Ordering::Relaxed)
        .is_ok()
}

pub fn play_notification_sound_with(
    kind: NotificationKind,
    preset: SoundPreset,
    volume: f32,
    bypass_cooldown: bool,
) {
    if volume <= 0.01 {
        return;
    }
    if !bypass_cooldown && (!kind.should_play_sound() || !should_play_sound_now()) {
        return;
    }
    std::thread::spawn(move || {
        let Some(wav_path) = cached_chime_path(kind, preset, volume) else {
            return;
        };
        play_wav_blocking(&wav_path, kind);
    });
}

#[cfg(target_os = "linux")]
fn play_wav_blocking(wav_path: &std::path::Path, kind: NotificationKind) {
    use std::process::{Command, Stdio};

    let path_str = wav_path.to_string_lossy();
    let players: &[(&str, &[&str])] = &[
        ("pw-play", &[path_str.as_ref()]),
        ("paplay", &[path_str.as_ref()]),
        ("aplay", &["-q", path_str.as_ref()]),
        (
            "ffplay",
            &["-nodisp", "-autoexit", "-loglevel", "quiet", path_str.as_ref()],
        ),
    ];
    for (bin, args) in players {
        if let Ok(status) = Command::new(bin)
            .args(*args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        {
            if status.success() {
                return;
            }
        }
    }
    let sound_id = match kind {
        NotificationKind::Question => "dialog-information",
        NotificationKind::Completed => "complete",
        NotificationKind::Stalled | NotificationKind::Exited => "dialog-warning",
        NotificationKind::Bell => "bell",
    };
    let _ = Command::new("canberra-gtk-play")
        .args(["-i", sound_id])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(target_os = "macos")]
fn play_wav_blocking(wav_path: &std::path::Path, _kind: NotificationKind) {
    use std::process::{Command, Stdio};
    let _ = Command::new("afplay")
        .arg(wav_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(target_os = "windows")]
fn play_wav_blocking(wav_path: &std::path::Path, _kind: NotificationKind) {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "winmm")]
    extern "system" {
        fn PlaySoundW(psz_sound: *const u16, hmod: isize, fdw_sound: u32) -> i32;
    }

    const SND_SYNC: u32 = 0x0000;
    const SND_NODEFAULT: u32 = 0x0002;
    const SND_FILENAME: u32 = 0x0002_0000;

    let wide: Vec<u16> = wav_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let _ = PlaySoundW(wide.as_ptr(), 0, SND_FILENAME | SND_SYNC | SND_NODEFAULT);
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn play_wav_blocking(_wav_path: &std::path::Path, _kind: NotificationKind) {}

#[cfg(target_os = "linux")]
fn resolve_notification_icon() -> String {
    if let Ok(home) = std::env::var("HOME") {
        let user_icon =
            PathBuf::from(home).join(".local/share/icons/hicolor/512x512/apps/srv-desktop.png");
        if user_icon.is_file() {
            return user_icon.to_string_lossy().to_string();
        }
    }
    let sys_icon = PathBuf::from("/usr/share/icons/hicolor/512x512/apps/srv-desktop.png");
    if sys_icon.is_file() {
        return sys_icon.to_string_lossy().to_string();
    }
    "srv-desktop".to_string()
}

/// Fallback OS notification used ONLY on Wayland when the SRV window is unfocused
/// (on X11 and Windows, SRV renders its own native floating GPUI overlay window instead).
pub fn dispatch_os_fallback(ev: &SessionNotification, suppress_os_sound: bool) {
    let (tag, default_msg, timeout_ms) = match ev.kind {
        NotificationKind::Question => ("Question", "needs your input", 9000),
        NotificationKind::Completed => ("Done", "finished working", 6000),
        NotificationKind::Stalled => ("Stopped", "hit an error and stopped", 7000),
        NotificationKind::Exited => ("Stopped", "session ended", 6000),
        NotificationKind::Bell => ("Checkpoint", "updated progress", 4500),
    };
    let summary = format!("SRV · {} — {tag}", ev.server_host);
    let label = if ev.title.is_empty() {
        ev.agent.clone()
    } else if ev.agent.is_empty() || ev.title.eq_ignore_ascii_case(&ev.agent) {
        ev.title.clone()
    } else {
        format!("{} ({})", ev.title, ev.agent)
    };
    let body = match ev.detail.as_deref() {
        Some(detail) if !detail.is_empty() => format!("{label}: {detail}"),
        _ => format!("{label} {default_msg}"),
    };
    let kind = ev.kind;

    std::thread::spawn(move || {
        let mut n = notify_rust::Notification::new();
        n.summary(&summary)
            .body(&body)
            .appname("SRV Desktop")
            .timeout(notify_rust::Timeout::Milliseconds(timeout_ms));

        #[cfg(target_os = "linux")]
        {
            n.icon(&resolve_notification_icon());
            n.urgency(match kind {
                NotificationKind::Question | NotificationKind::Stalled => {
                    notify_rust::Urgency::Critical
                }
                _ => notify_rust::Urgency::Normal,
            });
            n.hint(notify_rust::Hint::Category(match kind {
                NotificationKind::Question => "im.received".into(),
                NotificationKind::Completed => "transfer.complete".into(),
                NotificationKind::Stalled | NotificationKind::Exited => "device.removed".into(),
                NotificationKind::Bell => "im.received".into(),
            }));
            if suppress_os_sound {
                n.hint(notify_rust::Hint::SuppressSound(true));
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (kind, suppress_os_sound);
        }

        let _ = n.show();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_session(
        id: &str,
        name: &str,
        agent: &str,
        waiting: bool,
        exited: bool,
        updated: i64,
        preview: &[&str],
    ) -> SessionInfo {
        SessionInfo {
            id: id.into(),
            name: name.into(),
            agent: agent.into(),
            dir: "/root/app".into(),
            host: String::new(),
            cols: 120,
            rows: 40,
            worker: String::new(),
            started: 1000,
            updated,
            exited,
            shell: agent == "shell",
            shared: false,
            read_only: false,
            can_share: false,
            share_read_only: false,
            preview: preview.iter().map(|s| (*s).to_string()).collect(),
            waiting,
            revision: "1".into(),
        }
    }

    #[test]
    fn suppresses_initial_storm_per_server_and_fires_on_question_and_exit() {
        let mut notifier = SessionNotifier::new();
        let t0 = Instant::now();

        let s1 = make_session("s1", "API", "claude", true, false, 1000, &["Allow? (y/n)"]);
        assert!(notifier.update("srv1", &[s1.clone()], t0).is_empty());

        let s2 = make_session("s2", "Web", "codex", true, false, 1000, &["Proceed?"]);
        assert!(notifier.update("srv2", &[s2], t0).is_empty());

        assert!(notifier
            .update("srv1", &[s1], t0 + Duration::from_secs(1))
            .is_empty());

        let running = make_session("s1", "API", "claude", false, false, 2000, &["Compiling..."]);
        assert!(notifier
            .update("srv1", &[running], t0 + Duration::from_secs(2))
            .is_empty());

        let asking = make_session(
            "s1",
            "API",
            "claude",
            false,
            false,
            3000,
            &[
                "Which database should we use?",
                "❯ 1. PostgreSQL",
                "  2. SQLite",
                "Enter to select · Esc to cancel",
            ],
        );
        let evs = notifier.update("srv1", &[asking], t0 + Duration::from_secs(3));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].kind, NotificationKind::Question);
        assert!(evs[0].kind.should_play_sound());
        assert!(evs[0].detail.as_deref().unwrap_or("").contains("SQLite"));

        let exited = make_session("s1", "API", "claude", false, true, 4000, &["Done."]);
        let evs = notifier.update("srv1", &[exited], t0 + Duration::from_secs(10));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].kind, NotificationKind::Exited);
    }

    #[test]
    fn suppresses_false_done_on_mid_work_checkpoints_and_strips_ctx_footer() {
        let mut notifier = SessionNotifier::new();
        let t0 = Instant::now();

        let idle = make_session(
            "s1",
            "suka",
            "agy",
            false,
            false,
            1000,
            &[
                "Ready to help.",
                "────────────────────────────────────────",
                "> █",
                "CTX ─────── 41% (544k/1.0M) | Gem 5h ── 30% ↺29m",
            ],
        );
        assert!(notifier.update("srv1", &[idle], t0).is_empty());

        // Status bar timer ticks (29m -> 28m -> 27m) while idle MUST NOT trigger Done!
        for (i, mins) in [28, 27, 26].iter().enumerate() {
            let tick = make_session(
                "s1",
                "suka",
                "agy",
                false,
                false,
                2000 + (i as i64) * 1500,
                &[
                    "Ready to help.",
                    "────────────────────────────────────────",
                    "> █",
                    &format!("CTX ─────── 41% (544k/1.0M) | Gem 5h ── 30% ↺{mins}m"),
                ],
            );
            assert!(notifier
                .update("srv1", &[tick], t0 + Duration::from_secs(2 + i as u64 * 2))
                .is_empty());
        }
        assert!(notifier.poll_completed(t0 + Duration::from_secs(14)).is_empty());

        // Agent actively working on step 4/6 (exact pattern from user's screenshot!)
        let mid_step = make_session(
            "s1",
            "suka",
            "agy",
            false,
            false,
            20000,
            &[
                "● Explored 1 file (Icon.tsx) (ctrl+o to expand)",
                "⣿ 4/6 steps · Reading file...",
                "  └ ✓ Create universal AI hub module",
                "    ● Verify gates, build, and runtime render",
                "    ○ Commit, push, deploy, and verify live",
                "▸ WORK | Gemini 4 Neon (XHigh) | /",
                "CTX ─────── 41% (544k/1.0M) | Gem 5h ── 30% ↺25m",
            ],
        );
        assert!(notifier
            .update("srv1", &[mid_step], t0 + Duration::from_secs(20))
            .is_empty());

        // Even after 12 seconds thinking on step 4/6, MUST NOT fire Completed!
        assert!(notifier.poll_completed(t0 + Duration::from_secs(32)).is_empty());

        // Terminal checkpoint bell mid-work MUST be visual-only (no sound) and MUST NOT cancel final Done!
        let chk = notifier
            .record_terminal_alert(
                "srv1",
                "s1",
                "suka",
                "agy",
                Some("Step 4/6 complete".into()),
                t0 + Duration::from_secs(33),
            )
            .expect("checkpoint visual event");
        assert_eq!(chk.kind, NotificationKind::Bell);
        assert!(!chk.kind.should_play_sound());

        // Now agent genuinely finishes all work & returns to clean idle prompt
        let finished = make_session(
            "s1",
            "suka",
            "agy",
            false,
            false,
            40000,
            &[
                "Deployed live and verified all gates pass.",
                "────────────────────────────────────────",
                "> █",
                "CTX ─────── 44% (560k/1.0M) | Gem 5h ── 28% ↺22m",
            ],
        );
        assert!(notifier
            .update("srv1", &[finished], t0 + Duration::from_secs(40))
            .is_empty());

        let done = notifier.poll_completed(t0 + Duration::from_secs(46));
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].kind, NotificationKind::Completed);
        assert!(done[0].kind.should_play_sound());
        assert_eq!(
            done[0].detail.as_deref(),
            Some("Deployed live and verified all gates pass.")
        );

        // If session exits 3 seconds after Completed, MUST NOT fire duplicate Exited alert!
        let exited_soon = make_session("s1", "suka", "agy", false, true, 49000, &["Bye"]);
        assert!(notifier
            .update("srv1", &[exited_soon], t0 + Duration::from_secs(49))
            .is_empty());
    }

    #[test]
    fn fires_stalled_with_sound_when_agent_hits_error_and_stops() {
        let mut notifier = SessionNotifier::new();
        let t0 = Instant::now();

        let working = make_session("s1", "API", "claude", false, false, 1000, &["⠋ Running tests..."]);
        assert!(notifier.update("srv1", &[working], t0).is_empty());

        let errored = make_session(
            "s1",
            "API",
            "claude",
            false,
            false,
            5000,
            &[
                "API Error: 429 Too Many Requests — rate limit exceeded",
                "> ",
            ],
        );
        let evs = notifier.update("srv1", &[errored], t0 + Duration::from_secs(5));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].kind, NotificationKind::Stalled);
        assert!(evs[0].kind.should_play_sound());
        assert!(evs[0].detail.as_deref().unwrap_or("").contains("429"));
        // Must not ALSO emit Completed after Stalled!
        assert!(notifier.poll_completed(t0 + Duration::from_secs(15)).is_empty());
    }

    #[test]
    fn suppresses_false_done_while_user_is_typing_prompt_without_submitting() {
        let mut notifier = SessionNotifier::new();
        let t0 = Instant::now();

        let idle = make_session(
            "s1",
            "alo",
            "claude",
            false,
            false,
            1000,
            &[
                "Ready.",
                "❯ ",
                "[!] claude 2.1.334 - paste: ! claude update",
            ],
        );
        assert!(notifier.update("srv1", &[idle], t0).is_empty());

        // User types a prompt over 5 seconds (without pressing Enter) -> server preview echoes each chunk.
        for (i, draft) in [
            "❯ я просто в claude",
            "❯ я просто в claude пишу",
            "❯ я просто в claude пишу запрос",
        ]
        .iter()
        .enumerate()
        {
            let step_t = t0 + Duration::from_secs(1 + i as u64 * 2);
            notifier.record_user_input("srv1", "s1", false, step_t);
            let echoed = make_session(
                "s1",
                "alo",
                "claude",
                false,
                false,
                2000 + (i as i64) * 2000,
                &[
                    "Ready.",
                    draft,
                    "[!] claude 2.1.334 - paste: ! claude update",
                ],
            );
            assert!(notifier
                .update("srv1", &[echoed], step_t + Duration::from_millis(800))
                .is_empty());
        }

        // User pauses typing to think — MUST NOT fire a false `DONE` notification!
        assert!(notifier.poll_completed(t0 + Duration::from_secs(12)).is_empty());

        // Once user presses Enter and agent runs + finishes, real `DONE` fires cleanly.
        notifier.record_user_input("srv1", "s1", true, t0 + Duration::from_secs(13));
        let work1 = make_session("s1", "alo", "claude", false, false, 14000, &["⠋ Reading files..."]);
        assert!(notifier.update("srv1", &[work1], t0 + Duration::from_secs(14)).is_empty());
        let done_view = make_session(
            "s1",
            "alo",
            "claude",
            false,
            false,
            18000,
            &[
                "Готово, поправил оба файла.",
                "❯ ",
                "[!] claude 2.1.334 - paste: ! claude update",
            ],
        );
        assert!(notifier.update("srv1", &[done_view], t0 + Duration::from_secs(18)).is_empty());
        let done = notifier.poll_completed(t0 + Duration::from_secs(24));
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].kind, NotificationKind::Completed);
        assert_eq!(done[0].detail.as_deref(), Some("Готово, поправил оба файла."));
    }

    #[test]
    fn ignores_omc_statusline_ticks_and_passive_idle_noise_on_agent() {
        let mut notifier = SessionNotifier::new();
        let t0 = Instant::now();

        let idle = make_session(
            "alo1",
            "alo",
            "claude",
            false,
            false,
            1000,
            &[
                "Готово, проверил логи.",
                "────────────────────────────────────────",
                "❯ ",
                "[OMC#5.8.6L] | Model: deepseek-v4.1-flash | elapsed: 12s",
            ],
        );
        assert!(notifier.update("srv1", &[idle], t0).is_empty());

        // Continuous OMC statusline ticks and passive idle redraws while chat is idle MUST NEVER trigger DONE.
        for (i, line) in [
            "[OMC#5.8.6L] | Model: deepseek-v4.1-flash | elapsed: 14s",
            "[OMC#5.8.6L] | Model: deepseek-v4.1-flash | elapsed: 16s",
            "Some random plugin banner refresh",
            "Another passive redraw line",
        ]
        .iter()
        .enumerate()
        {
            let tick = make_session(
                "alo1",
                "alo",
                "claude",
                false,
                false,
                2000 + (i as i64) * 1500,
                &[
                    "Готово, проверил логи.",
                    "────────────────────────────────────────",
                    "❯ ",
                    line,
                ],
            );
            assert!(notifier
                .update("srv1", &[tick], t0 + Duration::from_secs(2 + i as u64 * 2))
                .is_empty());
        }
        assert!(notifier.poll_completed(t0 + Duration::from_secs(20)).is_empty());
    }

    #[test]
    fn claude_starburst_spinner_fires_done_and_bare_bell_does_not_swallow_it() {
        let mut notifier = SessionNotifier::new();
        let t0 = Instant::now();

        let idle = make_session("alo1", "alo", "claude", false, false, 1000, &["❯ "]);
        assert!(notifier.update("srv1", &[idle], t0).is_empty());

        // Claude Code active starburst spinner (non-Braille) above a multi-line OMC footer.
        let working = make_session(
            "alo1",
            "alo",
            "claude",
            false,
            false,
            2000,
            &[
                "✽ Simmering… (12s · ↓ 450 tokens)",
                "────────────────────────────────────────",
                "❯ ",
                "────────────────────────────────────────",
                "[OMC#5.8.6L] | Model: claude-opus-4-6 | elapsed: 12s",
            ],
        );
        assert!(notifier.update("srv1", &[working], t0 + Duration::from_secs(2)).is_empty());

        // Mid-work bare BEL must NOT block the upcoming Completed notification.
        let _ = notifier.record_terminal_alert(
            "srv1",
            "alo1",
            "alo",
            "claude",
            None,
            t0 + Duration::from_secs(4),
        );

        // Finished summary (`✻ Baked for 1m 2s` has no ellipsis -> NOT active) + real reply.
        let finished = make_session(
            "alo1",
            "alo",
            "claude",
            false,
            false,
            5000,
            &[
                "✻ Baked for 1m 2s",
                "Все тесты прошли, можно релизить.",
                "────────────────────────────────────────",
                "❯ ",
                "[OMC#5.8.6L] | Model: claude-opus-4-6 | elapsed: 62s",
            ],
        );
        assert!(notifier.update("srv1", &[finished], t0 + Duration::from_secs(5)).is_empty());

        // Bare BEL right after finishing must not steal or cancel Completed.
        assert!(notifier
            .record_terminal_alert("srv1", "alo1", "alo", "claude", None, t0 + Duration::from_secs(6))
            .is_none());

        // OMC footer ticking after finish must NOT reset the settle timer!
        let footer_tick = make_session(
            "alo1",
            "alo",
            "claude",
            false,
            false,
            7000,
            &[
                "✻ Baked for 1m 2s",
                "Все тесты прошли, можно релизить.",
                "────────────────────────────────────────",
                "❯ ",
                "[OMC#5.8.6L] | Model: claude-opus-4-6 | elapsed: 64s",
            ],
        );
        assert!(notifier.update("srv1", &[footer_tick], t0 + Duration::from_secs(7)).is_empty());

        let done = notifier.poll_completed(t0 + Duration::from_secs(9));
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].kind, NotificationKind::Completed);
        assert_eq!(
            done[0].detail.as_deref(),
            Some("Все тесты прошли, можно релизить.")
        );
    }

    #[test]
    fn shell_session_still_detects_sustained_command_completion() {
        let mut notifier = SessionNotifier::new();
        let t0 = Instant::now();

        let idle = make_session("sh1", "build", "shell", false, false, 1000, &["$ "]);
        assert!(notifier.update("srv1", &[idle], t0).is_empty());

        let s1 = make_session("sh1", "build", "shell", false, false, 2000, &["Compiling a v1"]);
        let s2 = make_session("sh1", "build", "shell", false, false, 5000, &["Finished release"]);
        assert!(notifier.update("srv1", &[s1], t0 + Duration::from_secs(2)).is_empty());
        assert!(notifier.update("srv1", &[s2], t0 + Duration::from_secs(5)).is_empty());

        let done = notifier.poll_completed(t0 + Duration::from_secs(9));
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].kind, NotificationKind::Completed);
        assert_eq!(done[0].detail.as_deref(), Some("Finished release"));
    }

    #[test]
    fn parses_osc_notifications_and_ignores_conpty_progress() {
        assert_eq!(
            extract_osc_notification("ok\x1b]9;Task finished!\x07rest"),
            Some("Task finished!".into())
        );
        assert_eq!(extract_osc_notification("\x1b]9;4;1;50\x07"), None);
        assert_eq!(
            extract_osc_notification("\x1b]777;notify;Claude;Waiting for approval\x1b\\"),
            Some("Claude: Waiting for approval".into())
        );
        assert_eq!(
            extract_osc_notification("\x1b]99;i=1:d=0;Tests passed\x07"),
            Some("Tests passed".into())
        );
    }

    #[test]
    fn synthesizes_valid_non_silent_wav_for_every_kind() {
        for kind in [
            NotificationKind::Question,
            NotificationKind::Completed,
            NotificationKind::Stalled,
            NotificationKind::Exited,
            NotificationKind::Bell,
        ] {
            let wav = synthesize_chime_wav(kind);
            assert!(wav.len() > 4000);
            assert_eq!(&wav[0..4], b"RIFF");
            assert_eq!(&wav[8..12], b"WAVE");
            assert_eq!(&wav[36..40], b"data");
            let max_amp = wav[44..]
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs())
                .max()
                .unwrap_or(0);
            assert!(max_amp > 5000, "chime {kind:?} was too quiet: {max_amp}");
        }
    }

    #[test]
    fn synthesizes_all_sound_presets_and_respects_volume() {
        for preset in [
            SoundPreset::Chime,
            SoundPreset::Bell,
            SoundPreset::Ping,
            SoundPreset::Retro,
            SoundPreset::Subtle,
        ] {
            let loud = synthesize_chime_wav_with(NotificationKind::Completed, preset, 1.0);
            let quiet = synthesize_chime_wav_with(NotificationKind::Completed, preset, 0.2);
            let muted = synthesize_chime_wav_with(NotificationKind::Completed, preset, 0.0);
            let peak = |wav: &[u8]| {
                wav[44..]
                    .chunks_exact(2)
                    .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs())
                    .max()
                    .unwrap_or(0)
            };
            assert!(peak(&loud) > peak(&quiet), "preset {preset:?} loud <= quiet");
            assert!(peak(&quiet) > 100, "preset {preset:?} quiet too silent");
            assert_eq!(peak(&muted), 0, "preset {preset:?} muted not silent");
        }
    }
}
