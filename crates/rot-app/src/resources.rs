use std::{
    path::{Component, Path, PathBuf},
    sync::Arc,
};

/// Read-only trusted project resources. Paths are relative to an explicit canonical root,
/// never implicitly to the process's working directory. This is not hostile-filesystem isolation.
#[derive(Clone, Debug)]
pub struct ResourceRoot(PathBuf);

impl ResourceRoot {
    pub fn new(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let root = path
            .canonicalize()
            .map_err(|e| format!("resource root {}: {e}", path.display()))?;
        if !root.is_dir() {
            return Err(format!(
                "resource root {} is not a directory",
                root.display()
            ));
        }
        Ok(Self(root))
    }

    pub fn beside_executable(relative: impl AsRef<Path>) -> Result<Self, String> {
        validate_relative(relative.as_ref())?;
        let executable = std::env::current_exe()
            .map_err(|e| format!("cannot locate application executable: {e}"))?;
        let parent = executable
            .parent()
            .ok_or("application executable has no parent directory")?;
        Self::new(parent.join(relative))
    }

    pub fn resolve(&self, relative: impl AsRef<Path>) -> Result<PathBuf, String> {
        let relative = relative.as_ref();
        validate_relative(relative)?;
        let path = self.0.join(relative);
        let resolved = path
            .canonicalize()
            .map_err(|e| format!("resource {}: {e}", path.display()))?;
        if !resolved.starts_with(&self.0) {
            return Err(format!(
                "resource {} escapes resource root {}",
                path.display(),
                self.0.display()
            ));
        }
        Ok(resolved)
    }

    pub fn scene(&self, relative: impl AsRef<Path>) -> Result<rot_scene::Scene, String> {
        let path = self.resolve(relative)?;
        if !path
            .metadata()
            .map_err(|e| format!("scene resource {}: {e}", path.display()))?
            .is_file()
        {
            return Err(format!(
                "scene resource {}: expected a regular file",
                path.display()
            ));
        }
        rot_scene::Scene::load(&path).map_err(|e| format!("scene resource {}: {e}", path.display()))
    }

    pub fn mesh(&self, relative: impl AsRef<Path>) -> Result<Arc<rot_assets::Mesh>, String> {
        self.mesh_with_normal_policy(relative, rot_assets::MeshNormalPolicy::Flat)
    }

    pub fn mesh_with_normal_policy(
        &self,
        relative: impl AsRef<Path>,
        policy: rot_assets::MeshNormalPolicy,
    ) -> Result<Arc<rot_assets::Mesh>, String> {
        let relative = relative.as_ref();
        let (bytes, packed) = self.read_mesh_source(relative)?;
        let mesh = if packed {
            rot_assets::decode_packaged_mesh(&bytes, policy)
        } else {
            rot_assets::parse_mesh_source(&relative.to_string_lossy(), &bytes, policy)
        };
        mesh.map(Arc::new)
            .map_err(|e| format!("mesh resource {}: {e}", relative.display()))
    }

    /// Hash the same resource and normal policy used when loading the creation.
    pub fn mesh_pin(
        &self,
        relative: impl AsRef<Path>,
        policy: rot_assets::MeshNormalPolicy,
    ) -> Result<rot_assets::ResourcePin, String> {
        let relative = relative.as_ref();
        let (bytes, packed) = self.read_mesh_source(relative)?;
        if packed {
            rot_assets::packaged_mesh_pin(&bytes, policy)
                .map_err(|e| format!("mesh resource {}: {e}", relative.display()))
        } else {
            Ok(rot_assets::ResourcePin::mesh(&bytes, policy))
        }
    }

    fn read_mesh_source(&self, relative: &Path) -> Result<(Vec<u8>, bool), String> {
        let packed = relative.extension().and_then(|ext| ext.to_str())
            == Some(rot_assets::PACKAGED_MESH_EXTENSION);
        let limit = if packed {
            rot_assets::MAX_PACKAGED_MESH_BYTES
        } else {
            rot_assets::MAX_SOURCE_BYTES
        };
        self.read(relative, limit).map(|bytes| (bytes, packed))
    }

    pub fn sound_pin(&self, relative: &str) -> Result<rot_assets::ResourcePin, String> {
        let mut file = self.open_regular(relative)?;
        rot_assets::ResourcePin::sound_file(&mut file)
            .map_err(|error| format!("sound resource {relative}: {error}"))
    }

