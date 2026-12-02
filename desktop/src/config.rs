use anyhow::{Context, Result};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Persistence(pub bool);

impl<'de> Deserialize<'de> for Persistence {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Bool(bool),
            Str(String),
        }
        match Raw::deserialize(deserializer)? {
            Raw::Bool(b) => Ok(Persistence(b)),
            Raw::Str(s) => match s.trim().to_ascii_lowercase().as_str() {
                "auto" | "true" | "on" => Ok(Persistence(true)),
                "off" | "false" => Ok(Persistence(false)),
                other => Err(serde::de::Error::custom(format!(
                    "expected persistent auto|off, got {other:?}"
                ))),
            },
        }
    }
}

impl Serialize for Persistence {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(if self.0 { "auto" } else { "off" })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Server {
    #[serde(default, skip_serializing_if = "is_false")]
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

    pub fn base_url(&self) -> String {
        self.url.trim().trim_end_matches('/').to_string()
    }

    pub fn ws_base_url(&self) -> String {
        let base = self.base_url();
        if let Some(rest) = base.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = base.strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            base
        }
    }

    pub fn display_group(&self) -> &str {
        if self.group.trim().is_empty() {
            "FLEET"
        } else {
            self.group.trim()
        }
    }

    pub fn default_dir(&self) -> String {
        if let Some(p) = self.pinned_dirs.first() {
            if !p.trim().is_empty() {
                return p.clone();
            }
        }
        if let Some(p) = self.projects.first() {
            if !p.dir.trim().is_empty() {
                return p.dir.clone();
            }
        }
        if !self.dir.trim().is_empty() {
            return self.dir.clone();
        }
        "~".to_string()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preset {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_true")]
    pub copy_on_select: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub full_access: bool,
    #[serde(default = "default_theme", skip_serializing_if = "String::is_empty")]
    pub theme: String,
    #[serde(default = "default_persistence")]
    pub persistent: Persistence,
    #[serde(default)]
    pub servers: Vec<Server>,
    #[serde(default)]
    pub presets: Vec<Preset>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            copy_on_select: true,
            full_access: false,
            theme: default_theme(),
            persistent: default_persistence(),
            servers: Vec::new(),
            presets: default_presets(),
        }
    }
}

fn default_true() -> bool {
    true
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn default_theme() -> String {
    "auto".to_string()
}

fn default_persistence() -> Persistence {
    Persistence(true)
}

pub fn default_presets() -> Vec<Preset> {
    vec![
        Preset {
            agent: "claude".into(),
            name: "Claude Code".into(),
            command: vec!["claude".into()],
            dir: String::new(),
        },
        Preset {
            agent: "opencode".into(),
            name: "OpenCode".into(),
            command: vec!["opencode".into()],
            dir: String::new(),
        },
        Preset {
            agent: "jcode".into(),
            name: "JCode".into(),
            command: vec!["jcode".into()],
            dir: String::new(),
        },
        Preset {
            agent: "agy".into(),
            name: "Agy".into(),
            command: vec!["agy".into()],
            dir: String::new(),
        },
        Preset {
            agent: "codex".into(),
            name: "Codex".into(),
            command: vec!["codex".into()],
            dir: String::new(),
        },
        Preset {
            agent: String::new(),
            name: "Shell".into(),
            command: Vec::new(),
            dir: String::new(),
        },
    ]
}

pub fn default_config_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("srv");
        }
    }
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            if !appdata.trim().is_empty() {
                let win_dir = PathBuf::from(appdata).join("srv");
                if win_dir.join("config.yaml").is_file() {
                    return win_dir;
                }
                if let Ok(home) = std::env::var("USERPROFILE") {
                    let dot = PathBuf::from(home).join(".config").join("srv");
                    if dot.join("config.yaml").is_file() {
                        return dot;
                    }
                }
                return win_dir;
            }
        }
    }
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".config").join("srv")
}

pub fn default_path() -> PathBuf {
    default_config_dir().join("config.yaml")
}

pub fn parse_yaml(raw: &str) -> Result<Config> {
    let mut cfg: Config = serde_yaml::from_str(raw).context("failed to parse config.yaml")?;
    if cfg.presets.is_empty() {
        cfg.presets = default_presets();
    }
    if cfg.theme.is_empty() {
        cfg.theme = default_theme();
    }
    Ok(cfg)
}

