use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone)]
pub struct PositionalFile {
    file: Arc<File>,
}

impl PositionalFile {
    pub fn open_for_write(path: &Path, total_size: u64) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create dir {}", parent.display()))?;
        }
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(path)
            .with_context(|| format!("open {}", path.display()))?;
        if file.metadata()?.len() != total_size {
            file.set_len(total_size)
                .with_context(|| format!("preallocate {} bytes", total_size))?;
        }
        Ok(Self {
            file: Arc::new(file),
        })
    }

    pub fn open_for_read(path: &Path) -> Result<(Self, u64)> {
        let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
        let size = file.metadata()?.len();
        Ok((
            Self {
                file: Arc::new(file),
            },
            size,
        ))
    }

    pub fn write_at(&self, offset: u64, data: &[u8]) -> Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileExt;
            self.file.write_all_at(data, offset)?;
            Ok(())
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileExt;
            let mut written = 0usize;
            while written < data.len() {
                let n = self
                    .file
                    .seek_write(&data[written..], offset + written as u64)?;
                if n == 0 {
                    anyhow::bail!("short positional write");
                }
                written += n;
            }
            Ok(())
        }
    }

    pub fn read_at(&self, offset: u64, len: usize) -> Result<Vec<u8>> {
        let mut buf = vec![0u8; len];
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileExt;
            self.file.read_exact_at(&mut buf, offset)?;
            Ok(buf)
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileExt;
            let mut read = 0usize;
            while read < len {
                let n = self.file.seek_read(&mut buf[read..], offset + read as u64)?;
                if n == 0 {
                    anyhow::bail!("unexpected EOF during positional read");
                }
                read += n;
            }
            Ok(buf)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResumeMeta {
    pub total_size: u64,
    pub mod_time: i64,
    pub chunk_size: u64,
    pub done: Vec<bool>,
}

impl ResumeMeta {
    pub fn meta_path(part_path: &Path) -> PathBuf {
        let mut s = part_path.as_os_str().to_os_string();
        s.push(".meta");
        PathBuf::from(s)
    }

    pub fn load_or_new(part_path: &Path, total_size: u64, mod_time: i64, chunk_size: u64) -> Self {
        let num_chunks = if total_size == 0 {
            0
        } else {
            total_size.div_ceil(chunk_size) as usize
        };
        let mp = Self::meta_path(part_path);
        if let Ok(raw) = fs::read_to_string(&mp) {
            if let Ok(meta) = serde_json::from_str::<Self>(&raw) {
                if meta.total_size == total_size
                    && meta.mod_time == mod_time
                    && meta.chunk_size == chunk_size
                    && meta.done.len() == num_chunks
                {
                    return meta;
                }
            }
        }
        Self {
            total_size,
            mod_time,
            chunk_size,
            done: vec![false; num_chunks],
        }
    }

    pub fn save(&self, part_path: &Path) {
        let mp = Self::meta_path(part_path);
        if let Ok(raw) = serde_json::to_string(self) {
            let _ = fs::write(mp, raw);
        }
    }

    pub fn cleanup(part_path: &Path) {
        let _ = fs::remove_file(Self::meta_path(part_path));
    }

    pub fn completed_bytes(&self) -> u64 {
        let mut sum = 0u64;
        for (i, &is_done) in self.done.iter().enumerate() {
            if is_done {
                let start = (i as u64) * self.chunk_size;
                let end = (start + self.chunk_size).min(self.total_size);
                sum += end.saturating_sub(start);
            }
        }
        sum
    }
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positional_write_out_of_order_resume_and_sha256() {
        let dir = std::env::temp_dir().join(format!("srv-io-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let part = dir.join("blob.bin.srvpart");
        let payload: Vec<u8> = (0..(128 * 1024)).map(|i| (i % 251) as u8).collect();
        let pf = PositionalFile::open_for_write(&part, payload.len() as u64).unwrap();

        let mut meta = ResumeMeta::load_or_new(&part, payload.len() as u64, 12345, 32 * 1024);
        assert_eq!(meta.done.len(), 4);

        // Write chunks out of order: 3, 1, 0, 2.
        for idx in [3usize, 1, 0, 2] {
            let start = idx * 32 * 1024;
            let end = (start + 32 * 1024).min(payload.len());
            pf.write_at(start as u64, &payload[start..end]).unwrap();
            meta.done[idx] = true;
            meta.save(&part);
        }

        let reloaded = ResumeMeta::load_or_new(&part, payload.len() as u64, 12345, 32 * 1024);
        assert_eq!(reloaded.completed_bytes(), payload.len() as u64);

        let expected = hex::encode(Sha256::digest(&payload));
        assert_eq!(sha256_file(&part).unwrap(), expected);

        ResumeMeta::cleanup(&part);
        let _ = fs::remove_dir_all(&dir);
    }
}
