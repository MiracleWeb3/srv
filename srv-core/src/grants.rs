//! Lock-free atomic-snapshot Access Control & Auth Engine (100% JSON-compatible with Go `grants.json`).
//!
//! Features:
//! - Access Management v2: `full_access`, one-time 8-char `pending_invite`, per-device SHA-256 `devices`.
//! - Open-addressed flat `[u8; 32]` pre-hashed token lookup table inside an immutable `Arc<GrantSnapshot>`:
//!   constant-time verification with **zero heap allocations per auth check**.
//! - Symlink-safe canonical `resolve_allowed_path` matching Go `internal/web/dirs.go`.

use crate::path_guard::{normalize_protected_path, path_within_root, PathGrant};
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DEFAULT_INVITE_TTL_SECS: i64 = 24 * 3600;
const INVITE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[inline]
pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[inline]
pub fn ct_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

#[inline]
pub fn ct_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[inline]
pub fn sha256_bytes(input: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(input);
    h.finalize().into()
}

pub fn random_hex(num_bytes: usize) -> String {
    let mut buf = vec![0u8; num_bytes];
    getrandom::getrandom(&mut buf).expect("OS CSPRNG unavailable");
    hex::encode(buf)
}

pub fn valid_worker_id(id: &str) -> bool {
    let b = id.as_bytes();
    if b.len() < 2 || b.len() > 21 || !b[0].is_ascii_lowercase() {
        return false;
    }
    b[1..]
        .iter()
        .all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-')
}

