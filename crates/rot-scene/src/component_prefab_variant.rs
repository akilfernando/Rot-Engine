//! Prefab Variants. A variant is a prefab whose root is a link to another
//! prefab, its base: the file holds the base's objects as they were last
//! resolved plus the link's overrides, and nothing else. It needs no field
//! of its own, so the cycle, depth and missing-base rules of inner prefabs
//! (`component_prefab_nesting.rs`) apply to it unchanged.
use super::{ComponentScene, ComponentSession, PrefabSource, ResolvedPrefab};
use crate::{SceneError, Transform};
use std::collections::BTreeMap;
use std::sync::Arc;

#[cfg(test)]
#[path = "component_prefab_variant_tests.rs"]
mod tests;

impl PrefabSource {
    /// The base prefab's asset ID when this prefab is a Prefab Variant.
    pub fn variant_base(&self) -> Option<&str> {
        self.scene()
            .prefabs
            .get(self.root())
            .map(|link| link.asset.as_str())
    }

    /// A new variant of `base` (asset `base_asset`, already resolved) with
    /// root object ID `root` named `name`. It changes nothing yet.
    pub fn variant(
        base_asset: &str,
        base: &ResolvedPrefab,
        root: &str,
        name: &str,
    ) -> Result<Self, SceneError> {
        let mut draft = ComponentSession::new(empty_prefab(root))?;
        draft.place_prefab(
            0,
            base_asset.to_owned(),
            base.hash.clone(),
            &base.source,
            root,
            Transform::default(),
            None,
        )?;
        let mut scene = draft.into_scene();
        if let Some(object) = scene.objects.iter_mut().find(|object| object.id == root) {
            name.trim().clone_into(&mut object.name);
        }
        Self::from_shared_document(Arc::new(scene))
    }
}

impl ComponentSession {
    /// Name the base in this Prefab Mode draft's refusals when the draft is
    /// a Prefab Variant. `name` is how the editor shows the base.
    pub fn set_variant_base_name(&mut self, name: impl Into<String>) {
        self.variant_base = Some(name.into());
    }

    /// The refusal for adding or removing an object, when this session is
    /// a Prefab Mode draft of a variant.
    pub(super) fn variant_refusal(&self) -> Option<SceneError> {
        let base = self.variant_base_name()?;
        Some(SceneError::Invalid(format!(
            "A Prefab Variant cannot add or remove child objects. Open {base} for that."
        )))
    }

    /// The refusal for another change a variant cannot hold, such as a
    /// renamed child or reordered components.
    pub(super) fn variant_value_refusal(&self) -> Option<SceneError> {
        let base = self.variant_base_name()?;
        Some(SceneError::Invalid(format!(
            "A Prefab Variant cannot change this. Open {base} to change it."
        )))
    }

    fn variant_base_name(&self) -> Option<&str> {
        let root = self.prefab_root()?;
        let link = self.scene().prefabs.get(root)?;
        Some(self.variant_base.as_deref().unwrap_or(&link.asset))
    }
}

fn empty_prefab(id: &str) -> ComponentScene {
    ComponentScene {
        id: id.to_owned(),
        objects: Vec::new(),
        prefabs: BTreeMap::new(),
        runtime_prefabs: BTreeMap::new(),
        materials: BTreeMap::new(),
        display: Default::default(),
        background: None,
        sky: None,
        sky_image: None,
        fog: None,
        post_process: None,
        screen_color: None,
        ambient: None,
        sources: BTreeMap::new(),
        script_files: BTreeMap::new(),
        script_modules: BTreeMap::new(),
        animation_clips: BTreeMap::new(),
        timeline_sequences: BTreeMap::new(),
        physics_materials: BTreeMap::new(),
        actions: BTreeMap::new(),
        hud: Default::default(),
        gameplay_camera: None,
        gravity: None,
        shadow_distance: None,
        wind: None,
        baked_lighting: None,
        lightmap_texels_per_metre: None,
    }
}
