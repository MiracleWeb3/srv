//! Ultra-Low-RAM Native Linux PTY Worker Daemon (`srv-rs worker`).
//!
//! Directly replaces Go `srv-web` (15.1 MiB RSS idle), `srv-worker@*` (15+ MiB/worker),
//! and `srv-personal` (99.6 MiB RSS for 2–4 PTYs!):
//! - Native Linux `libc::openpty` + `setsid` + `TIOCSCTTY` + `TIOCSWINSZ`.
//! - Non-blocking `tokio::io::unix::AsyncFd` master reader feeding directly into our
//!   8-byte-cell `VtScreen` (`<900 KiB` total per 120×40 + 6000-line PTY, zero GC!).
//! - Event-driven `tokio::sync::Notify` for instant zero-polling `/api/sessions/wait`.
//! - Wire-compatible Unix-domain-socket HTTP/1.1 API serving `/api/sessions`,
//!   `/api/visible-sessions`, `/api/sessions/{id}/{output,input,resize,close}`,
//!   `/api/exec`, `/api/files*`, and `/api/system/stats`.

use crate::agent_bridge::{
    ask_batch, ask_session, detect_waiting_approval, spawn_fleet, wait_sessions, AskBatchRequest,
    AskRequest, FleetRequest, WaitRequest,
};
use crate::agents::{apply_agent_launch_options, cached_owner_catalog_json, lookup_agent};
use crate::ansi::clean;
use crate::dirs::{list_dirs, list_files, preview_file, resolve_target_path, write_file_atomic};
use crate::exec_engine::{run_exec_request, ExecAPIRequest};
use crate::files::{build_merkle_manifest, surgical_replace, ShardedHashCache};
use crate::grants::{now_unix, random_hex, resolve_allowed_path, valid_worker_id};
use crate::proc_stats::read_system_stats_cached;
use crate::screen::{build_wire_frame, StreamClientState};
use crate::sound_packs::{list_sound_packs, serve_pack_clip};
use crate::transfer::{
    serve_file_download, UploadCommitReq, UploadInitReq, UploadManager,
};
use crate::vt_ring::VtScreen;
use crate::ws_frame::{
    build_ws_upgrade_response, read_ws_frame, write_ws_pong, write_ws_text, WsMessage,
};
use anyhow::{anyhow, Result};
use bytes::Bytes;
use http::{header, Method, Request, Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::unix::AsyncFd;
use tokio::net::UnixListener;
use tokio::sync::Notify;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LaunchSpec {
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub dir: String,
    #[serde(default)]
    pub agent: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default)]
    pub cols: usize,
    #[serde(default)]
    pub rows: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effort: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prompt: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub parent_session: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    #[serde(flatten)]
    pub launch: LaunchSpec,
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub worker: String,
    pub started: i64,
    pub updated: i64,
    pub exited: bool,
    pub shell: bool,
    pub shared: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preview: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting: bool,
    pub revision: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompactSession {
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub agent: String,
    pub dir: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub worker: String,
    pub state: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_line: String,
}

struct PtyInner {
    info: SessionInfo,
    vt: VtScreen,
    exited: bool,
    seen_idempotency: HashSet<String>,
}

pub struct PtySession {
    pub id: String,
    pub owner: String,
    pub child_pid: i32,
    master_fd: OwnedFd,
    inner: Mutex<PtyInner>,
    changed: Notify,
    async_tx: tokio::sync::mpsc::Sender<String>,
}

impl PtySession {
    pub fn memory_bytes(&self) -> usize {
        self.inner.lock().unwrap().vt.total_memory_bytes()
    }

    pub async fn changed_notified(&self) {
        self.changed.notified().await;
    }

    /// Non-blocking fire-and-forget prompt enqueue (`<20µs`, never blocks on settle sleep!).
    pub fn write_prompt_async(&self, text: &str, idempotency_key: &str) -> Result<()> {
        if text.is_empty() || text.len() > 4 * 1024 * 1024 {
            return Err(anyhow!("invalid prompt length"));
        }
        if !idempotency_key.is_empty() {
            let mut g = self.inner.lock().unwrap();
            if g.exited {
                return Err(anyhow!("process exited"));
            }
            if g.seen_idempotency.contains(idempotency_key) {
                return Ok(());
            }
            if g.seen_idempotency.len() > 512 {
                g.seen_idempotency.clear();
            }
            g.seen_idempotency.insert(idempotency_key.to_string());
        }
        match self.async_tx.try_send(text.to_string()) {
            Ok(()) => Ok(()),
            Err(_) => self.write_input("prompt", text, ""),
        }
    }

    pub fn set_name(&self, name: &str) -> Result<()> {
        let trimmed = name.trim();
        if trimmed.chars().count() > 80 || trimmed.chars().any(|c| c.is_control()) {
            return Err(anyhow!("invalid session name"));
        }
        let mut g = self.inner.lock().unwrap();
        g.info.launch.name = trimmed.to_string();
        g.info.updated = now_millis();
        drop(g);
        self.changed.notify_waiters();
        Ok(())
    }

    pub fn redraw(&self) -> Result<()> {
        self.write_bytes(b"\x0c")?;
        if self.child_pid > 0 {
            unsafe {
                libc::kill(-self.child_pid, libc::SIGWINCH);
            }
        }
        Ok(())
    }

