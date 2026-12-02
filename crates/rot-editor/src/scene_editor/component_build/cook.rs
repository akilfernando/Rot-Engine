use super::PublishError;
use rot_app::creation::CreationManifest;
use rot_assets::cook_cache::{field, Artifact, CookCache};
use rot_scene::cooked_scene::{self, Identity};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub(super) const COOKED_SCENE_NAME: &str = "scene.rotscene";

#[derive(Default)]
pub(super) struct SceneDependencies(BTreeMap<(&'static str, String), (String, [u8; 32])>);

impl SceneDependencies {
    pub(super) fn source(
        &mut self,
        kind: &'static str,
        id: &str,
        interpretation: &str,
        bytes: &[u8],
    ) {
        self.pin(kind, id, interpretation, Sha256::digest(bytes).into());
    }

    pub(super) fn pin(
        &mut self,
        kind: &'static str,
        id: &str,
        interpretation: &str,
        digest: [u8; 32],
    ) {
        self.0
            .insert((kind, id.to_owned()), (interpretation.to_owned(), digest));
    }

    pub(super) fn identity(
        self,
        source: [u8; 32],
        manifest: &CreationManifest,
    ) -> Result<Identity, String> {
        let mut dependencies = Sha256::new();
        dependencies.update(b"rot-scene-dependencies-v1");
        for ((kind, id), (interpretation, digest)) in self.0 {
            field(&mut dependencies, kind.as_bytes());
            field(&mut dependencies, id.as_bytes());
            field(&mut dependencies, interpretation.as_bytes());
            dependencies.update(digest);
        }
        let mut settings = Sha256::new();
        settings.update(b"rot-scene-build-settings-v2");
        let setting_bytes = serde_json::to_vec(&(
            manifest.version,
            manifest.tick_nanos,
            &manifest.player,
            &manifest.input,
            &manifest.audio,
            &manifest.physics,
        ))
        .map_err(|error| error.to_string())?;
        settings.update(setting_bytes);
        Ok(Identity {
            source,
            settings: settings.finalize().into(),
            dependencies: dependencies.finalize().into(),
        })
    }
}

pub(super) fn scene(
    cache: &CookCache<'_>,
    identity: Identity,
    encode: impl FnOnce() -> Result<Vec<u8>, PublishError>,
) -> Result<Vec<u8>, PublishError> {
    let key = identity.key();
    if let Some(bytes) = cache.read(Artifact::Scene, key, cooked_scene::MAX_BYTES) {
        if cooked_scene::verify(&bytes, Some(identity)).is_ok() {
            return Ok(bytes);
        }
    }
    let bytes = encode()?;
    cache.write(Artifact::Scene, key, &bytes);
    Ok(bytes)
}
