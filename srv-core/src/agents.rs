//! Agent Registry, 5s-Cached `$PATH` Binary Probe, `/api/catalog` Snapshot & Native Launch Options.
//!
//! Direct Rust port of Go `internal/agents/registry.go` + `internal/web/fleet.go` (`resolveAgyModel`,
//! `applyAgentLaunchOptions`) + `internal/web/server.go` (`/api/catalog` 5s snapshot cache).

use serde::{Deserialize, Serialize};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSpec {
    pub id: String,
    pub name: String,
    #[serde(skip)]
    pub command: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed: Option<bool>,
}

pub const DEFAULT_AGENTS: &[(&str, &str, &str)] = &[
    ("claude", "Claude Code", "claude"),
    ("opencode", "OpenCode", "opencode"),
    ("jcode", "JCode", "jcode"),
    ("agy", "Agy", "agy"),
    ("codex", "Codex", "codex"),
    ("gemini", "Gemini", "gemini"),
    ("cursor", "Cursor", "agent"),
    ("aider", "Aider", "aider"),
    ("copilot", "Copilot", "copilot"),
    ("pi", "Pi", "pi"),
    ("goose", "Goose", "goose"),
    ("qwen", "Qwen", "qwen"),
    ("kimi", "Kimi", "kimi"),
    ("cline", "Cline", "cline"),
];

pub fn default_agents() -> Vec<AgentSpec> {
    DEFAULT_AGENTS
        .iter()
        .map(|&(id, name, bin)| AgentSpec {
            id: id.to_string(),
            name: name.to_string(),
            command: vec![bin.to_string()],
            installed: None,
        })
        .collect()
}

pub fn lookup_agent(id_or_name: &str) -> Option<AgentSpec> {
    let q = id_or_name.trim();
    DEFAULT_AGENTS
        .iter()
        .find(|&&(id, name, _)| id.eq_ignore_ascii_case(q) || name.eq_ignore_ascii_case(q))
        .map(|&(id, name, bin)| AgentSpec {
            id: id.to_string(),
            name: name.to_string(),
            command: vec![bin.to_string()],
            installed: None,
        })
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    std::fs::metadata(p)
        .map(|m| !m.is_dir() && (m.permissions().mode() & 0o111) != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(p: &Path) -> bool {
    if std::fs::metadata(p).map(|m| m.is_file()).unwrap_or(false) {
        return true;
    }
    for ext in ["exe", "cmd", "bat"] {
        if std::fs::metadata(p.with_extension(ext))
            .map(|m| m.is_file())
            .unwrap_or(false)
        {
            return true;
        }
    }
    false
}

/// Uncached filesystem probe scanning `$PATH` and standard agent binary directories.
pub fn probe_binary_installed_uncached(cmd: &str, home: &Path) -> bool {
    let cmd = cmd.trim();
    if cmd.is_empty() {
        return false;
    }
    if cmd.contains('/') {
        return is_executable(Path::new(cmd));
    }
    if let Ok(path_env) = std::env::var("PATH") {
        let sep = if cfg!(windows) { ';' } else { ':' };
        for dir in path_env.split(sep) {
            if !dir.is_empty() && is_executable(&Path::new(dir).join(cmd)) {
                return true;
            }
        }
    }
    for sub in [
        ".local/bin",
        ".cargo/bin",
        ".grok/bin",
        ".opencode/bin",
        ".npm-global/bin",
    ] {
        if is_executable(&home.join(sub).join(cmd)) {
            return true;
        }
    }
    for sys in ["/usr/local/lib/srv-web/agents", "/usr/local/bin", "/usr/bin"] {
        if is_executable(&Path::new(sys).join(cmd)) {
            return true;
        }
    }
    false
}

struct CatalogCache {
    env_key: String,
    expires_at: Instant,
    owner_payload: Vec<u8>,
}

fn global_catalog_cache() -> &'static RwLock<Option<CatalogCache>> {
    static CACHE: OnceLock<RwLock<Option<CatalogCache>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(None))
}

fn current_env_key(home: &Path) -> String {
    let path = std::env::var("PATH").unwrap_or_default();
    format!("{path}\0{}", home.display())
}

/// Returns a pre-serialized `/api/catalog` JSON payload with 5-second TTL caching.
pub fn cached_owner_catalog_json(home: &Path, personal: bool, is_admin: bool, full_access: bool) -> Vec<u8> {
    let env_key = current_env_key(home);
    let now = Instant::now();
    if personal && is_admin && !full_access {
        if let Some(ref c) = *global_catalog_cache().read().unwrap() {
            if c.env_key == env_key && now < c.expires_at {
                return c.owner_payload.clone();
            }
        }
    }
    let payload = build_catalog_json_uncached(home, personal, is_admin, full_access, None, true);
    if personal && is_admin && !full_access {
        let mut g = global_catalog_cache().write().unwrap();
        *g = Some(CatalogCache {
            env_key,
            expires_at: now + Duration::from_secs(5),
            owner_payload: payload.clone(),
        });
    }
    payload
}

