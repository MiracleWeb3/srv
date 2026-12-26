//! Pure-Rust Local Multi-Server Management Panel (`srv panel`).
//!
//! Loopback HTTP/1 server replacing Go `internal/panel` across Linux, macOS, and Windows:
//! - Serves the embedded Web UI assets (`web-assets/`) with strict loopback Host + token auth.
//! - Exposes `/panel/api/servers` and proxies `/panel/api/server/{host}/api/*` to configured HTTPS nodes.
//! - Exposes `/panel/api/onboard/probe` for Smart Server Onboarding from the browser UI.

use crate::config::{default_config_path, load_or_empty};
use crate::grants::{ct_eq_32, random_hex, sha256_bytes};
use crate::onboard::probe_server;
use crate::web_assets::serve_asset;
use anyhow::Result;
use bytes::Bytes;
use http::{header, Method, Request, Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::client::legacy::{connect::HttpConnector, Client};
use hyper_util::rt::TokioExecutor;
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::net::TcpListener;

type RespBody = Full<Bytes>;

struct PanelState {
    cfg_path: PathBuf,
    token: String,
    token_hash: [u8; 32],
    cookie_name: String,
    http_client: Client<hyper_rustls::HttpsConnector<HttpConnector>, Full<Bytes>>,
}

impl PanelState {
    #[allow(deprecated)]
    fn new(cfg_path: PathBuf) -> Arc<Self> {
        let token = random_hex(24);
        let token_hash = sha256_bytes(token.as_bytes());
        let cookie_name = format!("srv_panel_{}", random_hex(6));
        let https = HttpsConnectorBuilder::new()
            .with_webpki_roots()
            .https_or_http()
            .enable_http1()
            .enable_http2()
            .build();
        let http_client = Client::builder(TokioExecutor::new()).build(https);
        Arc::new(Self {
            cfg_path,
            token,
            token_hash,
            cookie_name,
            http_client,
        })
    }

    fn match_tok(&self, raw: &str) -> bool {
        !raw.is_empty() && ct_eq_32(&sha256_bytes(raw.as_bytes()), &self.token_hash)
    }

    fn authed(&self, req: &Request<Incoming>) -> bool {
        if let Some(auth) = req
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
        {
            if let Some(tok) = auth.strip_prefix("Bearer ") {
                if self.match_tok(tok.trim()) {
                    return true;
                }
            }
        }
        if let Some(cookie) = req.headers().get(header::COOKIE).and_then(|v| v.to_str().ok()) {
            let prefix = format!("{}=", self.cookie_name);
            for part in cookie.split(';') {
                if let Some(val) = part.trim().strip_prefix(&prefix) {
                    if self.match_tok(val) {
                        return true;
                    }
                }
            }
        }
        if let Some(q) = req.uri().query() {
            for part in q.split('&') {
                if let Some(val) = part.strip_prefix("token=") {
                    if self.match_tok(val) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

fn json_resp(status: StatusCode, v: &serde_json::Value) -> Response<RespBody> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Full::new(Bytes::from(
            serde_json::to_vec(v).unwrap_or_else(|_| b"{}".to_vec()),
        )))
        .unwrap()
}

fn text_resp(status: StatusCode, s: &str) -> Response<RespBody> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Full::new(Bytes::from(s.to_string())))
        .unwrap()
}

async fn handle_panel_request(
    state: Arc<PanelState>,
    req: Request<Incoming>,
) -> Result<Response<RespBody>, std::convert::Infallible> {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let query = req.uri().query().map(str::to_string);

    // Token bootstrap on /?token=...
    if method == Method::GET && path == "/" {
        if let Some(q) = query.as_deref() {
            for part in q.split('&') {
                if let Some(val) = part.strip_prefix("token=") {
                    if state.match_tok(val) {
                        let resp = Response::builder()
                            .status(StatusCode::FOUND)
                            .header(header::LOCATION, "/")
                            .header(
                                header::SET_COOKIE,
                                format!(
                                    "{}={}; Path=/; HttpOnly; SameSite=Lax",
                                    state.cookie_name, state.token
                                ),
                            )
                            .body(Full::new(Bytes::new()))
                            .unwrap();
                        return Ok(resp);
                    }
                }
            }
        }
    }

    if !state.authed(&req) {
        return Ok(text_resp(StatusCode::UNAUTHORIZED, "unauthorized panel session"));
    }

    if path == "/panel/api/servers" && method == Method::GET {
        let cfg = load_or_empty(&state.cfg_path).unwrap_or_default();
        let rows: Vec<serde_json::Value> = cfg
            .servers
            .iter()
            .map(|s| {
                serde_json::json!({
                    "host": s.host,
                    "group": s.group,
                    "color": s.color,
                    "is_node": s.is_node(),
                    "mode": s.mode,
                    "os": s.os,
                    "arch": s.arch,
                    "reachable": s.is_node(),
                })
            })
            .collect();
        return Ok(json_resp(StatusCode::OK, &serde_json::Value::Array(rows)));
    }

    if path == "/panel/api/onboard/probe" && method == Method::POST {
        let Ok(body) = req.into_body().collect().await else {
            return Ok(text_resp(StatusCode::BAD_REQUEST, "invalid body"));
        };
        #[derive(Deserialize)]
        struct ProbeReq {
            target: String,
        }
        let Ok(pr) = serde_json::from_slice::<ProbeReq>(&body.to_bytes()) else {
            return Ok(text_resp(StatusCode::BAD_REQUEST, "invalid JSON"));
        };
        let target = pr.target;
        let res = tokio::task::spawn_blocking(move || probe_server(&target)).await;
        return match res {
            Ok(Ok(p)) => Ok(json_resp(StatusCode::OK, &serde_json::to_value(p).unwrap_or_default())),
            Ok(Err(e)) => Ok(text_resp(StatusCode::BAD_GATEWAY, &e.to_string())),
            Err(e) => Ok(text_resp(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string())),
        };
    }

    // Reverse proxy `/panel/api/server/{host}/api/{rest}` -> HTTPS node
    if let Some(rest) = path.strip_prefix("/panel/api/server/") {
        if let Some((host, sub)) = rest.split_once("/api/") {
            let cfg = load_or_empty(&state.cfg_path).unwrap_or_default();
            let Some(srv) = cfg.servers.iter().find(|s| s.host == host && s.is_node()) else {
                return Ok(text_resp(StatusCode::NOT_FOUND, "node not found"));
            };
            let target_url = match &query {
                Some(q) => format!("{}/api/{sub}?{q}", srv.url.trim_end_matches('/')),
                None => format!("{}/api/{sub}", srv.url.trim_end_matches('/')),
            };
            let ct = req
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let body_bytes = match req.into_body().collect().await {
                Ok(b) => b.to_bytes(),
                Err(_) => Bytes::new(),
            };
            let mut builder = Request::builder()
                .method(method)
                .uri(&target_url)
                .header(header::AUTHORIZATION, format!("Bearer {}", srv.token));
            if let Some(c) = ct {
                builder = builder.header(header::CONTENT_TYPE, c);
            }
            let Ok(out_req) = builder.body(Full::new(body_bytes)) else {
                return Ok(text_resp(StatusCode::BAD_REQUEST, "bad upstream request"));
            };
            return match state.http_client.request(out_req).await {
                Ok(up) => {
                    let st = up.status();
                    let up_ct = up
                        .headers()
                        .get(header::CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("application/octet-stream")
                        .to_string();
                    let bytes = up
                        .into_body()
                        .collect()
                        .await
                        .map(|b| b.to_bytes())
                        .unwrap_or_default();
                    Ok(Response::builder()
                        .status(st)
                        .header(header::CONTENT_TYPE, up_ct)
                        .header(header::CACHE_CONTROL, "no-store")
                        .body(Full::new(bytes))
                        .unwrap())
                }
                Err(e) => Ok(text_resp(StatusCode::BAD_GATEWAY, &e.to_string())),
            };
        }
    }

    // Embedded Web UI assets
    let asset_name = match path.trim_start_matches('/') {
        "" => "index.html",
        other => other,
    };
    let accept_enc = req
        .headers()
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let inm = req
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if let Some(resp) = serve_asset(asset_name, accept_enc, inm) {
        return Ok(resp);
    }
    Ok(text_resp(StatusCode::NOT_FOUND, "not found"))
}

pub async fn run_panel_cli(args: &[String]) -> Result<()> {
    let mut listen = "127.0.0.1:0".to_string();
    let mut i = 0;
    while i < args.len() {
        if (args[i] == "--listen" || args[i] == "-listen") && i + 1 < args.len() {
            listen = args[i + 1].clone();
            i += 2;
        } else {
            i += 1;
        }
    }
    let addr: SocketAddr = listen.parse()?;
    let listener = TcpListener::bind(addr).await?;
    let bound = listener.local_addr()?;
    let state = PanelState::new(default_config_path());
    println!("SRV Panel listening on http://{bound}/?token={}", state.token);

    let mut builder =
        hyper_util::server::conn::auto::Builder::new(hyper_util::rt::TokioExecutor::new());
    builder.http1().half_close(true);
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            res = listener.accept() => {
                let Ok((stream, _)) = res else { break; };
                let st = state.clone();
                let b = builder.clone();
                tokio::spawn(async move {
                    let io = TokioIo::new(stream);
                    let svc = service_fn(move |req| handle_panel_request(st.clone(), req));
                    let _ = b.serve_connection(io, svc).await;
                });
            }
        }
    }
    Ok(())
}