    pub fn write_bytes(&self, data: &[u8]) -> Result<()> {
        let fd = self.master_fd.as_raw_fd();
        let mut written = 0usize;
        while written < data.len() {
            let n = unsafe {
                libc::write(
                    fd,
                    data[written..].as_ptr() as *const libc::c_void,
                    data.len() - written,
                )
            };
            if n < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EAGAIN)
                    || err.raw_os_error() == Some(libc::EINTR)
                {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                return Err(err.into());
            }
            written += n as usize;
        }
        Ok(())
    }

    pub fn write_input(&self, input_type: &str, text: &str, idempotency_key: &str) -> Result<()> {
        if !idempotency_key.is_empty() {
            let mut g = self.inner.lock().unwrap();
            if g.seen_idempotency.contains(idempotency_key) {
                return Ok(());
            }
            if g.seen_idempotency.len() > 512 {
                g.seen_idempotency.clear();
            }
            g.seen_idempotency.insert(idempotency_key.to_string());
        }
        match input_type {
            "prompt" => {
                self.write_bytes(text.as_bytes())?;
                self.write_bytes(b"\r")
            }
            "paste" => {
                let mut payload = Vec::with_capacity(text.len() + 16);
                payload.extend_from_slice(b"\x1b[200~");
                payload.extend_from_slice(text.as_bytes());
                payload.extend_from_slice(b"\x1b[201~");
                self.write_bytes(&payload)
            }
            "fast_cmd" => {
                let mut payload = text.trim_end_matches(&['\r', '\n'][..]).as_bytes().to_vec();
                payload.push(b'\n');
                self.write_bytes(&payload)
            }
            "key" => {
                let seq: &[u8] = match text {
                    "Enter" => b"\r",
                    "Esc" => b"\x1b",
                    "Ctrl+C" => b"\x03",
                    "Tab" => b"\t",
                    "⇧Tab" => b"\x1b[Z",
                    "Backspace" => b"\x7f",
                    "↑" => b"\x1b[A",
                    "↓" => b"\x1b[B",
                    "→" => b"\x1b[C",
                    "←" => b"\x1b[D",
                    "y" => b"y",
                    "n" => b"n",
                    _ => return Err(anyhow!("unknown key: {text}")),
                };
                self.write_bytes(seq)
            }
            _ => self.write_bytes(text.as_bytes()),
        }
    }

    pub fn resize(&self, cols: usize, rows: usize) -> Result<()> {
        let cols = cols.clamp(20, 240);
        let rows = rows.clamp(6, 240);
        let ws = libc::winsize {
            ws_row: rows as u16,
            ws_col: cols as u16,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        unsafe {
            libc::ioctl(self.master_fd.as_raw_fd(), libc::TIOCSWINSZ, &ws);
        }
        let mut g = self.inner.lock().unwrap();
        g.vt.resize(cols, rows);
        g.info.launch.cols = cols;
        g.info.launch.rows = rows;
        g.info.updated = now_millis();
        drop(g);
        self.changed.notify_waiters();
        Ok(())
    }

    pub fn snapshot_info(&self, with_preview: bool) -> SessionInfo {
        let g = self.inner.lock().unwrap();
        let mut info = g.info.clone();
        info.exited = g.exited;
        info.shell = g.vt.shell_active || info.launch.agent.eq_ignore_ascii_case("shell");
        if with_preview {
            let mut plain = String::with_capacity(g.vt.cols() * g.vt.rows());
            g.vt.render_plain_into(&mut plain);
            let lines: Vec<String> = plain
                .lines()
                .map(|l| l.trim_end().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            let start = lines.len().saturating_sub(16);
            info.preview = lines[start..].to_vec();
            info.waiting = detect_waiting_approval(&info.preview, info.shell, info.exited);
        }
        info
    }

    pub fn compact_info(&self) -> CompactSession {
        let g = self.inner.lock().unwrap();
        let mut plain = String::with_capacity(2048);
        g.vt.render_plain_into(&mut plain);
        let last_line = plain
            .lines()
            .rev()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(|l| clean(l).into_owned())
            .unwrap_or_default();
        let state = if g.exited { "exited" } else { "ready" };
        CompactSession {
            id: g.info.id.clone(),
            name: g.info.launch.name.clone(),
            agent: g.info.launch.agent.clone(),
            dir: g.info.launch.dir.clone(),
            worker: g.info.worker.clone(),
            state: state.to_string(),
            last_line,
        }
    }

    pub fn output_text(&self, max_lines: usize) -> String {
        let g = self.inner.lock().unwrap();
        let mut out_lines: Vec<String> = Vec::new();
        let mut plain = String::with_capacity(g.vt.cols() * g.vt.rows());
        g.vt.render_plain_into(&mut plain);
        let screen_lines: Vec<String> = plain
            .lines()
            .map(|l| l.trim_end().to_string())
            .filter(|l| !l.is_empty())
            .collect();
        if screen_lines.len() < max_lines {
            let need = max_lines - screen_lines.len();
            let avail = g.vt.scrollback.len().min(need);
            for off in (0..avail).rev() {
                if let Some(bytes) = g.vt.scrollback.get_from_tail(off) {
                    let s = String::from_utf8_lossy(bytes);
                    out_lines.push(clean(&s).into_owned());
                }
            }
        }
        out_lines.extend(screen_lines);
        let start = out_lines.len().saturating_sub(max_lines);
        out_lines[start..].join("\n")
    }

    pub fn terminate(&self) {
        if self.child_pid > 0 {
            unsafe {
                libc::kill(-self.child_pid, libc::SIGKILL);
                libc::kill(self.child_pid, libc::SIGKILL);
            }
        }
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        self.terminate();
    }
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_else(|_| now_unix() * 1000)
}

#[cfg(unix)]
fn set_nonblocking(fd: RawFd) -> Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

/// Pure-Rust PTY Session Hub + File Hash Cache + Non-PTY Exec Engine.
pub struct PtyHub {
    pub home: PathBuf,
    pub sessions: RwLock<HashMap<String, Arc<PtySession>>>,
    pub hash_cache: ShardedHashCache,
    pub uploads: UploadManager,
    pub events_notify: Notify,
}

impl PtyHub {
    pub fn new(home: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            home,
            sessions: RwLock::new(HashMap::with_capacity(16)),
            hash_cache: ShardedHashCache::new(),
            uploads: UploadManager::new(),
            events_notify: Notify::new(),
        })
    }

    /// Spawns a real Linux PTY session via `libc::openpty` + `fork/exec` with zero GC overhead.
    pub fn spawn_session(self: &Arc<Self>, mut spec: LaunchSpec, owner: String) -> Result<Arc<PtySession>> {
        if spec.cols == 0 {
            spec.cols = 120;
        }
        if spec.rows == 0 {
            spec.rows = 40;
        }
        spec.cols = spec.cols.clamp(20, 240);
        spec.rows = spec.rows.clamp(6, 240);
        if spec.host.is_empty() {
            spec.host = "local".into();
        }
        if spec.agent.is_empty() {
            spec.agent = "shell".into();
        }
        let work_dir = if spec.dir.is_empty() || spec.dir == "~" {
            self.home.clone()
        } else if let Some(rest) = spec.dir.strip_prefix("~/") {
            self.home.join(rest)
        } else if Path::new(&spec.dir).is_absolute() {
            PathBuf::from(&spec.dir)
        } else {
            self.home.join(&spec.dir)
        };
        if !work_dir.is_dir() {
            return Err(anyhow!("working directory does not exist: {}", work_dir.display()));
        }
        spec.dir = work_dir.to_string_lossy().into_owned();

        let (prog, argv): (String, Vec<String>) = if !spec.args.is_empty() {
            (spec.args[0].clone(), spec.args[1..].to_vec())
        } else if spec.agent.eq_ignore_ascii_case("shell") {
            let sh = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
            let sh = if Path::new(&sh).is_file() {
                sh
            } else {
                "/bin/sh".into()
            };
            (sh, vec!["-i".into()])
        } else {
            let base = lookup_agent(&spec.agent)
                .map(|a| a.command)
                .unwrap_or_else(|| vec![spec.agent.clone()]);
            let (full_argv, _) = apply_agent_launch_options(
                &spec.agent,
                &base,
                &spec.model,
                &spec.effort,
                &spec.prompt,
            );
            if full_argv.is_empty() {
                (spec.agent.clone(), Vec::new())
            } else {
                (full_argv[0].clone(), full_argv[1..].to_vec())
            }
        };

        let mut master: RawFd = -1;
        let mut slave: RawFd = -1;
        let mut ws = libc::winsize {
            ws_row: spec.rows as u16,
            ws_col: spec.cols as u16,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        if unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut ws,
            )
        } != 0
        {
            return Err(std::io::Error::last_os_error().into());
        }

        // Dup master FD for the async reader task; keep one owned master FD on PtySession for writes/ioctl.
        let read_fd = unsafe { libc::dup(master) };
        if read_fd < 0 {
            let err = std::io::Error::last_os_error();
            unsafe {
                libc::close(master);
                libc::close(slave);
            }
            return Err(err.into());
        }
        set_nonblocking(master)?;
        set_nonblocking(read_fd)?;

        let id = random_hex(16);
        let c_prog = CString::new(prog.as_str())?;
        let mut c_args: Vec<CString> = Vec::with_capacity(argv.len() + 1);
        c_args.push(c_prog.clone());
        for a in &argv {
            c_args.push(CString::new(a.as_str())?);
        }
        let mut c_ptrs: Vec<*const libc::c_char> = c_args.iter().map(|s| s.as_ptr()).collect();
        c_ptrs.push(std::ptr::null());
        let c_dir = CString::new(work_dir.to_string_lossy().as_bytes())?;
        let c_term_k = CString::new("TERM").unwrap();
        let c_term_v = CString::new("xterm-256color").unwrap();
        let c_path_k = CString::new("PATH").unwrap();
        let cur_path = std::env::var("PATH").unwrap_or_default();
        let mut path_parts: Vec<String> = Vec::new();
        for extra in [
            self.home.join(".local/bin"),
            self.home.join(".cargo/bin"),
            self.home.join(".opencode/bin"),
            self.home.join(".npm-global/bin"),
            PathBuf::from("/usr/local/lib/srv-web/agents"),
        ] {
            let s = extra.to_string_lossy().into_owned();
            if extra.is_dir() && !cur_path.split(':').any(|p| p == s) && !path_parts.contains(&s) {
                path_parts.push(s);
            }
        }
        if !cur_path.is_empty() {
            path_parts.push(cur_path);
        }
        let c_path_v = CString::new(path_parts.join(":")).ok();
        let c_sid_k = CString::new("SRV_SESSION_ID").unwrap();
        let c_sid_v = CString::new(id.as_str())?;
        let c_owner_k = CString::new("SRV_SESSION_OWNER").unwrap();
        let c_owner_v = if !owner.is_empty() {
            Some(CString::new(owner.as_str())?)
        } else {
            None
        };
        let c_parent_k = CString::new("SRV_PARENT_SESSION_ID").unwrap();
        let c_parent_v = if !spec.parent_session.is_empty() {
            Some(CString::new(spec.parent_session.as_str())?)
        } else {
            None
        };

        let pid = unsafe { libc::fork() };
        if pid < 0 {
            let err = std::io::Error::last_os_error();
            unsafe {
                libc::close(master);
                libc::close(read_fd);
                libc::close(slave);
            }
            return Err(err.into());
        }
        if pid == 0 {
            // Child process: detach session, attach controlling TTY, dup2 stdio, chdir, execvp!
            unsafe {
                libc::close(master);
                libc::close(read_fd);
                libc::setsid();
                libc::ioctl(slave, libc::TIOCSCTTY as _, 0);
                libc::dup2(slave, 0);
                libc::dup2(slave, 1);
                libc::dup2(slave, 2);
                if slave > 2 {
                    libc::close(slave);
                }
                let _ = libc::chdir(c_dir.as_ptr());
                let prev_umask = libc::umask(0o022);
                if prev_umask != 0o077 {
                    libc::umask(prev_umask);
                }
                libc::setenv(c_term_k.as_ptr(), c_term_v.as_ptr(), 1);
                if let Some(ref v) = c_path_v {
                    libc::setenv(c_path_k.as_ptr(), v.as_ptr(), 1);
                }
                libc::setenv(c_sid_k.as_ptr(), c_sid_v.as_ptr(), 1);
                if let Some(ref v) = c_owner_v {
                    libc::setenv(c_owner_k.as_ptr(), v.as_ptr(), 1);
                } else {
                    libc::unsetenv(c_owner_k.as_ptr());
                }
                if let Some(ref v) = c_parent_v {
                    libc::setenv(c_parent_k.as_ptr(), v.as_ptr(), 1);
                } else {
                    libc::unsetenv(c_parent_k.as_ptr());
                }
                libc::execvp(c_prog.as_ptr(), c_ptrs.as_ptr());
                libc::_exit(127);
            }
        }

        // Parent closes slave FD immediately so EOF triggers cleanly on child exit.
        unsafe {
            libc::close(slave);
        }

        let now = now_millis();
        let info = SessionInfo {
            launch: spec.clone(),
            id: id.clone(),
            worker: owner.clone(),
            started: now,
            updated: now,
            exited: false,
            shell: spec.agent.eq_ignore_ascii_case("shell"),
            shared: false,
            preview: Vec::new(),
            waiting: false,
            revision: random_hex(8),
        };

        let (async_tx, mut async_rx) = tokio::sync::mpsc::channel::<String>(64);
        let sess = Arc::new(PtySession {
            id: id.clone(),
            owner,
            child_pid: pid,
            master_fd: unsafe { OwnedFd::from_raw_fd(master) },
            inner: Mutex::new(PtyInner {
                info,
                vt: VtScreen::new(spec.cols, spec.rows, 6000),
                exited: false,
                seen_idempotency: HashSet::new(),
            }),
            changed: Notify::new(),
            async_tx,
        });

        // Per-session FIFO async prompt drain task (non-blocking wait: false ask delivery)
        let sess_async = sess.clone();
        tokio::spawn(async move {
            while let Some(text) = async_rx.recv().await {
                let (exited, is_shell) = {
                    let g = sess_async.inner.lock().unwrap();
                    (g.exited, g.info.shell || g.info.launch.agent.eq_ignore_ascii_case("shell"))
                };
                if exited {
                    break;
                }
                if is_shell {
                    let _ = sess_async.write_input("fast_cmd", &text, "");
                } else {
                    if sess_async.write_input("paste", &text, "").is_ok() {
                        tokio::time::sleep(Duration::from_millis(35)).await;
                        let _ = sess_async.write_bytes(b"\r");
                    }
                }
            }
        });

        self.sessions.write().unwrap().insert(id, sess.clone());
        self.events_notify.notify_waiters();

        // Spawn async non-blocking PTY master reader task (feeds directly into VtScreen!)
        let sess_reader = sess.clone();
        let hub_reader = self.clone();
        tokio::spawn(async move {
            let owned_read = unsafe { OwnedFd::from_raw_fd(read_fd) };
            #[allow(deprecated)]
            let Ok(async_fd) = AsyncFd::new(owned_read) else {
                return;
            };
            let mut buf = [0u8; 32768];
            loop {
                let Ok(mut guard) = async_fd.readable().await else {
                    break;
                };
                match guard.try_io(|inner| {
                    let n = unsafe {
                        libc::read(
                            inner.as_raw_fd(),
                            buf.as_mut_ptr() as *mut libc::c_void,
                            buf.len(),
                        )
                    };
                    if n < 0 {
                        Err(std::io::Error::last_os_error())
                    } else {
                        Ok(n as usize)
                    }
                }) {
                    Ok(Ok(0)) => break,
                    Ok(Ok(n)) => {
                        {
                            let mut g = sess_reader.inner.lock().unwrap();
                            g.vt.feed(&buf[..n]);
                            g.info.updated = now_millis();
                        }
                        sess_reader.changed.notify_waiters();
                    }
                    Ok(Err(_)) => break,
                    Err(_would_block) => continue,
                }
            }
            // Reap child without blocking the Tokio runtime threads.
            let cpid = sess_reader.child_pid;
            let _ = tokio::task::spawn_blocking(move || {
                let mut status: libc::c_int = 0;
                unsafe {
                    libc::waitpid(cpid, &mut status, 0);
                }
            })
            .await;
            {
                let mut g = sess_reader.inner.lock().unwrap();
                g.exited = true;
                g.info.exited = true;
                g.info.updated = now_millis();
            }
            sess_reader.changed.notify_waiters();
            hub_reader.events_notify.notify_waiters();
        });

        Ok(sess)
    }

    pub fn get(&self, id: &str) -> Option<Arc<PtySession>> {
        self.sessions.read().unwrap().get(id).cloned()
    }

    pub fn list(&self, with_preview: bool) -> Vec<SessionInfo> {
        let sessions: Vec<Arc<PtySession>> = self.sessions.read().unwrap().values().cloned().collect();
        let mut out: Vec<SessionInfo> = sessions
            .into_iter()
            .map(|s| s.snapshot_info(with_preview))
            .collect();
        out.sort_by(|a, b| a.started.cmp(&b.started));
        out
    }

    pub fn list_compact(&self) -> Vec<CompactSession> {
        let sessions: Vec<Arc<PtySession>> = self.sessions.read().unwrap().values().cloned().collect();
        sessions.into_iter().map(|s| s.compact_info()).collect()
    }

    pub fn close(&self, id: &str) -> bool {
        if let Some(sess) = self.sessions.write().unwrap().remove(id) {
            sess.terminate();
            self.events_notify.notify_waiters();
            true
        } else {
            false
        }
    }

    /// Resolves `(parent_session_id, owner)` for a Unix socket caller PID by walking its
    /// kernel-verified ancestor PID chain against active PTY sessions, with a fallback to
    /// `/proc/<pid>/environ` (`SRV_SESSION_ID` / `SRV_SESSION_OWNER`) for reparented children.
    pub fn resolve_caller_session(&self, peer_pid: i32) -> Option<(String, String)> {
        if peer_pid <= 1 || peer_pid == std::process::id() as i32 {
            return None;
        }
        let pid_map: HashMap<i32, (String, String)> = {
            let g = self.sessions.read().unwrap();
            g.values()
                .filter(|s| s.child_pid > 0)
                .map(|s| (s.child_pid, (s.id.clone(), s.owner.clone())))
                .collect()
        };

        if !pid_map.is_empty() {
            let mut cur = peer_pid;
            for _ in 0..64 {
                if let Some(found) = pid_map.get(&cur) {
                    return Some(found.clone());
                }
                let Some(ppid) = read_proc_ppid(cur) else {
                    break;
                };
                if ppid <= 1 || ppid == cur {
                    break;
                }
                cur = ppid;
            }
        }

        // Fallback for detached/reparented subprocesses (setsid / nohup / double-fork)
        let (env_sid, env_owner) = read_proc_srv_env(peer_pid);
        if let Some(ref sid) = env_sid {
            if let Some(sess) = self.get(sid) {
                return Some((sess.id.clone(), sess.owner.clone()));
            }
        }
        if let Some(owner) = env_owner {
            if valid_worker_id(&owner) {
                return Some((env_sid.unwrap_or_default(), owner));
            }
        }
        None
    }
}