/// Builds `/api/catalog` uncached by probing every agent binary on disk (also used as T0 in `perf_proof`).
pub fn build_catalog_json_uncached(
    home: &Path,
    personal: bool,
    is_admin: bool,
    full_access: bool,
    allowed_agents: Option<&[String]>,
    allow_shell: bool,
) -> Vec<u8> {
    let mut list = default_agents();
    if let Some(allowed) = allowed_agents {
        if !allowed.is_empty() {
            list.retain(|a| {
                allowed
                    .iter()
                    .any(|x| x.eq_ignore_ascii_case(&a.id) || x.eq_ignore_ascii_case(&a.name))
            });
        }
    }
    for a in &mut list {
        let bin = a.command.first().map(String::as_str).unwrap_or(&a.id);
        a.installed = Some(probe_binary_installed_uncached(bin, home));
    }
    if allow_shell {
        list.push(AgentSpec {
            id: "shell".into(),
            name: "Shell terminal".into(),
            command: vec![],
            installed: Some(true),
        });
    }
    let hosts = serde_json::json!({ "local": ["~"] });
    let obj = serde_json::json!({
        "hosts": hosts,
        "agents": list,
        "personal": personal,
        "canInvite": personal && is_admin,
        "role": if is_admin || full_access { "owner" } else { "team" },
        "isAdmin": is_admin,
        "fullAccess": full_access,
    });
    serde_json::to_vec(&obj).unwrap_or_else(|_| b"{}".to_vec())
}

/// Maps human-friendly names ("Gemini Neon (XHigh)", "neon", "opus") into exact `agy` CLI `--model` IDs.
pub fn resolve_agy_model(model: &str, effort: &str) -> (String, String) {
    let mut m = model.trim().to_string();
    let mut e = effort.trim().to_ascii_lowercase();
    if m.is_empty() {
        return (String::new(), e);
    }
    // Extract inline "(XHigh)" suffix without regex!
    if m.ends_with(')') {
        if let Some(open) = m.rfind('(') {
            let inside = m[open + 1..m.len() - 1].trim().to_ascii_lowercase();
            if matches!(inside.as_str(), "none" | "low" | "medium" | "high" | "xhigh" | "max") {
                m = m[..open].trim().to_string();
                if e.is_empty() {
                    e = inside;
                }
            }
        }
    }
    let low = m.to_ascii_lowercase();
    if low.starts_with("gemini-") || low.starts_with("claude-") {
        if !e.is_empty() && !low.ends_with(&format!("-{e}")) {
            for suf in ["-low", "-medium", "-high", "-xhigh", "-max"] {
                if let Some(stem) = low.strip_suffix(suf) {
                    return (format!("{stem}-{e}"), e);
                }
            }
        }
        return (low, e);
    }
    let pick = |def: &str, allowed: &[&str]| -> String {
        if !e.is_empty() && allowed.iter().any(|&a| a == e) {
            e.clone()
        } else {
            def.to_string()
        }
    };
    match low.as_str() {
        "neon" | "gemini neon" | "gemini 4 neon" => {
            let eff = pick("high", &["low", "medium", "high", "xhigh"]);
            (format!("gemini-4-neon-{eff}"), eff)
        }
        "carbon" | "gemini carbon" | "gemini 4 carbon" => {
            let eff = pick("medium", &["low", "medium", "high"]);
            (format!("gemini-4-carbon-{eff}"), eff)
        }
        "helium" | "gemini helium" => {
            let eff = pick("high", &["low", "medium", "high", "xhigh"]);
            (format!("gemini-helium-{eff}"), eff)
        }
        "hydrogen" | "gemini hydrogen" | "gemini 4 hydrogen" => {
            let eff = pick("high", &["low", "medium", "high", "xhigh"]);
            (format!("gemini-4-hydrogen-{eff}"), eff)
        }
        "orchestrator neon" | "orchestrator (neon)" => ("gemini-pro-orchestrator-neon".into(), e),
        "orchestrator" | "orchestrator carbon" | "orchestrator (carbon)" => {
            ("gemini-pro-orchestrator".into(), e)
        }
        "opus" | "claude opus" | "claude opus 5.5" => {
            let eff = pick("high", &["low", "medium", "high"]);
            (format!("claude-opus-5-5-{eff}"), eff)
        }
        "sonnet" | "claude sonnet" | "claude sonnet 5.5" => {
            let eff = pick("high", &["low", "medium", "high"]);
            (format!("claude-sonnet-5-5-{eff}"), eff)
        }
        _ => (m, e),
    }
}

