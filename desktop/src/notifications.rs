use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::client::SessionInfo;

const BUSY_MIN_CHANGES: u32 = 2;
const BUSY_MIN_DURATION: Duration = Duration::from_secs(2);
const BUSY_BURST_CHANGES: u32 = 4;
const BUSY_BURST_DURATION: Duration = Duration::from_millis(1200);
const IDLE_DONE_QUIET: Duration = Duration::from_millis(3000);
const SHELL_BUSY_GAP: Duration = Duration::from_secs(6);
const USER_TYPING_ECHO_WINDOW: Duration = Duration::from_secs(4);
const ACTIVE_INPUT_QUESTION_SUPPRESS: Duration = Duration::from_secs(20);
const SESSION_ALERT_COOLDOWN: Duration = Duration::from_secs(6);
const TERMINAL_ALERT_COOLDOWN: Duration = Duration::from_secs(4);
const DONE_EXIT_DEDUP: Duration = Duration::from_secs(15);
const GLOBAL_SOUND_COOLDOWN_MS: u64 = 650;
const STILL_WAITING_NUDGE_AFTER: Duration = Duration::from_secs(90);
const ERROR_STREAK_WINDOW: Duration = Duration::from_secs(600);
const IDLE_RETURN_THRESHOLD: Duration = Duration::from_secs(45 * 60);
const RAGE_INPUT_WINDOW: Duration = Duration::from_secs(20);
const RAGE_INPUT_THRESHOLD: usize = 4;
const RAGE_INPUT_COOLDOWN: Duration = Duration::from_secs(75);
const QUICK_TASK_SECS: u64 = 20;
const MARATHON_TASK_SECS: u64 = 120;
const PCM_CACHE_MAX_ENTRIES: usize = 32;

/// Controls how talkative the Aperture Science / Facility Voice Announcer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AnnouncerVerbosity {
    /// Core actionable alerts only (Done, Question/Approval, Quota, Error, Exited).
    Focused = 0,
    /// Core alerts + major milestones & anomalies (Boot, Fleet, Offline, Rage Ctrl+C, Updates).
    Standard = 1,
    /// Full Aperture Science awareness (+ Idle return, New session, Waiting nudge, Reconnect).
    Full = 2,
}

impl AnnouncerVerbosity {
    pub fn from_key(key: &str) -> Self {
        match key.trim().to_ascii_lowercase().as_str() {
            "focused" | "quiet" | "minimal" => Self::Focused,
            "standard" | "balanced" | "normal" => Self::Standard,
            _ => Self::Full,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Focused => "focused",
            Self::Standard => "standard",
            Self::Full => "full",
        }
    }

    pub fn allows(self, cue: AnnouncerCue) -> bool {
        self >= cue.min_verbosity()
    }
}

/// 20 distinct real-world SRV lifecycle situations routed to specialized Aperture GLaDOS
/// voice categories (with smooth CESP v1.0 fallback for any third-party or custom pack).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnnouncerCue {
    Boot,
    BootLateNight,
    ReturnFromIdle,
    SessionSpawn,
    FleetLaunch,
    DoneQuick,
    DoneStandard,
    DoneMarathon,
    DoneStreak,
    NeedInput,
    NeedApproval,
    StillWaiting,
    RateLimitQuota,
    ErrorSingle,
    ErrorStreak,
    SessionExited,
    NodeOffline,
    NodeOnline,
    RageInput,
    UpdateReady,
}

impl AnnouncerCue {
    pub fn category_priority(self) -> &'static [&'static str] {
        match self {
            Self::Boot => &["srv.boot", "session.start"],
            Self::BootLateNight => &["srv.boot.night", "srv.boot", "session.start"],
            Self::ReturnFromIdle => &["srv.idle.return", "srv.boot", "session.start"],
            Self::SessionSpawn => &["srv.session.spawn", "task.acknowledge", "session.start"],
            Self::FleetLaunch => &["srv.fleet.launch", "srv.session.spawn", "session.start"],
            Self::DoneQuick => &["srv.done.quick", "task.complete", "task.acknowledge"],
            Self::DoneStandard => &["task.complete", "srv.done.quick", "task.acknowledge"],
            Self::DoneMarathon => &["srv.done.marathon", "task.complete"],
            Self::DoneStreak => &["srv.done.streak", "srv.done.marathon", "task.complete"],
            Self::NeedInput => &["input.required", "srv.approval", "session.start"],
            Self::NeedApproval => &["srv.approval", "input.required"],
            Self::StillWaiting => &["srv.waiting.nudge", "input.required"],
            Self::RateLimitQuota => &["resource.limit", "task.error"],
            Self::ErrorSingle => &["task.error", "resource.limit"],
            Self::ErrorStreak => &["srv.error.streak", "task.error", "user.spam"],
            Self::SessionExited => &["srv.session.exited", "task.error"],
            Self::NodeOffline => &["srv.node.offline", "task.error"],
            Self::NodeOnline => &["srv.node.online", "task.acknowledge", "session.start"],
            Self::RageInput => &["user.spam", "srv.error.streak", "task.error"],
            Self::UpdateReady => &["srv.update.ready", "task.complete", "session.start"],
        }
    }

    /// Strictly on-topic primary category pools merged into one shuffle-bag so every event
    /// always speaks situationally accurate lines (e.g. `NodeOffline` only uses connection-drop
    /// lines, never unrelated errors or sarcasm).
    pub fn diversity_pool(self) -> &'static [&'static str] {
        match self {
            Self::Boot => &["srv.boot"],
            Self::BootLateNight => &["srv.boot.night", "srv.boot"],
            Self::ReturnFromIdle => &["srv.idle.return"],
            Self::SessionSpawn => &["srv.session.spawn"],
            Self::FleetLaunch => &["srv.fleet.launch", "srv.session.spawn"],
            Self::DoneQuick => &["srv.done.quick", "task.complete"],
            Self::DoneStandard => &[
                "task.complete",
                "srv.done.quick",
                "srv.done.marathon",
                "srv.done.streak",
            ],
            Self::DoneMarathon => &["srv.done.marathon", "task.complete", "srv.done.streak"],
            Self::DoneStreak => &["srv.done.streak", "srv.done.marathon", "task.complete"],
            Self::NeedInput => &["input.required", "srv.approval", "srv.waiting.nudge"],
            Self::NeedApproval => &["srv.approval", "input.required"],
            Self::StillWaiting => &["srv.waiting.nudge"],
            Self::RateLimitQuota => &["resource.limit"],
            Self::ErrorSingle => &["task.error", "srv.error.streak"],
            Self::ErrorStreak => &["srv.error.streak", "task.error"],
            Self::SessionExited => &["srv.session.exited"],
            Self::NodeOffline => &["srv.node.offline"],
            Self::NodeOnline => &["srv.node.online"],
            Self::RageInput => &["user.spam"],
            Self::UpdateReady => &["srv.update.ready"],
        }
    }

    /// Optional low-probability (~12%) wildcard spice categories permitted ONLY on broad
    /// completion/error cues. Specific situational cues (`NodeOffline`, `NodeOnline`,
    /// `UpdateReady`, `RateLimitQuota`, `NeedApproval`, `StillWaiting`, etc.) return `&[]`
    /// so they stay 100% strictly on-topic.
    pub fn spice_categories(self) -> &'static [&'static str] {
        match self {
            Self::DoneStandard
            | Self::DoneQuick
            | Self::DoneMarathon
            | Self::DoneStreak
            | Self::ErrorSingle
            | Self::ErrorStreak
            | Self::ReturnFromIdle => &["srv.sarcasm"],
            _ => &[],
        }
    }

    pub fn fallback_kind(self) -> NotificationKind {
        match self {
            Self::NeedInput | Self::NeedApproval | Self::StillWaiting => NotificationKind::Question,
            Self::RateLimitQuota
            | Self::ErrorSingle
            | Self::ErrorStreak
            | Self::NodeOffline
            | Self::RageInput => NotificationKind::Stalled,
            Self::SessionExited => NotificationKind::Exited,
            Self::Boot
            | Self::BootLateNight
            | Self::ReturnFromIdle
            | Self::SessionSpawn
            | Self::FleetLaunch
            | Self::DoneQuick
            | Self::DoneStandard
            | Self::DoneMarathon
            | Self::DoneStreak
            | Self::NodeOnline
            | Self::UpdateReady => NotificationKind::Completed,
        }
    }

    pub fn from_kind(kind: NotificationKind) -> Self {
        match kind {
            NotificationKind::Question => Self::NeedInput,
            NotificationKind::Completed => Self::DoneStandard,
            NotificationKind::Stalled => Self::ErrorSingle,
            NotificationKind::Exited => Self::SessionExited,
            NotificationKind::Bell => Self::SessionSpawn,
        }
    }

    pub fn priority(self) -> u8 {
        match self {
            Self::ErrorStreak => 10,
            Self::RateLimitQuota | Self::NeedApproval => 9,
            Self::NeedInput | Self::RageInput => 8,
            Self::ErrorSingle | Self::SessionExited | Self::NodeOffline => 7,
            Self::DoneMarathon | Self::DoneStreak => 6,
            Self::StillWaiting | Self::UpdateReady => 5,
            Self::DoneStandard | Self::DoneQuick => 4,
            Self::FleetLaunch | Self::NodeOnline => 3,
            Self::Boot | Self::BootLateNight | Self::ReturnFromIdle => 2,
            Self::SessionSpawn => 1,
        }
    }

    pub fn min_verbosity(self) -> AnnouncerVerbosity {
        match self {
            Self::DoneQuick
            | Self::DoneStandard
            | Self::DoneMarathon
            | Self::DoneStreak
            | Self::NeedInput
            | Self::NeedApproval
            | Self::RateLimitQuota
            | Self::ErrorSingle
            | Self::ErrorStreak
            | Self::SessionExited
            | Self::NodeOffline
            | Self::NodeOnline => AnnouncerVerbosity::Focused,
            Self::Boot
            | Self::BootLateNight
            | Self::FleetLaunch
            | Self::RageInput
            | Self::UpdateReady => AnnouncerVerbosity::Standard,
            Self::ReturnFromIdle | Self::SessionSpawn | Self::StillWaiting => {
                AnnouncerVerbosity::Full
            }
        }
    }

    /// Minimum per-cue anti-spam cooldown in milliseconds (ignored when auditing in Settings).
    pub fn cooldown_ms(self) -> u64 {
        match self {
            Self::Boot | Self::BootLateNight => 300_000,
            Self::ReturnFromIdle => 180_000,
            Self::SessionSpawn => 90_000,
            Self::FleetLaunch => 20_000,
            Self::NodeOffline | Self::NodeOnline => 25_000,
            Self::StillWaiting => 60_000,
            Self::RageInput => 60_000,
            Self::UpdateReady => 60_000,
            _ => 900,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Boot => "Boot",
            Self::BootLateNight => "Late Night",
            Self::ReturnFromIdle => "AFK Return",
            Self::SessionSpawn => "Spawn",
            Self::FleetLaunch => "Fleet",
            Self::DoneQuick => "Quick Done",
            Self::DoneStandard => "Done",
            Self::DoneMarathon => "Marathon",
            Self::DoneStreak => "Streak",
            Self::NeedInput => "Question",
            Self::NeedApproval => "Approval",
            Self::StillWaiting => "Waiting Nudge",
            Self::RateLimitQuota => "Quota / 429",
            Self::ErrorSingle => "Error",
            Self::ErrorStreak => "Error Streak",
            Self::SessionExited => "Exited",
            Self::NodeOffline => "Node Offline",
            Self::NodeOnline => "Node Online",
            Self::RageInput => "Rage Ctrl+C",
            Self::UpdateReady => "Update Ready",
        }
    }
}

/// Returns `true` when the local clock is between 00:00 and 05:00 (for late-night GLaDOS boot lines).
pub fn is_late_night_now() -> bool {
    let hour = local_hour_24();
    hour < 5
}

fn local_hour_24() -> u32 {
    #[cfg(target_os = "linux")]
    {
        let now_sec = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as libc::time_t)
            .unwrap_or(0);
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let ptr = unsafe { libc::localtime_r(&now_sec, &mut tm) };
        if !ptr.is_null() && (0..24).contains(&tm.tm_hour) {
            return tm.tm_hour as u32;
        }
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    ((secs / 3600) % 24) as u32
}

pub fn boot_cue_for_now() -> AnnouncerCue {
    if is_late_night_now() {
        AnnouncerCue::BootLateNight
    } else {
        AnnouncerCue::Boot
    }
}

pub fn is_rate_limit_text(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    low.contains("rate limit")
        || low.contains("quota exceeded")
        || low.contains("insufficient_quota")
        || low.contains("exceeded your current quota")
        || low.contains("too many requests")
        || low.contains("429 ")
        || low.contains("http 429")
        || low.contains("overloaded_error")
        || low.contains("capacity limit")
}

pub fn is_approval_prompt_text(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    low.contains("approv")
        || low.contains("permission")
        || low.contains("allow this action")
        || low.contains("yes, allow")
        || low.contains("allow once")
        || low.contains("allow always")
        || low.contains("confirm")
        || low.contains("proceed?")
        || low.contains("passphrase")
        || low.contains("password for ")
        || low.contains("sudo")
        || low.contains("подтверд")
        || low.contains("разреш")
}

