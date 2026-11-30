use anyhow::{anyhow, Context, Result};
use quinn::{ClientConfig, Endpoint, TransportConfig, VarInt};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::transfer::http_multi::ChunkTask;
use crate::transfer::io::{PositionalFile, ResumeMeta};

const MAGIC: &[u8; 4] = b"SRVP";
const OP_READ: u8 = 0;
const OP_WRITE: u8 = 1;

#[derive(Debug)]
struct PinnedSha256Verifier {
    expected: [u8; 32],
}

impl ServerCertVerifier for PinnedSha256Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        let digest = Sha256::digest(end_entity.as_ref());
        if digest.as_slice() == self.expected.as_slice() {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("QUIC P2P certificate pin mismatch".into()))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

async fn connect_quic(
    host: &str,
    udp_port: u16,
    cert_sha256_hex: &str,
) -> Result<(Endpoint, quinn::Connection)> {
    let pin_bytes = hex::decode(cert_sha256_hex.trim())
        .context("invalid cert_sha256 hex")?;
    if pin_bytes.len() != 32 {
        return Err(anyhow!("cert_sha256 must be 32 bytes"));
    }
    let mut expected = [0u8; 32];
    expected.copy_from_slice(&pin_bytes);

    let mut tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .dangerous()
    .with_custom_certificate_verifier(Arc::new(PinnedSha256Verifier { expected }))
    .with_no_client_auth();
    tls.alpn_protocols = vec![b"srv-p2p-v1".to_vec()];

    let mut transport = TransportConfig::default();
    transport.stream_receive_window(VarInt::from_u32(8 * 1024 * 1024));
    transport.receive_window(VarInt::from_u32(16 * 1024 * 1024));
    transport.send_window(16 * 1024 * 1024);
    transport.max_concurrent_bidi_streams(VarInt::from_u32(64));
    transport.keep_alive_interval(Some(Duration::from_secs(5)));

    let mut client_cfg = ClientConfig::new(Arc::new(
        quinn::crypto::rustls::QuicClientConfig::try_from(tls)?,
    ));
    client_cfg.transport_config(Arc::new(transport));

    let remote_addr = tokio::net::lookup_host((host, udp_port))
        .await?
        .find(|a| a.is_ipv4())
        .ok_or_else(|| anyhow!("failed to resolve UDP host {host}:{udp_port}"))?;

    let bind_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);
    let mut endpoint = Endpoint::client(bind_addr)?;
    endpoint.set_default_client_config(client_cfg);

    let conn = tokio::time::timeout(
        Duration::from_millis(1200),
        endpoint.connect(remote_addr, "srv-p2p")?,
    )
    .await
    .map_err(|_| anyhow!("QUIC UDP handshake timeout"))??;

    Ok((endpoint, conn))
}

fn encode_header(op: u8, ticket: &[u8; 32], offset: u64, len: u32) -> [u8; 49] {
    let mut hdr = [0u8; 49];
    hdr[0..4].copy_from_slice(MAGIC);
    hdr[4] = op;
    hdr[5..37].copy_from_slice(ticket);
    hdr[37..45].copy_from_slice(&offset.to_le_bytes());
    hdr[45..49].copy_from_slice(&len.to_le_bytes());
    hdr
}

