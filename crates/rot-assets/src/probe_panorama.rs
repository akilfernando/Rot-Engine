//! Content-addressed source files for scene-baked Reflection Probes.
use super::{confined_path, digest, error, read_bounded, AssetError, AssetStore};
use std::{fs, io, io::Write};

const MAX_PROBE_PANORAMA_BYTES: usize = 2 * 1024 * 1024;

pub struct ProbePanoramaSource {
    pub source: String,
    pub digest: String,
}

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
        let digest = digest(bytes);
        let source = format!("Assets/ReflectionProbes/{digest}.hdr");
        self.with_current_catalog(|| {
            if !active() {
                return Err(error("The reflection bake was cancelled."));
            }
            for folder in ["Assets", "Assets/ReflectionProbes"] {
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
                if read_bounded(&path, MAX_PROBE_PANORAMA_BYTES)? != bytes {
                    return Err(error(
                        "The hashed panorama filename already holds different bytes.",
                    ));
                }
                Ok(())
            };
            match fs::symlink_metadata(&path) {
                Ok(_) => same_existing()?,
                Err(failure) if failure.kind() == io::ErrorKind::NotFound => {
                    let mut staged = tempfile::Builder::new()
                        .prefix(".rot-reflection-")
                        .tempfile_in(path.parent().expect("generated Assets directory"))?;
                    staged.write_all(bytes)?;
                    staged.as_file().sync_all()?;
                    if !active() {
                        return Err(error("The reflection bake was cancelled."));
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
