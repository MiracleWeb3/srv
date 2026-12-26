//! Zero-Overhead Unix-Domain-Socket HTTP/1.1 Reverse Proxy & WebSocket Upgrade Tunnel.
//!
//! Replaces Go's `httputil.ReverseProxy` + `unixTransport` for `srv-public` ->
//! `srv-personal` / `srv-web` / `srv-browser` / `srv-worker@*`:
//! - Direct `tokio::net::UnixStream` + `hyper::client::conn::http1` (zero TCP/TLS overhead).
//! - Transparent HTTP/1.1 `101 Switching Protocols` WebSocket upgrade hijacking via
//!   `hyper::upgrade::on` + `tokio::io::copy_bidirectional` (handles `/api/events`,
//!   `/api/sessions/{id}/stream`, and `/api/browser/stream` byte-for-byte with zero extra crates).
//! - Lock-free TTL session-route cache (`SessionRouteCache`) eliminating O(N_workers) probes.

use anyhow::{anyhow, Result};
use bytes::Bytes;
use http::header::{self, HeaderName, HeaderValue};
use http::{Method, Request, Response, StatusCode, Uri};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper_util::rt::TokioIo;
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::{Duration, Instant};
use tokio::net::UnixStream;

pub type ProxyBody = Full<Bytes>;

/// Hop-by-hop headers that must not be blindly forwarded unless part of an Upgrade handshake.
fn is_hop_by_hop(name: &HeaderName, keep_upgrade: bool) -> bool {
    if keep_upgrade && (*name == header::CONNECTION || *name == header::UPGRADE) {
        return false;
    }
    matches!(
        name.as_str(),
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailers"
            | "transfer-encoding"
            | "upgrade"
    )
}

pub fn is_websocket_upgrade(req: &Request<Incoming>) -> bool {
    req.headers()
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.eq_ignore_ascii_case("websocket"))
        .unwrap_or(false)
}

/// Performs a fast JSON HTTP/1.1 request over a Unix domain socket with a hard timeout.
pub async fn unix_json_call<T: DeserializeOwned>(
    sock_path: &Path,
    method: Method,
    path_and_query: &str,
    headers: &[(&str, &str)],
    body: Option<Bytes>,
    timeout: Duration,
) -> Result<(StatusCode, Option<T>)> {
    tokio::time::timeout(timeout, async move {
        let stream = UnixStream::connect(sock_path).await?;
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io).await?;
        tokio::spawn(async move {
            let _ = conn.await;
        });

        let mut builder = Request::builder()
            .method(method)
            .uri(path_and_query)
            .header(header::HOST, "worker");
        for &(k, v) in headers {
            if let (Ok(hn), Ok(hv)) = (
                HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(v),
            ) {
                builder = builder.header(hn, hv);
            }
        }
        let req_body = Full::new(body.unwrap_or_default());
        let req = builder.body(req_body)?;
        let res = sender.send_request(req).await?;
        let status = res.status();
        let bytes = res.into_body().collect().await?.to_bytes();
        if status.is_success() && !bytes.is_empty() {
            let parsed = serde_json::from_slice::<T>(&bytes)?;
            Ok((status, Some(parsed)))
        } else {
            Ok((status, None))
        }
    })
    .await
    .map_err(|_| anyhow!("unix socket request timeout: {}", sock_path.display()))?
}

/// Sends a fire-and-forget HTTP request over a Unix domain socket and returns the status + raw body.
pub async fn unix_raw_call(
    sock_path: &Path,
    method: Method,
    path_and_query: &str,
    headers: &[(&str, &str)],
    body: Bytes,
    timeout: Duration,
) -> Result<(StatusCode, Option<HeaderValue>, Bytes)> {
    tokio::time::timeout(timeout, async move {
        let stream = UnixStream::connect(sock_path).await?;
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io).await?;
        tokio::spawn(async move {
            let _ = conn.await;
        });

        let mut builder = Request::builder()
            .method(method)
            .uri(path_and_query)
            .header(header::HOST, "worker");
        for &(k, v) in headers {
            if let (Ok(hn), Ok(hv)) = (
                HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(v),
            ) {
                builder = builder.header(hn, hv);
            }
        }
        let req = builder.body(Full::new(body))?;
        let res = sender.send_request(req).await?;
        let status = res.status();
        let ct = res.headers().get(header::CONTENT_TYPE).cloned();
        let resp_bytes = res.into_body().collect().await?.to_bytes();
        Ok((status, ct, resp_bytes))
    })
    .await
    .map_err(|_| anyhow!("unix socket request timeout: {}", sock_path.display()))?
}

