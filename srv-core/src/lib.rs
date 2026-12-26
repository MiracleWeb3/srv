//! `srv-core` — Zero-GC, ultra-low-RAM Rust core engine for SRV.
//!
//! Replaces Go server/worker/gateway/MCP/browser daemons with compact, hardware-optimized Rust:
//! - `ansi`: Runtime-dispatched AVX2/SSE2 SIMD clean-ASCII fast path + zero-regex VT stripper
//! - `vt_ring`: 8-byte `CompactCell` screen + O(1) fixed-slab scrollback + dirty-span `memcmp` differ
//! - `grants`: Wire-compatible Access Management v2 store with lock-free RCU O(1) token table
//! - `files`: 32-shard stat-keyed SHA-256 cache + 1-RTT Merkle manifest + zero-copy surgical edit
//! - `transcript`: Incremental byte-offset JSONL tail reader
//! - `proc_stats`: Zero-alloc Linux `/proc` & cgroup v2 parser + 500ms cached telemetry
//! - `web_assets`: Compile-time embedded Web UI assets with lazy gzip + ETag 304 cache
//! - `unix_proxy`: Zero-overhead Unix-domain-socket HTTP/1.1 proxy & WebSocket 101 tunnel
//! - `exec_engine`: Zero-idle non-PTY command & parallel multi-core batch executor
//! - `pty_worker`: Native Linux `openpty` + `AsyncFd` + `VtScreen` worker daemon
//! - `gateway`: Async `hyper 1.x` HTTP/1+HTTP/2 gateway with strict owner session privacy
//! - `mcp`: Ultra-low-RAM stdio JSON-RPC 2.0 MCP bridge with HTTP/2+TLS & Unix socket transport
//! - `browser`: Headless Chrome CDP daemon & Unix socket controller

pub mod agent_bridge;
pub mod agents;
pub mod ansi;
pub mod browser;
pub mod cli_client;
pub mod dirs;
pub mod exec_engine;
pub mod files;
pub mod gateway;
pub mod grants;
pub mod mcp;
pub mod path_guard;
pub mod proc_stats;
pub mod provision;
pub mod pty_worker;
pub mod screen;
pub mod sound_packs;
pub mod transcript;
pub mod transfer;
pub mod unix_proxy;
pub mod vt_ring;
pub mod web_assets;
pub mod ws_frame;

#[cfg(test)]
mod perf_proof;
