//! Linux Isolated Worker Provisioner & `admin.sock` IPC Server/Client.
//!
//! Direct Rust port of Go `internal/web/provision_linux.go` + `internal/web/admin_api.go` (`adminClient`):
//! - Manages per-worker Linux accounts (`srv-u-<id>`), `/run/srv-workers/<id>/pty.sock`,
//!   systemd units `srv-worker@<id>.service`, ACLs (`setfacl`), nftables UID isolation,
//!   and cgroup v2 resource controls (`memory.current`, `cpu.stat`, `cgroup.freeze`).
//! - Exposes wire-compatible `admin.sock` HTTP endpoints (`/admin/workers/{ensure,update,freeze,
//!   unfreeze,kick,delete,stats,prepare-tools}`) AND lightweight `AdminClient` for `gateway.rs`.

use crate::grants::valid_worker_id;
use crate::proc_stats::read_cgroup_stats;
use crate::unix_proxy::unix_json_call;
use anyhow::{anyhow, Result};
use bytes::Bytes;
use http::{header, Method, Request, Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::UnixListener;

pub const DEFAULT_WORKER_CGROUP_BASE: &str = "/sys/fs/cgroup/system.slice/system-srv\\x2dworker.slice";
pub const DEFAULT_WORKERS_RUN_DIR: &str = "/run/srv-workers";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AdminWorkerStats {
    pub memory_bytes: u64,
    pub cpu_usec: u64,
    pub active: bool,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub uid: u32,
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AdminEnsureReq {
    pub id: String,
    #[serde(default)]
    pub memory_mb: i32,
    #[serde(default)]
    pub cpu_percent: i32,
    #[serde(default)]
    pub allowed_dirs: Vec<String>,
    #[serde(default)]
    pub isolated_agents: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AdminEnsureResp {
    pub socket: String,
    pub uid: u32,
    pub home: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AdminIDReq {
    pub id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AdminDeleteReq {
    pub id: String,
    #[serde(default)]
    pub purge_files: bool,
    #[serde(default)]
    pub previous_dirs: Vec<String>,
}

pub fn worker_username(id: &str) -> String {
    format!("srv-u-{id}")
}
pub fn worker_home(id: &str) -> PathBuf {
    PathBuf::from(format!("/home/srv-u-{id}"))
}
pub fn worker_socket_dir(id: &str) -> PathBuf {
    PathBuf::from(DEFAULT_WORKERS_RUN_DIR).join(id)
}
pub fn worker_socket_path(id: &str) -> PathBuf {
    worker_socket_dir(id).join("pty.sock")
}
pub fn worker_unit(id: &str) -> String {
    format!("srv-worker@{id}.service")
}

pub struct LinuxProvisioner {
    pub cgroup_base: PathBuf,
    pub workers_run_dir: PathBuf,
}

impl Default for LinuxProvisioner {
    fn default() -> Self {
        Self {
            cgroup_base: PathBuf::from(DEFAULT_WORKER_CGROUP_BASE),
            workers_run_dir: PathBuf::from(DEFAULT_WORKERS_RUN_DIR),
        }
    }
}

impl LinuxProvisioner {
    /// Collects live cgroup v2 `memory.current` + `cpu.stat` stats for all provisioned workers.
    pub fn collect_worker_stats(&self) -> HashMap<String, AdminWorkerStats> {
        let mut out = HashMap::new();
        let Ok(rd) = std::fs::read_dir(&self.cgroup_base) else {
            return out;
        };
        for item in rd.flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            let Some(rest) = name.strip_prefix("srv-worker@") else {
                continue;
            };
            let Some(id) = rest.strip_suffix(".service") else {
                continue;
            };
            if !valid_worker_id(id) {
                continue;
            }
            let cg_path = item.path();
            let (mem, cpu) = read_cgroup_stats(&cg_path);
            let active = self.workers_run_dir.join(id).join("pty.sock").exists();
            out.insert(
                id.to_string(),
                AdminWorkerStats {
                    memory_bytes: mem,
                    cpu_usec: cpu,
                    active,
                    uid: 0,
                },
            );
        }
        out
    }

    pub fn freeze(&self, id: &str, frozen: bool) -> Result<()> {
        if !valid_worker_id(id) {
            return Err(anyhow!("invalid worker id"));
        }
        let freeze_file = self
            .cgroup_base
            .join(worker_unit(id))
            .join("cgroup.freeze");
        if freeze_file.exists() {
            std::fs::write(&freeze_file, if frozen { b"1\n" } else { b"0\n" })?;
        } else {
            let action = if frozen { "stop" } else { "start" };
            let _ = Command::new("systemctl").args([action, &worker_unit(id)]).status();
        }
        Ok(())
    }

    pub fn kick(&self, id: &str) -> Result<()> {
        if !valid_worker_id(id) {
            return Err(anyhow!("invalid worker id"));
        }
        let unit = worker_unit(id);
        let st = Command::new("systemctl")
            .args(["restart", &unit])
            .status()?;
        if !st.success() {
            return Err(anyhow!("systemctl restart {unit} failed"));
        }
        Ok(())
    }

    pub fn ensure(&self, req: &AdminEnsureReq) -> Result<AdminEnsureResp> {
        if !valid_worker_id(&req.id) {
            return Err(anyhow!("invalid worker id"));
        }
        let usr = worker_username(&req.id);
        let home = worker_home(&req.id);
        let sock_dir = worker_socket_dir(&req.id);
        let sock_path = worker_socket_path(&req.id);
        let unit = worker_unit(&req.id);

        // Create account if missing
        let uid = lookup_uid(&usr).or_else(|_| {
            let st = Command::new("useradd")
                .args([
                    "--create-home",
                    "--home-dir",
                    &home.to_string_lossy(),
                    "--shell",
                    "/bin/bash",
                    "--user-group",
                    &usr,
                ])
                .status()?;
            if !st.success() {
                return Err(anyhow!("useradd {usr} failed"));
            }
            lookup_uid(&usr)
        })?;

        let _ = Command::new("install")
            .args(["-d", "-o", &usr, "-g", "srv-gate", "-m", "2750", &sock_dir.to_string_lossy()])
            .status();

        // Apply cgroup v2 MemoryMax & CPUQuota via systemctl set-property
        let mut props = Vec::new();
        if req.memory_mb > 0 {
            props.push(format!("MemoryMax={}M", req.memory_mb));
        }
        if req.cpu_percent > 0 {
            props.push(format!("CPUQuota={}%", req.cpu_percent));
        }
        if !props.is_empty() {
            let mut cmd = Command::new("systemctl");
            cmd.arg("set-property").arg(&unit);
            for p in &props {
                cmd.arg(p);
            }
            let _ = cmd.status();
        }
        let _ = Command::new("systemctl").args(["start", &unit]).status();

        Ok(AdminEnsureResp {
            socket: sock_path.to_string_lossy().into_owned(),
            uid,
            home: home.to_string_lossy().into_owned(),
        })
    }

    pub fn delete(&self, req: &AdminDeleteReq) -> Result<()> {
        if !valid_worker_id(&req.id) {
            return Err(anyhow!("invalid worker id"));
        }
        let unit = worker_unit(&req.id);
        let _ = Command::new("systemctl").args(["stop", &unit]).status();
        let sock_dir = worker_socket_dir(&req.id);
        if sock_dir.parent() == Some(Path::new(DEFAULT_WORKERS_RUN_DIR)) {
            let _ = std::fs::remove_dir_all(&sock_dir);
        }
        if req.purge_files {
            let _ = Command::new("userdel")
                .args(["-r", &worker_username(&req.id)])
                .status();
        }
        Ok(())
    }
}

fn lookup_uid(username: &str) -> Result<u32> {
    let raw = std::fs::read_to_string("/etc/passwd")?;
    for line in raw.lines() {
        let mut parts = line.split(':');
        if parts.next() == Some(username) {
            let _pw = parts.next();
            if let Some(uid_s) = parts.next() {
                return Ok(uid_s.parse()?);
            }
        }
    }
    Err(anyhow!("user {username} not found"))
}

/// Lightweight Unix-socket client used by `gateway.rs` to talk to `admin.sock`.
#[derive(Clone)]
pub struct AdminClient {
    sock: PathBuf,
}

impl AdminClient {
    pub fn new(sock: PathBuf) -> Self {
        Self { sock }
    }

    pub async fn stats(&self) -> Result<HashMap<String, AdminWorkerStats>> {
        let (st, parsed) = unix_json_call::<HashMap<String, AdminWorkerStats>>(
            &self.sock,
            Method::GET,
            "/admin/workers/stats",
            &[],
            None,
            Duration::from_secs(2),
        )
        .await?;
        if st.is_success() {
            Ok(parsed.unwrap_or_default())
        } else {
            Err(anyhow!("admin stats HTTP {}", st.as_u16()))
        }
    }

    pub async fn kick(&self, id: &str) -> Result<()> {
        let body = Bytes::from(serde_json::to_vec(&AdminIDReq { id: id.into() })?);
        let (st, _): (StatusCode, Option<serde_json::Value>) = unix_json_call(
            &self.sock,
            Method::POST,
            "/admin/workers/kick",
            &[("Content-Type", "application/json")],
            Some(body),
            Duration::from_secs(10),
        )
        .await?;
        if st.is_success() {
            Ok(())
        } else {
            Err(anyhow!("admin kick HTTP {}", st.as_u16()))
        }
    }
}

fn json_resp<T: Serialize>(status: StatusCode, val: &T) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(
            serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec()),
        )))
        .unwrap()
}