fn decode_ticket(ticket_hex: &str) -> Result<[u8; 32]> {
    let raw = hex::decode(ticket_hex.trim()).context("invalid ticket hex")?;
    if raw.len() != 32 {
        return Err(anyhow!("ticket must be 32 bytes"));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&raw);
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
pub async fn download_quic_p2p(
    host: &str,
    udp_port: u16,
    cert_sha256_hex: &str,
    ticket_hex: &str,
    part_path: &Path,
    total_size: u64,
    mod_time: i64,
    chunk_size: u64,
    streams: usize,
    bytes_done: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
) -> Result<()> {
    let ticket = decode_ticket(ticket_hex)?;
    let (endpoint, conn) = connect_quic(host, udp_port, cert_sha256_hex).await?;
    let pf = PositionalFile::open_for_write(part_path, total_size)?;

    if total_size == 0 {
        conn.close(0u32.into(), b"done");
        endpoint.wait_idle().await;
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
        conn.close(0u32.into(), b"done");
        return Ok(());
    }

    let worker_count = streams.clamp(1, 16).min(queue.len());
    let shared_q = Arc::new(Mutex::new(queue));
    let first_err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let part_buf = Arc::new(part_path.to_path_buf());

    let mut handles = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let conn_c = conn.clone();
        let q = shared_q.clone();
        let pf_c = pf.clone();
        let meta_c = meta.clone();
        let bytes_c = bytes_done.clone();
        let cancel_c = cancelled.clone();
        let err_c = first_err.clone();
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

                let res: Result<()> = async {
                    let (mut send, mut recv) = conn_c.open_bi().await?;
                    let hdr = encode_header(OP_READ, &ticket, task.offset, task.len as u32);
                    send.write_all(&hdr).await?;
                    send.finish()?;

                    let mut status = [0u8; 1];
                    recv.read_exact(&mut status).await?;
                    if status[0] != 0 {
                        let msg = recv.read_to_end(4096).await.unwrap_or_default();
                        return Err(anyhow!(
                            "p2p read error: {}",
                            String::from_utf8_lossy(&msg)
                        ));
                    }
                    let mut buf = vec![0u8; task.len as usize];
                    recv.read_exact(&mut buf).await?;

                    let pf_w = pf_c.clone();
                    let off = task.offset;
                    tokio::task::spawn_blocking(move || pf_w.write_at(off, &buf)).await??;
                    Ok(())
                }
                .await;

                match res {
                    Ok(()) => {
                        bytes_c.fetch_add(task.len, Ordering::Relaxed);
                        let mut m = meta_c.lock().unwrap();
                        if task.index < m.done.len() {
                            m.done[task.index] = true;
                            m.save(&pp);
                        }
                    }
                    Err(e) => {
                        let mut g = err_c.lock().unwrap();
                        if g.is_none() {
                            *g = Some(e.to_string());
                        }
                        return;
                    }
                }
            }
        }));
    }

    for h in handles {
        let _ = h.await;
    }

    conn.close(0u32.into(), b"done");
    if cancelled.load(Ordering::Relaxed) {
        return Err(anyhow!("cancelled"));
    }
    if let Some(e) = first_err.lock().unwrap().take() {
        return Err(anyhow!(e));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn upload_quic_p2p(
    host: &str,
    udp_port: u16,
    cert_sha256_hex: &str,
    ticket_hex: &str,
    local_path: &Path,
    total_size: u64,
    chunk_size: u64,
    streams: usize,
    bytes_done: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
) -> Result<()> {
    let ticket = decode_ticket(ticket_hex)?;
    let (endpoint, conn) = connect_quic(host, udp_port, cert_sha256_hex).await?;
    let (pf, _) = PositionalFile::open_for_read(local_path)?;

    if total_size == 0 {
        conn.close(0u32.into(), b"done");
        endpoint.wait_idle().await;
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

    let mut handles = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let conn_c = conn.clone();
        let q = shared_q.clone();
        let pf_c = pf.clone();
        let bytes_c = bytes_done.clone();
        let cancel_c = cancelled.clone();
        let err_c = first_err.clone();

        handles.push(tokio::spawn(async move {
            loop {
                if cancel_c.load(Ordering::Relaxed) || err_c.lock().unwrap().is_some() {
                    return;
                }
                let task = { q.lock().unwrap().pop_front() };
                let Some(task) = task else {
                    return;
                };

                let res: Result<()> = async {
                    let pf_r = pf_c.clone();
                    let off = task.offset;
                    let len = task.len as usize;
                    let data = tokio::task::spawn_blocking(move || pf_r.read_at(off, len)).await??;

                    let (mut send, mut recv) = conn_c.open_bi().await?;
                    let hdr = encode_header(OP_WRITE, &ticket, task.offset, task.len as u32);
                    send.write_all(&hdr).await?;
                    send.write_all(&data).await?;
                    send.finish()?;

                    let mut status = [0u8; 1];
                    recv.read_exact(&mut status).await?;
                    if status[0] != 0 {
                        let msg = recv.read_to_end(4096).await.unwrap_or_default();
                        return Err(anyhow!(
                            "p2p write error: {}",
                            String::from_utf8_lossy(&msg)
                        ));
                    }
                    Ok(())
                }
                .await;

                match res {
                    Ok(()) => {
                        bytes_c.fetch_add(task.len, Ordering::Relaxed);
                    }
                    Err(e) => {
                        let mut g = err_c.lock().unwrap();
                        if g.is_none() {
                            *g = Some(e.to_string());
                        }
                        return;
                    }
                }
            }
        }));
    }

    for h in handles {
        let _ = h.await;
    }

    conn.close(0u32.into(), b"done");
    if cancelled.load(Ordering::Relaxed) {
        return Err(anyhow!("cancelled"));
    }
    if let Some(e) = first_err.lock().unwrap().take() {
        return Err(anyhow!(e));
    }
    Ok(())
}