#[allow(dead_code)]
pub fn load(path: &Path) -> Result<Config> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    parse_yaml(&raw)
}

pub fn load_or_empty(path: &Path) -> Result<Config> {
    match fs::read_to_string(path) {
        Ok(raw) => parse_yaml(&raw),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(e).with_context(|| format!("failed to read {}", path.display())),
    }
}

pub fn save_atomic(path: &Path, cfg: &Config) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    let yaml = serde_yaml::to_string(cfg).context("failed to serialize config.yaml")?;
    let tmp = path.with_extension("yaml.tmp");
    fs::write(&tmp, yaml.as_bytes())
        .with_context(|| format!("failed to write {}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path)
        .with_context(|| format!("failed to rename {} to {}", tmp.display(), path.display()))?;
    Ok(())
}

pub fn remove_server(path: &Path, host: &str) -> Result<Config> {
    let host = host.trim();
    if host.is_empty() {
        anyhow::bail!("server alias is required");
    }
    let mut cfg = load_or_empty(path)?;
    let before = cfg.servers.len();
    cfg.servers.retain(|s| s.host != host);
    if cfg.servers.len() == before {
        anyhow::bail!("server {host} is not in config");
    }
    save_atomic(path, &cfg)?;
    Ok(cfg)
}

impl Config {
    pub fn node_servers(&self) -> Vec<&Server> {
        self.servers.iter().filter(|s| s.is_node()).collect()
    }

    pub fn server_by_host(&self, host: &str) -> Option<&Server> {
        self.servers.iter().find(|s| s.host == host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_go_compatible_config_yaml() {
        let yaml = r##"
theme: auto
persistent: auto
servers:
  - host: srv1
    group: PROD
    color: "#38bdf8"
    projects:
      - {name: Home, dir: "~"}
    scan_roots: ["~/projects", "~/src"]
    ports: [3000, 8080, 5173]
    pinned_dirs:
      - /root/parserx-work
      - /opt
    hidden_dirs: []
    url: https://srv.example.com
    token: secret-token-123
  - host: srv2
    group: STAGING
    color: "#94b5aa"
    projects:
      - {name: App, dir: "~/projects/app"}
presets:
  - {name: Claude Code, command: [claude]}
  - {name: Clean Shell}
"##;
        let cfg = parse_yaml(yaml).expect("parse yaml");
        assert!(cfg.persistent.0);
        assert_eq!(cfg.servers.len(), 2);
        assert!(cfg.servers[0].is_node());
        assert!(!cfg.servers[1].is_node());
        assert_eq!(cfg.servers[0].ws_base_url(), "wss://srv.example.com");
        assert_eq!(cfg.servers[0].default_dir(), "/root/parserx-work");
        assert_eq!(cfg.node_servers().len(), 1);
        assert_eq!(cfg.presets.len(), 2);
    }

    #[test]
    fn persistence_roundtrip_and_bool_variants() {
        let off = parse_yaml("persistent: off\nservers: []\n").unwrap();
        assert!(!off.persistent.0);
        let bool_true = parse_yaml("persistent: true\nservers: []\n").unwrap();
        assert!(bool_true.persistent.0);
        let serialized = serde_yaml::to_string(&bool_true).unwrap();
        assert!(serialized.contains("persistent: auto"));
    }

    #[test]
    fn save_and_reload_atomic() {
        let dir = std::env::temp_dir().join(format!("srv-desktop-cfg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("config.yaml");
        let mut cfg = Config::default();
        cfg.servers.push(Server {
            host: "node1".into(),
            url: "https://node1.example.com".into(),
            token: "tok".into(),
            group: "PROD".into(),
            color: "#38bdf8".into(),
            ..Default::default()
        });
        save_atomic(&path, &cfg).expect("save");
        let loaded = load(&path).expect("reload");
        assert_eq!(loaded.servers.len(), 1);
        assert_eq!(loaded.servers[0].host, "node1");

        let after = remove_server(&path, "node1").expect("remove");
        assert!(after.servers.is_empty());
        assert!(load(&path).expect("reload after remove").servers.is_empty());
        assert!(remove_server(&path, "node1").is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
