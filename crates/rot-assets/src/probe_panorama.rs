//! Content-addressed source files for scene-baked Reflection Probes and
//! baked lighting.
use super::{confined_path, digest, error, read_bounded, AssetError, AssetStore};
use std::{fs, io, io::Write};

const MAX_PROBE_PANORAMA_BYTES: usize = 2 * 1024 * 1024;
/// A 4096 by 4096 texel lighting bake at four bytes a texel, and a header.
const MAX_BAKED_LIGHTING_BYTES: usize = 64 * 1024 * 1024 + 4096;

pub struct ProbePanoramaSource {
    pub source: String,
    pub digest: String,
}

/// Where one kind of generated HDR lives.
struct Generated {
    folder: &'static str,
    max_bytes: usize,
    prefix: &'static str,
    what: &'static str,
}

const REFLECTION: Generated = Generated {
    folder: "Assets/ReflectionProbes",
    max_bytes: MAX_PROBE_PANORAMA_BYTES,
    prefix: ".rot-reflection-",
    what: "reflection",
};

const BAKED_LIGHTING: Generated = Generated {
    folder: "Assets/BakedLighting",
    max_bytes: MAX_BAKED_LIGHTING_BYTES,
    prefix: ".rot-baked-lighting-",
    what: "lighting",
};

impl AssetStore {
    /// Publish immutable source bytes under the current catalog lock. The
    /// project watcher still runs the ordinary HDR importer and owns the ID.
    pub fn publish_probe_panorama(
        &self,
        bytes: &[u8],
        active: impl Fn() -> bool,
    ) -> Result<ProbePanoramaSource, AssetError> {
        if bytes.len() > MAX_PROBE_PANORAMA_BYTES || !bytes.starts_with(b"#?RADIANCE") {
            return Err(error("The baked panorama is not a bounded Radiance HDR."));
        }
        self.publish_generated_hdr(bytes, active, &REFLECTION)
    }

    /// Publish a lighting bake's per-vertex HDR as
    /// `Assets/BakedLighting/<sha>.hdr`, the way probe panoramas publish.
    pub fn publish_baked_lighting(
        &self,
        bytes: &[u8],
        active: impl Fn() -> bool,
    ) -> Result<ProbePanoramaSource, AssetError> {
        if bytes.len() > MAX_BAKED_LIGHTING_BYTES || !bytes.starts_with(b"#?RADIANCE") {
            return Err(error("The baked lighting is not a bounded Radiance HDR."));
        }
        self.publish_generated_hdr(bytes, active, &BAKED_LIGHTING)
    }

    fn publish_generated_hdr(
        &self,
        bytes: &[u8],
        active: impl Fn() -> bool,
        kind: &Generated,
    ) -> Result<ProbePanoramaSource, AssetError> {
        let digest = digest(bytes);
        let source = format!("{}/{digest}.hdr", kind.folder);
        let cancelled = || error(format!("The {} bake was cancelled.", kind.what));
        self.with_current_catalog(|| {
            if !active() {
                return Err(cancelled());
            }
            for folder in ["Assets", kind.folder] {
                let path = confined_path(&self.root, folder, true)?;
                match fs::create_dir(&path) {
                    Ok(()) => {}
                    Err(failure) if failure.kind() == io::ErrorKind::AlreadyExists => {
                        if !confined_path(&self.root, folder, false)?.is_dir() {
                            return Err(error(format!(
                                "Choose a real project folder at {folder}."
                            )));
                        }
                    }
                    Err(failure) => return Err(failure.into()),
                }
            }
            let path = confined_path(&self.root, &source, true)?;
            let same_existing = || {
                if read_bounded(&path, kind.max_bytes)? != bytes {
                    return Err(error(
                        "The hashed HDR filename already holds different bytes.",
                    ));
                }
                Ok(())
            };
            match fs::symlink_metadata(&path) {
                Ok(_) => same_existing()?,
                Err(failure) if failure.kind() == io::ErrorKind::NotFound => {
                    let mut staged = tempfile::Builder::new()
                        .prefix(kind.prefix)
                        .tempfile_in(path.parent().expect("generated Assets directory"))?;
                    staged.write_all(bytes)?;
                    staged.as_file().sync_all()?;
                    if !active() {
                        return Err(cancelled());
                    }
                    let path = confined_path(&self.root, &source, true)?;
                    if let Err(failure) = staged.persist_noclobber(&path) {
                        if failure.error.kind() == io::ErrorKind::AlreadyExists {
                            same_existing()?;
                        } else {
                            return Err(failure.error.into());
                        }
                    }
                }
                Err(failure) => return Err(failure.into()),
            }
            Ok(())
        })?;
        Ok(ProbePanoramaSource { source, digest })
    }
}

#[cfg(test)]
mod tests {
    use crate::{AssetStore, TextureFormat};
    use std::{collections::BTreeSet, fs, path::PathBuf};

    #[test]
    fn baked_lighting_publishes_one_hashed_hdr_that_imports_at_its_size() {
        let root = tempfile::tempdir().unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 3\n".to_vec();
        bytes.extend([128, 64, 32, 129, 255, 10, 0, 128, 0, 0, 0, 0]);
        let published = store.publish_baked_lighting(&bytes, || true).unwrap();
        assert_eq!(
            published.source,
            format!("Assets/BakedLighting/{}.hdr", published.digest)
        );
        assert_eq!(
            fs::read(root.path().join(&published.source)).unwrap(),
            bytes
        );
        let again = store.publish_baked_lighting(&bytes, || true).unwrap();
        assert_eq!(again.source, published.source);
        assert!(store
            .publish_baked_lighting(&bytes[..bytes.len() - 4], || false)
            .is_err());
        assert!(store
            .publish_baked_lighting(b"P6 not hdr", || true)
            .is_err());
        assert_eq!(
            fs::read_dir(root.path().join("Assets/BakedLighting"))
                .unwrap()
                .count(),
            1,
            "a cancelled bake writes nothing"
        );

        let changed = BTreeSet::from([PathBuf::from(&published.source)]);
        assert!(store.reconcile_project_files(&changed, || true).is_empty());
        let id = store
            .infos()
            .find(|info| info.source == published.source)
            .unwrap()
            .id
            .clone();
        let texture = store.texture_snapshots()[&id].clone();
        assert_eq!(texture.format, TextureFormat::Rgba16Float);
        assert_eq!((texture.mips[0].width, texture.mips[0].height), (3, 1));
        let bytes = &texture.mips[0].bytes;
        assert_eq!(half::f16::from_le_bytes([bytes[0], bytes[1]]).to_f32(), 1.0);
    }
}
