use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::client::SessionInfo;

const BUSY_MIN_CHANGES: u32 = 2;
const BUSY_MIN_DURATION: Duration = Duration::from_secs(2);
const BUSY_BURST_CHANGES: u32 = 4;
const BUSY_BURST_DURATION: Duration = Duration::from_millis(1200);
const IDLE_DONE_QUIET: Duration = Duration::from_millis(4500);
const SESSION_ALERT_COOLDOWN: Duration = Duration::from_secs(6);
const TERMINAL_ALERT_COOLDOWN: Duration = Duration::from_secs(4);
const GLOBAL_SOUND_COOLDOWN_MS: u64 = 700;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationKind {
    /// Agent is asking a question, requesting approval, or waiting for a choice.
    Question,
    /// Session finished an active run of work and settled back to idle/ready.
    Completed,
    /// Session process exited / ended.
    Exited,
    /// Terminal emitted an explicit BEL (`\x07`) or OSC 9/777/99 attention alert.
    Bell,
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
    question_sig: u64,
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
}

/// Tracks per-server, per-session lifecycle transitions across all connected nodes:
/// - Question / approval / interactive prompt detection (server flag + client preview heuristics)
/// - Task completion (sustained activity followed by quiet settle)
/// - Process exit
/// - Live terminal BEL & OSC 9/777/99 alerts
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
            let preview_hash = hash_preview(&s.preview);
            let last_line = last_meaningful_line(&s.preview).unwrap_or_default();
            let detected_question = if s.exited {
                None
            } else {
                detect_question_prompt(&s.preview)
            };
            let is_waiting = !s.exited && (s.waiting || detected_question.is_some());
            let q_sig = detected_question
                .as_deref()
                .map(hash_str)
                .unwrap_or(if s.waiting { 1 } else { 0 });

            if let Some(prev) = self.sessions.get_mut(&key) {
                let was_waiting = prev.waiting;
                let was_exited = prev.exited;
                let prev_q_sig = prev.question_sig;
                let content_changed =
                    s.updated > prev.last_updated_ms && preview_hash != prev.last_preview_hash;

                prev.title = title.clone();
                prev.agent = agent.clone();
                prev.waiting = is_waiting;
                prev.question_sig = q_sig;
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
                        prev.last_alert_at = Some(now);
                        events.push(SessionNotification {
                            session_id: s.id.clone(),
                            server_host: server_host.to_string(),
                            title,
                            agent,
                            kind: NotificationKind::Exited,
                            detail: non_empty(prev.last_preview_line.as_str()),
                        });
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
                    } else if !s.exited && content_changed {
                        let started = match prev.active_started_at {
                            Some(t) if now.duration_since(prev.last_activity_at) < IDLE_DONE_QUIET => {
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
                        if (prev.busy_changes >= BUSY_MIN_CHANGES && span >= BUSY_MIN_DURATION)
                            || (prev.busy_changes >= BUSY_BURST_CHANGES
                                && span >= BUSY_BURST_DURATION)
                        {
                            prev.was_busy = true;
                            prev.notified_idle = false;
                        }
                    }
                }
            } else {
                let mut tr = TrackedSession {
                    server_host: server_host.to_string(),
                    session_id: s.id.clone(),
                    title: title.clone(),
                    agent: agent.clone(),
                    waiting: is_waiting,
                    question_sig: q_sig,
                    exited: s.exited,
                    last_updated_ms: s.updated,
                    last_preview_hash: preview_hash,
                    last_preview_line: last_line.clone(),
                    active_started_at: None,
                    last_activity_at: now,
                    busy_changes: 0,
                    was_busy: false,
                    notified_idle: true,
                    last_alert_at: None,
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
            if tr.exited || tr.waiting || !tr.was_busy || tr.notified_idle {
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
        if let Some(tr) = self.sessions.get_mut(&key) {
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
            tr.last_alert_at = Some(now);
        }

        let cleaned = custom_body.as_deref().and_then(clean_excerpt);
        let kind = classify_terminal_alert(cleaned.as_deref());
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

pub fn detect_question_prompt(preview: &[String]) -> Option<String> {
    let lines: Vec<&str> = preview
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    let tail_start = lines.len().saturating_sub(6);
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
        let t = line.trim();
        if t.len() < 2 {
            return None;
        }
        if t.chars().all(|c| {
            matches!(
                c,
                '─' | '═' | '━' | '-' | '_' | '│' | '╭' | '╮' | '╰' | '╯' | ' '
            )
        }) {
            return None;
        }
        clean_excerpt(t)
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
        line.trim().hash(&mut h);
    }
    h.finish()
}

fn hash_str(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// Synthesizes a clean 16-bit PCM mono WAV (44.1 kHz) chime with warm harmonics
/// and smooth attack/decay envelope. Zero audio crate dependencies required.
pub fn synthesize_chime_wav(kind: NotificationKind) -> Vec<u8> {
    const SAMPLE_RATE: u32 = 44_100;
    // (start_sec, duration_sec, freq_hz, volume)
    let notes: &[(f32, f32, f32, f32)] = match kind {
        // Rising two-tone question chime (E5 -> B5)
        NotificationKind::Question => &[
            (0.00, 0.16, 659.25, 0.50),
            (0.12, 0.30, 987.77, 0.56),
        ],
        // Uplifting major chord arpeggio (C5 -> E5 -> G5)
        NotificationKind::Completed => &[
            (0.00, 0.16, 523.25, 0.44),
            (0.09, 0.18, 659.25, 0.46),
            (0.18, 0.34, 783.99, 0.52),
        ],
        // Clear descending exit tone (G4 -> D4)
        NotificationKind::Exited => &[
            (0.00, 0.18, 392.00, 0.46),
            (0.14, 0.30, 293.66, 0.48),
        ],
        // Crisp crystal bell (A5 + soft overtone)
        NotificationKind::Bell => &[
            (0.00, 0.26, 880.00, 0.52),
            (0.02, 0.22, 1318.51, 0.22),
        ],
    };

    let total_sec = notes
        .iter()
        .map(|(s, d, _, _)| s + d)
        .fold(0.0f32, f32::max)
        + 0.04;
    let num_samples = (total_sec * SAMPLE_RATE as f32) as usize;
    let mut mix = vec![0.0f32; num_samples];

    for &(start, dur, freq, vol) in notes {
        let start_idx = (start * SAMPLE_RATE as f32) as usize;
        let len = (dur * SAMPLE_RATE as f32) as usize;
        let attack = (0.006 * SAMPLE_RATE as f32).max(1.0);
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
                (-4.2 * p).exp() * (1.0 - p * 0.15)
            };
            let w = 2.0 * std::f32::consts::PI * freq * t;
            let wave = w.sin() + 0.28 * (2.0 * w).sin() + 0.10 * (3.0 * w).sin();
            mix[idx] += wave * env * vol * 0.65;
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

fn cached_chime_path(kind: NotificationKind) -> Option<PathBuf> {
    static QUESTION_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    static COMPLETED_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    static EXITED_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    static BELL_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();

    let (cell, slug) = match kind {
        NotificationKind::Question => (&QUESTION_PATH, "question"),
        NotificationKind::Completed => (&COMPLETED_PATH, "completed"),
        NotificationKind::Exited => (&EXITED_PATH, "exited"),
        NotificationKind::Bell => (&BELL_PATH, "bell"),
    };

    cell.get_or_init(|| {
        let path = std::env::temp_dir().join(format!("srv-sfx-{slug}-v1.wav"));
        let wav = synthesize_chime_wav(kind);
        let tmp = std::env::temp_dir().join(format!("srv-sfx-{slug}-{}.tmp", std::process::id()));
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
    })
    .clone()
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

pub fn play_notification_sound(kind: NotificationKind, bypass_cooldown: bool) {
    if !bypass_cooldown && !should_play_sound_now() {
        return;
    }
    std::thread::spawn(move || {
        let Some(wav_path) = cached_chime_path(kind) else {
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
        NotificationKind::Exited => "dialog-warning",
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

pub fn dispatch_notification(ev: &SessionNotification, enable_push: bool, enable_sound: bool) {
    if enable_sound {
        play_notification_sound(ev.kind, false);
    }
    if !enable_push {
        return;
    }

    let (tag, default_msg, timeout_ms) = match ev.kind {
        NotificationKind::Question => ("Question", "needs your input", 9000),
        NotificationKind::Completed => ("Done", "finished working", 6000),
        NotificationKind::Exited => ("Session exited", "process ended", 6000),
        NotificationKind::Bell => ("Attention", "requested attention", 6000),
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
                NotificationKind::Question => notify_rust::Urgency::Critical,
                _ => notify_rust::Urgency::Normal,
            });
            n.hint(notify_rust::Hint::Category(match kind {
                NotificationKind::Question => "im.received".into(),
                NotificationKind::Completed => "transfer.complete".into(),
                NotificationKind::Exited => "device.removed".into(),
                NotificationKind::Bell => "im.received".into(),
            }));
            if enable_sound {
                n.hint(notify_rust::Hint::SuppressSound(true));
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = kind;

        let _ = n.show();
    });
}

pub fn send_test_notification(enable_push: bool, enable_sound: bool) {
    if enable_sound {
        play_notification_sound(NotificationKind::Question, true);
    }
    if enable_push {
        let ev = SessionNotification {
            session_id: "test".into(),
            server_host: "Test".into(),
            title: "SRV Alerts".into(),
            agent: "desktop".into(),
            kind: NotificationKind::Question,
            detail: Some("Sound & OS push notifications are working!".into()),
        };
        dispatch_notification(&ev, true, false);
    }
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
        assert!(evs[0].detail.as_deref().unwrap_or("").contains("SQLite"));

        let exited = make_session("s1", "API", "claude", false, true, 4000, &["Done."]);
        let evs = notifier.update("srv1", &[exited], t0 + Duration::from_secs(10));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].kind, NotificationKind::Exited);
    }

    #[test]
    fn fires_completed_after_sustained_work_settles_quiet_and_dedups_terminal_bell() {
        let mut notifier = SessionNotifier::new();
        let t0 = Instant::now();

        let idle = make_session("s1", "App", "claude", false, false, 1000, &["❯ "]);
        assert!(notifier.update("srv1", &[idle], t0).is_empty());

        let w1 = make_session("s1", "App", "claude", false, false, 2000, &["Reading files..."]);
        assert!(notifier
            .update("srv1", &[w1], t0 + Duration::from_secs(1))
            .is_empty());
        let w2 = make_session("s1", "App", "claude", false, false, 4500, &["All 46 tests passed!"]);
        assert!(notifier
            .update("srv1", &[w2], t0 + Duration::from_secs(4))
            .is_empty());

        assert!(notifier.poll_completed(t0 + Duration::from_secs(6)).is_empty());

        let done = notifier.poll_completed(t0 + Duration::from_secs(9));
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].kind, NotificationKind::Completed);
        assert_eq!(done[0].detail.as_deref(), Some("All 46 tests passed!"));

        assert!(notifier.poll_completed(t0 + Duration::from_secs(15)).is_empty());

        let w3 = make_session("s1", "App", "claude", false, false, 20000, &["Building..."]);
        notifier.update("srv1", &[w3], t0 + Duration::from_secs(20));
        let w4 = make_session("s1", "App", "claude", false, false, 23000, &["Finished build"]);
        notifier.update("srv1", &[w4], t0 + Duration::from_secs(23));

        let bell = notifier.record_terminal_alert(
            "srv1",
            "s1",
            "App",
            "claude",
            Some("Build finished!".into()),
            t0 + Duration::from_secs(24),
        );
        assert_eq!(
            bell.as_ref().map(|b| b.kind),
            Some(NotificationKind::Completed)
        );
        assert!(notifier.poll_completed(t0 + Duration::from_secs(30)).is_empty());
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
}
