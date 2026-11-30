use anyhow::{anyhow, Result};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use url::Url;

use crate::transfer::io::{PositionalFile, ResumeMeta};

#[derive(Debug, Clone, Copy)]
pub struct ChunkTask {
    pub index: usize,
    pub offset: u64,
    pub len: u64,
}

fn build_single_socket_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .http1_only()
        .tcp_nodelay(true)
        .pool_max_idle_per_host(1)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .build()?)
}

/// Downloads a remote file across `streams` independent HTTP/1.1 TCP+TLS sockets
/// using HTTP `Range: bytes=start-end` and a work-stealing chunk queue.
#[allow(clippy::too_many_arguments)]
pub async fn download_multi_tcp(
    base_url: &str,
    auth_header: &str,
    remote_path: &str,
    part_path: &Path,
    total_size: u64,
    mod_time: i64,
    chunk_size: u64,
    streams: usize,
    bytes_done: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
) -> Result<()> {
    let pf = PositionalFile::open_for_write(part_path, total_size)?;
    if total_size == 0 {
        return Ok(());
    }

    let meta = Arc::new(Mutex::new(ResumeMeta::load_or_new(
        part_path, total_size, mod_time, chunk_size,
    )));
    let mut queue = VecDeque::new();
    {
        let m = meta.lock().unwrap();
        bytes_done.store(m.completed_bytes(), Ordering::Relaxed);
        for (idx, &done) in m.done.iter().enumerate() {
            if !done {
                let offset = (idx as u64) * chunk_size;
                let len = chunk_size.min(total_size - offset);
                queue.push_back(ChunkTask { index: idx, offset, len });
            }
        }
    }
    if queue.is_empty() {
        return Ok(());
    }

    let worker_count = streams.clamp(1, 16).min(queue.len());
    let shared_q = Arc::new(Mutex::new(queue));
    let first_err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

    let mut dl_url = Url::parse(&format!("{base_url}/api/files/download"))?;
    dl_url.query_pairs_mut().append_pair("path", remote_path);
    let url_str = Arc::new(dl_url.to_string());
    let auth = Arc::new(auth_header.to_string());
    let part_buf = Arc::new(part_path.to_path_buf());

    let mut handles = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let client = build_single_socket_client()?;
        let q = shared_q.clone();
        let pf_c = pf.clone();
        let meta_c = meta.clone();
        let bytes_c = bytes_done.clone();
        let cancel_c = cancelled.clone();
        let err_c = first_err.clone();
        let u = url_str.clone();
        let a = auth.clone();
        let pp = part_buf.clone();

        handles.push(tokio::spawn(async move {
            loop {
                if cancel_c.load(Ordering::Relaxed) || err_c.lock().unwrap().is_some() {
                    return;
                }
                let task = { q.lock().unwrap().pop_front() };
                let Some(task) = task else {
                    return;
                };

                let end_inclusive = task.offset + task.len - 1;
                let range_hdr = format!("bytes={}-{}", task.offset, end_inclusive);

                let mut last_err = None;
                for attempt in 0..3u32 {
                    if cancel_c.load(Ordering::Relaxed) {
                        return;
                    }
                    let res = client
                        .get(u.as_str())
                        .header(reqwest::header::AUTHORIZATION, a.as_str())
                        .header(reqwest::header::RANGE, &range_hdr)
                        .send()
                        .await;
                    match res {
                        Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                            Ok(body) if body.len() as u64 == task.len => {
                                let pf_w = pf_c.clone();
                                let off = task.offset;
                                let write_res = tokio::task::spawn_blocking(move || {
                                    pf_w.write_at(off, &body)
                                })
                                .await;
                                match write_res {
                                    Ok(Ok(())) => {
                                        bytes_c.fetch_add(task.len, Ordering::Relaxed);
                                        let mut m = meta_c.lock().unwrap();
                                        if task.index < m.done.len() {
                                            m.done[task.index] = true;
                                            m.save(&pp);
                                        }
                                        last_err = None;
                                        break;
                                    }
                                    Ok(Err(e)) => last_err = Some(e.to_string()),
                                    Err(e) => last_err = Some(e.to_string()),
                                }
                            }
                            Ok(body) => {
                                last_err = Some(format!(
                                    "short range chunk: got {} want {}",
                                    body.len(),
                                    task.len
                                ));
                            }
                            Err(e) => last_err = Some(e.to_string()),
                        },
                        Ok(resp) => {
                            last_err = Some(format!("HTTP {}", resp.status().as_u16()));
                        }
                        Err(e) => last_err = Some(e.to_string()),
                    }
                    tokio::time::sleep(Duration::from_millis(250 * (attempt as u64 + 1))).await;
                }

                if let Some(e) = last_err {
                    let mut g = err_c.lock().unwrap();
                    if g.is_none() {
                        *g = Some(e);
                    }
                    return;
                }
            }
        }));
    }

    for h in handles {
        let _ = h.await;
    }

    if cancelled.load(Ordering::Relaxed) {
        return Err(anyhow!("cancelled"));
    }
    if let Some(e) = first_err.lock().unwrap().take() {
        return Err(anyhow!(e));
    }
    Ok(())
}