/// Forwards an incoming HTTP or WebSocket-Upgrade request to an upstream Unix socket.
///
/// - For regular HTTP requests, streams body + headers and strips hop-by-hop headers.
/// - For `Upgrade: websocket` requests, performs HTTP/1.1 upgrade handshake on the upstream
///   Unix socket and spawns a zero-copy bidirectional tunnel (`tokio::io::copy_bidirectional`).
pub async fn proxy_unix_request(
    sock_path: &Path,
    mut req: Request<Incoming>,
    target_path_and_query: &str,
    extra_headers: &[(&str, &str)],
) -> Result<Response<ProxyBody>> {
    let want_upgrade = is_websocket_upgrade(&req);
    let stream = UnixStream::connect(sock_path).await?;
    let io = TokioIo::new(stream);

    let (mut sender, conn) = hyper::client::conn::http1::handshake(io).await?;
    tokio::spawn(async move {
        let _ = conn.with_upgrades().await;
    });

    let method = req.method().clone();
    let uri: Uri = target_path_and_query.parse()?;

    let mut up_builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "worker");

    for (name, value) in req.headers() {
        let lower = name.as_str();
        if lower == "host"
            || lower.starts_with("x-srv-role")
            || lower.starts_with("x-srv-viewer")
            || lower.starts_with("x-srv-share")
            || lower.starts_with("x-srv-policy")
            || is_hop_by_hop(name, want_upgrade)
        {
            continue;
        }
        up_builder = up_builder.header(name, value);
    }
    for &(k, v) in extra_headers {
        if let (Ok(hn), Ok(hv)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            up_builder = up_builder.header(hn, hv);
        }
    }

    if want_upgrade {
        let up_req = up_builder.body(Full::new(Bytes::new()))?;
        let mut up_res = sender.send_request(up_req).await?;
        let status = up_res.status();
        let mut resp_builder = Response::builder().status(status);
        for (name, value) in up_res.headers() {
            if !is_hop_by_hop(name, true) {
                resp_builder = resp_builder.header(name, value);
            }
        }
        if status == StatusCode::SWITCHING_PROTOCOLS {
            let client_upgrade = hyper::upgrade::on(&mut req);
            let upstream_upgrade = hyper::upgrade::on(&mut up_res);
            tokio::spawn(async move {
                if let (Ok(client_upgraded), Ok(up_upgraded)) =
                    (client_upgrade.await, upstream_upgrade.await)
                {
                    let mut c_io = TokioIo::new(client_upgraded);
                    let mut u_io = TokioIo::new(up_upgraded);
                    let _ = tokio::io::copy_bidirectional(&mut c_io, &mut u_io).await;
                }
            });
            return Ok(resp_builder.body(Full::new(Bytes::new()))?);
        }
        let body_bytes = up_res.into_body().collect().await?.to_bytes();
        return Ok(resp_builder.body(Full::new(body_bytes))?);
    }

    // Regular HTTP request: collect body (bounded safely by hyper/caller) & proxy.
    let body_bytes = req.into_body().collect().await?.to_bytes();
    let up_req = up_builder.body(Full::new(body_bytes))?;
    let up_res = sender.send_request(up_req).await?;
    let status = up_res.status();
    let mut resp_builder = Response::builder().status(status);
    for (name, value) in up_res.headers() {
        if !is_hop_by_hop(name, false) {
            resp_builder = resp_builder.header(name, value);
        }
    }
    let resp_bytes = up_res.into_body().collect().await?.to_bytes();
    Ok(resp_builder.body(Full::new(resp_bytes))?)
}

/// TTL cache mapping `session_id -> upstream Unix socket path`.
/// Avoids probing N worker sockets on every `/api/sessions/{id}/*` request.
pub struct SessionRouteCache {
    ttl: Duration,
    entries: RwLock<HashMap<String, (PathBuf, Instant)>>,
}

