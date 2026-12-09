//! Create Prefab Variant: a new prefab file beside its base whose root is a
//! link to the base (`rot-scene`'s `component_prefab_variant.rs`). It writes
//! a new file, so it is not an Undo step, as other created files are not.
//! The Assets context menu, its name dialog and the MCP `scene_prefab`
//! action `variant` all end in `create_prefab_variant`.
use super::prefab_marks::display_name;
use super::prefabs::unique_id;
use super::{project_directory, ComponentWorkspace};
use crate::strings::Text;
use rot_scene::component_scene::{PrefabFileEdit, PrefabSource};
use rot_scene::SceneError;
use std::sync::Arc;

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "prefab_variants_tests.rs"]
mod tests;

fn invalid(message: impl Into<String>) -> SceneError {
    SceneError::Invalid(message.into())
}

/// The file a variant named `name` gets: `<name>.prefab` in the folder of
/// `base_source`. The typed name may end in `.prefab`.
pub(super) fn variant_source(base_source: &str, name: &str) -> Result<String, String> {
    let name = name.trim();
    let stem = name.strip_suffix(".prefab").unwrap_or(name).trim();
    if stem.is_empty()
        || stem.starts_with('.')
        || stem.contains(['/', '\\'])
        || stem.chars().any(char::is_control)
        || stem.len() > 120
    {
        return Err("Use a name up to 120 bytes without slashes or a leading dot.".into());
    }
    let folder = base_source
        .rsplit_once(['/', '\\'])
        .map_or("Assets", |(folder, _)| folder);
    Ok(format!("{folder}/{stem}.prefab"))
}

/// The name Create Prefab Variant suggests for a variant of `base_source`.
pub(super) fn default_variant_name(base_source: &str) -> String {
    Text::PrefabVariantName
        .plain()
        .replace("{name}", display_name(base_source))
}

/// The name Prefab Mode and the Inspector show for the base of the open
/// variant, or `None` when the open prefab is not a variant.
pub(super) fn variant_base_name(workspace: &ComponentWorkspace) -> Option<String> {
    workspace.prefab_stage.as_ref()?;
    let root = workspace.session.prefab_root()?;
    let link = workspace.session.scene().prefabs.get(root)?;
    Some(
        workspace
            .prefab_files
            .get(&link.asset)
            .map_or(link.asset.as_str(), |file| display_name(&file.source))
            .to_owned(),
    )
}

impl ComponentWorkspace {
    /// Write a new variant of the prefab `base` beside it, named `name` or
    /// "<base> Variant". Returns the new asset ID and file.
    pub(super) fn create_prefab_variant(
        &mut self,
        base: &str,
        name: Option<&str>,
    ) -> Result<(String, String), SceneError> {
        if self.runtime.in_play_mode() {
            return Err(invalid("Stop Play to edit prefabs."));
        }
        let file = self
            .prefab_files
            .get(base)
            .cloned()
            .ok_or_else(|| invalid(Text::PrefabUnavailable.plain()))?;
        let name = name.map_or_else(|| default_variant_name(&file.source), str::to_owned);
        let source = variant_source(&file.source, &name).map_err(invalid)?;
        let resolved = self.prefab_library().resolve(base)?;
        let asset = unique_id("prefab");
        let root = unique_id("variant");
        let variant = PrefabSource::variant(base, &resolved, &root, display_name(&source))?;
        let bytes: Arc<[u8]> = variant.bytes()?.into();
        rot_assets::publish_project_prefab(
            project_directory(&self.path),
            &source,
            &asset,
            None,
            Some(&bytes),
        )
        .map_err(|error| invalid(error.to_string()))?;
        self.accept_prefab_edit(PrefabFileEdit {
            asset: asset.clone(),
            path_hint: source.clone(),
            before: None,
            after: Some(bytes),
        });
        self.warn_prefabs(&resolved.warnings);
        Ok((asset, source))
    }

    /// Create the variant the Assets name dialog asked for.
    pub(super) fn create_requested_prefab_variant(&mut self) {
        if let Some((base, name)) = self.asset_browser.create_variant.take() {
            let result = self.create_prefab_variant(&base, Some(&name));
            if let Ok((asset, _)) = &result {
                self.asset_browser.selected = Some(asset.clone());
            }
            self.report_prefab_result(Text::PrefabVariantCreate, result);
        }
    }
}
