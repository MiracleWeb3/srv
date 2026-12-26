//! Cross-platform SRV client configuration (`config.yaml`), compatible 1-to-1 with
//! `srv-desktop` and legacy Go `internal/config`.

use crate::agents::default_agents;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    pub dir: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Server {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub web_sessions: bool,
    pub host: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub token: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub os: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub arch: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub color: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dir: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<Project>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned_dirs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_dirs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scan_roots: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<u16>,
}

impl Server {
    pub fn is_node(&self) -> bool {
        !self.url.trim().is_empty() && !self.token.trim().is_empty()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Preset {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_true")]
    pub copy_on_select: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub full_access: bool,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_persistent")]
    pub persistent: serde_yaml::Value,
    #[serde(default)]
    pub servers: Vec<Server>,
    #[serde(default)]
    pub presets: Vec<Preset>,
}

fn default_true() -> bool {
    true
}

fn default_theme() -> String {
    "auto".to_string()
}

fn default_persistent() -> serde_yaml::Value {
    serde_yaml::Value::String("auto".to_string())
}

impl Default for Config {
    fn default() -> Self {
        let mut presets: Vec<Preset> = default_agents()
            .into_iter()
            .map(|a| Preset {
                agent: a.id,
                name: a.name,
                command: Vec::new(),
                dir: String::new(),
            })
            .collect();
        presets.push(Preset {
            agent: String::new(),
            name: "Shell".into(),
            command: Vec::new(),
            dir: String::new(),
        });
        Self {
            copy_on_select: true,
            full_access: true,
            theme: "auto".into(),
            persistent: default_persistent(),
            servers: Vec::new(),
            presets,
        }
    }
}

pub fn default_home_dir() -> PathBuf {
    if let Some(h) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(h);
    }
    if let Some(h) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
        return PathBuf::from(h);
    }
    if cfg!(windows) {
        PathBuf::from("C:\\")
    } else {
        PathBuf::from("/root")
    }
}

pub fn default_config_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(xdg).join("srv");
    }
    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
        return PathBuf::from(appdata).join("srv");
    }
    default_home_dir().join(".config").join("srv")
}

pub fn default_config_path() -> PathBuf {
    default_config_dir().join("config.yaml")
}

pub fn valid_alias(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 101 || !b[0].is_ascii_alphanumeric() {
        return false;
    }
    b.iter()
        .all(|&c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
}

pub fn valid_no_ctrl(s: &str) -> bool {
    !s.chars().any(|c| c.is_control())
}

pub fn load_config(path: &Path) -> Result<Config> {
    let raw = fs::read_to_string(path)?;
    let cfg: Config = serde_yaml::from_str(&raw)?;
    Ok(cfg)
}

pub fn load_or_empty(path: &Path) -> Result<Config> {
    match fs::read_to_string(path) {
        Ok(raw) if !raw.trim().is_empty() => Ok(serde_yaml::from_str(&raw)?),
        Ok(_) => Ok(Config::default()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(e.into()),
    }
}

pub fn save_config_atomic(path: &Path, cfg: &Config) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let yaml = serde_yaml::to_string(cfg)?;
    let tmp = path.with_extension(format!("yaml.tmp.{}", std::process::id()));
    fs::write(&tmp, yaml.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

pub fn upsert_node_server(path: &Path, srv: Server) -> Result<Config> {
    if !valid_alias(&srv.host) {
        return Err(anyhow!("invalid server alias {:?}", srv.host));
    }
    let mut cfg = load_or_empty(path)?;
    if cfg.presets.is_empty() {
        cfg.presets = Config::default().presets;
    }
    if let Some(existing) = cfg.servers.iter_mut().find(|s| s.host == srv.host) {
        existing.url = srv.url;
        existing.token = srv.token;
        if !srv.mode.is_empty() {
            existing.mode = srv.mode;
        }
        if !srv.dir.is_empty() {
            existing.dir = srv.dir;
        }
        if !srv.os.is_empty() {
            existing.os = srv.os;
        }
        if !srv.arch.is_empty() {
            existing.arch = srv.arch;
        }
    } else {
        let mut s = srv;
        if s.color.is_empty() {
            s.color = "#89b4fa".into();
        }
        if s.dir.is_empty() {
            s.dir = "~".into();
        }
        cfg.servers.push(s);
    }
    save_config_atomic(path, &cfg)?;
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_and_upsert_work() {
        let tmp = std::env::temp_dir().join(format!("srv-cfg-test-{}.yaml", std::process::id()));
        let _ = fs::remove_file(&tmp);
        assert!(valid_alias("srv1"));
        assert!(!valid_alias("-bad"));

        let cfg = upsert_node_server(
            &tmp,
            Server {
                host: "srv1".into(),
                url: "https://srv.example.com".into(),
                token: "tok123".into(),
                mode: "node".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(cfg.servers.len(), 1);
        let loaded = load_config(&tmp).unwrap();
        assert_eq!(loaded.servers[0].host, "srv1");
        assert!(loaded.servers[0].is_node());
        let _ = fs::remove_file(&tmp);
    }
}