fn read_proc_ppid(pid: i32) -> Option<i32> {
    let raw = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rparen = raw.rfind(')')?;
    let after = raw.get(rparen + 1..)?.trim_start();
    // Fields after "(comm)": state(0) ppid(1) pgrp(2) session(3) ...
    after.split_whitespace().nth(1)?.parse::<i32>().ok()
}

fn read_proc_srv_env(pid: i32) -> (Option<String>, Option<String>) {
    let Ok(raw) = std::fs::read(format!("/proc/{pid}/environ")) else {
        return (None, None);
    };
    let mut sid = None;
    let mut owner = None;
    for entry in raw.split(|&b| b == 0) {
        if let Some(v) = entry.strip_prefix(b"SRV_SESSION_ID=") {
            let s = String::from_utf8_lossy(v).trim().to_string();
            if !s.is_empty() {
                sid = Some(s);
            }
        } else if let Some(v) = entry.strip_prefix(b"SRV_SESSION_OWNER=") {
            let s = String::from_utf8_lossy(v).trim().to_string();
            if !s.is_empty() {
                owner = Some(s);
            }
        }
    }
    (sid, owner)
}

fn resolve_effective_owner_and_parent(
    hub: &PtyHub,
    viewer_hdr: &str,
    parent_hdr: &str,
    owner_hdr: &str,
    body_parent: &str,
    peer_pid: Option<i32>,
) -> (String, String) {
    let explicit_parent = if !body_parent.trim().is_empty() {
        body_parent.trim()
    } else {
        parent_hdr.trim()
    };

    if !viewer_hdr.trim().is_empty() {
        return (viewer_hdr.trim().to_string(), explicit_parent.to_string());
    }

    if !explicit_parent.is_empty() {
        if let Some(parent_sess) = hub.get(explicit_parent) {
            return (parent_sess.owner.clone(), parent_sess.id.clone());
        }
        let oh = owner_hdr.trim();
        if !oh.is_empty() && valid_worker_id(oh) {
            return (oh.to_string(), explicit_parent.to_string());
        }
    }

    if let Some(pid) = peer_pid {
        if let Some((psid, owner)) = hub.resolve_caller_session(pid) {
            let parent = if !explicit_parent.is_empty() {
                explicit_parent.to_string()
            } else {
                psid
            };
            return (owner, parent);
        }
    }

    let oh = owner_hdr.trim();
    if !oh.is_empty() && valid_worker_id(oh) {
        return (oh.to_string(), explicit_parent.to_string());
    }

    (String::new(), explicit_parent.to_string())
}

