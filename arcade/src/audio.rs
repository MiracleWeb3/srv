//! Zero-dependency retro & calm UI WAV synthesizer with non-blocking OS playback.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
#[cfg(not(windows))]
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(windows)]
#[link(name = "winmm")]
extern "system" {
    fn PlaySoundW(psz_sound: *const u16, hmod: *mut std::ffi::c_void, fdw_sound: u32) -> i32;
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum SfxKind {
    Select,
    Confirm,
    Jump,
    Boost,
    Coin,
    Card,
    Chip,
    Slash,
    Deflect,
    Slowmo,
    Laser,
    Hit,
    Crash,
    Win,
    DownloadDone,
}

pub struct Sfx {
    pub enabled: bool,
    #[cfg_attr(windows, allow(dead_code))]
    player: Option<(&'static str, &'static [&'static str])>,
    cache: HashMap<SfxKind, PathBuf>,
    last_play: Instant,
    #[cfg(not(windows))]
    children: Vec<Child>,
}

impl Sfx {
    pub fn new(enabled: bool) -> Self {
        let player = detect_player();
        Self {
            enabled,
            player,
            cache: HashMap::new(),
            last_play: Instant::now() - Duration::from_secs(1),
            #[cfg(not(windows))]
            children: Vec::with_capacity(4),
        }
    }

    fn reap(&mut self) {
        #[cfg(not(windows))]
        self.children.retain_mut(|ch| matches!(ch.try_wait(), Ok(None)));
    }

    pub fn play(&mut self, kind: SfxKind) {
        if !self.enabled {
            return;
        }
        #[cfg(not(windows))]
        if self.player.is_none() {
            return;
        }
        self.reap();
        let now = Instant::now();
        let urgent = matches!(
            kind,
            SfxKind::Win | SfxKind::DownloadDone | SfxKind::Crash | SfxKind::Deflect
        );
        if !urgent && now.duration_since(self.last_play) < Duration::from_millis(75) {
            return;
        }
        #[cfg(not(windows))]
        if !urgent && self.children.len() >= 3 {
            return;
        }
        self.last_play = now;

        let path = match self.ensure_wav(kind) {
            Some(p) => p,
            None => return,
        };
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
            // SND_ASYNC (0x1) | SND_NODEFAULT (0x2) | SND_FILENAME (0x20000)
            unsafe {
                PlaySoundW(wide.as_ptr(), std::ptr::null_mut(), 0x0002_0003);
            }
        }
        #[cfg(not(windows))]
        if let Some((cmd, args)) = self.player {
            match Command::new(cmd)
                .args(args)
                .arg(&path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(child) => self.children.push(child),
                Err(_) => self.player = None,
            }
        }
    }

    fn ensure_wav(&mut self, kind: SfxKind) -> Option<PathBuf> {
        if let Some(p) = self.cache.get(&kind) {
            return Some(p.clone());
        }
        let tag = match kind {
            SfxKind::Select => "sel",
            SfxKind::Confirm => "cfm",
            SfxKind::Jump => "jmp",
            SfxKind::Boost => "bst",
            SfxKind::Coin => "cin",
            SfxKind::Card => "crd",
            SfxKind::Chip => "chp",
            SfxKind::Slash => "sls",
            SfxKind::Deflect => "dfl",
            SfxKind::Slowmo => "slw",
            SfxKind::Laser => "lsr",
            SfxKind::Hit => "hit",
            SfxKind::Crash => "crs",
            SfxKind::Win => "win",
            SfxKind::DownloadDone => "dld",
        };
        let path = std::env::temp_dir().join(format!("srv-sfx-v3-{}.wav", tag));
        if !path.is_file() {
            let wav = synth_wav(kind);
            let tmp = std::env::temp_dir().join(format!("srv-sfx-v3-{}.{}.tmp", tag, std::process::id()));
            if fs::write(&tmp, &wav).is_ok() {
                let _ = fs::rename(&tmp, &path);
            } else {
                return None;
            }
        }
        self.cache.insert(kind, path.clone());
        Some(path)
    }
}

fn detect_player() -> Option<(&'static str, &'static [&'static str])> {
    #[cfg(windows)]
    {
        return Some(("winmm", &[]));
    }
    #[cfg(target_os = "macos")]
    let candidates: &[(&str, &[&str])] = &[("afplay", &[])];
    #[cfg(all(not(target_os = "macos"), not(windows)))]
    let candidates: &[(&str, &[&str])] = &[
        ("pw-play", &[]),
        ("paplay", &[]),
        ("aplay", &["-q"]),
    ];

    #[cfg(not(windows))]
    {
        let path_var = std::env::var_os("PATH")?;
        for &(cmd, args) in candidates {
            for dir in std::env::split_paths(&path_var) {
                let full = dir.join(cmd);
                if full.is_file() {
                    return Some((cmd, args));
                }
            }
        }
        None
    }
}

// (start_s, dur_s, f0, f1, wave: 0=sin, 1=soft_sq, 2=noise_mix, 3=noise, vol)
fn synth_wav(kind: SfxKind) -> Vec<u8> {
    let specs: &[(f32, f32, f32, f32, u8, f32)] = match kind {
        SfxKind::Select => &[(0.0, 0.042, 540.0, 680.0, 0, 0.24)],
        SfxKind::Confirm => &[
            (0.0, 0.055, 587.3, 587.3, 0, 0.28),
            (0.045, 0.11, 880.0, 880.0, 0, 0.30),
        ],
        SfxKind::Jump => &[(0.0, 0.085, 280.0, 620.0, 1, 0.24)],
        SfxKind::Boost => &[
            (0.0, 0.07, 440.0, 720.0, 0, 0.30),
            (0.05, 0.14, 720.0, 1140.0, 0, 0.34),
        ],
        SfxKind::Coin => &[
            (0.0, 0.06, 988.0, 988.0, 0, 0.28),
            (0.05, 0.13, 1318.5, 1318.5, 0, 0.32),
        ],
        SfxKind::Card => &[(0.0, 0.045, 920.0, 420.0, 2, 0.22)],
        SfxKind::Chip => &[
            (0.0, 0.035, 1850.0, 1650.0, 0, 0.22),
            (0.025, 0.045, 2240.0, 2100.0, 0, 0.18),
        ],
        SfxKind::Slash => &[(0.0, 0.09, 1080.0, 250.0, 2, 0.34)],
        SfxKind::Deflect => &[
            (0.0, 0.055, 1180.0, 1780.0, 0, 0.36),
            (0.04, 0.11, 1560.0, 2120.0, 0, 0.28),
        ],
        SfxKind::Slowmo => &[(0.0, 0.20, 400.0, 135.0, 0, 0.34)],
        SfxKind::Laser => &[(0.0, 0.065, 880.0, 310.0, 1, 0.20)],
        SfxKind::Hit => &[(0.0, 0.11, 210.0, 82.0, 2, 0.34)],
        SfxKind::Crash => &[(0.0, 0.20, 175.0, 55.0, 3, 0.38)],
        SfxKind::Win => &[
            (0.0, 0.10, 523.25, 523.25, 0, 0.32),
            (0.08, 0.11, 659.25, 659.25, 0, 0.34),
            (0.16, 0.24, 783.99, 783.99, 0, 0.36),
        ],
        SfxKind::DownloadDone => &[
            (0.0, 0.11, 523.25, 523.25, 0, 0.34),
            (0.09, 0.11, 659.25, 659.25, 0, 0.36),
            (0.18, 0.12, 783.99, 783.99, 0, 0.38),
            (0.28, 0.34, 1046.5, 1046.5, 0, 0.40),
        ],
    };

    let sr = 22050usize;
    let total_s = specs
        .iter()
        .map(|s| s.0 + s.1)
        .fold(0.05f32, f32::max)
        + 0.015;
    let n = (total_s * sr as f32) as usize;
    let mut mix = vec![0.0f32; n];
    let mut rng: u32 = 0x9e3779b9;
    let mut phase = 0.0f32;

    for &(start, dur, f0, f1, wave, vol) in specs {
        let i0 = (start * sr as f32) as usize;
        let ln = ((dur * sr as f32) as usize).max(1);
        for i in 0..ln {
            let idx = i0 + i;
            if idx >= n {
                break;
            }
            let p = i as f32 / ln as f32;
            let freq = f0 + (f1 - f0) * p;
            phase += std::f32::consts::TAU * freq / sr as f32;
            let attack = (i as f32 / (0.005 * sr as f32).max(1.0)).min(1.0);
            let env = attack * (-3.8 * p).exp();
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            let noise = (rng as f32 / u32::MAX as f32) * 2.0 - 1.0;
            let s = phase.sin();
            let val = match wave {
                1 => if s >= 0.0 { 0.55 } else { -0.55 },
                2 => noise * 0.50 + s * 0.50,
                3 => noise * 0.72 + s * 0.28,
                _ => s + 0.18 * (2.0 * phase).sin(),
            };
            mix[idx] += val * env * vol;
        }
    }

    let pcm_len = (n * 2) as u32;
    let mut out = Vec::with_capacity(44 + pcm_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + pcm_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(sr as u32).to_le_bytes());
    out.extend_from_slice(&((sr * 2) as u32).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&pcm_len.to_le_bytes());
    for s in mix {
        let clamped = s.clamp(-0.95, 0.95);
        let sample = (clamped * 32767.0) as i16;
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}