fn classify_completed_cue(elapsed_secs: Option<u64>) -> AnnouncerCue {
    match elapsed_secs {
        Some(s) if s >= MARATHON_TASK_SECS => AnnouncerCue::DoneMarathon,
        Some(s) if s < QUICK_TASK_SECS => AnnouncerCue::DoneQuick,
        _ => AnnouncerCue::DoneStandard,
    }
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionLiveStatus {
    /// Actively streaming PTY bytes or displaying an agent spinner / `▸ WORK` / `esc to interrupt`.
    Working,
    /// Waiting for user answer or approval (`WAIT`).
    Waiting,
    /// Stopped on an error / rate-limit / 429 (`ERR`).
    Stalled,
    /// Alive at prompt with no recent output (`idle` / `4m` / `2h`).
    Idle { idle_mins: u32 },
    /// Process exited.
    Exited,
}

pub fn format_idle_age(idle_mins: u32) -> String {
    if idle_mins == 0 {
        "idle".to_string()
    } else if idle_mins < 60 {
        format!("{idle_mins}m")
    } else {
        let h = idle_mins / 60;
        if h < 24 {
            format!("{h}h")
        } else {
            format!("{}d", h / 24)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionNotification {
    pub session_id: String,
    pub server_host: String,
    pub title: String,
    pub agent: String,
    pub kind: NotificationKind,
    pub cue: AnnouncerCue,
    pub detail: Option<String>,
    /// Elapsed active work time in seconds when known (used for Apple × Game magnitude tiers).
    pub elapsed_secs: Option<u64>,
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
    last_content_change_at: Option<Instant>,
    busy_changes: u32,
    was_busy: bool,
    notified_idle: bool,
    last_alert_at: Option<Instant>,
    last_bell_at: Option<Instant>,
    last_done_or_exit_at: Option<Instant>,
    last_typing_at: Option<Instant>,
    last_input_at: Option<Instant>,
    waiting_since: Option<Instant>,
    waiting_nudged: bool,
    consecutive_errors: u32,
    last_error_at: Option<Instant>,
}

/// Tracks per-server, per-session lifecycle transitions across all connected nodes:
/// - Question vs Approval prompt detection + unanswered `StillWaiting` nudge after 90s
/// - Active work / mid-step checkpoint suppression (never fires false Done while agent spins/steps)
/// - Task completion magnitude (`DoneQuick` / `DoneStandard` / `DoneMarathon`)
/// - Rate-limit/quota (`RateLimitQuota`), single error (`ErrorSingle`), consecutive `ErrorStreak`, & `SessionExited`
/// - Global AFK idle return (`ReturnFromIdle`) & rapid Ctrl+C burst (`RageInput`)
/// - Live terminal BEL & OSC 9/777/99 alerts (silent visual checkpoints vs sound-worthy events)
#[derive(Debug, Default)]
pub struct SessionNotifier {
    initialized_servers: HashSet<String>,
    sessions: HashMap<String, TrackedSession>,
    last_user_interaction_at: Option<Instant>,
    interrupt_times: VecDeque<Instant>,
    last_rage_at: Option<Instant>,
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
                        let elapsed_secs = prev
                            .active_started_at
                            .map(|t| now.duration_since(t).as_secs());
                        prev.was_busy = false;
                        prev.notified_idle = true;
                        prev.active_started_at = None;
                        prev.busy_changes = 0;
                        prev.waiting_since = None;
                        prev.waiting_nudged = false;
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
                                cue: AnnouncerCue::SessionExited,
                                detail: non_empty(prev.last_preview_line.as_str()),
                                elapsed_secs,
                            });
                        }
                    } else if is_waiting {
                        let elapsed_secs = prev
                            .active_started_at
                            .map(|t| now.duration_since(t).as_secs());
                        // Alert ONLY ONCE per waiting episode (`!was_waiting`). Never re-fire while
                        // staying inside a multi-question wizard, moving ↑/↓ options, or typing into
                        // custom answer inputs (`> 3. ...`), and suppress rapid back-to-back flickers
                        // while the user is actively interacting with this session.
                        let recently_interacted = prev
                            .last_input_at
                            .is_some_and(|t| now.duration_since(t) < ACTIVE_INPUT_QUESTION_SUPPRESS);
                        let cooled = prev
                            .last_alert_at
                            .map(|t| now.duration_since(t) >= SESSION_ALERT_COOLDOWN)
                            .unwrap_or(true);
                        let new_question = !was_waiting && !recently_interacted && cooled;
                        prev.was_busy = false;
                        prev.notified_idle = true;
                        prev.active_started_at = None;
                        prev.busy_changes = 0;
                        if new_question {
                            let detail = detected_question.or_else(|| non_empty(&last_line));
                            let cue = if detail
                                .as_deref()
                                .is_some_and(is_approval_prompt_text)
                            {
                                AnnouncerCue::NeedApproval
                            } else {
                                AnnouncerCue::NeedInput
                            };
                            prev.last_alert_at = Some(now);
                            prev.waiting_since = Some(now);
                            prev.waiting_nudged = false;
                            events.push(SessionNotification {
                                session_id: s.id.clone(),
                                server_host: server_host.to_string(),
                                title,
                                agent,
                                kind: NotificationKind::Question,
                                cue,
                                detail,
                                elapsed_secs,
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
                        prev.waiting_since = None;
                        prev.waiting_nudged = false;
                    } else if let Some(err_detail) = detected_error {
                        let elapsed_secs = prev
                            .active_started_at
                            .map(|t| now.duration_since(t).as_secs());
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
                        prev.waiting_since = None;
                        prev.waiting_nudged = false;
                        if new_error {
                            let streak_alive = prev
                                .last_error_at
                                .is_some_and(|t| now.duration_since(t) <= ERROR_STREAK_WINDOW);
                            prev.consecutive_errors = if streak_alive {
                                prev.consecutive_errors.saturating_add(1)
                            } else {
                                1
                            };
                            prev.last_error_at = Some(now);
                            let cue = if is_rate_limit_text(&err_detail) {
                                AnnouncerCue::RateLimitQuota
                            } else if prev.consecutive_errors >= 2 {
                                AnnouncerCue::ErrorStreak
                            } else {
                                AnnouncerCue::ErrorSingle
                            };
                            prev.last_alert_at = Some(now);
                            prev.last_done_or_exit_at = Some(now);
                            events.push(SessionNotification {
                                session_id: s.id.clone(),
                                server_host: server_host.to_string(),
                                title,
                                agent,
                                kind: NotificationKind::Stalled,
                                cue,
                                detail: Some(err_detail),
                                elapsed_secs,
                            });
                        }
                    } else if !s.exited && content_changed {
                        prev.waiting_since = None;
                        prev.waiting_nudged = false;
                        let from_user_typing = prev
                            .last_typing_at
                            .map(|t| now.duration_since(t) < USER_TYPING_ECHO_WINDOW)
                            .unwrap_or(false);
                        if !from_user_typing {
                            prev.last_content_change_at = Some(now);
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
                        prev.waiting_since = None;
                        prev.waiting_nudged = false;
                    } else if !is_waiting {
                        prev.waiting_since = None;
                        prev.waiting_nudged = false;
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
                    last_content_change_at: None,
                    busy_changes: 0,
                    was_busy: actively_working,
                    notified_idle: !actively_working,
                    last_alert_at: None,
                    last_bell_at: None,
                    last_done_or_exit_at: None,
                    last_typing_at: None,
                    last_input_at: None,
                    waiting_since: if is_waiting { Some(now) } else { None },
                    waiting_nudged: false,
                    consecutive_errors: 0,
                    last_error_at: None,
                };
                if is_initialized && is_waiting {
                    let detail = detected_question.or_else(|| non_empty(&last_line));
                    let cue = if detail.as_deref().is_some_and(is_approval_prompt_text) {
                        AnnouncerCue::NeedApproval
                    } else {
                        AnnouncerCue::NeedInput
                    };
                    tr.last_alert_at = Some(now);
                    events.push(SessionNotification {
                        session_id: s.id.clone(),
                        server_host: server_host.to_string(),
                        title,
                        agent,
                        kind: NotificationKind::Question,
                        cue,
                        detail,
                        elapsed_secs: None,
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

    /// Returns the coarse live status of a session (open OR closed!) so the sidebar immediately
    /// distinguishes `RUN` / `WAIT` / `ERR` / `idle 14m` / `exit` without opening the tab.
    pub fn live_status(
        &self,
        server_host: &str,
        session: &SessionInfo,
        open_pane_energy: Option<f32>,
        now: Instant,
        now_epoch_ms: i64,
    ) -> SessionLiveStatus {
        if session.exited {
            return SessionLiveStatus::Exited;
        }
        let key = format!("{server_host}:{}", session.id);
        let tr = self.sessions.get(&key);
        let is_waiting = session.waiting || tr.is_some_and(|t| t.waiting);
        if is_waiting {
            return SessionLiveStatus::Waiting;
        }
        let explicit_ready = is_explicitly_ready(&session.preview);
        let preview_working = tr
            .map(|t| t.working || t.was_busy)
            .unwrap_or_else(|| is_actively_working(&session.preview));
        let recent_output = !explicit_ready
            && tr.is_some_and(|t| {
                t.last_content_change_at
                    .is_some_and(|at| now.saturating_duration_since(at) < Duration::from_secs(6))
            });
        if preview_working || open_pane_energy.is_some_and(|e| e > 0.04) || recent_output {
            return SessionLiveStatus::Working;
        }
        let is_stalled = tr
            .map(|t| t.error_sig != 0)
            .unwrap_or_else(|| detect_stalled_error(&session.preview).is_some());
        if is_stalled {
            return SessionLiveStatus::Stalled;
        }
        let idle_mins = if session.updated > 0 {
            let updated_ms = if session.updated > 1_000_000_000_000 {
                session.updated
            } else {
                session.updated.saturating_mul(1000)
            };
            let delta_ms = now_epoch_ms.saturating_sub(updated_ms).max(0);
            (delta_ms / 60_000).min(u32::MAX as i64) as u32
        } else {
            tr.map(|t| (now.saturating_duration_since(t.last_activity_at).as_secs() / 60) as u32)
                .unwrap_or(0)
        };
        SessionLiveStatus::Idle { idle_mins }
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
            let elapsed_secs = tr
                .active_started_at
                .map(|t| tr.last_activity_at.saturating_duration_since(t).as_secs());
            tr.was_busy = false;
            tr.notified_idle = true;
            tr.active_started_at = None;
            tr.busy_changes = 0;
            tr.consecutive_errors = 0;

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
                cue: classify_completed_cue(elapsed_secs),
                detail: non_empty(tr.last_preview_line.as_str()),
                elapsed_secs,
            });
        }
        events
    }

    /// Emits a single gentle `StillWaiting` nudge when an unanswered Question/Approval has sat
    /// untouched for >= 90s (fires at most once per waiting period; cancelled on any user input).
    pub fn poll_still_waiting(&mut self, now: Instant) -> Vec<SessionNotification> {
        let mut events = Vec::new();
        for tr in self.sessions.values_mut() {
            if tr.exited || !tr.waiting || tr.waiting_nudged {
                continue;
            }
            let Some(since) = tr.waiting_since else {
                continue;
            };
            if now.duration_since(since) < STILL_WAITING_NUDGE_AFTER {
                continue;
            }
            tr.waiting_nudged = true;
            events.push(SessionNotification {
                session_id: tr.session_id.clone(),
                server_host: tr.server_host.clone(),
                title: tr.title.clone(),
                agent: tr.agent.clone(),
                kind: NotificationKind::Question,
                cue: AnnouncerCue::StillWaiting,
                detail: Some("Still waiting for your response".to_string()),
                elapsed_secs: Some(now.duration_since(since).as_secs()),
            });
        }
        events
    }

    /// Records local user keyboard/paste/scroll input so composing a prompt (without Enter)
    /// never makes preview echoes look like an active agent run that fires a false `DONE` alert.
    /// Returns `Some(AnnouncerCue::ReturnFromIdle)` when returning after >= 45m of silence.
    pub fn record_user_input(
        &mut self,
        server_host: &str,
        session_id: &str,
        submitted: bool,
        now: Instant,
    ) -> Option<AnnouncerCue> {
        let returned_from_idle = self
            .last_user_interaction_at
            .is_some_and(|prev| now.duration_since(prev) >= IDLE_RETURN_THRESHOLD);
        self.last_user_interaction_at = Some(now);

        let key = format!("{server_host}:{session_id}");
        if let Some(tr) = self.sessions.get_mut(&key) {
            tr.last_input_at = Some(now);
            tr.waiting_since = None;
            tr.waiting_nudged = false;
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
        returned_from_idle.then_some(AnnouncerCue::ReturnFromIdle)
    }

    pub fn is_session_recently_interacted(
        &self,
        server_host: &str,
        session_id: &str,
        now: Instant,
    ) -> bool {
        let key = format!("{server_host}:{session_id}");
        self.sessions
            .get(&key)
            .and_then(|tr| tr.last_input_at)
            .is_some_and(|t| now.duration_since(t) < ACTIVE_INPUT_QUESTION_SUPPRESS)
    }

    /// Records a Ctrl+C / SIGINT interrupt. Fires `AnnouncerCue::RageInput` when 4+ rapid
    /// interrupts occur within 20s (subject to a 75s cooldown).
    pub fn record_interrupt(&mut self, now: Instant) -> Option<AnnouncerCue> {
        self.last_user_interaction_at = Some(now);
        while let Some(&front) = self.interrupt_times.front() {
            if now.duration_since(front) > RAGE_INPUT_WINDOW {
                self.interrupt_times.pop_front();
            } else {
                break;
            }
        }
        self.interrupt_times.push_back(now);
        if self.interrupt_times.len() >= RAGE_INPUT_THRESHOLD {
            let cooled = self
                .last_rage_at
                .is_none_or(|prev| now.duration_since(prev) >= RAGE_INPUT_COOLDOWN);
            if cooled {
                self.interrupt_times.clear();
                self.last_rage_at = Some(now);
                return Some(AnnouncerCue::RageInput);
            }
        }
        None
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

        let mut elapsed_secs = None;
        let mut err_streak = 0u32;
        if let Some(tr) = self.sessions.get_mut(&key) {
            let recently_interacted = tr
                .last_input_at
                .is_some_and(|t| now.duration_since(t) < ACTIVE_INPUT_QUESTION_SUPPRESS);
            // Suppress redundant Question / Bell OSC pings while the user is already actively
            // answering a prompt or navigating a multi-question wizard in this session.
            if matches!(kind, NotificationKind::Question | NotificationKind::Bell)
                && (tr.waiting || recently_interacted)
            {
                return None;
            }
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
                elapsed_secs = tr
                    .active_started_at
                    .map(|t| now.duration_since(t).as_secs());
                tr.was_busy = false;
                tr.notified_idle = true;
                tr.active_started_at = None;
                tr.busy_changes = 0;
                if matches!(kind, NotificationKind::Completed) {
                    tr.consecutive_errors = 0;
                } else if matches!(kind, NotificationKind::Stalled) {
                    let alive = tr
                        .last_error_at
                        .is_some_and(|t| now.duration_since(t) <= ERROR_STREAK_WINDOW);
                    tr.consecutive_errors = if alive {
                        tr.consecutive_errors.saturating_add(1)
                    } else {
                        1
                    };
                    tr.last_error_at = Some(now);
                    err_streak = tr.consecutive_errors;
                }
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
        let detail = cleaned.or(fallback_detail);
        let cue = match kind {
            NotificationKind::Question => {
                if detail.as_deref().is_some_and(is_approval_prompt_text) {
                    AnnouncerCue::NeedApproval
                } else {
                    AnnouncerCue::NeedInput
                }
            }
            NotificationKind::Completed => classify_completed_cue(elapsed_secs),
            NotificationKind::Stalled => {
                if detail.as_deref().is_some_and(is_rate_limit_text) {
                    AnnouncerCue::RateLimitQuota
                } else if err_streak >= 2 {
                    AnnouncerCue::ErrorStreak
                } else {
                    AnnouncerCue::ErrorSingle
                }
            }
            NotificationKind::Exited => AnnouncerCue::SessionExited,
            NotificationKind::Bell => AnnouncerCue::SessionSpawn,
        };

        Some(SessionNotification {
            session_id: session_id.to_string(),
            server_host: server_host.to_string(),
            title: title.to_string(),
            agent: agent.to_string(),
            kind,
            cue,
            detail,
            elapsed_secs,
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

/// Detects explicit idle/ready footer banners (e.g. Antigravity CLI `● READY │ ...`).
pub fn is_explicitly_ready(preview: &[String]) -> bool {
    let tail_start = preview.len().saturating_sub(6);
    for raw in &preview[tail_start..] {
        let low = raw.trim().to_lowercase();
        if low.starts_with("● ready")
            || low.starts_with("▸ ready")
            || low.contains("● ready │")
            || low.contains("● ready |")
            || low.contains("▸ ready │")
            || low.contains("▸ ready |")
        {
            return true;
        }
    }
    false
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
        // Skip Antigravity explicit READY status footer so `● READY` never looks like a pending step.
        if low.starts_with("● ready") || low.starts_with("▸ ready") {
            continue;
        }
        // Claude Code / CLI starburst & quarter-circle active spinners (`✽ Simmering…`, `✻ Reading…`).
        // Finished summaries (`✻ Baked for 1m 2s`) have no ellipsis and must NOT match as active.
        if let Some(first) = t.chars().next() {
            if matches!(
                first,
                '✢' | '✳' | '✶' | '✻' | '✽' | '◐' | '◓' | '◑' | '◒'
            ) && (t.contains('…')
                || t.contains("...")
                || low.contains("esc to interrupt")
                || low.contains("esc to cancel")
                || low.contains("ctrl+b to run"))
            {
                return true;
            }
        }
        if low.starts_with("▸ work")
            || low.contains("▸ work |")
            || low.contains("▸ work │")
            || low.contains("esc to interrupt")
            || low.contains("esc to cancel")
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
            "reading file…",
            "writing file...",
            "writing file…",
            "editing file...",
            "editing file…",
            "searching...",
            "searching…",
            "thinking...",
            "thinking…",
            "reasoning...",
            "reasoning…",
            "working...",
            "working…",
            "generating...",
            "generating…",
            "executing...",
            "executing…",
            "running command",
            "running…",
            "compiling...",
            "compiling…",
            "building...",
            "building…",
            "testing...",
            "testing…",
            "analyzing...",
            "analyzing…",
            "exploring...",
            "exploring…",
            "installing...",
            "installing…",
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

    let is_wizard_chrome = |line: &str| -> bool {
        let low = line.to_lowercase();
        let is_footer_hint = low.contains("enter to select")
            || low.contains("enter to submit")
            || low.contains("esc to cancel")
            || low.contains("↑/↓ to navigate")
            || low.contains("use arrow keys")
            || low.contains("tab to toggle")
            || low.contains("ctrl+g to edit");
        if is_footer_hint {
            return true;
        }
        let trimmed = line.trim_start_matches(['>', '❯', '•', '›', ' ']);
        let starts_numbered_choice = trimmed
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_digit())
            && trimmed
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .starts_with('.');
        let is_user_cursor_line = line.starts_with('>') || line.starts_with('❯');
        starts_numbered_choice || is_user_cursor_line
    };

    // 1. Prefer the actual question line ending in `?` (e.g. Claude AskUserQuestion header).
    for &line in tail.iter().rev() {
        if !is_wizard_chrome(line) && line.contains('?') {
            if let Some(ex) = clean_excerpt(line) {
                return Some(ex);
            }
        }
    }
    // 2. Otherwise pick the last non-chrome, non-choice prompt line.
    for &line in tail.iter().rev() {
        if !is_wizard_chrome(line) {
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
pub enum SoundCategory {
    Apple,
    Game,
    Classic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundPreset {
    // Apple × Game flagship fusion + Apple studio series
    TahoeTrophy,
    Glass,
    Marimba,
    TriTone,
    AiryTap,
    // Game-inspired synthesized series
    Cyberpunk,
    HalfLife,
    Portal,
    PsTrophy,
    MinecraftXp,
    ZeldaRpg,
    PipBoy,
    // Classic SRV presets (backward-compatible)
    Chime,
    Bell,
    Ping,
    Retro,
    Subtle,
}

impl SoundPreset {
    pub const ALL: &'static [Self] = &[
        Self::TahoeTrophy,
        Self::Glass,
        Self::Marimba,
        Self::TriTone,
        Self::AiryTap,
        Self::Cyberpunk,
        Self::HalfLife,
        Self::Portal,
        Self::PsTrophy,
        Self::MinecraftXp,
        Self::ZeldaRpg,
        Self::PipBoy,
        Self::Chime,
        Self::Bell,
        Self::Ping,
        Self::Retro,
        Self::Subtle,
    ];

    /// Curated SRV-fitting synthesized tones shown in Settings (drops off-theme arcade/RPG presets
    /// while keeping `ALL` and `from_key` 100% backward-compatible for existing configs).
    pub const VISIBLE: &'static [Self] = &[
        Self::TahoeTrophy,
        Self::Glass,
        Self::Marimba,
        Self::TriTone,
        Self::AiryTap,
        Self::Portal,
        Self::HalfLife,
        Self::Cyberpunk,
        Self::PipBoy,
        Self::Chime,
        Self::Ping,
        Self::Subtle,
    ];

    pub fn from_key(key: &str) -> Self {
        match key.trim().to_ascii_lowercase().as_str() {
            "tahoe-trophy" | "tahoetrophy" | "liquid-trophy" => Self::TahoeTrophy,
            "glass" => Self::Glass,
            "marimba" => Self::Marimba,
            "tri-tone" | "tritone" => Self::TriTone,
            "airy-tap" | "airytap" => Self::AiryTap,
            "cyberpunk" | "deus-ex" => Self::Cyberpunk,
            "half-life" | "halflife" | "hev" => Self::HalfLife,
            "portal" | "aperture" => Self::Portal,
            "ps-trophy" | "pstrophy" | "trophy" => Self::PsTrophy,
            "minecraft-xp" | "minecraft" | "xp" => Self::MinecraftXp,
            "zelda-rpg" | "zelda" | "rpg" => Self::ZeldaRpg,
            "pip-boy" | "pipboy" | "fallout" => Self::PipBoy,
            "chime" => Self::Chime,
            "bell" => Self::Bell,
            "ping" => Self::Ping,
            "retro" => Self::Retro,
            "subtle" => Self::Subtle,
            _ => Self::Glass,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::TahoeTrophy => "tahoe-trophy",
            Self::Glass => "glass",
            Self::Marimba => "marimba",
            Self::TriTone => "tri-tone",
            Self::AiryTap => "airy-tap",
            Self::Cyberpunk => "cyberpunk",
            Self::HalfLife => "half-life",
            Self::Portal => "portal",
            Self::PsTrophy => "ps-trophy",
            Self::MinecraftXp => "minecraft-xp",
            Self::ZeldaRpg => "zelda-rpg",
            Self::PipBoy => "pip-boy",
            Self::Chime => "chime",
            Self::Bell => "bell",
            Self::Ping => "ping",
            Self::Retro => "retro",
            Self::Subtle => "subtle",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::TahoeTrophy => "Tahoe Trophy",
            Self::Glass => "Glass",
            Self::Marimba => "Marimba",
            Self::TriTone => "Tri-Tone",
            Self::AiryTap => "Airy Tap",
            Self::Cyberpunk => "Cyberpunk",
            Self::HalfLife => "Half-Life HEV",
            Self::Portal => "Portal",
            Self::PsTrophy => "PS Trophy",
            Self::MinecraftXp => "Minecraft XP",
            Self::ZeldaRpg => "Zelda / RPG",
            Self::PipBoy => "Pip-Boy",
            Self::Chime => "Warm Chime",
            Self::Bell => "Soft Bell",
            Self::Ping => "Glass Ping",
            Self::Retro => "Arcade 8-Bit",
            Self::Subtle => "Quiet Tick",
        }
    }

    pub fn tagline(self) -> &'static str {
        match self {
            Self::TahoeTrophy => "Apple Liquid Glass × PS5 bloom",
            Self::Glass => "macOS crystal shimmer",
            Self::Marimba => "Warm wooden mallet",
            Self::TriTone => "Crisp three-note chime",
            Self::AiryTap => "Soft focus tap",
            Self::Cyberpunk => "Neon synth arpeggio",
            Self::HalfLife => "HEV suit telemetry",
            Self::Portal => "Aperture lab ping",
            Self::PsTrophy => "Major-7th achievement",
            Self::MinecraftXp => "Crystal orb cascade",
            Self::ZeldaRpg => "Quest clear fanfare",
            Self::PipBoy => "CRT click & tube chime",
            Self::Chime => "Harmonic triad",
            Self::Bell => "Metallic resonance",
            Self::Ping => "Bright crystal ping",
            Self::Retro => "Classic chiptune",
            Self::Subtle => "Minimal quiet tick",
        }
    }

    pub fn category(self) -> SoundCategory {
        match self {
            Self::TahoeTrophy | Self::Glass | Self::Marimba | Self::TriTone | Self::AiryTap => {
                SoundCategory::Apple
            }
            Self::Cyberpunk
            | Self::HalfLife
            | Self::Portal
            | Self::PsTrophy
            | Self::MinecraftXp
            | Self::ZeldaRpg
            | Self::PipBoy => SoundCategory::Game,
            Self::Chime | Self::Bell | Self::Ping | Self::Retro | Self::Subtle => {
                SoundCategory::Classic
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoleyLevel {
    Off,
    Subtle,
    Tactile,
}

impl FoleyLevel {
    pub fn from_key(key: &str) -> Self {
        match key.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "false" => Self::Off,
            "tactile" | "full" | "high" => Self::Tactile,
            _ => Self::Subtle,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Subtle => "subtle",
            Self::Tactile => "tactile",
        }
    }

    pub fn gain(self) -> f32 {
        match self {
            Self::Off => 0.0,
            Self::Subtle => 0.24,
            Self::Tactile => 0.44,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoleyEvent {
    DetentSnap,
    RingOpen,
    RingTick,
    RingConfirm,
    MissionToggle,
    QuickLookPop,
}

#[derive(Debug, Clone, Copy)]
enum Timbre {
    CrystalGlass,
    WoodMallet,
    AiryPluck,
    WarmSynth,
    SciFiChirp,
    TrophyPad,
    XpOrb,
    ChipLead,
    PipTube,
    MetallicBell,
}

#[derive(Debug, Clone, Copy)]
struct SynthVoice {
    start: f32,
    dur: f32,
    freq_start: f32,
    freq_end: f32,
    vol: f32,
    attack: f32,
    decay: f32,
    timbre: Timbre,
}

impl SynthVoice {
    const fn tone(
        start: f32,
        dur: f32,
        freq: f32,
        vol: f32,
        attack: f32,
        decay: f32,
        timbre: Timbre,
    ) -> Self {
        Self {
            start,
            dur,
            freq_start: freq,
            freq_end: freq,
            vol,
            attack,
            decay,
            timbre,
        }
    }

    const fn glide(
        start: f32,
        dur: f32,
        freq_start: f32,
        freq_end: f32,
        vol: f32,
        attack: f32,
        decay: f32,
        timbre: Timbre,
    ) -> Self {
        Self {
            start,
            dur,
            freq_start,
            freq_end,
            vol,
            attack,
            decay,
            timbre,
        }
    }
}

/// Synthesizes a 16-bit PCM mono WAV (44.1 kHz) alert in the default Apple Glass preset.
/// Zero external audio crate dependencies required.
#[cfg(test)]
pub fn synthesize_chime_wav(kind: NotificationKind) -> Vec<u8> {
    synthesize_chime_wav_with(kind, SoundPreset::Glass, 0.75)
}

#[allow(dead_code)]
pub fn synthesize_chime_wav_with(
    kind: NotificationKind,
    preset: SoundPreset,
    volume: f32,
) -> Vec<u8> {
    synthesize_chime_wav_with_streak(kind, preset, volume, 0)
}

/// Musical pentatonic pitch-ladder multiplier for consecutive agent completions (0..=4).
pub fn streak_pitch_multiplier(streak_step: u8) -> f32 {
    match streak_step.min(4) {
        0 => 1.0,
        1 => 1.0595, // +1 semitone (warm lift)
        2 => 1.1225, // +2 semitones (major 2nd)
        3 => 1.1892, // +3 semitones
        _ => 1.2599, // +4 semitones (major 3rd bloom)
    }
}

pub fn synthesize_chime_wav_with_streak(
    kind: NotificationKind,
    preset: SoundPreset,
    volume: f32,
    streak_step: u8,
) -> Vec<u8> {
    use NotificationKind as K;
    use SoundPreset as P;
    use Timbre::*;
    const SAMPLE_RATE: u32 = 44_100;
    const TWO_PI: f32 = std::f32::consts::TAU;
    let dt = 1.0 / SAMPLE_RATE as f32;
    let gain = volume.clamp(0.0, 1.0);
    let pitch_mult = if matches!(kind, K::Completed) {
        streak_pitch_multiplier(streak_step)
    } else {
        1.0
    };

    let (voices, reverb_wet): (&[SynthVoice], f32) = match (preset, kind) {
        // ── Apple Liquid Glass × PS5 Trophy Flagship ─────────────────────
        (P::TahoeTrophy, K::Question) => (
            &[
                // Soft incoming codec pulse + crystal glass harmonic bloom
                SynthVoice::tone(0.00, 0.20, 440.00, 0.22, 0.005, 5.2, TrophyPad),
                SynthVoice::glide(0.00, 0.16, 783.99, 880.00, 0.36, 0.003, 5.4, CrystalGlass),
                SynthVoice::tone(0.085, 0.32, 1318.51, 0.40, 0.003, 4.2, CrystalGlass),
                SynthVoice::tone(0.11, 0.36, 1760.00, 0.22, 0.005, 4.4, TrophyPad),
            ],
            0.30,
        ),
        (P::TahoeTrophy, K::Completed) => (
            &[
                // Apple crystal ping + lush major-9th PS5 trophy bloom with warm sub body
                SynthVoice::tone(0.00, 0.50, 261.63, 0.22, 0.012, 3.6, TrophyPad),
                SynthVoice::tone(0.00, 0.26, 1046.50, 0.36, 0.003, 5.0, CrystalGlass),
                SynthVoice::tone(0.035, 0.34, 1567.98, 0.36, 0.003, 4.4, CrystalGlass),
                SynthVoice::tone(0.06, 0.56, 523.25, 0.22, 0.014, 3.2, TrophyPad),
                SynthVoice::tone(0.075, 0.58, 659.25, 0.22, 0.015, 3.1, TrophyPad),
                SynthVoice::tone(0.09, 0.60, 783.99, 0.24, 0.015, 3.0, TrophyPad),
                SynthVoice::tone(0.105, 0.62, 1174.66, 0.26, 0.014, 2.9, CrystalGlass),
            ],
            0.34,
        ),
        (P::TahoeTrophy, K::Stalled | K::Exited) => (
            &[
                SynthVoice::tone(0.00, 0.26, 220.00, 0.24, 0.008, 4.8, TrophyPad),
                SynthVoice::tone(0.00, 0.22, 659.25, 0.36, 0.004, 5.0, CrystalGlass),
                SynthVoice::tone(0.11, 0.34, 493.88, 0.38, 0.005, 4.2, TrophyPad),
            ],
            0.24,
        ),
        (P::TahoeTrophy, K::Bell) => (
            &[
                SynthVoice::tone(0.00, 0.16, 1318.51, 0.30, 0.003, 6.8, CrystalGlass),
                SynthVoice::tone(0.02, 0.18, 1975.53, 0.18, 0.004, 6.4, CrystalGlass),
            ],
            0.22,
        ),

        // ── Apple Studio Series ──────────────────────────────────────────
        (P::Glass, K::Question) => (
            &[
                SynthVoice::tone(0.00, 0.24, 659.25, 0.28, 0.004, 4.8, CrystalGlass),
                SynthVoice::tone(0.00, 0.24, 1318.51, 0.42, 0.003, 5.2, CrystalGlass),
                SynthVoice::tone(0.09, 0.34, 1975.53, 0.44, 0.003, 4.4, CrystalGlass),
            ],
            0.24,
        ),
        (P::Glass, K::Completed) => (
            &[
                SynthVoice::tone(0.00, 0.30, 783.99, 0.36, 0.004, 4.6, CrystalGlass),
                SynthVoice::tone(0.045, 0.34, 1174.66, 0.38, 0.004, 4.2, CrystalGlass),
                SynthVoice::tone(0.095, 0.42, 1567.98, 0.42, 0.004, 3.8, CrystalGlass),
            ],
            0.26,
        ),
        (P::Glass, K::Stalled | K::Exited) => (
            &[
                SynthVoice::tone(0.00, 0.20, 880.00, 0.38, 0.004, 5.2, CrystalGlass),
                SynthVoice::tone(0.09, 0.22, 698.46, 0.38, 0.004, 5.0, CrystalGlass),
                SynthVoice::tone(0.18, 0.32, 587.33, 0.42, 0.005, 4.4, CrystalGlass),
            ],
            0.20,
        ),
        (P::Glass, K::Bell) => (
            &[SynthVoice::tone(0.00, 0.24, 1760.00, 0.36, 0.003, 5.8, CrystalGlass)],
            0.22,
        ),

        (P::Marimba, K::Question) => (
            &[
                SynthVoice::tone(0.00, 0.18, 523.25, 0.48, 0.002, 7.2, WoodMallet),
                SynthVoice::tone(0.10, 0.24, 783.99, 0.54, 0.002, 6.4, WoodMallet),
            ],
            0.16,
        ),
        (P::Marimba, K::Completed) => (
            &[
                SynthVoice::tone(0.00, 0.16, 523.25, 0.44, 0.002, 7.5, WoodMallet),
                SynthVoice::tone(0.07, 0.16, 659.25, 0.46, 0.002, 7.2, WoodMallet),
                SynthVoice::tone(0.14, 0.18, 783.99, 0.48, 0.002, 6.8, WoodMallet),
                SynthVoice::tone(0.21, 0.28, 1046.50, 0.52, 0.002, 5.6, WoodMallet),
            ],
            0.18,
        ),
        (P::Marimba, K::Stalled | K::Exited) => (
            &[
                SynthVoice::tone(0.00, 0.18, 659.25, 0.46, 0.002, 7.2, WoodMallet),
                SynthVoice::tone(0.09, 0.18, 523.25, 0.46, 0.002, 7.0, WoodMallet),
                SynthVoice::tone(0.18, 0.26, 440.00, 0.48, 0.002, 6.2, WoodMallet),
            ],
            0.14,
        ),
        (P::Marimba, K::Bell) => (
            &[SynthVoice::tone(0.00, 0.20, 783.99, 0.46, 0.002, 7.0, WoodMallet)],
            0.14,
        ),

        (P::TriTone, K::Question) => (
            &[
                SynthVoice::tone(0.00, 0.14, 1174.66, 0.40, 0.003, 6.2, CrystalGlass),
                SynthVoice::tone(0.095, 0.14, 1567.98, 0.42, 0.003, 6.0, CrystalGlass),
                SynthVoice::tone(0.19, 0.28, 1760.00, 0.46, 0.003, 4.8, CrystalGlass),
            ],
            0.20,
        ),
        (P::TriTone, K::Completed) => (
            &[
                SynthVoice::tone(0.00, 0.14, 1046.50, 0.40, 0.003, 6.0, CrystalGlass),
                SynthVoice::tone(0.10, 0.14, 1318.51, 0.42, 0.003, 5.8, CrystalGlass),
                SynthVoice::tone(0.20, 0.30, 1567.98, 0.46, 0.003, 4.6, CrystalGlass),
            ],
            0.22,
        ),
        (P::TriTone, K::Stalled | K::Exited) => (
            &[
                SynthVoice::tone(0.00, 0.14, 783.99, 0.42, 0.003, 6.0, CrystalGlass),
                SynthVoice::tone(0.10, 0.14, 698.46, 0.40, 0.003, 6.0, CrystalGlass),
                SynthVoice::tone(0.20, 0.26, 587.33, 0.44, 0.003, 5.0, CrystalGlass),
            ],
            0.18,
        ),
        (P::TriTone, K::Bell) => (
            &[SynthVoice::tone(0.00, 0.20, 1318.51, 0.38, 0.003, 6.2, CrystalGlass)],
            0.18,
        ),

        (P::AiryTap, K::Question) => (
            &[
                SynthVoice::glide(0.00, 0.09, 620.0, 760.0, 0.34, 0.003, 10.5, AiryPluck),
                SynthVoice::tone(0.075, 0.14, 932.33, 0.36, 0.003, 9.2, AiryPluck),
            ],
            0.10,
        ),
        (P::AiryTap, K::Completed) => (
            &[
                SynthVoice::glide(0.00, 0.11, 520.0, 680.0, 0.36, 0.003, 9.8, AiryPluck),
                SynthVoice::tone(0.03, 0.13, 1020.0, 0.22, 0.004, 10.5, AiryPluck),
            ],
            0.12,
        ),
        (P::AiryTap, K::Stalled | K::Exited) => (
            &[
                SynthVoice::glide(0.00, 0.10, 440.0, 340.0, 0.38, 0.003, 9.5, AiryPluck),
                SynthVoice::glide(0.09, 0.12, 340.0, 270.0, 0.34, 0.003, 9.0, AiryPluck),
            ],
            0.08,
        ),
        (P::AiryTap, K::Bell) => (
            &[SynthVoice::glide(0.00, 0.09, 700.0, 760.0, 0.32, 0.002, 11.0, AiryPluck)],
            0.08,
        ),

        // ── Game-Inspired Packs ──────────────────────────────────────────
        (P::Cyberpunk, K::Question) => (
            &[
                SynthVoice::tone(0.00, 0.28, 146.83, 0.26, 0.008, 4.5, WarmSynth),
                SynthVoice::glide(0.00, 0.14, 293.66, 440.00, 0.36, 0.004, 5.2, WarmSynth),
                SynthVoice::tone(0.09, 0.18, 587.33, 0.36, 0.004, 5.0, WarmSynth),
                SynthVoice::tone(0.16, 0.28, 739.99, 0.38, 0.005, 4.2, CrystalGlass),
            ],
            0.30,
        ),
        (P::Cyberpunk, K::Completed) => (
            &[
                SynthVoice::tone(0.00, 0.44, 110.00, 0.28, 0.010, 3.6, WarmSynth),
                SynthVoice::tone(0.00, 0.22, 440.00, 0.32, 0.005, 4.4, WarmSynth),
                SynthVoice::tone(0.065, 0.24, 554.37, 0.32, 0.005, 4.2, WarmSynth),
                SynthVoice::tone(0.13, 0.28, 659.25, 0.34, 0.005, 3.8, WarmSynth),
                SynthVoice::tone(0.19, 0.38, 987.77, 0.36, 0.006, 3.4, CrystalGlass),
            ],
            0.32,
        ),
        (P::Cyberpunk, K::Stalled | K::Exited) => (
            &[
                SynthVoice::tone(0.00, 0.28, 98.00, 0.30, 0.006, 4.5, WarmSynth),
                SynthVoice::glide(0.00, 0.15, 659.25, 493.88, 0.36, 0.003, 5.6, WarmSynth),
                SynthVoice::glide(0.13, 0.26, 440.00, 220.00, 0.40, 0.004, 4.6, WarmSynth),
            ],
            0.24,
        ),
        (P::Cyberpunk, K::Bell) => (
            &[SynthVoice::glide(0.00, 0.16, 880.0, 1174.66, 0.34, 0.003, 6.4, WarmSynth)],
            0.24,
        ),

        (P::HalfLife, K::Question) => (
            &[
                SynthVoice::tone(0.00, 0.075, 1396.91, 0.44, 0.002, 5.5, SciFiChirp),
                SynthVoice::tone(0.095, 0.095, 1760.00, 0.48, 0.002, 5.0, SciFiChirp),
            ],
            0.08,
        ),
        (P::HalfLife, K::Completed) => (
            &[
                SynthVoice::tone(0.00, 0.065, 1174.66, 0.40, 0.002, 5.8, SciFiChirp),
                SynthVoice::tone(0.075, 0.065, 1567.98, 0.42, 0.002, 5.5, SciFiChirp),
                SynthVoice::tone(0.15, 0.135, 2093.00, 0.46, 0.002, 4.8, SciFiChirp),
                SynthVoice::tone(0.15, 0.145, 587.33, 0.20, 0.003, 5.2, SciFiChirp),
            ],
            0.09,
        ),
        (P::HalfLife, K::Stalled | K::Exited) => (
            &[
                SynthVoice::tone(0.00, 0.085, 987.77, 0.44, 0.002, 5.0, SciFiChirp),
                SynthVoice::tone(0.095, 0.085, 659.25, 0.44, 0.002, 5.0, SciFiChirp),
                SynthVoice::tone(0.19, 0.085, 987.77, 0.42, 0.002, 5.0, SciFiChirp),
                SynthVoice::tone(0.285, 0.14, 659.25, 0.46, 0.002, 4.5, SciFiChirp),
            ],
            0.07,
        ),
        (P::HalfLife, K::Bell) => (
            &[SynthVoice::tone(0.00, 0.085, 1567.98, 0.42, 0.002, 6.2, SciFiChirp)],
            0.08,
        ),

        (P::Portal, K::Question) => (
            &[
                SynthVoice::tone(0.00, 0.16, 659.25, 0.38, 0.003, 5.5, SciFiChirp),
                SynthVoice::glide(0.07, 0.22, 987.77, 1318.51, 0.42, 0.003, 4.8, CrystalGlass),
            ],
            0.26,
        ),
        (P::Portal, K::Completed) => (
            &[
                SynthVoice::tone(0.00, 0.20, 880.00, 0.36, 0.003, 5.0, SciFiChirp),
                SynthVoice::tone(0.065, 0.24, 1108.73, 0.38, 0.003, 4.6, CrystalGlass),
                SynthVoice::tone(0.13, 0.32, 1318.51, 0.42, 0.003, 4.0, CrystalGlass),
                SynthVoice::tone(0.19, 0.34, 1760.00, 0.28, 0.006, 4.2, CrystalGlass),
            ],
            0.28,
        ),
        (P::Portal, K::Stalled | K::Exited) => (
            &[
                SynthVoice::glide(0.00, 0.20, 880.00, 440.00, 0.40, 0.004, 4.8, SciFiChirp),
                SynthVoice::glide(0.16, 0.26, 659.25, 329.63, 0.42, 0.004, 4.4, SciFiChirp),
            ],
            0.24,
        ),
        (P::Portal, K::Bell) => (
            &[SynthVoice::tone(0.00, 0.18, 1046.50, 0.38, 0.003, 6.0, SciFiChirp)],
            0.24,
        ),

        (P::PsTrophy, K::Question) => (
            &[
                SynthVoice::tone(0.00, 0.30, 739.99, 0.34, 0.006, 4.0, TrophyPad),
                SynthVoice::tone(0.08, 0.38, 1108.73, 0.38, 0.006, 3.6, TrophyPad),
                SynthVoice::tone(0.10, 0.28, 1479.98, 0.24, 0.004, 5.2, CrystalGlass),
            ],
            0.34,
        ),
        (P::PsTrophy, K::Completed) => (
            &[
                // Crisp initial trophy ping + radiant B-major-7th glassy bloom
                SynthVoice::tone(0.00, 0.24, 987.77, 0.34, 0.003, 5.4, CrystalGlass),
                SynthVoice::tone(0.025, 0.30, 1479.98, 0.34, 0.003, 4.8, CrystalGlass),
                SynthVoice::tone(0.04, 0.54, 493.88, 0.24, 0.016, 3.2, TrophyPad),
                SynthVoice::tone(0.05, 0.54, 622.25, 0.22, 0.018, 3.2, TrophyPad),
                SynthVoice::tone(0.06, 0.56, 739.99, 0.24, 0.018, 3.0, TrophyPad),
                SynthVoice::tone(0.075, 0.58, 932.33, 0.22, 0.020, 3.0, TrophyPad),
                SynthVoice::tone(0.09, 0.58, 987.77, 0.26, 0.018, 2.9, TrophyPad),
            ],
            0.36,
        ),
        (P::PsTrophy, K::Stalled | K::Exited) => (
            &[
                SynthVoice::tone(0.00, 0.24, 587.33, 0.32, 0.008, 4.4, TrophyPad),
                SynthVoice::tone(0.06, 0.26, 493.88, 0.32, 0.008, 4.2, TrophyPad),
                SynthVoice::tone(0.14, 0.34, 440.00, 0.36, 0.010, 3.8, TrophyPad),
            ],
            0.28,
        ),
        (P::PsTrophy, K::Bell) => (
            &[SynthVoice::tone(0.00, 0.28, 1479.98, 0.36, 0.004, 4.6, CrystalGlass)],
            0.30,
        ),

        (P::MinecraftXp, K::Question) => (
            &[
                SynthVoice::glide(0.00, 0.17, 1046.50, 1072.0, 0.42, 0.002, 6.2, XpOrb),
                SynthVoice::glide(0.085, 0.22, 1396.91, 1430.0, 0.46, 0.002, 5.4, XpOrb),
            ],
            0.22,
        ),
        (P::MinecraftXp, K::Completed) => (
            &[
                SynthVoice::glide(0.00, 0.16, 987.77, 1008.0, 0.38, 0.002, 6.4, XpOrb),
                SynthVoice::glide(0.058, 0.17, 1174.66, 1198.0, 0.40, 0.002, 6.0, XpOrb),
                SynthVoice::glide(0.116, 0.20, 1479.98, 1510.0, 0.42, 0.002, 5.6, XpOrb),
                SynthVoice::glide(0.174, 0.28, 1975.53, 2015.0, 0.46, 0.002, 4.8, XpOrb),
            ],
            0.24,
        ),
        (P::MinecraftXp, K::Stalled | K::Exited) => (
            &[
                SynthVoice::glide(0.00, 0.15, 440.0, 320.0, 0.44, 0.002, 7.2, WoodMallet),
                SynthVoice::glide(0.10, 0.22, 320.0, 196.0, 0.46, 0.003, 6.4, WoodMallet),
            ],
            0.14,
        ),
        (P::MinecraftXp, K::Bell) => (
            &[SynthVoice::glide(0.00, 0.18, 1479.98, 1510.0, 0.40, 0.002, 6.2, XpOrb)],
            0.20,
        ),

        (P::ZeldaRpg, K::Question) => (
            &[
                SynthVoice::tone(0.00, 0.09, 880.00, 0.36, 0.003, 6.8, ChipLead),
                SynthVoice::tone(0.06, 0.09, 1174.66, 0.38, 0.003, 6.4, ChipLead),
                SynthVoice::tone(0.12, 0.20, 1479.98, 0.42, 0.003, 5.0, CrystalGlass),
            ],
            0.18,
        ),
        (P::ZeldaRpg, K::Completed) => (
            &[
                SynthVoice::tone(0.00, 0.09, 587.33, 0.36, 0.003, 6.4, ChipLead),
                SynthVoice::tone(0.075, 0.09, 739.99, 0.38, 0.003, 6.2, ChipLead),
                SynthVoice::tone(0.15, 0.09, 880.00, 0.40, 0.003, 6.0, ChipLead),
                SynthVoice::tone(0.225, 0.32, 1174.66, 0.44, 0.003, 4.2, ChipLead),
                SynthVoice::tone(0.23, 0.34, 1479.98, 0.28, 0.004, 4.4, CrystalGlass),
            ],
            0.20,
        ),
        (P::ZeldaRpg, K::Stalled | K::Exited) => (
            &[
                SynthVoice::tone(0.00, 0.09, 659.25, 0.38, 0.003, 6.5, ChipLead),
                SynthVoice::tone(0.08, 0.09, 622.25, 0.38, 0.003, 6.5, ChipLead),
                SynthVoice::tone(0.16, 0.09, 587.33, 0.38, 0.003, 6.2, ChipLead),
                SynthVoice::tone(0.24, 0.24, 493.88, 0.42, 0.003, 4.8, ChipLead),
            ],
            0.14,
        ),
        (P::ZeldaRpg, K::Bell) => (
            &[SynthVoice::tone(0.00, 0.16, 987.77, 0.38, 0.002, 6.6, ChipLead)],
            0.16,
        ),

        (P::PipBoy, K::Question) => (
            &[
                SynthVoice::glide(0.00, 0.12, 587.33, 698.46, 0.44, 0.002, 7.0, PipTube),
                SynthVoice::tone(0.095, 0.18, 880.00, 0.46, 0.002, 6.0, PipTube),
            ],
            0.12,
        ),
        (P::PipBoy, K::Completed) => (
            &[
                SynthVoice::tone(0.00, 0.13, 523.25, 0.42, 0.002, 6.8, PipTube),
                SynthVoice::tone(0.09, 0.15, 783.99, 0.44, 0.002, 6.2, PipTube),
                SynthVoice::tone(0.17, 0.24, 1046.50, 0.46, 0.002, 5.2, PipTube),
            ],
            0.14,
        ),
        (P::PipBoy, K::Stalled | K::Exited) => (
            &[
                SynthVoice::glide(0.00, 0.14, 466.16, 392.00, 0.44, 0.002, 6.8, PipTube),
                SynthVoice::glide(0.12, 0.24, 349.23, 246.94, 0.46, 0.003, 5.4, PipTube),
            ],
            0.10,
        ),
        (P::PipBoy, K::Bell) => (
            &[SynthVoice::tone(0.00, 0.14, 659.25, 0.42, 0.002, 7.2, PipTube)],
            0.10,
        ),

        // ── Classic SRV Series (refreshed through new DSP bus) ───────────
        (P::Chime, K::Question) => (
            &[
                SynthVoice::tone(0.00, 0.18, 659.25, 0.44, 0.004, 4.8, CrystalGlass),
                SynthVoice::tone(0.11, 0.30, 987.77, 0.50, 0.004, 4.2, CrystalGlass),
            ],
            0.20,
        ),
        (P::Chime, K::Completed) => (
            &[
                SynthVoice::tone(0.00, 0.18, 523.25, 0.40, 0.004, 4.8, CrystalGlass),
                SynthVoice::tone(0.085, 0.20, 659.25, 0.42, 0.004, 4.5, CrystalGlass),
                SynthVoice::tone(0.17, 0.34, 783.99, 0.48, 0.004, 4.0, CrystalGlass),
            ],
            0.22,
        ),
        (P::Chime, K::Stalled | K::Exited) => (
            &[
                SynthVoice::tone(0.00, 0.18, 392.00, 0.44, 0.004, 4.8, CrystalGlass),
                SynthVoice::tone(0.13, 0.30, 293.66, 0.46, 0.005, 4.2, CrystalGlass),
            ],
            0.16,
        ),
        (P::Chime, K::Bell) => (
            &[
                SynthVoice::tone(0.00, 0.22, 880.00, 0.40, 0.004, 5.2, CrystalGlass),
                SynthVoice::tone(0.02, 0.18, 1318.51, 0.18, 0.004, 6.0, CrystalGlass),
            ],
            0.18,
        ),

        (P::Bell, K::Question) => (
            &[
                SynthVoice::tone(0.00, 0.34, 1046.50, 0.44, 0.003, 3.2, MetallicBell),
                SynthVoice::tone(0.06, 0.36, 1318.51, 0.34, 0.003, 3.2, MetallicBell),
            ],
            0.22,
        ),
        (P::Bell, K::Completed) => (
            &[
                SynthVoice::tone(0.00, 0.38, 880.00, 0.42, 0.003, 3.0, MetallicBell),
                SynthVoice::tone(0.08, 0.42, 1318.51, 0.40, 0.003, 3.0, MetallicBell),
            ],
            0.24,
        ),
        (P::Bell, _) => (
            &[
                SynthVoice::tone(0.00, 0.28, 587.33, 0.44, 0.003, 3.4, MetallicBell),
                SynthVoice::tone(0.12, 0.32, 440.00, 0.40, 0.003, 3.4, MetallicBell),
            ],
            0.18,
        ),

        (P::Ping, K::Question) => (
            &[SynthVoice::tone(0.00, 0.20, 1174.66, 0.46, 0.003, 6.4, CrystalGlass)],
            0.18,
        ),
        (P::Ping, K::Completed) => (
            &[
                SynthVoice::tone(0.00, 0.14, 987.77, 0.42, 0.003, 6.8, CrystalGlass),
                SynthVoice::tone(0.08, 0.22, 1479.98, 0.44, 0.003, 6.0, CrystalGlass),
            ],
            0.20,
        ),
        (P::Ping, _) => (
            &[
                SynthVoice::tone(0.00, 0.14, 523.25, 0.44, 0.003, 6.8, CrystalGlass),
                SynthVoice::tone(0.10, 0.20, 392.00, 0.44, 0.003, 6.2, CrystalGlass),
            ],
            0.16,
        ),

        (P::Retro, K::Question) => (
            &[
                SynthVoice::tone(0.00, 0.08, 587.33, 0.40, 0.002, 5.5, ChipLead),
                SynthVoice::tone(0.075, 0.08, 880.00, 0.42, 0.002, 5.5, ChipLead),
                SynthVoice::tone(0.15, 0.16, 1174.66, 0.44, 0.002, 4.8, ChipLead),
            ],
            0.10,
        ),
        (P::Retro, K::Completed) => (
            &[
                SynthVoice::tone(0.00, 0.07, 523.25, 0.38, 0.002, 5.6, ChipLead),
                SynthVoice::tone(0.068, 0.07, 659.25, 0.40, 0.002, 5.6, ChipLead),
                SynthVoice::tone(0.136, 0.07, 783.99, 0.42, 0.002, 5.6, ChipLead),
                SynthVoice::tone(0.204, 0.18, 1046.50, 0.44, 0.002, 4.8, ChipLead),
            ],
            0.12,
        ),
        (P::Retro, _) => (
            &[
                SynthVoice::tone(0.00, 0.09, 392.00, 0.42, 0.002, 5.6, ChipLead),
                SynthVoice::tone(0.09, 0.18, 261.63, 0.42, 0.002, 4.8, ChipLead),
            ],
            0.08,
        ),

        (P::Subtle, K::Question) => (
            &[
                SynthVoice::tone(0.00, 0.08, 740.00, 0.30, 0.003, 9.5, AiryPluck),
                SynthVoice::tone(0.07, 0.10, 987.77, 0.28, 0.003, 9.2, AiryPluck),
            ],
            0.08,
        ),
        (P::Subtle, K::Completed) => (
            &[SynthVoice::tone(0.00, 0.09, 660.00, 0.28, 0.003, 9.5, AiryPluck)],
            0.08,
        ),
        (P::Subtle, _) => (
            &[
                SynthVoice::tone(0.00, 0.09, 440.00, 0.30, 0.003, 9.5, AiryPluck),
                SynthVoice::tone(0.08, 0.11, 349.23, 0.28, 0.003, 9.2, AiryPluck),
            ],
            0.06,
        ),
    };

    let tail_sec = if reverb_wet > 0.15 { 0.14 } else { 0.06 };
    let total_sec = voices
        .iter()
        .map(|v| v.start + v.dur)
        .fold(0.0f32, f32::max)
        + tail_sec;
    let num_samples = (total_sec * SAMPLE_RATE as f32).ceil().max(1.0) as usize;
    let mut dry = vec![0.0f32; num_samples];

    for v in voices {
        let start_idx = (v.start * SAMPLE_RATE as f32) as usize;
        let len = (v.dur * SAMPLE_RATE as f32).max(1.0) as usize;
        let attack = (v.attack * SAMPLE_RATE as f32).max(1.0);
        let mut phase = 0.0f32;
        let mut detune_phase = 0.0f32;
        let mut lp = 0.0f32;

        for i in 0..len {
            let idx = start_idx + i;
            if idx >= num_samples {
                break;
            }
            let u = i as f32 / len as f32;
            let f0 = v.freq_start * pitch_mult;
            let f1 = v.freq_end * pitch_mult;
            let freq = if (f0 - f1).abs() < 0.05 {
                f0
            } else {
                f0 * (f1 / f0).powf(u)
            };
            phase += TWO_PI * freq * dt;
            detune_phase += TWO_PI * (freq * 1.0045) * dt;

            let env = if (i as f32) < attack {
                let a = (i as f32) / attack;
                a * a * (3.0 - 2.0 * a) // smoothstep attack eliminates clicks
            } else {
                let p = (i as f32 - attack) / (len as f32 - attack).max(1.0);
                let tail_fade = if p > 0.85 {
                    ((1.0 - p) / 0.15).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                (-v.decay * p).exp() * tail_fade
            };

            let bright_decay = (-v.decay * 2.8 * u).exp();
            let raw = match v.timbre {
                Timbre::CrystalGlass => {
                    let fm = 0.24 * bright_decay * (2.0 * phase).sin();
                    0.70 * (phase + fm).sin()
                        + 0.18 * detune_phase.sin()
                        + 0.20 * bright_decay * (2.0 * phase).sin()
                        + 0.09 * bright_decay * (3.005 * phase).sin()
                }
                Timbre::WoodMallet => {
                    let strike = (-45.0 * u).exp() * (6.2 * phase).sin() * 0.22;
                    let over = (-14.0 * u).exp() * (3.98 * phase).sin() * 0.34;
                    0.82 * phase.sin() + over + strike
                }
                Timbre::AiryPluck => {
                    0.86 * phase.sin() + 0.14 * bright_decay * (2.0 * phase).sin()
                }
                Timbre::WarmSynth => {
                    // Warm dual-detuned triangle/saw hybrid through single-pole LP sweep
                    let saw1 = 2.0 * ((phase / TWO_PI).fract()) - 1.0;
                    let saw2 = 2.0 * ((detune_phase / TWO_PI).fract()) - 1.0;
                    let tri = 2.0 / std::f32::consts::PI * phase.sin().asin();
                    let src = 0.42 * tri + 0.30 * saw1 + 0.28 * saw2;
                    let cutoff = 0.08 + 0.34 * bright_decay;
                    lp += cutoff * (src - lp);
                    lp + 0.22 * (0.5 * phase).sin()
                }
                Timbre::SciFiChirp => {
                    let fm = 0.32 * bright_decay * (1.5 * phase).sin();
                    0.78 * (phase + fm).sin() + 0.22 * (2.0 * phase).sin()
                }
                Timbre::TrophyPad => {
                    let vib = 0.015 * (TWO_PI * 5.2 * (i as f32 * dt)).sin();
                    let fm = 0.18 * bright_decay * (3.0 * phase).sin();
                    0.62 * (phase + fm + vib).sin()
                        + 0.26 * detune_phase.sin()
                        + 0.16 * bright_decay * (2.0 * phase).sin()
                }
                Timbre::XpOrb => {
                    let fm = 0.48 * bright_decay * (2.0 * phase).sin();
                    0.74 * (phase + fm).sin()
                        + 0.22 * bright_decay * (3.0 * phase).sin()
                        + 0.12 * detune_phase.sin()
                }
                Timbre::ChipLead => {
                    // Smooth 25% duty pulse + warm triangle sub
                    let frac = (phase / TWO_PI).fract();
                    let pulse = if frac < 0.25 { 0.85 } else { -0.45 };
                    lp += 0.32 * (pulse - lp);
                    0.65 * lp + 0.35 * phase.sin()
                }
                Timbre::PipTube => {
                    // Subtle vintage CRT relay click in first 3ms + tube-warm saturated triangle
                    let click = if i < 110 {
                        let c = 1.0 - (i as f32 / 110.0);
                        c * c * ((i as f32 * 0.93).sin() * 0.45)
                    } else {
                        0.0
                    };
                    let tri = 2.0 / std::f32::consts::PI * phase.sin().asin();
                    let warm = (tri * 1.35 + 0.25 * (2.0 * phase).sin()).tanh();
                    0.84 * warm + click
                }
                Timbre::MetallicBell => {
                    0.68 * phase.sin()
                        + 0.26 * (2.76 * phase).sin()
                        + 0.12 * bright_decay * (5.40 * phase).sin()
                }
            };

            dry[idx] += raw * env * v.vol;
        }
    }

    // Studio micro-reverb: 3 mutually prime early-reflection taps with gentle HF damping.
    let mut wet = vec![0.0f32; num_samples];
    if reverb_wet > 0.01 {
        const TAPS: &[(usize, f32)] = &[(751, 0.46), (1283, 0.31), (2069, 0.20)];
        let mut damp = 0.0f32;
        for i in 0..num_samples {
            let mut acc = 0.0f32;
            for &(delay, amp) in TAPS {
                if i >= delay {
                    acc += (dry[i - delay] + 0.28 * wet[i - delay]) * amp;
                }
            }
            damp += 0.42 * (acc - damp);
            wet[i] = damp;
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

    let fade_out = 180usize.min(num_samples);
    for i in 0..num_samples {
        let end_env = if i + fade_out >= num_samples {
            (num_samples - 1 - i) as f32 / fade_out.max(1) as f32
        } else {
            1.0
        };
        let mixed = (dry[i] + wet[i] * reverb_wet) * gain * 0.92 * end_env;
        // Soft limiter prevents digital clipping on dense chords (e.g. PS Trophy / Cyberpunk)
        let limited = mixed.tanh().clamp(-0.98, 0.98);
        let pcm = (limited * i16::MAX as f32) as i16;
        wav.extend_from_slice(&pcm.to_le_bytes());
    }
    wav
}

fn cached_chime_path(
    kind: NotificationKind,
    preset: SoundPreset,
    volume: f32,
    streak_step: u8,
) -> Option<PathBuf> {
    let slug = match kind {
        NotificationKind::Question => "question",
        NotificationKind::Completed => "completed",
        NotificationKind::Stalled | NotificationKind::Exited => "exited",
        NotificationKind::Bell => "bell",
    };
    let step = if matches!(kind, NotificationKind::Completed) {
        streak_step.min(4)
    } else {
        0
    };
    let vol_pct = (volume.clamp(0.0, 1.0) * 100.0).round() as u8;
    let path = std::env::temp_dir().join(format!(
        "srv-sfx-{slug}-{}-{vol_pct}-s{step}-v4.wav",
        preset.key()
    ));
    if path.is_file() {
        return Some(path);
    }
    let wav = synthesize_chime_wav_with_streak(kind, preset, volume, step);
    let tmp = std::env::temp_dir().join(format!(
        "srv-sfx-{slug}-{}-{vol_pct}-s{step}-{}.tmp",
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

/// Synthesizes a 15–30ms Taptic-style micro-foley WAV for spatial Apple × Game landmarks.
pub fn synthesize_foley_wav(event: FoleyEvent, volume: f32) -> Vec<u8> {
    const SAMPLE_RATE: u32 = 44_100;
    const TWO_PI: f32 = std::f32::consts::TAU;
    let dt = 1.0 / SAMPLE_RATE as f32;
    let gain = volume.clamp(0.0, 1.0);

    let (dur_sec, f0, f1, decay, overtone): (f32, f32, f32, f32, f32) = match event {
        FoleyEvent::DetentSnap => (0.028, 760.0, 420.0, 11.5, 0.25),
        FoleyEvent::RingOpen => (0.048, 420.0, 860.0, 7.2, 0.30),
        FoleyEvent::RingTick => (0.020, 980.0, 680.0, 14.0, 0.22),
        FoleyEvent::RingConfirm => (0.056, 660.0, 1180.0, 6.5, 0.34),
        FoleyEvent::MissionToggle => (0.052, 340.0, 620.0, 7.4, 0.26),
        FoleyEvent::QuickLookPop => (0.036, 540.0, 920.0, 9.2, 0.28),
    };
    let n = (dur_sec * SAMPLE_RATE as f32).ceil().max(1.0) as usize;
    let data_bytes = (n * 2) as u32;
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

    let mut phase = 0.0f32;
    let attack = (0.002 * SAMPLE_RATE as f32).max(1.0);
    for i in 0..n {
        let u = i as f32 / n as f32;
        let freq = f0 * (f1 / f0).powf(u);
        phase += TWO_PI * freq * dt;
        let env = if (i as f32) < attack {
            (i as f32) / attack
        } else {
            (-decay * u).exp() * (1.0 - u).clamp(0.0, 1.0)
        };
        let s = (0.78 * phase.sin() + overtone * (2.0 * phase).sin()) * env * gain;
        let pcm = (s.tanh().clamp(-0.95, 0.95) * i16::MAX as f32) as i16;
        wav.extend_from_slice(&pcm.to_le_bytes());
    }
    wav
}

fn cached_foley_path(event: FoleyEvent, volume: f32) -> Option<PathBuf> {
    let slug = match event {
        FoleyEvent::DetentSnap => "detent",
        FoleyEvent::RingOpen => "ring-open",
        FoleyEvent::RingTick => "ring-tick",
        FoleyEvent::RingConfirm => "ring-ok",
        FoleyEvent::MissionToggle => "mission",
        FoleyEvent::QuickLookPop => "quicklook",
    };
    let vol_pct = (volume.clamp(0.0, 1.0) * 100.0).round() as u8;
    let path = std::env::temp_dir().join(format!("srv-foley-{slug}-{vol_pct}-v1.wav"));
    if path.is_file() {
        return Some(path);
    }
    let wav = synthesize_foley_wav(event, volume);
    let tmp = std::env::temp_dir().join(format!(
        "srv-foley-{slug}-{vol_pct}-{}.tmp",
        std::process::id()
    ));
    if std::fs::write(&tmp, &wav).is_ok() && std::fs::rename(&tmp, &path).is_ok() {
        return Some(path);
    }
    let _ = std::fs::remove_file(&tmp);
    std::fs::write(&path, &wav).ok().map(|_| path)
}

pub fn play_ui_foley(event: FoleyEvent, level: FoleyLevel, master_volume: f32) {
    if matches!(level, FoleyLevel::Off) || master_volume <= 0.01 {
        return;
    }
    static LAST_FOLEY_MS: AtomicU64 = AtomicU64::new(0);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let prev = LAST_FOLEY_MS.load(Ordering::Relaxed);
    if now_ms.saturating_sub(prev) < 48 {
        return;
    }
    if LAST_FOLEY_MS
        .compare_exchange(prev, now_ms, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let vol = (level.gain() * master_volume.clamp(0.0, 1.0)).clamp(0.05, 0.70);
    std::thread::spawn(move || {
        if let Some(wav_path) = cached_foley_path(event, vol) {
            play_audio_file_blocking(&wav_path, 1.0, NotificationKind::Bell);
        }
    });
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

fn cue_cooldown_passed(cue: AnnouncerCue) -> bool {
    static CUE_TIMES: OnceLock<Mutex<HashMap<AnnouncerCue, Instant>>> = OnceLock::new();
    let map = CUE_TIMES.get_or_init(|| Mutex::new(HashMap::new()));
    let now = Instant::now();
    let cd = Duration::from_millis(cue.cooldown_ms());
    if let Ok(mut guard) = map.lock() {
        if let Some(&prev) = guard.get(&cue) {
            if now.duration_since(prev) < cd {
                return false;
            }
        }
        guard.insert(cue, now);
    }
    true
}

// ── Single-Lane Priority Voice Arbiter (Zero Overlap · Priority Preemption · Zero Thread Churn) ──

#[derive(Debug, Clone)]
struct QueuedVoiceJob {
    path: PathBuf,
    volume: f32,
    kind: NotificationKind,
    priority: u8,
    preempt: bool,
}

#[derive(Default)]
struct VoiceMailbox {
    pending: Option<QueuedVoiceJob>,
}

struct VoiceArbiter {
    state: Mutex<VoiceMailbox>,
    wake: Condvar,
}

impl VoiceArbiter {
    fn global() -> &'static Self {
        static ARBITER: OnceLock<VoiceArbiter> = OnceLock::new();
        ARBITER.get_or_init(|| {
            let arbiter = VoiceArbiter {
                state: Mutex::new(VoiceMailbox::default()),
                wake: Condvar::new(),
            };
            let _ = std::thread::Builder::new()
                .name("srv-announcer-voice".into())
                .spawn(|| Self::worker_loop());
            arbiter
        })
    }

    fn enqueue(&self, job: QueuedVoiceJob) {
        if let Ok(mut guard) = self.state.lock() {
            let replace = match guard.pending.as_ref() {
                None => true,
                Some(cur) => job.preempt || job.priority >= cur.priority,
            };
            if replace {
                guard.pending = Some(job);
                self.wake.notify_one();
            }
        }
    }

    fn worker_loop() {
        let arbiter = Self::global();
        loop {
            let job = {
                let Ok(mut guard) = arbiter.state.lock() else {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                };
                while guard.pending.is_none() {
                    guard = match arbiter.wake.wait(guard) {
                        Ok(g) => g,
                        Err(e) => e.into_inner(),
                    };
                }
                guard.pending.take()
            };
            if let Some(job) = job {
                let _duck = crate::music::VoiceDuckGuard::acquire();
                play_audio_file_blocking(&job.path, job.volume, job.kind);
            }
        }
    }
}

#[allow(dead_code)]
pub fn play_notification_sound_with(
    kind: NotificationKind,
    preset: SoundPreset,
    volume: f32,
    bypass_cooldown: bool,
) {
    let _ = play_notification_key(kind, preset.key(), volume, 0, bypass_cooldown);
}

/// Plays a situational Aperture / Facility announcer cue (or studio synth fallback) through the
/// single-lane priority voice arbiter so voice clips never overlap or drown out each other.
/// Returns the spoken voice quote label when a voice pack clip was selected.
pub fn play_announcer_cue(
    cue: AnnouncerCue,
    preset_key: &str,
    volume: f32,
    verbosity: AnnouncerVerbosity,
    streak_step: u8,
    bypass_cooldown: bool,
) -> Option<String> {
    if volume <= 0.01 {
        return None;
    }
    if !bypass_cooldown {
        if !verbosity.allows(cue) {
            return None;
        }
        if !cue_cooldown_passed(cue) || !should_play_sound_now() {
            return None;
        }
    }
    let kind = cue.fallback_kind();
    if let Some(pack_id) = crate::sound_packs::pack_id_from_key(preset_key) {
        if let Some(clip) = crate::sound_packs::pick_voice_clip_for_cue(pack_id, cue) {
            let quote = clip.label.clone();
            VoiceArbiter::global().enqueue(QueuedVoiceJob {
                path: clip.path,
                volume: volume.clamp(0.0, 1.0),
                kind,
                priority: cue.priority(),
                preempt: bypass_cooldown,
            });
            return quote;
        }
    }
    // Non-voice synth presets only chime on actionable notification kinds (not ambient Boot/Spawn/Idle).
    if !bypass_cooldown && cue.min_verbosity() > AnnouncerVerbosity::Focused {
        return None;
    }
    let preset = if crate::sound_packs::pack_id_from_key(preset_key).is_some() {
        SoundPreset::TahoeTrophy
    } else {
        SoundPreset::from_key(preset_key)
    };
    if let Some(wav_path) = cached_chime_path(kind, preset, volume, streak_step) {
        VoiceArbiter::global().enqueue(QueuedVoiceJob {
            path: wav_path,
            volume: 1.0,
            kind,
            priority: cue.priority(),
            preempt: bypass_cooldown,
        });
    }
    None
}

/// Plays either an installed facility voice pack (`pack:<id>`) or a built-in studio
/// synth preset with optional completion pitch-ladder (`streak_step`).
/// Returns the spoken voice quote label when a voice clip was selected.
pub fn play_notification_key(
    kind: NotificationKind,
    preset_key: &str,
    volume: f32,
    streak_step: u8,
    bypass_cooldown: bool,
) -> Option<String> {
    if !bypass_cooldown && !kind.should_play_sound() {
        return None;
    }
    play_announcer_cue(
        AnnouncerCue::from_kind(kind),
        preset_key,
        volume,
        AnnouncerVerbosity::Full,
        streak_step,
        bypass_cooldown,
    )
}

fn last_audio_error_slot() -> &'static std::sync::Mutex<Option<String>> {
    static SLOT: std::sync::OnceLock<std::sync::Mutex<Option<String>>> = std::sync::OnceLock::new();
    SLOT.get_or_init(|| std::sync::Mutex::new(None))
}

fn record_audio_result(res: Result<(), String>) {
    if let Ok(mut guard) = last_audio_error_slot().lock() {
        match res {
            Ok(()) => *guard = None,
            Err(msg) => {
                eprintln!("[srv-audio] {msg}");
                *guard = Some(msg);
            }
        }
    }
}

#[allow(dead_code)]
pub fn last_audio_error() -> Option<String> {
    last_audio_error_slot().lock().ok().and_then(|g| g.clone())
}

// ── Hot In-Memory Pre-Decoded PCM Clip Cache (Zero Repeat MP3/OGG Decoding) ───────────────

struct DecodedPcmClip {
    channels: u16,
    sample_rate: u32,
    samples: Vec<f32>,
}

struct PcmCacheEntry {
    sig: (u128, u64),
    clip: Arc<DecodedPcmClip>,
    last_used: u64,
}

#[derive(Default)]
struct PcmClipCache {
    tick: u64,
    entries: HashMap<PathBuf, PcmCacheEntry>,
}

fn pcm_clip_cache() -> &'static Mutex<PcmClipCache> {
    static CACHE: OnceLock<Mutex<PcmClipCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(PcmClipCache::default()))
}

pub fn clear_pcm_cache_for_dir(dir: &Path) {
    if let Ok(mut cache) = pcm_clip_cache().lock() {
        cache.entries.retain(|path, _| !path.starts_with(dir));
    }
}

fn audio_file_sig(path: &Path) -> Option<(u128, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some((mtime, meta.len()))
}

fn decode_pcm_cached(audio_path: &Path) -> Result<Arc<DecodedPcmClip>, String> {
    let sig = audio_file_sig(audio_path)
        .ok_or_else(|| format!("stat {}: file unavailable", audio_path.display()))?;
    if let Ok(mut cache) = pcm_clip_cache().lock() {
        cache.tick = cache.tick.wrapping_add(1);
        let t = cache.tick;
        if let Some(entry) = cache.entries.get_mut(audio_path) {
            if entry.sig == sig {
                entry.last_used = t;
                return Ok(entry.clip.clone());
            }
        }
    }

    let decoded = std::panic::catch_unwind(|| -> Result<DecodedPcmClip, String> {
        use rodio::Source;
        use std::io::BufReader;

        let file = std::fs::File::open(audio_path)
            .map_err(|e| format!("open {}: {e}", audio_path.display()))?;
        let decoder = rodio::Decoder::new(BufReader::new(file))
            .map_err(|e| format!("decode {}: {e}", audio_path.display()))?;

        let channels = decoder.channels().max(1);
        let sample_rate = decoder.sample_rate().max(8_000);
        let max_samples = (sample_rate as usize)
            .saturating_mul(channels as usize)
            .saturating_mul(20);

        let samples: Vec<f32> = decoder
            .convert_samples::<f32>()
            .take(max_samples)
            .collect();
        if samples.is_empty() {
            return Err(format!("decoded 0 audio samples from {}", audio_path.display()));
        }
        Ok(DecodedPcmClip {
            channels,
            sample_rate,
            samples,
        })
    })
    .map_err(|_| format!("decoder panicked on {}", audio_path.display()))??;

    let arc = Arc::new(decoded);
    if let Ok(mut cache) = pcm_clip_cache().lock() {
        if cache.entries.len() >= PCM_CACHE_MAX_ENTRIES {
            if let Some(oldest_key) = cache
                .entries
                .iter()
                .min_by_key(|(_, e)| e.last_used)
                .map(|(k, _)| k.clone())
            {
                cache.entries.remove(&oldest_key);
            }
        }
        cache.tick = cache.tick.wrapping_add(1);
        let t = cache.tick;
        cache.entries.insert(
            audio_path.to_path_buf(),
            PcmCacheEntry {
                sig,
                clip: arc.clone(),
                last_used: t,
            },
        );
    }
    Ok(arc)
}

/// Decodes any supported audio file (WAV/PCM/ADPCM, MP3, OGG, FLAC, M4A/AAC) using our hot
/// in-memory PCM LRU cache + Symphonia and renders a clean, volume-pre-scaled 16-bit PCM WAV buffer.
/// Pre-scaling volume into PCM eliminates locale-dependent float CLI flags (e.g. `pw-play --volume 0.60`
/// parsing as 0.0 under `LC_NUMERIC=ru_RU.UTF-8`) and lets simple WAV players play MP3/OGG/M4A clips.
pub fn decode_to_scaled_wav_bytes(audio_path: &std::path::Path, volume: f32) -> Result<Vec<u8>, String> {
    let clip = decode_pcm_cached(audio_path)?;
    let channels = clip.channels;
    let sample_rate = clip.sample_rate;
    let gain = volume.clamp(0.0, 1.0);

    let data_bytes = (clip.samples.len() * 2) as u32;
    let byte_rate = sample_rate * (channels as u32) * 2;
    let block_align = channels * 2;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for &sample in &clip.samples {
        let scaled = (sample * gain).clamp(-0.98, 0.98);
        let pcm = (scaled * i16::MAX as f32) as i16;
        wav.extend_from_slice(&pcm.to_le_bytes());
    }
    Ok(wav)
}

struct TempAudioFile(PathBuf);

impl Drop for TempAudioFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn write_temp_scaled_wav(audio_path: &std::path::Path, volume: f32) -> Result<TempAudioFile, String> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(1);
    let wav = decode_to_scaled_wav_bytes(audio_path, volume)?;
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "srv-play-{}-{seq}.wav",
        std::process::id()
    ));
    std::fs::write(&path, &wav).map_err(|e| format!("write temp wav: {e}"))?;
    Ok(TempAudioFile(path))
}

/// Native in-process audio playback via `rodio` (WASAPI on Windows, CoreAudio on macOS, ALSA on Linux).
/// Opens the current default output device per clip so headphone / Bluetooth switches work seamlessly,
/// and decodes WAV/MP3/OGG/FLAC/M4A directly in Rust with zero subprocess or MCI/COM dependencies.
fn play_via_rodio(audio_path: &std::path::Path, volume: f32) -> Result<(), String> {
    use std::io::BufReader;

    let file = std::fs::File::open(audio_path)
        .map_err(|e| format!("open {}: {e}", audio_path.display()))?;
    let source = rodio::Decoder::new(BufReader::new(file))
        .map_err(|e| format!("decode {}: {e}", audio_path.display()))?;
    let (_stream, handle) = rodio::OutputStream::try_default()
        .map_err(|e| format!("open default audio output: {e}"))?;
    let sink = rodio::Sink::try_new(&handle)
        .map_err(|e| format!("create audio sink: {e}"))?;
    sink.set_volume(volume.clamp(0.0, 1.0));
    sink.append(source);
    sink.sleep_until_end();
    // Brief drain tail prevents WASAPI/CoreAudio buffer teardown from clipping ultra-short foley clicks.
    std::thread::sleep(Duration::from_millis(35));
    Ok(())
}

#[cfg(target_os = "linux")]
fn play_audio_file_blocking(audio_path: &std::path::Path, volume: f32, kind: NotificationKind) {
    use std::process::{Command, Stdio};

    let vol = volume.clamp(0.0, 1.0);
    let is_wav = audio_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"));

    // Bake volume into a clean PCM WAV when volume < 100% or clip is MP3/OGG/FLAC/M4A so
    // PipeWire (`pw-play`) and PulseAudio (`paplay`) never depend on locale-sensitive `--volume`
    // float parsing (which silently mutes under `LC_NUMERIC=ru_RU.UTF-8`) or external MP3 codecs.
    let temp_wav = if !is_wav || (vol - 1.0).abs() > 0.02 {
        write_temp_scaled_wav(audio_path, vol).ok()
    } else {
        None
    };
    let wav_target = temp_wav
        .as_ref()
        .map(|t| t.0.as_path())
        .unwrap_or(audio_path);
    let wav_str = wav_target.to_string_lossy().to_string();

    let run_cli = |bin: &str, args: &[String]| -> bool {
        Command::new(bin)
            .args(args)
            .env("LC_NUMERIC", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };

    // 1. Prefer PipeWire / PulseAudio session utilities on clean pre-scaled PCM WAV so audio
    //    always follows the user's active desktop sink (Bluetooth headphones, USB DAC, etc.).
    if is_wav || temp_wav.is_some() {
        for (bin, args) in [
            ("pw-play", vec![wav_str.clone()]),
            ("paplay", vec![wav_str.clone()]),
        ] {
            if run_cli(bin, &args) {
                record_audio_result(Ok(()));
                return;
            }
        }
    }

    // 2. Native in-process ALSA playback via rodio (works with zero external audio binaries).
    let rodio_err = match play_via_rodio(audio_path, vol) {
        Ok(()) => {
            record_audio_result(Ok(()));
            return;
        }
        Err(e) => e,
    };

    // 3. Last-resort CLI fallbacks with forced C numeric locale.
    let orig_str = audio_path.to_string_lossy().to_string();
    let pct_vol = format!("{}", (vol * 100.0).round() as u32);
    let pw_vol = format!("{vol:.2}");
    let fallback_players: Vec<(&str, Vec<String>)> = vec![
        ("aplay", vec!["-q".into(), wav_str.clone()]),
        (
            "ffplay",
            vec![
                "-nodisp".into(),
                "-autoexit".into(),
                "-loglevel".into(),
                "quiet".into(),
                "-volume".into(),
                pct_vol.clone(),
                orig_str.clone(),
            ],
        ),
        (
            "mpv",
            vec![
                "--no-video".into(),
                "--really-quiet".into(),
                format!("--volume={pct_vol}"),
                orig_str.clone(),
            ],
        ),
        (
            "gst-play-1.0",
            vec!["--quiet".into(), format!("--volume={pw_vol}"), orig_str],
        ),
    ];
    for (bin, args) in &fallback_players {
        if run_cli(bin, args) {
            record_audio_result(Ok(()));
            return;
        }
    }

    let sound_id = match kind {
        NotificationKind::Question => "dialog-information",
        NotificationKind::Completed => "complete",
        NotificationKind::Stalled | NotificationKind::Exited => "dialog-warning",
        NotificationKind::Bell => "bell",
    };
    if run_cli("canberra-gtk-play", &["-i".into(), sound_id.into()]) {
        record_audio_result(Ok(()));
        return;
    }
    record_audio_result(Err(format!(
        "Linux audio failed (pw-play/paplay unavailable; rodio: {rodio_err})"
    )));
}

#[cfg(target_os = "macos")]
fn play_audio_file_blocking(audio_path: &std::path::Path, volume: f32, _kind: NotificationKind) {
    use std::process::{Command, Stdio};

    let vol = volume.clamp(0.0, 1.0);
    // 1. Primary: native CoreAudio via rodio (zero subprocess, PATH, or locale issues inside .app).
    let rodio_err = match play_via_rodio(audio_path, vol) {
        Ok(()) => {
            record_audio_result(Ok(()));
            return;
        }
        Err(e) => e,
    };

    // 2. Fallback: explicit /usr/bin/afplay with C numeric locale so `-v 0.60` always parses cleanly.
    let vol_s = format!("{vol:.2}");
    for bin in ["/usr/bin/afplay", "afplay"] {
        if Command::new(bin)
            .args(["-v", &vol_s])
            .arg(audio_path)
            .env("LC_NUMERIC", "C")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            record_audio_result(Ok(()));
            return;
        }
    }
    record_audio_result(Err(format!(
        "macOS audio failed (rodio: {rodio_err}; /usr/bin/afplay failed)"
    )));
}

#[cfg(target_os = "windows")]
fn play_audio_file_blocking(audio_path: &std::path::Path, volume: f32, _kind: NotificationKind) {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "winmm")]
    extern "system" {
        fn PlaySoundW(psz_sound: *const u16, hmod: isize, fdw_sound: u32) -> i32;
    }

    let vol = volume.clamp(0.0, 1.0);
    // 1. Primary: native WASAPI via rodio — plays WAV/MP3/OGG/FLAC/M4A directly in-process
    //    without fragile Win16 MCI (`mciSendStringW` fails silently on background threads / Unicode paths).
    let rodio_err = match play_via_rodio(audio_path, vol) {
        Ok(()) => {
            record_audio_result(Ok(()));
            return;
        }
        Err(e) => e,
    };

    // 2. Fallback: decode + volume-scale to temp PCM WAV in Rust and play via PlaySoundW.
    let is_wav = audio_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    let temp_wav = if !is_wav || (vol - 1.0).abs() > 0.02 {
        write_temp_scaled_wav(audio_path, vol).ok()
    } else {
        None
    };
    let target = temp_wav
        .as_ref()
        .map(|t| t.0.as_path())
        .or_else(|| is_wav.then_some(audio_path));

    if let Some(wav_path) = target {
        const SND_SYNC: u32 = 0x0000;
        const SND_NODEFAULT: u32 = 0x0002;
        const SND_FILENAME: u32 = 0x0002_0000;

        let wide: Vec<u16> = wav_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let ok = unsafe { PlaySoundW(wide.as_ptr(), 0, SND_FILENAME | SND_SYNC | SND_NODEFAULT) } != 0;
        if ok {
            record_audio_result(Ok(()));
            return;
        }
    }
    record_audio_result(Err(format!(
        "Windows audio failed (WASAPI rodio: {rodio_err}; PlaySoundW fallback failed)"
    )));
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn play_audio_file_blocking(_audio_path: &std::path::Path, _volume: f32, _kind: NotificationKind) {}

#[cfg(target_os = "linux")]
fn resolve_notification_icon() -> String {
    if let Ok(home) = std::env::var("HOME") {
        let base = PathBuf::from(home).join(".local/share/icons/hicolor");
        for rel in [
            "128x128/apps/srv-desktop.png",
            "512x512/apps/srv-desktop.png",
        ] {
            let user_icon = base.join(rel);
            if user_icon.is_file() {
                return user_icon.to_string_lossy().to_string();
            }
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
            shared_with: Vec::new(),
            read_only: false,
            can_share: false,
            share_read_only: false,
            preview: preview.iter().map(|s| (*s).to_string()).collect(),
            waiting,
            revision: "1".into(),
            ..Default::default()
        }
    }

    #[test]
    fn live_status_distinguishes_agy_work_ready_claude_stalled_waiting_and_exited() {
        let mut notifier = SessionNotifier::new();
        let t0 = Instant::now();
        let now_ms = 1_800_000_000_000i64;
        let idle_15m_ms = now_ms - 15 * 60 * 1000;

        let s_work = make_session(
            "w1",
            "rr_menu",
            "agy",
            false,
            false,
            now_ms,
            &["▸ WORK │ Gemini Neon (High) │ menu"],
        );
        let s_ready = make_session(
            "r1",
            "rr_mem",
            "agy",
            false,
            false,
            idle_15m_ms,
            &["● READY │ Gemini Neon (High) │ mem"],
        );
        let s_claude = make_session(
            "c1",
            "niggerpenis",
            "claude",
            false,
            false,
            now_ms,
            &["⏵⏵ bypass permissions on · esc to interrupt"],
        );
        let s_err = make_session(
            "e1",
            "rr_glue",
            "agy",
            false,
            false,
            idle_15m_ms,
            &["Error: 429 Too Many Requests — rate limit exceeded"],
        );
        let s_wait = make_session("q1", "rr_view", "agy", true, false, now_ms, &["Proceed?"]);
        let s_exit = make_session("x1", "old", "agy", false, true, idle_15m_ms, &[]);

        let list = vec![
            s_work.clone(),
            s_ready.clone(),
            s_claude.clone(),
            s_err.clone(),
            s_wait.clone(),
            s_exit.clone(),
        ];
        notifier.update("srv1", &list, t0);

        assert_eq!(
            notifier.live_status("srv1", &s_work, None, t0, now_ms),
            SessionLiveStatus::Working
        );
        assert_eq!(
            notifier.live_status("srv1", &s_ready, None, t0, now_ms),
            SessionLiveStatus::Idle { idle_mins: 15 }
        );
        assert_eq!(
            notifier.live_status("srv1", &s_claude, None, t0, now_ms),
            SessionLiveStatus::Working
        );
        assert_eq!(
            notifier.live_status("srv1", &s_err, None, t0, now_ms),
            SessionLiveStatus::Stalled
        );
        assert_eq!(
            notifier.live_status("srv1", &s_wait, None, t0, now_ms),
            SessionLiveStatus::Waiting
        );
        assert_eq!(
            notifier.live_status("srv1", &s_exit, None, t0, now_ms),
            SessionLiveStatus::Exited
        );
        assert_eq!(format_idle_age(0), "idle");
        assert_eq!(format_idle_age(15), "15m");
        assert_eq!(format_idle_age(125), "2h");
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
        assert!(evs[0]
            .detail
            .as_deref()
            .unwrap_or("")
            .contains("Which database should we use?"));

        let exited = make_session("s1", "API", "claude", false, true, 4000, &["Done."]);
        let evs = notifier.update("srv1", &[exited], t0 + Duration::from_secs(10));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].kind, NotificationKind::Exited);
    }

    #[test]
    fn suppresses_question_spam_during_multi_question_wizard_and_active_typing() {
        let mut notifier = SessionNotifier::new();
        let t0 = Instant::now();

        let init = make_session("s1", "niggerpenis", "claude", false, false, 1000, &["Working..."]);
        assert!(notifier.update("srv1", &[init], t0).is_empty());

        // 1. Agent opens multi-tab AskUserQuestion wizard -> fires ONCE with the real question!
        let q1 = make_session(
            "s1",
            "niggerpenis",
            "claude",
            true,
            false,
            2000,
            &[
                "Ask  Объём v1  Поставка  Лицензия  Submit",
                "Встраиваем нашу HWID-лицензию в v1?",
                "  1. Нет, простой zip",
                "  2. Да, ключ из cheat/license",
                "> 3. Type something...",
                "↑/↓ to navigate · enter to submit · ctrl+g to edit in Vim · esc to cancel",
            ],
        );
        let evs = notifier.update("srv1", &[q1], t0 + Duration::from_secs(30));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].kind, NotificationKind::Question);
        assert_eq!(
            evs[0].detail.as_deref(),
            Some("Встраиваем нашу HWID-лицензию в v1?")
        );

        // 2. User types into option 3 (`> 3. к`, `> 3. ка`, `> 3. как`) across >10s -> ZERO spam!
        notifier.record_user_input("srv1", "s1", false, t0 + Duration::from_secs(32));
        let typing_1 = make_session(
            "s1",
            "niggerpenis",
            "claude",
            true,
            false,
            3000,
            &[
                "Встраиваем нашу HWID-лицензию в v1?",
                "  1. Нет, простой zip",
                "  2. Да, ключ из cheat/license",
                "> 3. к",
                "↑/↓ to navigate · enter to submit · esc to cancel",
            ],
        );
        assert!(notifier.update("srv1", &[typing_1], t0 + Duration::from_secs(40)).is_empty());

        let typing_2 = make_session(
            "s1",
            "niggerpenis",
            "claude",
            true,
            false,
            4000,
            &[
                "Встраиваем нашу HWID-лицензию в v1?",
                "  1. Нет, простой zip",
                "  2. Да, ключ из cheat/license",
                "> 3. как",
                "↑/↓ to navigate · enter to submit · esc to cancel",
            ],
        );
        assert!(notifier.update("srv1", &[typing_2], t0 + Duration::from_secs(50)).is_empty());

        // 3. User hits Enter on Question 1 -> brief flicker out of waiting -> Question 2 appears
        //    within 2s + Claude emits OSC 9 ping -> ZERO spam!
        notifier.record_user_input("srv1", "s1", true, t0 + Duration::from_secs(51));
        let flicker = make_session("s1", "niggerpenis", "claude", false, false, 5000, &["Ask ..."]);
        assert!(notifier.update("srv1", &[flicker], t0 + Duration::from_secs(52)).is_empty());
        let q2 = make_session(
            "s1",
            "niggerpenis",
            "claude",
            true,
            false,
            6000,
            &[
                "Какой формат поставки?",
                "> 1. ZIP",
                "  2. Installer",
                "↑/↓ to navigate · enter to submit · esc to cancel",
            ],
        );
        assert!(notifier.update("srv1", &[q2], t0 + Duration::from_secs(53)).is_empty());
        assert!(notifier
            .record_terminal_alert(
                "srv1",
                "s1",
                "niggerpenis",
                "claude",
                Some("Claude is waiting for input".into()),
                t0 + Duration::from_secs(54),
            )
            .is_none());

        // 4. Later, after user submitted and waited >= 25s while agent ran and stopped on a brand
        //    new approval prompt, it DOES alert cleanly once!
        let working = make_session("s1", "niggerpenis", "claude", false, false, 7000, &["⠋ Running tests..."]);
        assert!(notifier.update("srv1", &[working], t0 + Duration::from_secs(60)).is_empty());
        let next_q = make_session(
            "s1",
            "niggerpenis",
            "claude",
            true,
            false,
            8000,
            &["Do you want to proceed? (y/n)"],
        );
        let evs = notifier.update("srv1", &[next_q], t0 + Duration::from_secs(85));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].kind, NotificationKind::Question);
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
        let peak = |wav: &[u8]| {
            wav[44..]
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs())
                .max()
                .unwrap_or(0)
        };
        for &preset in SoundPreset::ALL {
            assert_eq!(SoundPreset::from_key(preset.key()), preset);
            assert!(!preset.label().is_empty());
            assert!(!preset.tagline().is_empty());
            for kind in [
                NotificationKind::Question,
                NotificationKind::Completed,
                NotificationKind::Stalled,
                NotificationKind::Bell,
            ] {
                let loud = synthesize_chime_wav_with(kind, preset, 1.0);
                let quiet = synthesize_chime_wav_with(kind, preset, 0.2);
                let muted = synthesize_chime_wav_with(kind, preset, 0.0);
                assert_eq!(&loud[0..4], b"RIFF");
                assert!(
                    peak(&loud) > peak(&quiet),
                    "preset {preset:?} kind {kind:?} loud <= quiet"
                );
                assert!(
                    peak(&quiet) > 100,
                    "preset {preset:?} kind {kind:?} quiet too silent"
                );
                assert_eq!(
                    peak(&muted),
                    0,
                    "preset {preset:?} kind {kind:?} muted not silent"
                );
            }
        }
        // Legacy and alias keys resolve cleanly.
        assert_eq!(SoundPreset::from_key("tahoe-trophy"), SoundPreset::TahoeTrophy);
        assert_eq!(SoundPreset::from_key("deus-ex"), SoundPreset::Cyberpunk);
        assert_eq!(SoundPreset::from_key("hev"), SoundPreset::HalfLife);
        assert_eq!(SoundPreset::from_key("fallout"), SoundPreset::PipBoy);
        assert_eq!(SoundPreset::from_key("chime"), SoundPreset::Chime);
        assert_eq!(SoundPreset::from_key("unknown-key"), SoundPreset::Glass);

        // Streak pitch ladder climbs smoothly and clamps.
        assert!(streak_pitch_multiplier(0) < streak_pitch_multiplier(1));
        assert!(streak_pitch_multiplier(1) < streak_pitch_multiplier(4));
        assert_eq!(streak_pitch_multiplier(4), streak_pitch_multiplier(9));

        // Tactile micro-foley synthesizes clean non-silent short WAVs.
        for ev in [
            FoleyEvent::DetentSnap,
            FoleyEvent::RingOpen,
            FoleyEvent::RingTick,
            FoleyEvent::RingConfirm,
            FoleyEvent::MissionToggle,
            FoleyEvent::QuickLookPop,
        ] {
            let wav = synthesize_foley_wav(ev, 0.35);
            assert_eq!(&wav[0..4], b"RIFF");
            assert!(peak(&wav) > 300, "foley {ev:?} too quiet");
        }
    }

    #[test]
    fn decodes_and_scales_audio_to_pcm_wav() {
        let peak = |wav: &[u8]| {
            wav[44..]
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs())
                .max()
                .unwrap_or(0)
        };
        let src_wav = synthesize_chime_wav_with(NotificationKind::Completed, SoundPreset::TahoeTrophy, 1.0);
        let dir = std::env::temp_dir().join(format!("srv-audio-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let src_path = dir.join("clip.wav");
        std::fs::write(&src_path, &src_wav).expect("write test wav");

        let full = decode_to_scaled_wav_bytes(&src_path, 1.0).expect("decode full");
        let half = decode_to_scaled_wav_bytes(&src_path, 0.45).expect("decode half");
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(&full[0..4], b"RIFF");
        assert_eq!(&full[8..12], b"WAVE");
        assert!(peak(&full) > 5000, "decoded full peak too low: {}", peak(&full));
        assert!(
            peak(&full) > peak(&half) && peak(&half) > 1000,
            "volume scaling failed: full={} half={}",
            peak(&full),
            peak(&half)
        );
    }

    #[test]
    fn situational_cues_detect_approval_quota_error_streak_waiting_and_rage() {
        let mut n = SessionNotifier::new();
        let t0 = Instant::now();
        let idle = make_session("s1", "api", "claude", false, false, 100, &["ready"]);
        assert!(n.update("srv1", &[idle], t0).is_empty());

        // Approval prompt routes to NeedApproval (distinct from generic NeedInput)
        let approve = make_session(
            "s1",
            "api",
            "claude",
            true,
            false,
            200,
            &["Allow this action? (y/n)"],
        );
        let evs = n.update("srv1", &[approve], t0 + Duration::from_secs(2));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].cue, AnnouncerCue::NeedApproval);

        // Waiting untouched for 95s fires StillWaiting once, then suppresses repeats
        let nudges = n.poll_still_waiting(t0 + Duration::from_secs(97));
        assert_eq!(nudges.len(), 1);
        assert_eq!(nudges[0].cue, AnnouncerCue::StillWaiting);
        assert!(n.poll_still_waiting(t0 + Duration::from_secs(180)).is_empty());

        // Rate limit / 429 routes directly to RateLimitQuota
        let quota = make_session(
            "s1",
            "api",
            "claude",
            false,
            false,
            300,
            &["HTTP 429 Too Many Requests: rate limit exceeded"],
        );
        let evs = n.update("srv1", &[quota], t0 + Duration::from_secs(105));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].cue, AnnouncerCue::RateLimitQuota);

        // Consecutive failure within 10m escalates to ErrorStreak
        let crash = make_session(
            "s1",
            "api",
            "claude",
            false,
            false,
            400,
            &["panic: database pool exhausted"],
        );
        let evs = n.update("srv1", &[crash], t0 + Duration::from_secs(120));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].cue, AnnouncerCue::ErrorStreak);

        // 4 rapid Ctrl+C interrupts within 20s trigger RageInput
        assert_eq!(n.record_interrupt(t0 + Duration::from_secs(200)), None);
        assert_eq!(n.record_interrupt(t0 + Duration::from_secs(202)), None);
        assert_eq!(n.record_interrupt(t0 + Duration::from_secs(204)), None);
        assert_eq!(
            n.record_interrupt(t0 + Duration::from_secs(206)),
            Some(AnnouncerCue::RageInput)
        );
        // Cooldown prevents immediate second RageInput
        assert_eq!(n.record_interrupt(t0 + Duration::from_secs(207)), None);

        // Verbosity gating respects Focused < Standard < Full
        assert!(AnnouncerVerbosity::Focused.allows(AnnouncerCue::RateLimitQuota));
        assert!(!AnnouncerVerbosity::Focused.allows(AnnouncerCue::Boot));
        assert!(AnnouncerVerbosity::Standard.allows(AnnouncerCue::Boot));
        assert!(!AnnouncerVerbosity::Standard.allows(AnnouncerCue::StillWaiting));
        assert!(AnnouncerVerbosity::Full.allows(AnnouncerCue::StillWaiting));
    }
}
