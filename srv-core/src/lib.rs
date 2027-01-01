//! `srv-core` — Zero-GC, ultra-low-RAM 100% Pure-Rust Engine, Gateway, Worker, Panel & CLI for SRV.
//!
//! Cross-platform core (Linux, macOS, Windows):
//! - `ansi`: Runtime-dispatched AVX2/SSE2 SIMD clean-ASCII fast path + zero-regex VT stripper
//! - `vt_ring` + `screen`: 8-byte `CompactCell` screen + O(1) scrollback + dirty-span `WireFrame`
//! - `grants` + `path_guard`: Access Management v2 + Super Root Path Guard + Live Approvals
//! - `files` + `dirs` + `transfer`: 32-shard stat-keyed SHA-256 + 1-RTT Merkle + 16 GiB chunked upload
//! - `transcript` + `proc_stats` + `agents` + `sound_packs` + `exec_engine`
//! - `web_assets` + `ws_frame`: Embedded Web UI with lazy gzip/ETag 304 + RFC 6455 WS framing
//! - `config` + `setup` + `updater` + `onboard` + `panel` + `swiss` + `cli_client` + `mcp`
//!
//! Unix daemon stack (`#[cfg(unix)]`):
//! - `unix_proxy` + `pty_worker` + `agent_bridge` + `gateway` + `browser` + `provision`

pub mod agents;
pub mod ansi;
pub mod cli_client;
pub mod config;
pub mod dirs;
pub mod exec_engine;
pub mod feedback;
pub mod files;
pub mod grants;
pub mod mcp;
pub mod onboard;
pub mod panel;
pub mod path_guard;
pub mod proc_stats;
pub mod real_vt;
pub mod screen;
pub mod setup;
pub mod sound_packs;
pub mod swiss;
pub mod transcript;
pub mod transfer;
pub mod updater;
pub mod vt_ring;
pub mod web_assets;
pub mod ws_frame;

#[cfg(unix)]
pub mod agent_bridge;
#[cfg(unix)]
pub mod browser;
#[cfg(unix)]
pub mod gateway;
#[cfg(unix)]
pub mod provision;
#[cfg(unix)]
pub mod pty_worker;
#[cfg(unix)]
pub mod unix_proxy;

#[cfg(all(test, target_os = "linux"))]
mod perf_proof;