/// Uploads a local file across `streams` independent HTTP/1.1 TCP+TLS sockets
/// to `/api/files/upload-chunk?id=...&offset=...` via work-stealing.
#[allow(clippy::too_many_arguments)]
pub async fn upload_multi_tcp(
    base_url: &str,
    auth_header: &str,
    upload_id: &str,
    local_path: &Path,
    total_size: u64,
    chunk_size: u64,
    streams: usize,
    bytes_done: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
) -> Result<()> {
    let (pf, _) = PositionalFile::open_for_read(local_path)?;
    if total_size == 0 {
        return Ok(());
    }

    let mut queue = VecDeque::new();
    let num_chunks = total_size.div_ceil(chunk_size) as usize;
    for idx in 0..num_chunks {
        let offset = (idx as u64) * chunk_size;
        let len = chunk_size.min(total_size - offset);
        queue.push_back(ChunkTask {
            index: idx,
            offset,
            len,
        });
    }

    let worker_count = streams.clamp(1, 16).min(queue.len());
    let shared_q = Arc::new(Mutex::new(queue));
    let first_err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let base = Arc::new(base_url.to_string());
    let auth = Arc::new(auth_header.to_string());
    let uid = Arc::new(upload_id.to_string());

    let mut handles = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let client = build_single_socket_client()?;
        let q = shared_q.clone();
        let pf_c = pf.clone();
        let bytes_c = bytes_done.clone();
        let cancel_c = cancelled.clone();
        let err_c = first_err.clone();
        let b = base.clone();
        let a = auth.clone();
        let u = uid.clone();

        handles.push(tokio::spawn(async move {
            loop {
                if cancel_c.load(Ordering::Relaxed) || err_c.lock().unwrap().is_some() {
                    return;
                }
                let task = { q.lock().unwrap().pop_front() };
                let Some(task) = task else {
                    return;
                };

                let pf_r = pf_c.clone();
                let off = task.offset;
                let len = task.len as usize;
                let chunk_bytes = match tokio::task::spawn_blocking(move || pf_r.read_at(off, len))
                    .await
                {
                    Ok(Ok(data)) => data,
                    Ok(Err(e)) => {
                        *err_c.lock().unwrap() = Some(e.to_string());
                        return;
                    }
                    Err(e) => {
                        *err_c.lock().unwrap() = Some(e.to_string());
                        return;
                    }
                };

                let mut url = match Url::parse(&format!("{}/api/files/upload-chunk", b)) {
                    Ok(v) => v,
                    Err(e) => {
                        *err_c.lock().unwrap() = Some(e.to_string());
                        return;
                    }
                };
                url.query_pairs_mut()
                    .append_pair("id", u.as_str())
                    .append_pair("offset", &task.offset.to_string());

                let mut last_err = None;
                for attempt in 0..3u32 {
                    if cancel_c.load(Ordering::Relaxed) {
                        return;
                    }
                    let res = client
                        .put(url.clone())
                        .header(reqwest::header::AUTHORIZATION, a.as_str())
                        .body(chunk_bytes.clone())
                        .send()
                        .await;
                    match res {
                        Ok(resp) if resp.status().is_success() => {
                            bytes_c.fetch_add(task.len, Ordering::Relaxed);
                            last_err = None;
                            break;
                        }
                        Ok(resp) => {
                            last_err = Some(format!("HTTP {}", resp.status().as_u16()));
                        }
                        Err(e) => last_err = Some(e.to_string()),
                    }
                    tokio::time::sleep(Duration::from_millis(250 * (attempt as u64 + 1))).await;
                }

                if let Some(e) = last_err {
                    let mut g = err_c.lock().unwrap();
                    if g.is_none() {
                        *g = Some(e);
                    }
                    return;
                }
            }
        }));
    }

    for h in handles {
        let _ = h.await;
    }

    if cancelled.load(Ordering::Relaxed) {
        return Err(anyhow!("cancelled"));
    }
    if let Some(e) = first_err.lock().unwrap().take() {
        return Err(anyhow!(e));
    }
    Ok(())
}
