use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use url::Url;

use crate::client::NodeClient;
use crate::settings::DesktopSettings;
use crate::transfer::{http_multi, io::ResumeMeta, p2p_quic};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferDir {
    Download,
    Upload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferState {
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct TransferItem {
    pub id: u64,
    pub name: String,
    pub direction: TransferDir,
    pub transport: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub speed_bps: f64,
    pub state: TransferState,
    pub error: Option<String>,
    #[allow(dead_code)]
    pub local_path: PathBuf,
    #[allow(dead_code)]
    pub remote_path: String,
    pub cancel_flag: Arc<AtomicBool>,
}

impl TransferItem {
    pub fn progress(&self) -> f32 {
        if self.bytes_total == 0 {
            if self.state == TransferState::Done {
                1.0
            } else {
                0.0
            }
        } else {
            (self.bytes_done as f32 / self.bytes_total as f32).clamp(0.0, 1.0)
        }
    }
}

#[derive(Debug, Clone)]
pub struct TransferUpdate {
    pub id: u64,
    pub transport: Option<String>,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub speed_bps: f64,
    pub state: TransferState,
    pub error: Option<String>,
}

pub fn format_speed(bps: f64) -> String {
    if bps >= 1024.0 * 1024.0 {
        format!("{:.1} MB/s", bps / (1024.0 * 1024.0))
    } else if bps >= 1024.0 {
        format!("{:.0} KB/s", bps / 1024.0)
    } else {
        format!("{:.0} B/s", bps)
    }
}

fn extract_host(base_url: &str) -> Option<String> {
    Url::parse(base_url)
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_string()))
}