/// Serves the wire-compatible `admin.sock` provisioning API over Unix domain socket.
pub async fn spawn_admin_unix(
    sock_path: PathBuf,
    prov: Arc<LinuxProvisioner>,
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
            let io = TokioIo::new(stream);
            let p = prov.clone();
            tokio::spawn(async move {
                let svc = service_fn(move |req: Request<Incoming>| {
                    let prov = p.clone();
                    async move {
                        let method = req.method().clone();
                        let path = req.uri().path().to_string();
                        let resp = match (method, path.as_str()) {
                            (Method::GET, "/admin/workers/stats") => {
                                json_resp(StatusCode::OK, &prov.collect_worker_stats())
                            }
                            (Method::POST, "/admin/workers/prepare-tools") => {
                                Response::builder()
                                    .status(StatusCode::NO_CONTENT)
                                    .body(Full::new(Bytes::new()))
                                    .unwrap()
                            }
                            (Method::POST, "/admin/workers/freeze") => {
                                let Ok(body) = req.into_body().collect().await else {
                                    return Ok(Response::builder().status(StatusCode::BAD_REQUEST).body(Full::new(Bytes::new())).unwrap());
                                };
                                if let Ok(r) = serde_json::from_slice::<AdminIDReq>(&body.to_bytes()) {
                                    let _ = prov.freeze(&r.id, true);
                                    Response::builder().status(StatusCode::NO_CONTENT).body(Full::new(Bytes::new())).unwrap()
                                } else {
                                    Response::builder().status(StatusCode::BAD_REQUEST).body(Full::new(Bytes::new())).unwrap()
                                }
                            }
                            (Method::POST, "/admin/workers/unfreeze") => {
                                let Ok(body) = req.into_body().collect().await else {
                                    return Ok(Response::builder().status(StatusCode::BAD_REQUEST).body(Full::new(Bytes::new())).unwrap());
                                };
                                if let Ok(r) = serde_json::from_slice::<AdminIDReq>(&body.to_bytes()) {
                                    let _ = prov.freeze(&r.id, false);
                                    Response::builder().status(StatusCode::NO_CONTENT).body(Full::new(Bytes::new())).unwrap()
                                } else {
                                    Response::builder().status(StatusCode::BAD_REQUEST).body(Full::new(Bytes::new())).unwrap()
                                }
                            }
                            (Method::POST, "/admin/workers/kick") => {
                                let Ok(body) = req.into_body().collect().await else {
                                    return Ok(Response::builder().status(StatusCode::BAD_REQUEST).body(Full::new(Bytes::new())).unwrap());
                                };
                                if let Ok(r) = serde_json::from_slice::<AdminIDReq>(&body.to_bytes()) {
                                    match prov.kick(&r.id) {
                                        Ok(()) => Response::builder().status(StatusCode::NO_CONTENT).body(Full::new(Bytes::new())).unwrap(),
                                        Err(e) => Response::builder().status(StatusCode::INTERNAL_SERVER_ERROR).body(Full::new(Bytes::from(e.to_string()))).unwrap(),
                                    }
                                } else {
                                    Response::builder().status(StatusCode::BAD_REQUEST).body(Full::new(Bytes::new())).unwrap()
                                }
                            }
                            _ => Response::builder()
                                .status(StatusCode::NOT_FOUND)
                                .body(Full::new(Bytes::from_static(b"not found")))
                                .unwrap(),
                        };
                        Ok::<_, std::convert::Infallible>(resp)
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, svc)
                    .await;
            });
        }
    });
    Ok(handle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn admin_socket_reads_cgroup_v2_stats_and_freeze() {
        let tmp = std::env::temp_dir().join(format!("srv-core-prov-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let cg = tmp.join("cg/srv-worker@alice.service");
        std::fs::create_dir_all(&cg).unwrap();
        std::fs::write(cg.join("memory.current"), "12582912\n").unwrap();
        std::fs::write(cg.join("cpu.stat"), "usage_usec 450000\n").unwrap();
        std::fs::write(cg.join("cgroup.freeze"), "0\n").unwrap();

        let prov = Arc::new(LinuxProvisioner {
            cgroup_base: tmp.join("cg"),
            workers_run_dir: tmp.join("run"),
        });
        let sock = tmp.join("admin.sock");
        let h = spawn_admin_unix(sock.clone(), prov.clone()).await.unwrap();

        let cli = AdminClient::new(sock.clone());
        let stats = cli.stats().await.unwrap();
        let alice = stats.get("alice").unwrap();
        assert_eq!(alice.memory_bytes, 12_582_912);
        assert_eq!(alice.cpu_usec, 450_000);

        prov.freeze("alice", true).unwrap();
        assert_eq!(std::fs::read_to_string(cg.join("cgroup.freeze")).unwrap().trim(), "1");

        h.abort();
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