/// Appends native CLI flags for `model`, `effort`, and initial `prompt` per coding agent.
pub fn apply_agent_launch_options(
    agent: &str,
    base_argv: &[String],
    model: &str,
    effort: &str,
    prompt: &str,
) -> (Vec<String>, bool) {
    apply_agent_launch_options_ex(agent, base_argv, model, effort, prompt, false, false)
}

/// Extended agent launch option builder supporting `yolo` (skip permission prompts)
/// and `defer_prompt` (wait until TUI reaches ready state before injecting prompt).
pub fn apply_agent_launch_options_ex(
    agent: &str,
    base_argv: &[String],
    model: &str,
    effort: &str,
    prompt: &str,
    yolo: bool,
    defer_prompt: bool,
) -> (Vec<String>, bool) {
    if base_argv.is_empty() {
        return (Vec::new(), false);
    }
    let mut argv = base_argv.to_vec();
    let a = agent.trim().to_ascii_lowercase();
    let model = model.trim();
    let effort = effort.trim().to_ascii_lowercase();

    if a == "agy" || a.contains("antigravity") {
        let (rm, re) = resolve_agy_model(model, &effort);
        if !rm.is_empty() {
            argv.push("--model".into());
            argv.push(rm);
        }
        if !re.is_empty() {
            argv.push("--effort".into());
            argv.push(re);
        }
        if yolo && !argv.iter().any(|x| x == "--dangerously-skip-permissions") {
            argv.push("--dangerously-skip-permissions".into());
        }
        if !prompt.is_empty() && !defer_prompt {
            argv.push("--prompt-interactive".into());
            argv.push(prompt.to_string());
            return (argv, true);
        }
        return (argv, false);
    }
    if a == "claude" {
        if !model.is_empty() {
            argv.push("--model".into());
            argv.push(model.to_string());
        }
        if !effort.is_empty() {
            argv.push("--effort".into());
            argv.push(effort);
        }
        if yolo && !argv.iter().any(|x| x == "--dangerously-skip-permissions") {
            argv.push("--dangerously-skip-permissions".into());
        }
        if !prompt.is_empty() && !defer_prompt {
            argv.push(prompt.to_string());
            return (argv, true);
        }
        return (argv, false);
    }
    if a == "codex" {
        if !model.is_empty() {
            argv.push("-m".into());
            argv.push(model.to_string());
        }
        if !effort.is_empty() {
            argv.push("-c".into());
            argv.push(format!("model_reasoning_effort={effort}"));
        }
        if yolo && !argv.iter().any(|x| x == "--dangerously-bypass-approvals-and-sandbox") {
            argv.push("--dangerously-bypass-approvals-and-sandbox".into());
        }
        if !prompt.is_empty() && !defer_prompt {
            argv.push(prompt.to_string());
            return (argv, true);
        }
        return (argv, false);
    }
    if a == "gemini" {
        if !model.is_empty() {
            argv.push("-m".into());
            argv.push(model.to_string());
        }
        if yolo && !argv.iter().any(|x| x == "--yolo" || x == "-y") {
            argv.push("--yolo".into());
        }
        if !prompt.is_empty() && !defer_prompt {
            argv.push("-i".into());
            argv.push(prompt.to_string());
            return (argv, true);
        }
        return (argv, false);
    }
    if !model.is_empty() {
        argv.push("--model".into());
        argv.push(model.to_string());
    }
    (argv, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_agent_models_and_cached_catalog() {
        assert_eq!(
            resolve_agy_model("Gemini Neon (XHigh)", ""),
            ("gemini-4-neon-xhigh".into(), "xhigh".into())
        );
        assert_eq!(
            resolve_agy_model("claude-opus-5-5-medium", "high"),
            ("claude-opus-5-5-high".into(), "high".into())
        );
        let (argv, native) = apply_agent_launch_options(
            "agy",
            &["agy".into()],
            "neon",
            "xhigh",
            "audit code",
        );
        assert!(native);
        assert_eq!(
            argv,
            vec!["agy", "--model", "gemini-4-neon-xhigh", "--effort", "xhigh", "--prompt-interactive", "audit code"]
        );
        let cat = cached_owner_catalog_json(Path::new("/root"), true, true, false);
        let parsed: serde_json::Value = serde_json::from_slice(&cat).unwrap();
        assert!(parsed["agents"].as_array().unwrap().len() >= 14);
        assert_eq!(parsed["isAdmin"], true);
    }
}