pub fn spawn_download(
    rt: &Handle,
    id: u64,
    client: NodeClient,
    remote_path: String,
    local_target: PathBuf,
    settings: DesktopSettings,
    cancel: Arc<AtomicBool>,
    tx: mpsc::UnboundedSender<TransferUpdate>,
) {
    rt.spawn(async move {
        let bytes_done = Arc::new(AtomicU64::new(0));
        let started = Instant::now();

        let (total_size, mod_time) = match client.head_download(&remote_path).await {
            Ok(meta) => meta,
            Err(e) => {
                let _ = tx.send(TransferUpdate {
                    id,
                    transport: None,
                    bytes_done: 0,
                    bytes_total: 0,
                    speed_bps: 0.0,
                    state: TransferState::Failed,
                    error: Some(e.to_string()),
                });
                return;
            }
        };

        let chunk_size = settings.chunk_bytes();
        let streams = settings.transfer_streams.clamp(1, 16);

        // Fast path for small files (< 1 MiB): single pooled HTTP GET on existing connection
        // (avoids cold multi-socket TLS handshakes, .srvpart/.srvresume metadata, and Range overhead).
        if total_size < 1024 * 1024 {
            let _ = tx.send(TransferUpdate {
                id,
                transport: Some("1x HTTP".into()),
                bytes_done: 0,
                bytes_total: total_size,
                speed_bps: 0.0,
                state: TransferState::Running,
                error: None,
            });
            let res = if total_size == 0 {
                Ok(Vec::new())
            } else {
                client
                    .read_file_bytes(&remote_path, 1024 * 1024)
                    .await
                    .map_err(|e| e.to_string())
            };
            let elapsed = started.elapsed().as_secs_f64().max(0.05);
            if cancel.load(Ordering::Relaxed) {
                let _ = tx.send(TransferUpdate {
                    id,
                    transport: None,
                    bytes_done: 0,
                    bytes_total: total_size,
                    speed_bps: 0.0,
                    state: TransferState::Cancelled,
                    error: Some("cancelled".into()),
                });
                return;
            }
            match res {
                Ok(bytes) => {
                    let target = local_target.clone();
                    let write_res = tokio::task::spawn_blocking(move || {
                        if let Some(parent) = target.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        std::fs::write(&target, &bytes)
                    })
                    .await;
                    match write_res {
                        Ok(Ok(())) => {
                            let _ = tx.send(TransferUpdate {
                                id,
                                transport: None,
                                bytes_done: total_size,
                                bytes_total: total_size,
                                speed_bps: total_size as f64 / elapsed,
                                state: TransferState::Done,
                                error: None,
                            });
                        }
                        Ok(Err(e)) => {
                            let _ = tx.send(TransferUpdate {
                                id,
                                transport: None,
                                bytes_done: 0,
                                bytes_total: total_size,
                                speed_bps: 0.0,
                                state: TransferState::Failed,
                                error: Some(format!("write failed: {e}")),
                            });
                        }
                        Err(e) => {
                            let _ = tx.send(TransferUpdate {
                                id,
                                transport: None,
                                bytes_done: 0,
                                bytes_total: total_size,
                                speed_bps: 0.0,
                                state: TransferState::Failed,
                                error: Some(e.to_string()),
                            });
                        }
                    }
                }
                Err(e) => {
                    let _ = tx.send(TransferUpdate {
                        id,
                        transport: None,
                        bytes_done: 0,
                        bytes_total: total_size,
                        speed_bps: 0.0,
                        state: TransferState::Failed,
                        error: Some(e),
                    });
                }
            }
            return;
        }

        let mut part_os = local_target.as_os_str().to_os_string();
        part_os.push(".srvpart");
        let part_path = PathBuf::from(part_os);

        // Background progress reporter (every 200ms).
        let stop_prog = Arc::new(AtomicBool::new(false));
        let prog_stop = stop_prog.clone();
        let prog_bytes = bytes_done.clone();
        let prog_tx = tx.clone();
        let prog_handle = tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_millis(200));
            while !prog_stop.load(Ordering::Acquire) {
                ticker.tick().await;
                if prog_stop.load(Ordering::Acquire) {
                    break;
                }
                let done = prog_bytes.load(Ordering::Relaxed);
                let elapsed = started.elapsed().as_secs_f64().max(0.05);
                let _ = prog_tx.send(TransferUpdate {
                    id,
                    transport: None,
                    bytes_done: done,
                    bytes_total: total_size,
                    speed_bps: done as f64 / elapsed,
                    state: TransferState::Running,
                    error: None,
                });
            }
        });

        // Tier 2: Try Direct QUIC/UDP P2P first when enabled and file >= 512 KiB.
        let mut quic_ok = false;
        if settings.transfer_quic_p2p && total_size >= 512 * 1024 {
            if let Ok(ticket) = client
                .request_p2p_ticket("download", &remote_path, "")
                .await
            {
                if let Some(host) = extract_host(client.base_url()) {
                    let _ = tx.send(TransferUpdate {
                        id,
                        transport: Some(format!("QUIC P2P ({streams}x)")),
                        bytes_done: 0,
                        bytes_total: total_size,
                        speed_bps: 0.0,
                        state: TransferState::Running,
                        error: None,
                    });
                    if p2p_quic::download_quic_p2p(
                        &host,
                        ticket.udp_port,
                        &ticket.cert_sha256,
                        &ticket.ticket,
                        &part_path,
                        total_size,
                        mod_time,
                        chunk_size,
                        streams,
                        bytes_done.clone(),
                        cancel.clone(),
                    )
                    .await
                    .is_ok()
                    {
                        quic_ok = true;
                    }
                }
            }
        }

        // Tier 1: Multi-Stream Parallel TCP+TLS Range Downloader (automatic fallback).
        let res = if quic_ok {
            Ok(())
        } else {
            let _ = tx.send(TransferUpdate {
                id,
                transport: Some(format!("{streams}x TCP")),
                bytes_done: bytes_done.load(Ordering::Relaxed),
                bytes_total: total_size,
                speed_bps: 0.0,
                state: TransferState::Running,
                error: None,
            });
            http_multi::download_multi_tcp(
                client.base_url(),
                &client.bearer_header(),
                &remote_path,
                &part_path,
                total_size,
                mod_time,
                chunk_size,
                streams,
                bytes_done.clone(),
                cancel.clone(),
            )
            .await
        };

        stop_prog.store(true, Ordering::Release);
        prog_handle.abort();
        let elapsed = started.elapsed().as_secs_f64().max(0.05);

        match res {
            Ok(()) => {
                #[cfg(windows)]
                let _ = std::fs::remove_file(&local_target);
                if let Err(e) = std::fs::rename(&part_path, &local_target) {
                    let _ = tx.send(TransferUpdate {
                        id,
                        transport: None,
                        bytes_done: total_size,
                        bytes_total: total_size,
                        speed_bps: total_size as f64 / elapsed,
                        state: TransferState::Failed,
                        error: Some(format!("rename failed: {e}")),
                    });
                    return;
                }
                ResumeMeta::cleanup(&part_path);
                let _ = tx.send(TransferUpdate {
                    id,
                    transport: None,
                    bytes_done: total_size,
                    bytes_total: total_size,
                    speed_bps: total_size as f64 / elapsed,
                    state: TransferState::Done,
                    error: None,
                });
            }
            Err(e) => {
                let state = if cancel.load(Ordering::Relaxed) {
                    TransferState::Cancelled
                } else {
                    TransferState::Failed
                };
                let _ = tx.send(TransferUpdate {
                    id,
                    transport: None,
                    bytes_done: bytes_done.load(Ordering::Relaxed),
                    bytes_total: total_size,
                    speed_bps: bytes_done.load(Ordering::Relaxed) as f64 / elapsed,
                    state,
                    error: Some(e.to_string()),
                });
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_upload(
    rt: &Handle,
    id: u64,
    client: NodeClient,
    local_path: PathBuf,
    remote_dir: String,
    settings: DesktopSettings,
    cancel: Arc<AtomicBool>,
    tx: mpsc::UnboundedSender<TransferUpdate>,
    on_done: Option<tokio::sync::oneshot::Sender<Result<String, String>>>,
) {
    rt.spawn(async move {
        let bytes_done = Arc::new(AtomicU64::new(0));
        let started = Instant::now();

        let meta = match tokio::fs::metadata(&local_path).await {
            Ok(m) => m,
            Err(e) => {
                let msg = e.to_string();
                let _ = tx.send(TransferUpdate {
                    id,
                    transport: None,
                    bytes_done: 0,
                    bytes_total: 0,
                    speed_bps: 0.0,
                    state: TransferState::Failed,
                    error: Some(msg.clone()),
                });
                if let Some(cb) = on_done {
                    let _ = cb.send(Err(msg));
                }
                return;
            }
        };
        let total_size = meta.len();
        let file_name = local_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("upload.bin")
            .to_string();

        // Small files (< 1 MiB): single fast HTTP POST (avoids init/commit round trips).
        if total_size < 1024 * 1024 {
            let _ = tx.send(TransferUpdate {
                id,
                transport: Some("1x HTTP".into()),
                bytes_done: 0,
                bytes_total: total_size,
                speed_bps: 0.0,
                state: TransferState::Running,
                error: None,
            });
            let res = match tokio::fs::read(&local_path).await {
                Ok(data) => client
                    .upload_file(&remote_dir, &file_name, data)
                    .await
                    .map(|r| r.path)
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            let elapsed = started.elapsed().as_secs_f64().max(0.05);
            match res {
                Ok(rpath) => {
                    let _ = tx.send(TransferUpdate {
                        id,
                        transport: None,
                        bytes_done: total_size,
                        bytes_total: total_size,
                        speed_bps: total_size as f64 / elapsed,
                        state: TransferState::Done,
                        error: None,
                    });
                    if let Some(cb) = on_done {
                        let _ = cb.send(Ok(rpath));
                    }
                }
                Err(e) => {
                    let _ = tx.send(TransferUpdate {
                        id,
                        transport: None,
                        bytes_done: 0,
                        bytes_total: total_size,
                        speed_bps: 0.0,
                        state: TransferState::Failed,
                        error: Some(e.clone()),
                    });
                    if let Some(cb) = on_done {
                        let _ = cb.send(Err(e));
                    }
                }
            }
            return;
        }

        let streams = settings.transfer_streams.clamp(1, 16);
        let chunk_size = settings.chunk_bytes();

        // Start chunked upload session on server.
        let init = match client
            .upload_init(&remote_dir, &file_name, total_size)
            .await
        {
            Ok(v) => v,
            Err(e) => {
                let msg = e.to_string();
                let _ = tx.send(TransferUpdate {
                    id,
                    transport: None,
                    bytes_done: 0,
                    bytes_total: total_size,
                    speed_bps: 0.0,
                    state: TransferState::Failed,
                    error: Some(msg.clone()),
                });
                if let Some(cb) = on_done {
                    let _ = cb.send(Err(msg));
                }
                return;
            }
        };

        let stop_prog = Arc::new(AtomicBool::new(false));
        let prog_stop = stop_prog.clone();
        let prog_bytes = bytes_done.clone();
        let prog_tx = tx.clone();
        let prog_handle = tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_millis(200));
            while !prog_stop.load(Ordering::Acquire) {
                ticker.tick().await;
                if prog_stop.load(Ordering::Acquire) {
                    break;
                }
                let done = prog_bytes.load(Ordering::Relaxed);
                let elapsed = started.elapsed().as_secs_f64().max(0.05);
                let _ = prog_tx.send(TransferUpdate {
                    id,
                    transport: None,
                    bytes_done: done,
                    bytes_total: total_size,
                    speed_bps: done as f64 / elapsed,
                    state: TransferState::Running,
                    error: None,
                });
            }
        });

        let mut quic_ok = false;
        if settings.transfer_quic_p2p {
            if let Ok(ticket) = client
                .request_p2p_ticket("upload", &remote_dir, &init.upload_id)
                .await
            {
                if let Some(host) = extract_host(client.base_url()) {
                    let _ = tx.send(TransferUpdate {
                        id,
                        transport: Some(format!("QUIC P2P ({streams}x)")),
                        bytes_done: 0,
                        bytes_total: total_size,
                        speed_bps: 0.0,
                        state: TransferState::Running,
                        error: None,
                    });
                    if p2p_quic::upload_quic_p2p(
                        &host,
                        ticket.udp_port,
                        &ticket.cert_sha256,
                        &ticket.ticket,
                        &local_path,
                        total_size,
                        chunk_size,
                        streams,
                        bytes_done.clone(),
                        cancel.clone(),
                    )
                    .await
                    .is_ok()
                    {
                        quic_ok = true;
                    }
                }
            }
        }

        let upload_res = if quic_ok {
            Ok(())
        } else {
            bytes_done.store(0, Ordering::Relaxed);
            let _ = tx.send(TransferUpdate {
                id,
                transport: Some(format!("{streams}x TCP")),
                bytes_done: 0,
                bytes_total: total_size,
                speed_bps: 0.0,
                state: TransferState::Running,
                error: None,
            });
            http_multi::upload_multi_tcp(
                client.base_url(),
                &client.bearer_header(),
                &init.upload_id,
                &local_path,
                total_size,
                chunk_size,
                streams,
                bytes_done.clone(),
                cancel.clone(),
            )
            .await
        };

        stop_prog.store(true, Ordering::Release);
        prog_handle.abort();
        let elapsed = started.elapsed().as_secs_f64().max(0.05);

        match upload_res {
            Ok(()) => match client.upload_commit(&init.upload_id, "").await {
                Ok(committed) => {
                    let _ = tx.send(TransferUpdate {
                        id,
                        transport: None,
                        bytes_done: total_size,
                        bytes_total: total_size,
                        speed_bps: total_size as f64 / elapsed,
                        state: TransferState::Done,
                        error: None,
                    });
                    if let Some(cb) = on_done {
                        let _ = cb.send(Ok(committed.path));
                    }
                }
                Err(e) => {
                    let msg = e.to_string();
                    let _ = tx.send(TransferUpdate {
                        id,
                        transport: None,
                        bytes_done: bytes_done.load(Ordering::Relaxed),
                        bytes_total: total_size,
                        speed_bps: total_size as f64 / elapsed,
                        state: TransferState::Failed,
                        error: Some(msg.clone()),
                    });
                    if let Some(cb) = on_done {
                        let _ = cb.send(Err(msg));
                    }
                }
            },
            Err(e) => {
                let _ = client.upload_abort(&init.upload_id).await;
                let msg = e.to_string();
                let state = if cancel.load(Ordering::Relaxed) {
                    TransferState::Cancelled
                } else {
                    TransferState::Failed
                };
                let _ = tx.send(TransferUpdate {
                    id,
                    transport: None,
                    bytes_done: bytes_done.load(Ordering::Relaxed),
                    bytes_total: total_size,
                    speed_bps: bytes_done.load(Ordering::Relaxed) as f64 / elapsed,
                    state,
                    error: Some(msg.clone()),
                });
                if let Some(cb) = on_done {
                    let _ = cb.send(Err(msg));
                }
            }
        }
    });
}
