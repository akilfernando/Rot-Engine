//! Best-effort local storage. Packages receive copies of verified cache entries.

use super::{atomic_write_with, hex_hash, is_direct_entry, open_regular_file};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
pub enum Artifact {
    Scene,
    Mesh,
    Texture,
    Audio,
}

const HEADER_BYTES: usize = 64;

/// Framed content key fields shared by the editor and asset cooker.
pub fn field(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}

pub struct CookCache<'a>(pub &'a Path);

impl CookCache<'_> {
    fn path(&self, artifact: Artifact, key: [u8; 32], create: bool) -> Option<PathBuf> {
        let cache = self.0.join(".rot-cache");
        let cook = cache.join("cook");
        for path in [&cache, &cook] {
            if create
                && fs::create_dir(path)
                    .is_err_and(|e| e.kind() != std::io::ErrorKind::AlreadyExists)
            {
                return None;
            }
            let metadata = fs::symlink_metadata(path).ok()?;
            if !metadata.is_dir() || !is_direct_entry(&metadata) {
                return None;
            }
        }
        let name = match artifact {
            Artifact::Scene => "scene",
            Artifact::Mesh => "mesh",
            Artifact::Texture => "texture",
            Artifact::Audio => "audio",
        };
        Some(cook.join(format!("v1-{name}-{}.bin", hex_hash(key))))
    }

    pub fn read(&self, artifact: Artifact, key: [u8; 32], max_bytes: usize) -> Option<Vec<u8>> {
        let path = self.path(artifact, key, false)?;
        if !is_direct_entry(&fs::symlink_metadata(&path).ok()?) {
            return None;
        }
        let mut file = open_regular_file(&path).ok()?;
        let length = usize::try_from(file.metadata().ok()?.len()).ok()?;
        let size = length.checked_sub(HEADER_BYTES)?;
        if size > max_bytes {
            return None;
        }
        let mut header = [0; HEADER_BYTES];
        file.read_exact(&mut header).ok()?;
        if header[..32] != key {
            return None;
        }
        let mut bytes = Vec::with_capacity(size);
        file.take((size + 1) as u64).read_to_end(&mut bytes).ok()?;
        if bytes.len() != size || header[32..] != checksum(key, &bytes) {
            return None;
        }
        Some(bytes)
    }

    pub fn write(&self, artifact: Artifact, key: [u8; 32], bytes: &[u8]) {
        let Some(path) = self.path(artifact, key, true) else {
            return;
        };
        if fs::symlink_metadata(&path).is_ok_and(|metadata| !is_direct_entry(&metadata)) {
            return;
        }
        // A competing writer may publish the same immutable generation.
        // Ignore an unavailable cache and continue with the freshly cooked bytes.
        let _ = atomic_write_with(path.parent().unwrap(), &path, |file| {
            file.write_all(&key)?;
            file.write_all(&checksum(key, bytes))?;
            file.write_all(bytes)?;
            Ok(())
        });
    }
}

fn checksum(key: [u8; 32], bytes: &[u8]) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(key);
    digest.update(bytes);
    digest.finalize().into()
}