pub fn valid_device_id(id: &str) -> bool {
    let b = id.as_bytes();
    (8..=32).contains(&b.len())
        && b.iter()
            .all(|&c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

pub fn normalize_invite_code(raw: &str) -> String {
    let mut clean = String::with_capacity(9);
    for ch in raw.trim().chars() {
        let up = ch.to_ascii_uppercase();
        if up.is_ascii_uppercase() || up.is_ascii_digit() {
            clean.push(up);
        }
    }
    if clean.len() == 8 {
        format!("{}-{}", &clean[..4], &clean[4..])
    } else {
        clean
    }
}

pub fn generate_invite_code() -> String {
    let mut raw = [0u8; 8];
    getrandom::getrandom(&mut raw).expect("OS CSPRNG unavailable");
    let mut out = [0u8; 9];
    for i in 0..4 {
        out[i] = INVITE_ALPHABET[(raw[i] as usize) % INVITE_ALPHABET.len()];
    }
    out[4] = b'-';
    for i in 0..4 {
        out[5 + i] = INVITE_ALPHABET[(raw[4 + i] as usize) % INVITE_ALPHABET.len()];
    }
    String::from_utf8(out.to_vec()).unwrap()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GrantDevice {
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub channel: String,
    pub token_hash: String,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub last_seen: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GrantDeviceView {
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub channel: String,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub last_seen: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GrantInvite {
    pub code: String,
    pub expires_at: i64,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub used_web: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub used_desktop: bool,
}

impl GrantInvite {
    #[inline]
    pub fn is_valid(&self, now: i64) -> bool {
        !self.code.is_empty() && (self.expires_at == 0 || now < self.expires_at)
    }
}

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}
fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}
fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Grant {
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    pub token: String,
    #[serde(default)]
    pub token_version: i32,
    #[serde(default)]
    pub status: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub full_access: bool,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub allow_desktop: bool,
    #[serde(default)]
    pub allow_web: bool,
    #[serde(default)]
    pub allow_shell: bool,
    #[serde(default)]
    pub allowed_agents: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub isolated_agents: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_dirs: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub max_sessions: i32,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub memory_mb: i32,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub cpu_percent: i32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub socket: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_invite: Option<GrantInvite>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<GrantDevice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path_grants: Vec<PathGrant>,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub expires_at: i64,
}

impl Grant {
    pub fn path_access_mode(&self, target_path: &str, now: i64) -> Option<&str> {
        let canon = normalize_protected_path(target_path);
        if canon.is_empty() {
            return None;
        }
        let mut best_len = 0usize;
        let mut best_mode: Option<&str> = None;
        for pg in &self.path_grants {
            if !pg.is_active(now) {
                continue;
            }
            let p = normalize_protected_path(&pg.path);
            if path_within_root(&canon, &p) && p.len() >= best_len {
                best_len = p.len();
                best_mode = Some(pg.mode.as_str());
            }
        }
        best_mode
    }

    #[inline]
    pub fn is_active(&self, now: i64) -> bool {
        self.status == "active" && (self.expires_at == 0 || now < self.expires_at)
    }

    #[inline]
    pub fn role_name(&self) -> &'static str {
        if self.full_access {
            "full"
        } else if self.read_only {
            "viewer"
        } else {
            "developer"
        }
    }

    pub fn device_views(&self) -> Vec<GrantDeviceView> {
        self.devices
            .iter()
            .map(|d| GrantDeviceView {
                id: d.id.clone(),
                name: d.name.clone(),
                channel: d.channel.clone(),
                created_at: d.created_at,
                last_seen: d.last_seen,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct GrantsFile {
    #[serde(default)]
    grants: Vec<Grant>,
}

/// Flat open-addressed pre-hashed `[u8; 32]` token table.
/// Lookup takes **1 stack SHA-256 + 1 cache-line probe** with **zero heap allocations**.
#[derive(Clone)]
struct TokenSlot {
    hash: [u8; 32],
    grant_idx: u32,
    device_idx: i32, // -1 = legacy grant token, >=0 = index into Grant::devices
    occupied: bool,
}

impl Default for TokenSlot {
    fn default() -> Self {
        Self {
            hash: [0; 32],
            grant_idx: 0,
            device_idx: -1,
            occupied: false,
        }
    }
}

pub struct GrantSnapshot {
    grants: Vec<Arc<Grant>>,
    by_id: HashMap<String, usize>,
    table: Vec<TokenSlot>,
    mask: usize,
}

impl GrantSnapshot {
    fn build(mut list: Vec<Grant>) -> Arc<Self> {
        list.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
        let grants: Vec<Arc<Grant>> = list.into_iter().map(Arc::new).collect();
        let mut by_id = HashMap::with_capacity(grants.len());
        let mut total_tokens = 0usize;
        for (i, g) in grants.iter().enumerate() {
            by_id.insert(g.id.clone(), i);
            if !g.token.is_empty() {
                total_tokens += 1;
            }
            total_tokens += g.devices.len();
        }
        let cap = (total_tokens * 2 + 8).next_power_of_two();
        let mask = cap - 1;
        let mut table = vec![TokenSlot::default(); cap];

        let mut insert = |hash: [u8; 32], grant_idx: u32, device_idx: i32| {
            let mut idx = (u64::from_le_bytes(hash[0..8].try_into().unwrap()) as usize) & mask;
            while table[idx].occupied {
                idx = (idx + 1) & mask;
            }
            table[idx] = TokenSlot {
                hash,
                grant_idx,
                device_idx,
                occupied: true,
            };
        };

        for (gi, g) in grants.iter().enumerate() {
            if !g.token.is_empty() {
                insert(sha256_bytes(g.token.as_bytes()), gi as u32, -1);
            }
            for (di, dev) in g.devices.iter().enumerate() {
                if let Ok(raw) = hex::decode(&dev.token_hash) {
                    if raw.len() == 32 {
                        let mut dh = [0u8; 32];
                        dh.copy_from_slice(&raw);
                        insert(dh, gi as u32, di as i32);
                    }
                }
            }
        }

        Arc::new(Self {
            grants,
            by_id,
            table,
            mask,
        })
    }

    /// Zero-allocation O(1) constant-time token authentication.
    #[inline]
    pub fn match_token<'a>(&'a self, token: &str) -> Option<(&'a Grant, Option<&'a str>)> {
        if token.is_empty() {
            return None;
        }
        let want = sha256_bytes(token.as_bytes());
        let mut idx = (u64::from_le_bytes(want[0..8].try_into().unwrap()) as usize) & self.mask;
        loop {
            let slot = &self.table[idx];
            if !slot.occupied {
                return None;
            }
            if ct_eq_32(&slot.hash, &want) {
                let g = self.grants[slot.grant_idx as usize].as_ref();
                let dev_id = if slot.device_idx >= 0 {
                    g.devices
                        .get(slot.device_idx as usize)
                        .map(|d| d.id.as_str())
                } else {
                    None
                };
                return Some((g, dev_id));
            }
            idx = (idx + 1) & self.mask;
        }
    }

    #[inline]
    pub fn get(&self, id: &str) -> Option<&Arc<Grant>> {
        self.by_id.get(id).map(|&i| &self.grants[i])
    }

    #[inline]
    pub fn list(&self) -> &[Arc<Grant>] {
        &self.grants
    }

    pub fn lookup_invite(&self, raw_code: &str, now: i64) -> Option<Arc<Grant>> {
        let want = normalize_invite_code(raw_code);
        if want.len() < 6 {
            return None;
        }
        let mut matched: Option<Arc<Grant>> = None;
        for g in &self.grants {
            if let Some(inv) = &g.pending_invite {
                if inv.is_valid(now) {
                    let cand = normalize_invite_code(&inv.code);
                    if ct_eq_bytes(cand.as_bytes(), want.as_bytes()) {
                        matched = Some(g.clone());
                    }
                }
            }
        }
        matched
    }
}

/// Concurrent read-mostly GrantStore backed by atomic-style `RwLock<Arc<GrantSnapshot>>`
/// and crash-safe atomic JSON persistence compatible with Go's `grants.json`.
pub struct GrantStore {
    path: PathBuf,
    write_mu: Mutex<HashMap<String, Grant>>,
    snap: RwLock<Arc<GrantSnapshot>>,
}

impl GrantStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let mut map = HashMap::new();
        if path.exists() {
            let raw = fs::read_to_string(&path)
                .with_context(|| format!("failed reading {}", path.display()))?;
            if !raw.trim().is_empty() {
                let parsed: GrantsFile = serde_json::from_str(&raw)
                    .with_context(|| format!("invalid JSON in {}", path.display()))?;
                for g in parsed.grants {
                    if valid_worker_id(&g.id) {
                        map.insert(g.id.clone(), g);
                    }
                }
            }
        }
        let snap = GrantSnapshot::build(map.values().cloned().collect());
        Ok(Self {
            path,
            write_mu: Mutex::new(map),
            snap: RwLock::new(snap),
        })
    }

    pub fn from_grants_in_memory(grants: Vec<Grant>) -> Self {
        let mut map = HashMap::with_capacity(grants.len());
        for g in grants {
            map.insert(g.id.clone(), g);
        }
        let snap = GrantSnapshot::build(map.values().cloned().collect());
        Self {
            path: PathBuf::new(),
            write_mu: Mutex::new(map),
            snap: RwLock::new(snap),
        }
    }

    #[inline]
    pub fn snapshot(&self) -> Arc<GrantSnapshot> {
        self.snap.read().unwrap().clone()
    }

    fn persist_and_swap(&self, map: &HashMap<String, Grant>) -> Result<()> {
        let mut list: Vec<Grant> = map.values().cloned().collect();
        list.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
        if !self.path.as_os_str().is_empty() {
            if let Some(parent) = self.path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut body = serde_json::to_vec_pretty(&GrantsFile {
                grants: list.clone(),
            })?;
            body.push(b'\n');
            let tmp = self.path.with_extension("json.tmp");
            fs::write(&tmp, &body)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
            }
            fs::rename(&tmp, &self.path)?;
        }
        let next = GrantSnapshot::build(list);
        *self.snap.write().unwrap() = next;
        Ok(())
    }

    pub fn upsert(&self, mut g: Grant) -> Result<Grant> {
        if !valid_worker_id(&g.id) {
            return Err(anyhow!("invalid worker ID"));
        }
        if g.status.is_empty() {
            g.status = "active".into();
        }
        if g.token.is_empty() {
            g.token = random_hex(24);
        }
        if g.token_version <= 0 {
            g.token_version = 1;
        }
        let now = now_unix();
        let mut map = self.write_mu.lock().unwrap();
        if let Some(prev) = map.get(&g.id) {
            if g.created_at == 0 {
                g.created_at = prev.created_at;
            }
        }
        if g.created_at == 0 {
            g.created_at = now;
        }
        g.updated_at = now;
        map.insert(g.id.clone(), g.clone());
        self.persist_and_swap(&map)?;
        Ok(g)
    }

    pub fn issue_invite(&self, id: &str, ttl_secs: i64) -> Result<Grant> {
        let ttl = if ttl_secs <= 0 {
            DEFAULT_INVITE_TTL_SECS
        } else {
            ttl_secs
        };
        let mut map = self.write_mu.lock().unwrap();
        let now = now_unix();
        let code = generate_invite_code();
        let g = map
            .get_mut(id)
            .ok_or_else(|| anyhow!("grant not found: {id}"))?;
        g.pending_invite = Some(GrantInvite {
            code,
            created_at: now,
            expires_at: now + ttl,
            used_web: false,
            used_desktop: false,
        });
        g.updated_at = now;
        let out = g.clone();
        self.persist_and_swap(&map)?;
        Ok(out)
    }

    /// Issues (or reuses) a short-lived desktop-only invite for an already-authenticated
    /// grant session so a user who signed into Web Workspace can connect SRV Desktop
    /// without asking the admin to generate another invite.
    pub fn issue_desktop_handoff(&self, id: &str, ttl_secs: i64) -> Result<Grant> {
        let ttl = if ttl_secs <= 0 { 900 } else { ttl_secs };
        let mut map = self.write_mu.lock().unwrap();
        let now = now_unix();
        let g = map
            .get_mut(id)
            .ok_or_else(|| anyhow!("grant not found: {id}"))?;
        if !g.is_active(now) {
            return Err(anyhow!("access for this account is currently paused"));
        }
        if !g.allow_desktop {
            return Err(anyhow!("desktop sign-in is disabled for this account"));
        }
        let reuse = g
            .pending_invite
            .as_ref()
            .is_some_and(|inv| inv.is_valid(now) && !inv.used_desktop);
        if reuse {
            if let Some(inv) = g.pending_invite.as_mut() {
                inv.expires_at = inv.expires_at.max(now + ttl);
            }
        } else {
            g.pending_invite = Some(GrantInvite {
                code: generate_invite_code(),
                created_at: now,
                expires_at: now + ttl,
                used_web: true,
                used_desktop: false,
            });
        }
        g.updated_at = now;
        let out = g.clone();
        self.persist_and_swap(&map)?;
        Ok(out)
    }

    pub fn claim_invite(
        &self,
        raw_code: &str,
        channel: &str,
        device_name: &str,
    ) -> Result<(Grant, GrantDevice, String)> {
        let want = normalize_invite_code(raw_code);
        if want.len() < 6 {
            return Err(anyhow!("invite code is invalid, already used, or expired"));
        }
        if channel != "web" && channel != "desktop" {
            return Err(anyhow!("unsupported sign-in channel"));
        }
        let now = now_unix();
        let mut map = self.write_mu.lock().unwrap();
        let mut found_id: Option<String> = None;
        for (id, g) in map.iter() {
            if let Some(inv) = &g.pending_invite {
                if inv.is_valid(now)
                    && ct_eq_bytes(normalize_invite_code(&inv.code).as_bytes(), want.as_bytes())
                {
                    found_id = Some(id.clone());
                }
            }
        }
        let target_id =
            found_id.ok_or_else(|| anyhow!("invite code is invalid, already used, or expired"))?;
        let g = map.get_mut(&target_id).unwrap();
        if !g.is_active(now) {
            return Err(anyhow!("access for this account is currently paused"));
        }
        if (channel == "web" && !g.allow_web) || (channel == "desktop" && !g.allow_desktop) {
            return Err(anyhow!("sign-in channel disabled"));
        }
        if let Some(inv) = &g.pending_invite {
            if channel == "web" && inv.used_web {
                return Err(anyhow!("invite already used on web"));
            }
            if channel == "desktop" && inv.used_desktop {
                return Err(anyhow!("invite already used on desktop"));
            }
        }
        let raw_token = random_hex(24);
        let dev = GrantDevice {
            id: random_hex(8),
            name: if device_name.trim().is_empty() {
                if channel == "desktop" {
                    "SRV Desktop".into()
                } else {
                    "Web Browser".into()
                }
            } else {
                device_name.trim().chars().take(80).collect()
            },
            channel: channel.to_string(),
            token_hash: hex::encode(sha256_bytes(raw_token.as_bytes())),
            created_at: now,
            last_seen: now,
        };
        // Burn this channel immediately. If the companion channel (e.g. SRV Desktop after
        // opening Web Workspace) is also allowed on the grant, keep the code usable once
        // for that companion channel for up to 30 minutes before full burn.
        const COMPANION_WINDOW_SECS: i64 = 30 * 60;
        let mut burn_all = true;
        if let Some(inv) = g.pending_invite.as_mut() {
            if channel == "web" {
                inv.used_web = true;
            } else {
                inv.used_desktop = true;
            }
            let web_left = g.allow_web && !inv.used_web;
            let desktop_left = g.allow_desktop && !inv.used_desktop;
            if web_left || desktop_left {
                let cap = now + COMPANION_WINDOW_SECS;
                inv.expires_at = if inv.expires_at == 0 {
                    cap
                } else {
                    inv.expires_at.min(cap)
                };
                burn_all = false;
            }
        }
        if burn_all {
            g.pending_invite = None;
        }
        g.devices.push(dev.clone());
        g.updated_at = now;
        let out = g.clone();
        self.persist_and_swap(&map)?;
        Ok((out, dev, raw_token))
    }

    pub fn revoke_device(&self, grant_id: &str, device_id: &str) -> Result<Option<Grant>> {
        let mut map = self.write_mu.lock().unwrap();
        let Some(g) = map.get_mut(grant_id) else {
            return Ok(None);
        };
        let before = g.devices.len();
        g.devices.retain(|d| d.id != device_id);
        if g.devices.len() == before {
            return Ok(None);
        }
        g.updated_at = now_unix();
        let out = g.clone();
        self.persist_and_swap(&map)?;
        Ok(Some(out))
    }

    pub fn set_path_grant(&self, grant_id: &str, path: &str, mode: &str, expires_at: i64) -> Result<Option<Grant>> {
        let canon = normalize_protected_path(path);
        if canon.is_empty() || (mode != "read_only" && mode != "full") {
            return Ok(None);
        }
        let now = now_unix();
        let mut map = self.write_mu.lock().unwrap();
        let Some(g) = map.get_mut(grant_id) else {
            return Ok(None);
        };
        g.path_grants.retain(|pg| normalize_protected_path(&pg.path) != canon);
        g.path_grants.push(PathGrant {
            path: canon,
            mode: mode.to_string(),
            granted_at: now,
            expires_at,
        });
        g.updated_at = now;
        let out = g.clone();
        self.persist_and_swap(&map)?;
        Ok(Some(out))
    }

    pub fn revoke_path_grant(&self, grant_id: &str, path: &str) -> Result<Option<Grant>> {
        let canon = normalize_protected_path(path);
        let mut map = self.write_mu.lock().unwrap();
        let Some(g) = map.get_mut(grant_id) else {
            return Ok(None);
        };
        let before = g.path_grants.len();
        g.path_grants.retain(|pg| normalize_protected_path(&pg.path) != canon);
        if g.path_grants.len() == before {
            return Ok(None);
        }
        g.updated_at = now_unix();
        let out = g.clone();
        self.persist_and_swap(&map)?;
        Ok(Some(out))
    }

    pub fn delete(&self, id: &str) -> Result<bool> {
        let mut map = self.write_mu.lock().unwrap();
        if map.remove(id).is_none() {
            return Ok(false);
        }
        self.persist_and_swap(&map)?;
        Ok(true)
    }
}

/// Symlink-safe path allowlist resolver matching Go `resolveAllowedPath`.
pub fn resolve_allowed_path(home: &Path, raw_target: &str, allowed_dirs: &[String]) -> Option<PathBuf> {
    if raw_target.is_empty() || raw_target.len() > 4096 || !home.is_absolute() {
        return None;
    }
    let expanded_target = expand_tilde(home, raw_target);
    let resolved_target = lexical_canonicalize(&expanded_target)?;

    let roots: Vec<PathBuf> = if allowed_dirs.is_empty() {
        vec![home.to_path_buf()]
    } else {
        allowed_dirs.iter().map(|d| expand_tilde(home, d)).collect()
    };

    for root in roots {
        if let Some(resolved_root) = lexical_canonicalize(&root) {
            if resolved_target == resolved_root || resolved_target.starts_with(&resolved_root) {
                return Some(resolved_target);
            }
        }
    }
    None
}

fn expand_tilde(home: &Path, raw: &str) -> PathBuf {
    if raw == "~" {
        home.to_path_buf()
    } else if let Some(rest) = raw.strip_prefix("~/") {
        home.join(rest)
    } else if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        home.join(raw)
    }
}

fn lexical_canonicalize(path: &Path) -> Option<PathBuf> {
    // Resolve the deepest existing prefix through real OS symlinks, then append clean non-existent tail.
    let mut existing = path.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while !existing.exists() {
        let name = existing.file_name()?.to_os_string();
        tail.push(name);
        if !existing.pop() {
            break;
        }
    }
    let mut base = fs::canonicalize(&existing).ok()?;
    for seg in tail.into_iter().rev() {
        let s = seg.to_string_lossy();
        if s == ".." {
            base.pop();
        } else if s != "." && !s.is_empty() {
            base.push(seg);
        }
    }
    let mut clean = PathBuf::new();
    for c in base.components() {
        match c {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => {}
            other => clean.push(other.as_os_str()),
        }
    }
    Some(clean)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grants_invite_claim_and_per_device_auth_roundtrip() {
        let store = GrantStore::from_grants_in_memory(vec![]);
        let g = store
            .upsert(Grant {
                id: "hydro".into(),
                label: "Hydro".into(),
                status: "active".into(),
                full_access: true,
                allow_desktop: true,
                allow_web: true,
                allow_shell: true,
                ..Default::default()
            })
            .unwrap();
        let g = store.issue_invite(&g.id, 3600).unwrap();
        let code = g.pending_invite.as_ref().unwrap().code.clone();

        let (_, dev, raw_tok) = store.claim_invite(&code, "desktop", "MacBook").unwrap();
        // Same-channel replay must fail immediately (1-time burn per channel).
        assert!(store.claim_invite(&code, "desktop", "Replay").is_err());

        // Companion channel (Web) can still be claimed once within the 30-min onboarding window,
        // after which the invite is completely burned.
        let (after_web, _, _) = store.claim_invite(&code, "web", "Chrome").unwrap();
        assert!(after_web.pending_invite.is_none());
        assert!(store.claim_invite(&code, "web", "ReplayWeb").is_err());
        assert!(store.claim_invite(&code, "desktop", "ReplayDesk").is_err());

        // Desktop handoff from an existing grant mints a desktop-only code (Web rejected, Desktop ok once).
        let handed = store.issue_desktop_handoff("hydro", 900).unwrap();
        let handoff_code = handed.pending_invite.as_ref().unwrap().code.clone();
        assert!(store.claim_invite(&handoff_code, "web", "WebTry").is_err());
        let (after_handoff, _, _) = store.claim_invite(&handoff_code, "desktop", "WinPC").unwrap();
        assert!(after_handoff.pending_invite.is_none());
        assert!(store.claim_invite(&handoff_code, "desktop", "WinReplay").is_err());

        let snap = store.snapshot();
        let (matched, dev_id) = snap.match_token(&raw_tok).expect("device token must match");
        assert_eq!(matched.id, "hydro");
        assert_eq!(dev_id, Some(dev.id.as_str()));

        store.revoke_device("hydro", &dev.id).unwrap();
        assert!(store.snapshot().match_token(&raw_tok).is_none());
    }
}