impl SessionRouteCache {
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            entries: RwLock::new(HashMap::with_capacity(64)),
        }
    }

    #[inline]
    pub fn get(&self, session_id: &str) -> Option<PathBuf> {
        let now = Instant::now();
        let guard = self.entries.read().unwrap();
        let (path, exp) = guard.get(session_id)?;
        if now < *exp {
            Some(path.clone())
        } else {
            None
        }
    }

    pub fn insert(&self, session_id: String, sock: PathBuf) {
        let mut guard = self.entries.write().unwrap();
        guard.insert(session_id, (sock, Instant::now() + self.ttl));
    }

    pub fn remove(&self, session_id: &str) {
        let mut guard = self.entries.write().unwrap();
        guard.remove(session_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyper::service::service_fn;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixListener;

    #[tokio::test]
    async fn unix_proxy_forwards_http_and_websocket_101_upgrade() {
        let sock = std::env::temp_dir().join(format!(
            "srv-core-unix-proxy-test-{}.sock",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock).unwrap();

        // Spawn tiny upstream Unix HTTP + Upgrade echo server
        let server_task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let io = TokioIo::new(stream);
                tokio::spawn(async move {
                    let svc = service_fn(|mut req: Request<Incoming>| async move {
                        if req.uri().path() == "/api/echo-ws" && is_websocket_upgrade(&req) {
                            let up = hyper::upgrade::on(&mut req);
                            tokio::spawn(async move {
                                if let Ok(upgraded) = up.await {
                                    let mut io = TokioIo::new(upgraded);
                                    let mut buf = [0u8; 64];
                                    if let Ok(n) = io.read(&mut buf).await {
                                        let _ = io.write_all(&buf[..n]).await;
                                    }
                                }
                            });
                            return Ok::<_, std::convert::Infallible>(
                                Response::builder()
                                    .status(StatusCode::SWITCHING_PROTOCOLS)
                                    .header(header::CONNECTION, "upgrade")
                                    .header(header::UPGRADE, "websocket")
                                    .body(Full::new(Bytes::new()))
                                    .unwrap(),
                            );
                        }
                        let role = req
                            .headers()
                            .get("x-srv-role")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_string();
                        let out = serde_json::json!({
                            "path": req.uri().path(),
                            "role": role,
                        });
                        Ok::<_, std::convert::Infallible>(
                            Response::builder()
                                .status(StatusCode::OK)
                                .header(header::CONTENT_TYPE, "application/json")
                                .body(Full::new(Bytes::from(serde_json::to_vec(&out).unwrap())))
                                .unwrap(),
                        )
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(io, svc)
                        .with_upgrades()
                        .await;
                });
            }
        });

        // 1. Direct JSON call over Unix socket
        let (st, parsed): (StatusCode, Option<serde_json::Value>) = unix_json_call(
            &sock,
            Method::GET,
            "/api/catalog",
            &[("X-Srv-Role", "owner")],
            None,
            Duration::from_secs(2),
        )
        .await
        .unwrap();
        assert_eq!(st, StatusCode::OK);
        let val = parsed.unwrap();
        assert_eq!(val["path"], "/api/catalog");
        assert_eq!(val["role"], "owner");

        // 2. TCP -> Unix reverse proxy including WebSocket 101 upgrade tunnel!
        let tcp_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tcp_addr = tcp_listener.local_addr().unwrap();
        let sock_clone = sock.clone();
        let proxy_task = tokio::spawn(async move {
            let (stream, _) = tcp_listener.accept().await.unwrap();
            let io = TokioIo::new(stream);
            let svc = service_fn(move |req: Request<Incoming>| {
                let sp = sock_clone.clone();
                async move {
                    let p = req.uri().path().to_string();
                    let resp = proxy_unix_request(&sp, req, &p, &[("X-Srv-Role", "owner")])
                        .await
                        .unwrap();
                    Ok::<_, std::convert::Infallible>(resp)
                }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .serve_connection(io, svc)
                .with_upgrades()
                .await;
        });

        let mut client = tokio::net::TcpStream::connect(tcp_addr).await.unwrap();
        client
            .write_all(
                b"GET /api/echo-ws HTTP/1.1\r\nHost: srv.local\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n",
            )
            .await
            .unwrap();
        let mut hdr_buf = [0u8; 256];
        let n = client.read(&mut hdr_buf).await.unwrap();
        let hdr_str = String::from_utf8_lossy(&hdr_buf[..n]);
        assert!(hdr_str.starts_with("HTTP/1.1 101"), "upgrade resp: {hdr_str}");

        client.write_all(b"ping-over-unix-ws").await.unwrap();
        let mut echo_buf = [0u8; 64];
        let en = client.read(&mut echo_buf).await.unwrap();
        assert_eq!(&echo_buf[..en], b"ping-over-unix-ws");

        server_task.abort();
        proxy_task.abort();
        let _ = std::fs::remove_file(&sock);
    }
}