    pub(crate) fn sound_stream(
        &self,
        relative: &str,
        cooked: Option<rot_assets::audio_cook::CookedSoundPin>,
    ) -> Result<rot_assets::SoundStream, String> {
        let path = self.resolve(relative)?;
        let canonical_relative = path.strip_prefix(&self.0).expect("confined path");
        rot_assets::SoundStream::packaged_with_pin(&self.0, canonical_relative, relative, cooked)
            .map_err(|error| format!("sound resource {relative}: {error}"))
    }

    pub fn texture(&self, relative: impl AsRef<Path>) -> Result<Arc<rot_assets::Texture>, String> {
        self.texture_with_role(relative, rot_assets::TextureRole::BaseColor)
    }

    pub fn texture_with_role(
        &self,
        relative: impl AsRef<Path>,
        role: rot_assets::TextureRole,
    ) -> Result<Arc<rot_assets::Texture>, String> {
        let path = relative.as_ref();
        let (bytes, declared) = self.read_texture_source(path)?;
        if is_cooked_texture(path, &bytes) {
            return rot_assets::cooked_texture::decode(&bytes, role)
                .map(Arc::new)
                .map_err(|error| format!("texture resource {}: {error}", path.display()));
        }
        // Existing manifests could give a PNG any confined filename.
        let format = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            rot_assets::TextureSourceFormat::Png
        } else {
            declared
        };
        rot_assets::decode_texture_source(format, &bytes, role)
            .map(Arc::new)
            .map_err(|error| format!("texture resource: {error}"))
    }

    /// Recover the same source and role pin used before Build.
    pub fn texture_pin(
        &self,
        relative: impl AsRef<Path>,
        role: rot_assets::TextureRole,
    ) -> Result<rot_assets::ResourcePin, String> {
        let path = relative.as_ref();
        let (bytes, _) = self.read_texture_source(path)?;
        if is_cooked_texture(path, &bytes) {
            rot_assets::cooked_texture::pin(&bytes, role)
                .map_err(|error| format!("texture resource {}: {error}", path.display()))
        } else {
            Ok(rot_assets::ResourcePin::texture(&bytes, role))
        }
    }

    fn read_texture_source(
        &self,
        path: &Path,
    ) -> Result<(Vec<u8>, rot_assets::TextureSourceFormat), String> {
        use rot_assets::{cooked_texture, TextureSourceFormat};
        let declared = TextureSourceFormat::from_path(path).unwrap_or(TextureSourceFormat::Png);
        let limit =
            if path.extension().and_then(|ext| ext.to_str()) == Some(cooked_texture::EXTENSION) {
                cooked_texture::MAX_BYTES
            } else {
                declared.source_limit()
            };
        self.read(path, limit).map(|bytes| (bytes, declared))
    }

    pub(crate) fn open_regular(&self, relative: impl AsRef<Path>) -> Result<std::fs::File, String> {
        let path = self.resolve(relative)?;
        rot_assets::open_regular_file(&path)
            .map_err(|error| format!("resource {}: {error}", path.display()))
    }

    /// Bounded regular-file bytes beneath this read-only resource root.
    pub fn read(&self, relative: impl AsRef<Path>, limit: usize) -> Result<Vec<u8>, String> {
        let path = self.resolve(relative)?;
        rot_assets::read_regular_file(&path, limit)
            .map_err(|error| format!("resource {}: {error}", path.display()))
    }

    pub(crate) fn read_unlinked(&self, relative: &str, limit: usize) -> Result<Vec<u8>, String> {
        rot_assets::read_confined_file(&self.0, relative, limit)
            .map_err(|error| format!("resource {relative}: {error}"))
    }

    pub(crate) fn read_optional(
        &self,
        relative: &str,
        limit: usize,
    ) -> Result<Option<Vec<u8>>, String> {
        validate_relative(Path::new(relative))?;
        match self.0.join(relative).symlink_metadata() {
            Ok(_) => self.read(relative, limit).map(Some),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("resource {relative}: {error}")),
        }
    }
}

fn is_cooked_texture(path: &Path, bytes: &[u8]) -> bool {
    rot_assets::cooked_texture::has_magic(bytes)
        || (path.extension().and_then(|ext| ext.to_str())
            == Some(rot_assets::cooked_texture::EXTENSION)
            && !bytes.starts_with(b"\x89PNG\r\n\x1a\n"))
}

fn validate_relative(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(format!(
            "resource path must be nonempty, relative and contain no '.' or '..': {}",
            path.display()
        ));
    }
    Ok(())
}
