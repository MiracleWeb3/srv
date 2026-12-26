//! Super Root Path Guard & Live Approval Request Store (100% JSON-compatible with Go `access_requests.json`).
//!
//! Enforces flexible Super Root folder protection for non-superroot grants (including Full Server grants):
//! - Maintains canonical `protected_paths` (default `/root/srv`, `/root/.ssh`, `/root/.config`, `/root/.gemini`, `/etc/srv`).
//! - Resolves symlinks on existing path prefixes to block symlink escape bypasses.
//! - Scans command/prompt text for cross-session references (`~/srv`, `/root/srv`, etc.).
//! - Deduplicates pending `AccessRequest` entries per `(grant_id, protected_root)` and persists atomically.

use crate::grants::{now_unix, random_hex};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PathGrant {
    pub path: String,
    pub mode: String, // "read_only" | "full"
    pub granted_at: i64,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub expires_at: i64,
}

impl PathGrant {
    pub fn is_active(&self, now: i64) -> bool {
        !self.path.is_empty()
            && (self.mode == "read_only" || self.mode == "full")
            && (self.expires_at == 0 || now < self.expires_at)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccessRequest {
    pub id: String,
    pub grant_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub grant_label: String,
    pub path: String,
    pub protected_root: String,
    pub action: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    pub requested_mode: String, // "read_only" | "full"
    pub status: String,         // "pending" | "approved_read" | "approved_full" | "denied"
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub resolved_at: i64,
}

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

#[derive(Debug, Serialize, Deserialize)]
struct AccessRequestsDisk {
    version: u32,
    protected_paths: Vec<String>,
    requests: Vec<AccessRequest>,
}

pub fn default_protected_paths() -> Vec<String> {
    vec![
        "/root/srv".into(),
        "/root/.ssh".into(),
        "/root/.config".into(),
        "/root/.gemini".into(),
        "/etc/srv".into(),
    ]
}

pub fn normalize_protected_path(raw: &str) -> String {
    let t = raw.trim().replace('\\', "/");
    if t.is_empty() {
        return String::new();
    }
    let expanded = if t == "~" {
        PathBuf::from("/root")
    } else if let Some(rest) = t.strip_prefix("~/") {
        PathBuf::from("/root").join(rest)
    } else if t.starts_with('/') {
        PathBuf::from(&t)
    } else {
        PathBuf::from("/root").join(&t)
    };
    let clean = clean_path(&expanded);
    #[cfg(unix)]
    {
        if let Ok(canon) = fs::canonicalize(&clean) {
            return canon.to_string_lossy().into_owned();
        }
        // Walk up until an existing parent can be canonicalized (blocks symlink bypasses on new files)
        let mut tail = Vec::new();
        let mut cur = clean.as_path();
        while let Some(parent) = cur.parent() {
            if let Some(name) = cur.file_name() {
                tail.push(name.to_os_string());
            }
            if let Ok(mut resolved) = fs::canonicalize(parent) {
                for seg in tail.into_iter().rev() {
                    resolved.push(seg);
                }
                return resolved.to_string_lossy().into_owned();
            }
            cur = parent;
        }
    }
    clean.to_string_lossy().replace('\\', "/")
}

fn clean_path(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub fn path_within_root(target: &str, root: &str) -> bool {
    if target.is_empty() || root.is_empty() {
        return false;
    }
    if target == root {
        return true;
    }
    if root == "/" {
        return target.starts_with('/');
    }
    target.starts_with(root) && target.as_bytes().get(root.len()) == Some(&b'/')
}

struct GuardInner {
    protected_paths: Vec<String>,
    requests: Vec<AccessRequest>,
}

pub struct PathGuardStore {
    path: Option<PathBuf>,
    inner: RwLock<GuardInner>,
}

impl PathGuardStore {
    pub fn open(path: Option<PathBuf>) -> Self {
        let mut protected_paths = default_protected_paths();
        let mut requests = Vec::new();
        if let Some(ref p) = path {
            if let Ok(raw) = fs::read(p) {
                if let Ok(disk) = serde_json::from_slice::<AccessRequestsDisk>(&raw) {
                    protected_paths = disk.protected_paths;
                    requests = disk.requests;
                }
            }
        }
        Self {
            path,
            inner: RwLock::new(GuardInner {
                protected_paths,
                requests,
            }),
        }
    }

    fn save_locked(&self, inner: &GuardInner) {
        let Some(ref p) = self.path else {
            return;
        };
        let disk = AccessRequestsDisk {
            version: 1,
            protected_paths: inner.protected_paths.clone(),
            requests: inner.requests.clone(),
        };
        if let Ok(mut b) = serde_json::to_vec_pretty(&disk) {
            b.push(b'\n');
            if let Some(parent) = p.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let tmp = p.with_extension("json.tmp");
            if fs::write(&tmp, &b).is_ok() {
                let _ = fs::rename(&tmp, p);
            }
        }
    }

    pub fn protected_paths(&self) -> Vec<String> {
        self.inner.read().unwrap().protected_paths.clone()
    }

    pub fn set_protected_paths(&self, paths: Vec<String>) -> Vec<String> {
        let mut cleaned = Vec::new();
        for p in paths {
            let n = normalize_protected_path(&p);
            if !n.is_empty() && n != "/" && !cleaned.contains(&n) {
                cleaned.push(n);
            }
        }
        cleaned.sort();
        let mut g = self.inner.write().unwrap();
        g.protected_paths = cleaned.clone();
        self.save_locked(&g);
        cleaned
    }

    pub fn match_protected(&self, raw: &str) -> Option<(String, String)> {
        let canon = normalize_protected_path(raw);
        if canon.is_empty() {
            return None;
        }
        let g = self.inner.read().unwrap();
        let mut best = "";
        for root in &g.protected_paths {
            if path_within_root(&canon, root) && root.len() > best.len() {
                best = root;
            }
        }
        if best.is_empty() {
            None
        } else {
            Some((canon, best.to_string()))
        }
    }

    pub fn match_protected_in_text(&self, text: &str) -> Option<String> {
        let g = self.inner.read().unwrap();
        for root in &g.protected_paths {
            if text.contains(root.as_str()) {
                return Some(root.clone());
            }
            if let Some(rest) = root.strip_prefix("/root/") {
                let tilde = format!("~/{rest}");
                if text.contains(&tilde) {
                    return Some(root.clone());
                }
            }
        }
        None
    }

    pub fn create_or_reuse_pending(
        &self,
        grant_id: &str,
        grant_label: &str,
        target_path: &str,
        protected_root: &str,
        action: &str,
        detail: &str,
        requested_mode: &str,
    ) -> AccessRequest {
        let mode = if requested_mode == "read_only" {
            "read_only"
        } else {
            "full"
        };
        let now = now_unix();
        let mut g = self.inner.write().unwrap();
        for r in &mut g.requests {
            if r.status == "pending"
                && r.grant_id == grant_id
                && r.protected_root == protected_root
            {
                if mode == "full" {
                    r.requested_mode = "full".into();
                }
                r.path = target_path.into();
                r.action = action.into();
                r.detail = detail.into();
                r.created_at = now;
                let cp = r.clone();
                self.save_locked(&g);
                return cp;
            }
        }
        let req = AccessRequest {
            id: format!("req_{}", random_hex(8)),
            grant_id: grant_id.into(),
            grant_label: grant_label.into(),
            path: target_path.into(),
            protected_root: protected_root.into(),
            action: action.into(),
            detail: detail.into(),
            requested_mode: mode.into(),
            status: "pending".into(),
            created_at: now,
            resolved_at: 0,
        };
        g.requests.push(req.clone());
        self.save_locked(&g);
        req
    }

    pub fn decide(&self, id: &str, decision: &str) -> Option<AccessRequest> {
        let status = match decision {
            "read_only" | "view" | "approved_read" => "approved_read",
            "full" | "allow" | "approved_full" => "approved_full",
            "deny" | "denied" => "denied",
            _ => return None,
        };
        let now = now_unix();
        let mut g = self.inner.write().unwrap();
        let mut matched: Option<(String, String, AccessRequest)> = None;
        for r in &mut g.requests {
            if r.id == id {
                r.status = status.into();
                r.resolved_at = now;
                matched = Some((r.grant_id.clone(), r.protected_root.clone(), r.clone()));
                break;
            }
        }
        let (gid, root, res) = matched?;
        for r in &mut g.requests {
            if r.id != id && r.status == "pending" && r.grant_id == gid && r.protected_root == root {
                r.status = status.into();
                r.resolved_at = now;
            }
        }
        self.save_locked(&g);
        Some(res)
    }

    pub fn list_all(&self) -> Vec<AccessRequest> {
        let mut out = self.inner.read().unwrap().requests.clone();
        out.sort_by(|a, b| {
            (b.status == "pending")
                .cmp(&(a.status == "pending"))
                .then_with(|| b.created_at.cmp(&a.created_at))
        });
        out
    }

    pub fn list_for_grant(&self, grant_id: &str) -> Vec<AccessRequest> {
        let mut out: Vec<AccessRequest> = self
            .inner
            .read()
            .unwrap()
            .requests
            .iter()
            .filter(|r| r.grant_id == grant_id)
            .cloned()
            .collect();
        out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_guard_matches_deduplicates_and_decides() {
        let pg = PathGuardStore::open(None);
        assert!(pg.match_protected("/root/srv/desktop").is_some());
        assert!(pg.match_protected("/tmp/workspace").is_none());
        assert_eq!(
            pg.match_protected_in_text("cd ~/srv && rm -rf x").as_deref(),
            Some("/root/srv")
        );

        let r1 = pg.create_or_reuse_pending("hydro", "Hydro", "/root/srv", "/root/srv", "browse_dir", "Browse", "read_only");
        let r2 = pg.create_or_reuse_pending("hydro", "Hydro", "/root/srv/main.go", "/root/srv", "write_file", "Edit", "full");
        assert_eq!(r1.id, r2.id);
        assert_eq!(r2.requested_mode, "full");

        let dec = pg.decide(&r1.id, "read_only").unwrap();
        assert_eq!(dec.status, "approved_read");
    }
}