fn json_resp<T: Serialize>(status: StatusCode, val: &T) -> Response<Full<Bytes>> {
    let body = serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec());
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(body)))
        .unwrap()
}

fn err_resp(status: StatusCode, msg: &str) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Full::new(Bytes::from(msg.to_string())))
        .unwrap()
}

fn query_param<'a>(query: &'a str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(percent_decode(v));
            }
        }
    }
    None
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub async fn handle_worker_request(
    hub: Arc<PtyHub>,
    req: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, std::convert::Infallible> {
    handle_worker_request_with_peer(hub, req, None).await
}

pub async fn handle_worker_request_with_peer(
    hub: Arc<PtyHub>,
    mut req: Request<Incoming>,
    peer_pid: Option<i32>,
) -> Result<Response<Full<Bytes>>, std::convert::Infallible> {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let query = req.uri().query().unwrap_or("").to_string();
    let viewer_id = req
        .headers()
        .get("x-srv-viewer")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let parent_session_hdr = req
        .headers()
        .get("x-srv-parent-session")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let session_owner_hdr = req
        .headers()
        .get("x-srv-session-owner")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let idem_key = req
        .headers()
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let policy_allowed_dirs: Option<Vec<String>> = req
        .headers()
        .get("x-srv-policy")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        .and_then(|v| v.get("allowed_dirs")?.as_array().cloned())
        .map(|arr| {
            arr.into_iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        });

    let route = path.strip_prefix("/api/").unwrap_or("");
    let parts: Vec<&str> = route.split('/').filter(|s| !s.is_empty()).collect();

    match (method.clone(), parts.as_slice()) {
        (Method::GET, ["catalog"]) => {
            let role = req
                .headers()
                .get("x-srv-role")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("owner");
            let is_owner = role == "owner";
            let payload = cached_owner_catalog_json(&hub.home, is_owner, is_owner, false);
            return Ok(Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Full::new(Bytes::from(payload)))
                .unwrap());
        }
        (Method::GET, ["sound-packs"]) => {
            return Ok(json_resp(StatusCode::OK, &list_sound_packs(&hub.home)));
        }
        (Method::GET, ["sound-packs", pack_id, "clip", rest @ ..]) if !rest.is_empty() => {
            let rel = rest.join("/");
            match serve_pack_clip(&hub.home, pack_id, &rel) {
                Ok(resp) => return Ok(resp),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::NOT_FOUND),
                        &m,
                    ))
                }
            }
        }
        (Method::POST, ["sessions", "fleet"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(mut freq) = serde_json::from_slice::<FleetRequest>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let (effective_owner, effective_parent) = resolve_effective_owner_and_parent(
                &hub,
                &viewer_id,
                &parent_session_hdr,
                &session_owner_hdr,
                &freq.parent_session,
                peer_pid,
            );
            if !effective_parent.is_empty() {
                for item in &mut freq.sessions {
                    if item.launch.parent_session.trim().is_empty() {
                        item.launch.parent_session = effective_parent.clone();
                    }
                }
            }
            let resp = spawn_fleet(&hub, &freq, effective_owner).await;
            return Ok(json_resp(StatusCode::OK, &resp));
        }
        (Method::POST, ["sessions", "ask-batch"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(breq) = serde_json::from_slice::<AskBatchRequest>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let resp = ask_batch(&hub, &breq).await;
            return Ok(json_resp(StatusCode::OK, &resp));
        }
        (Method::POST, ["sessions", "wait"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(wreq) = serde_json::from_slice::<WaitRequest>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let resp = wait_sessions(&hub, &wreq).await;
            return Ok(json_resp(StatusCode::OK, &resp));
        }
        (Method::GET, ["system", "stats"]) => {
            return Ok(json_resp(StatusCode::OK, &read_system_stats_cached()));
        }
        (Method::GET, ["sessions"]) | (Method::GET, ["visible-sessions"]) => {
            if query_param(&query, "compact").as_deref() == Some("1") {
                return Ok(json_resp(StatusCode::OK, &hub.list_compact()));
            }
            let preview = query_param(&query, "preview").as_deref() == Some("1");
            return Ok(json_resp(StatusCode::OK, &hub.list(preview)));
        }
        (Method::GET, ["session-access", sid]) => {
            if let Some(sess) = hub.get(sid) {
                return Ok(json_resp(StatusCode::OK, &sess.snapshot_info(false)));
            }
            return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
        }
        (Method::POST, ["sessions"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(mut spec) = serde_json::from_slice::<LaunchSpec>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let (effective_owner, effective_parent) = resolve_effective_owner_and_parent(
                &hub,
                &viewer_id,
                &parent_session_hdr,
                &session_owner_hdr,
                &spec.parent_session,
                peer_pid,
            );
            if spec.parent_session.trim().is_empty() && !effective_parent.is_empty() {
                spec.parent_session = effective_parent;
            }
            match hub.spawn_session(spec, effective_owner) {
                Ok(sess) => return Ok(json_resp(StatusCode::OK, &sess.snapshot_info(false))),
                Err(e) => return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string())),
            }
        }
        (Method::GET, ["sessions", sid, "stream"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let Some(resp) = build_ws_upgrade_response(&req) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "websocket upgrade required"));
            };
            let is_desktop = query_param(&query, "client").as_deref() == Some("desktop");
            let upgrade_fut = hyper::upgrade::on(&mut req);
            tokio::spawn(async move {
                let Ok(upgraded) = upgrade_fut.await else {
                    return;
                };
                let io = TokioIo::new(upgraded);
                let (mut r_half, mut w_half) = tokio::io::split(io);
                let (pong_tx, mut pong_rx) = tokio::sync::mpsc::channel::<String>(8);
                let sess_in = sess.clone();
                let reader_task = tokio::spawn(async move {
                    while let Ok(msg) = read_ws_frame(&mut r_half, 4 * 1024 * 1024).await {
                        match msg {
                            WsMessage::Text(txt) => {
                                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                                    let kind = v.get("type").and_then(|x| x.as_str()).unwrap_or("raw");
                                    let text = v.get("text").and_then(|x| x.as_str()).unwrap_or("");
                                    if kind == "ping" {
                                        let _ = pong_tx.try_send(text.to_string());
                                    } else if kind != "pong" && kind != "ack" {
                                        let _ = sess_in.write_input(kind, text, "");
                                    }
                                }
                            }
                            WsMessage::Binary(raw) => {
                                let _ = sess_in.write_bytes(&raw);
                            }
                            WsMessage::Close => break,
                            _ => {}
                        }
                    }
                });

                let mut seq = 0u64;
                let mut client_st = StreamClientState {
                    desktop: is_desktop,
                    ..Default::default()
                };
                // Initial 100% srv-desktop/xterm.js wire-compatible snapshot frame
                let first_json = {
                    let mut g = sess.inner.lock().unwrap();
                    let exited = g.exited;
                    seq += 1;
                    let f = build_wire_frame(&mut g.vt, exited, seq, &mut client_st);
                    serde_json::to_vec(&f).unwrap_or_default()
                };
                if write_ws_text(&mut w_half, &first_json).await.is_err() {
                    reader_task.abort();
                    return;
                }
                loop {
                    tokio::select! {
                        Some(nonce) = pong_rx.recv() => {
                            let pong = serde_json::to_vec(&serde_json::json!({"type":"pong","text":nonce})).unwrap();
                            if write_ws_text(&mut w_half, &pong).await.is_err() {
                                break;
                            }
                        }
                        _ = sess.changed.notified() => {
                            let (frame_json, exited) = {
                                let mut g = sess.inner.lock().unwrap();
                                let exited = g.exited;
                                seq += 1;
                                let f = build_wire_frame(&mut g.vt, exited, seq, &mut client_st);
                                (serde_json::to_vec(&f).unwrap_or_default(), exited)
                            };
                            if write_ws_text(&mut w_half, &frame_json).await.is_err() || exited {
                                break;
                            }
                        }
                        _ = tokio::time::sleep(Duration::from_secs(15)) => {
                            if write_ws_pong(&mut w_half, b"").await.is_err() {
                                break;
                            }
                        }
                    }
                }
                reader_task.abort();
            });
            return Ok(resp);
        }
        (Method::POST, ["sessions", sid, "ask"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(areq) = serde_json::from_slice::<AskRequest>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            match ask_session(&sess, &areq).await {
                Ok(resp) => return Ok(json_resp(StatusCode::OK, &resp)),
                Err(e) => return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string())),
            }
        }
        (Method::POST, ["sessions", sid, "name"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct NameReq { name: String }
            let Ok(nreq) = serde_json::from_slice::<NameReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            match sess.set_name(&nreq.name) {
                Ok(()) => {
                    hub.events_notify.notify_waiters();
                    return Ok(json_resp(StatusCode::OK, &sess.snapshot_info(false)));
                }
                Err(e) => return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string())),
            }
        }
        (Method::POST, ["sessions", sid, "redraw"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let _ = sess.redraw();
            return Ok(err_resp(StatusCode::NO_CONTENT, ""));
        }
        (Method::GET, ["sessions", sid, "output"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let lines = query_param(&query, "lines")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(100)
                .clamp(1, 6000);
            let text = sess.output_text(lines);
            return Ok(json_resp(
                StatusCode::OK,
                &serde_json::json!({
                    "id": sid,
                    "source": "vt",
                    "text": text,
                }),
            ));
        }
        (Method::POST, ["sessions", sid, "input"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct InReq {
                #[serde(rename = "type", default)]
                kind: String,
                #[serde(default)]
                text: String,
            }
            let Ok(inp) = serde_json::from_slice::<InReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            if let Err(e) = sess.write_input(&inp.kind, &inp.text, &idem_key) {
                return Ok(err_resp(StatusCode::CONFLICT, &e.to_string()));
            }
            return Ok(err_resp(StatusCode::NO_CONTENT, ""));
        }
        (Method::POST, ["sessions", sid, "resize"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct Sz {
                #[serde(alias = "Cols")]
                cols: usize,
                #[serde(alias = "Rows")]
                rows: usize,
            }
            let Ok(sz) = serde_json::from_slice::<Sz>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let _ = sess.resize(sz.cols, sz.rows);
            return Ok(err_resp(StatusCode::NO_CONTENT, ""));
        }
        (Method::POST, ["sessions", sid, "visibility"]) => {
            let Some(sess) = hub.get(sid) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
            };
            let _ = req.into_body().collect().await;
            return Ok(json_resp(StatusCode::OK, &sess.snapshot_info(false)));
        }
        (Method::POST, ["sessions", sid, "close"]) => {
            if hub.close(sid) {
                return Ok(err_resp(StatusCode::NO_CONTENT, ""));
            }
            return Ok(err_resp(StatusCode::NOT_FOUND, "not found"));
        }
        (Method::POST, ["exec"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(mut exec_req) = serde_json::from_slice::<ExecAPIRequest>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let (effective_owner, effective_parent) = resolve_effective_owner_and_parent(
                &hub,
                &viewer_id,
                &parent_session_hdr,
                &session_owner_hdr,
                "",
                peer_pid,
            );
            if !effective_owner.is_empty() {
                exec_req
                    .item
                    .env
                    .insert("SRV_SESSION_OWNER".into(), effective_owner.clone());
                if !effective_parent.is_empty() {
                    exec_req
                        .item
                        .env
                        .entry("SRV_SESSION_ID".into())
                        .or_insert_with(|| effective_parent.clone());
                }
                for sub in &mut exec_req.commands {
                    sub.env
                        .insert("SRV_SESSION_OWNER".into(), effective_owner.clone());
                    if !effective_parent.is_empty() {
                        sub.env
                            .entry("SRV_SESSION_ID".into())
                            .or_insert_with(|| effective_parent.clone());
                    }
                }
            }
            match run_exec_request(&hub.home, &exec_req, policy_allowed_dirs.as_deref()).await {
                Ok(resp) => return Ok(json_resp(StatusCode::OK, &resp)),
                Err((code, msg)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST),
                        &msg,
                    ));
                }
            }
        }
        (Method::GET, ["dirs"]) => {
            let raw_path = query_param(&query, "path").unwrap_or_else(|| "~".into());
            match list_dirs(&hub.home, &raw_path, policy_allowed_dirs.as_deref()) {
                Ok(listing) => return Ok(json_resp(StatusCode::OK, &listing)),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            }
        }
        (Method::POST, ["dirs"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct MkdirReq {
                path: String,
            }
            let Ok(mreq) = serde_json::from_slice::<MkdirReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let target = match resolve_target_path(&hub.home, &mreq.path, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            };
            if let Err(e) = std::fs::create_dir_all(&target) {
                return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string()));
            }
            match list_dirs(&hub.home, &target.to_string_lossy(), policy_allowed_dirs.as_deref()) {
                Ok(listing) => return Ok(json_resp(StatusCode::OK, &listing)),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
                        &m,
                    ))
                }
            }
        }
        (Method::GET, ["files"]) => {
            let raw_path = query_param(&query, "path").unwrap_or_else(|| "~".into());
            let show_hidden = query_param(&query, "hidden").as_deref() == Some("1");
            match list_files(&hub.home, &raw_path, show_hidden, policy_allowed_dirs.as_deref()) {
                Ok(listing) => return Ok(json_resp(StatusCode::OK, &listing)),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            }
        }
        (Method::GET, ["files", "preview"]) => {
            let raw_path = query_param(&query, "path").unwrap_or_default();
            let start_line = query_param(&query, "start_line").and_then(|s| s.parse().ok());
            let end_line = query_param(&query, "end_line").and_then(|s| s.parse().ok());
            let offset = query_param(&query, "offset").and_then(|s| s.parse().ok());
            let limit = query_param(&query, "limit").and_then(|s| s.parse().ok());
            match preview_file(
                &hub.home,
                &raw_path,
                start_line,
                end_line,
                offset,
                limit,
                policy_allowed_dirs.as_deref(),
            ) {
                Ok(prev) => return Ok(json_resp(StatusCode::OK, &prev)),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            }
        }
        (Method::POST, ["files", "write"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct WriteReq {
                path: String,
                content: String,
                #[serde(default)]
                expected_mod_time: Option<i64>,
            }
            let Ok(wreq) = serde_json::from_slice::<WriteReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            match write_file_atomic(
                &hub.home,
                &wreq.path,
                &wreq.content,
                wreq.expected_mod_time,
                policy_allowed_dirs.as_deref(),
            ) {
                Ok((p, sz, mtime)) => {
                    return Ok(json_resp(
                        StatusCode::OK,
                        &serde_json::json!({
                            "path": p.to_string_lossy(),
                            "size": sz,
                            "mod_time": mtime,
                        }),
                    ))
                }
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            }
        }
        (Method::POST, ["files", "mkdir"]) => {
            let body_bytes = req
                .into_body()
                .collect()
                .await
                .map(|b| b.to_bytes())
                .unwrap_or_default();
            #[derive(Deserialize, Default)]
            struct MkReq {
                #[serde(default)]
                path: String,
            }
            let raw_p = serde_json::from_slice::<MkReq>(&body_bytes)
                .ok()
                .map(|r| r.path)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| query_param(&query, "path"))
                .unwrap_or_default();
            if raw_p.trim().is_empty() {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "path is required"));
            }
            let target = match resolve_target_path(&hub.home, &raw_p, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            };
            if let Err(e) = std::fs::create_dir_all(&target) {
                return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string()));
            }
            return Ok(json_resp(
                StatusCode::OK,
                &serde_json::json!({ "path": target.to_string_lossy() }),
            ));
        }
        (Method::DELETE, ["files"]) => {
            let raw_path = query_param(&query, "path").unwrap_or_default();
            let recursive = query_param(&query, "recursive").as_deref() == Some("1");
            let target = match resolve_target_path(&hub.home, &raw_path, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            };
            let res = if target.is_dir() {
                if recursive {
                    std::fs::remove_dir_all(&target)
                } else {
                    std::fs::remove_dir(&target)
                }
            } else {
                std::fs::remove_file(&target)
            };
            match res {
                Ok(()) => return Ok(err_resp(StatusCode::NO_CONTENT, "")),
                Err(e) => return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string())),
            }
        }
        (Method::POST, ["files", "rename"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct RenReq {
                from: String,
                to: String,
            }
            let Ok(rreq) = serde_json::from_slice::<RenReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let src = match resolve_target_path(&hub.home, &rreq.from, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            };
            let dst = match resolve_target_path(&hub.home, &rreq.to, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            };
            if let Err(e) = std::fs::rename(&src, &dst) {
                return Ok(err_resp(StatusCode::BAD_REQUEST, &e.to_string()));
            }
            return Ok(json_resp(
                StatusCode::OK,
                &serde_json::json!({ "from": src.to_string_lossy(), "to": dst.to_string_lossy() }),
            ));
        }
        (Method::GET, ["files", "download"]) | (Method::HEAD, ["files", "download"]) => {
            let head_only = method == Method::HEAD;
            let raw_path = query_param(&query, "path").unwrap_or_default();
            let range_hdr = req
                .headers()
                .get(header::RANGE)
                .and_then(|v| v.to_str().ok());
            match serve_file_download(
                &hub.home,
                &raw_path,
                range_hdr,
                head_only,
                policy_allowed_dirs.as_deref(),
            ) {
                Ok(resp) => return Ok(resp),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            }
        }
        (Method::POST, ["files", "upload-init"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(ireq) = serde_json::from_slice::<UploadInitReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            match hub.uploads.init_upload(
                &hub.home,
                &ireq,
                &viewer_id,
                policy_allowed_dirs.as_deref(),
            ) {
                Ok(resp) => return Ok(json_resp(StatusCode::OK, &resp)),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            }
        }
        (Method::PUT, ["files", "upload-chunk"]) => {
            let id = query_param(&query, "id").unwrap_or_default();
            let offset: u64 = query_param(&query, "offset")
                .and_then(|s| s.parse().ok())
                .unwrap_or(u64::MAX);
            if id.is_empty() || offset == u64::MAX {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid chunk parameters"));
            }
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            match hub.uploads.write_chunk(&id, &viewer_id, offset, &body.to_bytes()) {
                Ok(()) => return Ok(err_resp(StatusCode::NO_CONTENT, "")),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            }
        }
        (Method::POST, ["files", "upload-commit"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            let Ok(creq) = serde_json::from_slice::<UploadCommitReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            match hub.uploads.commit_upload(&creq, &viewer_id) {
                Ok(resp) => return Ok(json_resp(StatusCode::OK, &resp)),
                Err((c, m)) => {
                    return Ok(err_resp(
                        StatusCode::from_u16(c).unwrap_or(StatusCode::BAD_REQUEST),
                        &m,
                    ))
                }
            }
        }
        (Method::DELETE, ["files", "upload-abort"]) => {
            let id = query_param(&query, "id").unwrap_or_default();
            hub.uploads.abort_upload(&id, &viewer_id);
            return Ok(err_resp(StatusCode::NO_CONTENT, ""));
        }
        (Method::GET, ["files", "hash"]) => {
            let raw_path = query_param(&query, "path").unwrap_or_else(|| "~".into());
            let target = match resolve_file_target(&hub.home, &raw_path, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => return Ok(err_resp(c, &m)),
            };
            match hub.hash_cache.hash_file(&target) {
                Ok(digest) => {
                    let meta = std::fs::metadata(&target).ok();
                    return Ok(json_resp(
                        StatusCode::OK,
                        &serde_json::json!({
                            "path": target.to_string_lossy(),
                            "sha256": hex::encode(digest),
                            "size": meta.as_ref().map(|m| m.len()).unwrap_or(0),
                        }),
                    ));
                }
                Err(e) => return Ok(err_resp(StatusCode::NOT_FOUND, &e.to_string())),
            }
        }
        (Method::POST, ["files", "edit"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct EditReq {
                #[serde(default)]
                path: String,
                #[serde(default)]
                target: String,
                #[serde(default)]
                replacement: String,
                #[serde(default)]
                allow_multiple: bool,
                #[serde(default)]
                edits: Vec<EditItem>,
            }
            #[derive(Deserialize)]
            struct EditItem {
                target: String,
                replacement: String,
                #[serde(default)]
                allow_multiple: bool,
            }
            let Ok(mut ereq) = serde_json::from_slice::<EditReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            if ereq.path.trim().is_empty() {
                ereq.path = query_param(&query, "path").unwrap_or_default();
            }
            let target = match resolve_file_target(&hub.home, &ereq.path, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => return Ok(err_resp(c, &m)),
            };
            let Ok(mut updated) = std::fs::read_to_string(&target) else {
                return Ok(err_resp(StatusCode::NOT_FOUND, "file not found"));
            };
            let mut total_count = 0usize;
            if !ereq.edits.is_empty() {
                for e in &ereq.edits {
                    match surgical_replace(&updated, &e.target, &e.replacement, e.allow_multiple) {
                        Ok((next, cnt)) => {
                            updated = next;
                            total_count += cnt;
                        }
                        Err(err) => return Ok(err_resp(StatusCode::CONFLICT, &err.to_string())),
                    }
                }
            } else {
                match surgical_replace(&updated, &ereq.target, &ereq.replacement, ereq.allow_multiple) {
                    Ok((next, cnt)) => {
                        updated = next;
                        total_count += cnt;
                    }
                    Err(err) => return Ok(err_resp(StatusCode::CONFLICT, &err.to_string())),
                }
            }
            if let Err(e) = std::fs::write(&target, updated.as_bytes()) {
                return Ok(err_resp(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()));
            }
            return Ok(json_resp(
                StatusCode::OK,
                &serde_json::json!({
                    "path": target.to_string_lossy(),
                    "replacements": total_count,
                    "size": updated.len(),
                }),
            ));
        }
        (Method::POST, ["files", "manifest"]) => {
            let Ok(body) = req.into_body().collect().await else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid body"));
            };
            #[derive(Deserialize)]
            struct ManReq {
                #[serde(alias = "root")]
                path: String,
                #[serde(default, alias = "known_digest")]
                known_root: String,
            }
            let Ok(mreq) = serde_json::from_slice::<ManReq>(&body.to_bytes()) else {
                return Ok(err_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
            };
            let target = match resolve_file_target(&hub.home, &mreq.path, policy_allowed_dirs.as_deref()) {
                Ok(p) => p,
                Err((c, m)) => return Ok(err_resp(c, &m)),
            };
            let known: Option<[u8; 32]> = hex::decode(&mreq.known_root)
                .ok()
                .and_then(|v| v.try_into().ok());
            match build_merkle_manifest(&target, &hub.hash_cache, known) {
                Ok(man) => {
                    let total_bytes: u64 = man.entries.iter().map(|e| e.size).sum();
                    return Ok(json_resp(
                        StatusCode::OK,
                        &serde_json::json!({
                            "root": target.to_string_lossy(),
                            "merkle_root": hex::encode(man.merkle_root),
                            "unchanged": man.unchanged,
                            "total_files": man.entries.len(),
                            "total_bytes": total_bytes,
                            "entries": man.entries.iter().map(|e| serde_json::json!({
                                "rel_path": e.rel_path,
                                "size": e.size,
                                "sha256": hex::encode(e.sha256),
                            })).collect::<Vec<_>>(),
                        }),
                    ));
                }
                Err(e) => return Ok(err_resp(StatusCode::NOT_FOUND, &e.to_string())),
            }
        }
        _ => Ok(err_resp(StatusCode::NOT_FOUND, "not found")),
    }
}

fn resolve_file_target(
    home: &Path,
    raw: &str,
    allowed_dirs: Option<&[String]>,
) -> Result<PathBuf, (StatusCode, String)> {
    if let Some(dirs) = allowed_dirs {
        resolve_allowed_path(home, raw, dirs)
            .ok_or_else(|| (StatusCode::FORBIDDEN, "path forbidden by access policy".into()))
    } else if raw == "~" || raw.is_empty() {
        Ok(home.to_path_buf())
    } else if let Some(rest) = raw.strip_prefix("~/") {
        Ok(home.join(rest))
    } else if Path::new(raw).is_absolute() {
        Ok(PathBuf::from(raw))
    } else {
        Ok(home.join(raw))
    }
}

/// Spawns the pure-Rust PTY worker daemon listening on a Unix domain socket.
pub async fn spawn_worker_unix(
    sock_path: PathBuf,
    hub: Arc<PtyHub>,
) -> Result<tokio::task::JoinHandle<()>> {
    if let Some(parent) = sock_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let _ = std::fs::remove_file(&sock_path);
    let listener = UnixListener::bind(&sock_path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o660));
    }
    let handle = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let peer_pid = stream.peer_cred().ok().and_then(|c| c.pid());
            let io = TokioIo::new(stream);
            let h = hub.clone();
            tokio::spawn(async move {
                let svc = service_fn(move |req| {
                    handle_worker_request_with_peer(h.clone(), req, peer_pid)
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, svc)
                    .with_upgrades()
                    .await;
            });
        }
    });
    Ok(handle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proc_stats::self_vm_rss_kib;
    use crate::unix_proxy::unix_json_call;

    #[tokio::test]
    async fn rust_pty_worker_spawns_real_linux_pty_exec_and_stays_ultra_low_ram() {
        let home = std::env::temp_dir();
        let hub = PtyHub::new(home);
        let sock = std::env::temp_dir().join(format!(
            "srv-core-pty-worker-test-{}.sock",
            std::process::id()
        ));
        let handle = spawn_worker_unix(sock.clone(), hub.clone()).await.unwrap();

        // Spawn 4 live real Linux PTY shells over the Unix socket API
        let mut ids = Vec::new();
        for i in 0..4 {
            let body = serde_json::to_vec(&serde_json::json!({
                "agent": "shell",
                "name": format!("rust-pty-{i}"),
                "cols": 120,
                "rows": 40,
            }))
            .unwrap();
            let (st, info): (StatusCode, Option<SessionInfo>) = unix_json_call(
                &sock,
                Method::POST,
                "/api/sessions",
                &[("Content-Type", "application/json")],
                Some(Bytes::from(body)),
                Duration::from_secs(3),
            )
            .await
            .unwrap();
            assert_eq!(st, StatusCode::OK);
            ids.push(info.unwrap().id);
        }

        // Send a command into PTY 0 and verify live VT output comes back cleanly!
        let sess0 = hub.get(&ids[0]).unwrap();
        sess0
            .write_input("prompt", "echo SRV_RUST_PTY_OK_42", "idem-1")
            .unwrap();
        // Idempotent duplicate is ignored
        sess0
            .write_input("prompt", "echo SHOULD_NOT_REPEAT", "idem-1")
            .unwrap();

        let mut got_marker = false;
        for _ in 0..40 {
            let out = sess0.output_text(40);
            if out.contains("SRV_RUST_PTY_OK_42") {
                got_marker = true;
                assert!(!out.contains("SHOULD_NOT_REPEAT"));
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(got_marker, "PTY 0 did not emit expected output: {}", sess0.output_text(40));

        // Verify per-PTY memory stays under 900 KiB each
        for id in &ids {
            let s = hub.get(id).unwrap();
            assert!(
                s.memory_bytes() < 900 * 1024,
                "PTY {} memory {} bytes >= 900 KiB",
                id,
                s.memory_bytes()
            );
        }
        let rss_with_4_ptys = self_vm_rss_kib();
        println!(
            "Rust PTY worker with 4 live 120x40 Linux PTYs: VmRSS = {} KiB ({:.2} MiB)",
            rss_with_4_ptys,
            rss_with_4_ptys as f64 / 1024.0
        );

        // Close all 4 sessions cleanly
        for id in &ids {
            assert!(hub.close(id));
        }
        handle.abort();
        let _ = std::fs::remove_file(&sock);
    }
}
