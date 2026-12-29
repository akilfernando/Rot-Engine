//! Apply one override to a chosen prefab. An object of an instance may come
//! through several prefabs: the one placed in the scene, each prefab inside
//! it on the way down, and the base of each Prefab Variant. A value belongs
//! to the outermost of these that overrides it, or else to the innermost
//! that has the object. Applying to an inner one therefore clears the same
//! value in the prefabs between, or they would hide it, and writes every
//! file it changed in one Undo step.
use super::prefab_chain::{held, source_component, Chains, Held};
use super::{
    apply_changes, ComponentSession, PrefabFileEdit, PrefabLibrary, PrefabProperty, PrefabSource,
};
use crate::component_scene::{
    names_scene_ids, Component, ComponentScene, ObjectNode, PrefabPart, MAX_PREFAB_NESTING,
};
use crate::timeline_property::component_type;
use crate::SceneError;
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

#[cfg(test)]
#[path = "component_prefab_apply_tests.rs"]
mod tests;

/// One prefab that could own the value of an instance's override.
#[derive(Clone, Debug, PartialEq)]
pub struct PrefabApplyLevel {
    pub asset: String,
    /// The outer prefabs whose own value for it is cleared, inner first.
    pub clears: Vec<String>,
    /// The object and the property in that prefab's file.
    pub(super) object: String,
    pub(super) property: PrefabProperty,
}

fn invalid(message: impl Into<String>) -> SceneError {
    SceneError::Invalid(message.into())
}

/// Whether `a` is `b` or a field inside it.
fn within(a: &str, b: &str) -> bool {
    a.strip_prefix(b)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// The overrides `part` records that would hide `property`, an ID of the
/// same file, once an inner prefab has it. `None` when one of them holds
/// more than that value, so it cannot go.
fn hiding(part: &PrefabPart, property: &PrefabProperty) -> Option<Vec<PrefabProperty>> {
    let mut found = Vec::new();
    for own in part.overrides() {
        let hides = match (property, &own) {
            (PrefabProperty::Field(id, path), PrefabProperty::Field(own_id, own_path))
                if id == own_id =>
            {
                if within(path, own_path) && path != own_path {
                    return None;
                }
                within(own_path, path)
            }
            // A removed component takes every change to it along.
            (
                PrefabProperty::Removed(id),
                PrefabProperty::Tint(own)
                | PrefabProperty::Static(own)
                | PrefabProperty::Material(own)
                | PrefabProperty::Script(own, _)
                | PrefabProperty::Field(own, _),
            ) => id == own,
            (PrefabProperty::Added(_), _) => false,
            _ => property == &own,
        };
        if hides {
            found.push(own);
        }
    }
    Some(found)
}

/// `property` as the prefab that `held` links names it, or `None` when the
/// value cannot come from there.
fn inward(held: &Held<'_>, property: &PrefabProperty) -> Option<PrefabProperty> {
    let component = |id: &String| source_component(held.part, id).map(str::to_owned);
    Some(match property {
        // An instance keeps its own place, so its root's Transform never
        // comes from the prefab.
        PrefabProperty::Transform(_) if held.source == held.link.source_root => return None,
        PrefabProperty::Transform(_)
        | PrefabProperty::Tags
        | PrefabProperty::Layer
        | PrefabProperty::Added(_) => property.clone(),
        PrefabProperty::Tint(id) => PrefabProperty::Tint(component(id)?),
        PrefabProperty::Static(id) => PrefabProperty::Static(component(id)?),
        PrefabProperty::Material(id) => PrefabProperty::Material(component(id)?),
        PrefabProperty::Script(id, name) => PrefabProperty::Script(component(id)?, name.clone()),
        PrefabProperty::Field(id, path) => PrefabProperty::Field(component(id)?, path.clone()),
        PrefabProperty::Removed(id) => PrefabProperty::Removed(component(id)?),
        // `component_prefab_children_apply.rs` follows these.
        PrefabProperty::AddedObject(_) | PrefabProperty::RemovedObject(_) => return None,
    })
}

impl ComponentSession {
    /// The prefabs that could own the override `property` of `object`, inner
    /// first. Empty when it cannot be applied anywhere, as an object
    /// reference cannot.
    pub fn prefab_apply_levels(
        &self,
        library: &PrefabLibrary,
        object: &str,
        property: &PrefabProperty,
    ) -> Vec<PrefabApplyLevel> {
        self.prefab_apply_levels_in(&Chains::new(library), object, property)
    }

    /// [`Self::prefab_apply_levels`] for each of `overrides`, reading every
    /// prefab once.
    pub fn prefab_apply_levels_of<'a>(
        &self,
        library: &PrefabLibrary,
        overrides: impl IntoIterator<Item = (&'a str, &'a PrefabProperty)>,
    ) -> Vec<Vec<PrefabApplyLevel>> {
        let chains = Chains::new(library);
        overrides
            .into_iter()
            .map(|(object, property)| self.prefab_apply_levels_in(&chains, object, property))
            .collect()
    }

    fn prefab_apply_levels_in(
        &self,
        chains: &Chains<'_>,
        object: &str,
        property: &PrefabProperty,
    ) -> Vec<PrefabApplyLevel> {
        if let PrefabProperty::AddedObject(_) | PrefabProperty::RemovedObject(_) = property {
            return self.prefab_child_levels(chains, object, property);
        }
        let mut levels: Vec<PrefabApplyLevel> = Vec::new();
        let Some((link, live)) = self
            .scene
            .prefabs
            .values()
            .find(|link| link.parts.values().any(|part| part.object == object))
            .zip(self.scene.objects.iter().find(|item| item.id == object))
        else {
            return levels;
        };
        if names_scene_ids(&self.scene, live, property) {
            return levels;
        }
        let Ok((mut source, mut own)) = link.clone().take_override(object, property) else {
            return levels;
        };
        let mut asset = link.asset.clone();
        let mut clears = Vec::new();
        while levels.len() <= MAX_PREFAB_NESTING {
            let Some(file) = chains.file(&asset) else {
                break;
            };
            // What the prefab cannot take is not offered.
            let mut trial = file.scene().clone();
            let copied = PrefabSource::copy_property(
                &mut trial,
                &source,
                own.clone(),
                live,
                property,
                &self.scene.materials,
            );
            if copied.is_err() {
                break;
            }
            levels.push(PrefabApplyLevel {
                asset: asset.clone(),
                clears: clears.iter().rev().cloned().collect(),
                object: source.clone(),
                property: own.clone(),
            });
            let Some(held) = held(&file, &source) else {
                break;
            };
            let (Some(next), Some(hidden)) = (inward(&held, &own), hiding(held.part, &own)) else {
                break;
            };
            if !hidden.is_empty() {
                clears.push(asset);
            }
            asset = held.link.asset.clone();
            source = held.source.to_owned();
            own = next;
        }
        levels.reverse();
        levels
    }

    /// How many other prefabs, and other instances in this scene, follow a
    /// change of the prefab `asset` made from the instance of `object`.
    pub fn prefab_apply_reach(
        &self,
        library: &PrefabLibrary,
        object: &str,
        asset: &str,
    ) -> (usize, usize) {
        let users = library.users(asset);
        let copies = self
            .scene
            .prefabs
            .values()
            .filter(|link| link.asset == asset || users.contains(&link.asset))
            .filter(|link| link.parts.values().all(|part| part.object != object))
            .count();
        (users.len(), copies)
    }

    /// Write the override `property` of `object` into the prefab `level`,
    /// one of [`Self::prefab_apply_levels`], and refresh every copy. The
    /// instance shows the value it did, without an override. `publish`
    /// compares each file's old bytes and replaces it atomically; when one
    /// fails, every file and the scene stay as they were.
    pub fn apply_prefab_override_at(
        &mut self,
        expected: u64,
        (object, property): (&str, &PrefabProperty),
        level: &str,
        library: &PrefabLibrary,
        publish: impl FnMut(&PrefabFileEdit) -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        if let PrefabProperty::AddedObject(_) | PrefabProperty::RemovedObject(_) = property {
            return self.apply_prefab_child(expected, (object, property), level, library, publish);
        }
        self.check_revision(expected)?;
        let (root, link) = self
            .scene
            .prefabs
            .iter()
            .find(|(_, link)| link.parts.values().any(|part| part.object == object))
            .ok_or_else(|| invalid("Choose a prefab instance property."))?;
        let before = library.resolve(&link.asset)?;
        if link.source_hash != before.hash {
            return Err(SceneError::Conflict);
        }
        let mut instance = link.clone();
        let (part, _) = instance.take_override(object, property)?;
        let live = &self.scene.objects[self.object_index(object)?];
        let levels = self.prefab_apply_levels(library, object, property);
        let at = levels
            .iter()
            .position(|item| item.asset == level)
            .ok_or_else(|| invalid(format!("{} can't take this value.", library.name(level))))?;
        let chosen = &levels[at];

        // Take the value out of the prefabs between first, while the inner
        // ones still have what they override.
        let mut cleared = Vec::new();
        for between in &levels[at + 1..] {
            if !chosen.clears.contains(&between.asset) {
                continue;
            }
            let mut draft = open(library, &between.asset)?;
            let (link_root, hidden) = {
                let (link_root, part) = part_of(draft.scene(), &between.object)?;
                (
                    link_root,
                    hiding(part, &between.property).unwrap_or_default(),
                )
            };
            for own in hidden {
                let inner = draft.scene().prefabs[&link_root].clone();
                let source = library.resolve(&inner.asset)?;
                draft.revert_prefab_override(
                    draft.revision(),
                    &link_root,
                    &between.object,
                    &own,
                    &source.source,
                    &source.hash,
                )?;
            }
            cleared.push((between.asset.as_str(), close(draft)?));
        }

        let mut files = library.clone();
        let mut edits = Vec::new();
        let mut save = |files: &mut PrefabLibrary,
                        asset: &str,
                        source: &PrefabSource|
         -> Result<(), SceneError> {
            let after: Arc<[u8]> = source.bytes()?.into();
            let before = files.bytes(asset).cloned();
            if before.as_ref() == Some(&after) {
                return Ok(());
            }
            let path_hint = files.name(asset).to_owned();
            files.insert(asset, path_hint.clone(), Arc::clone(&after));
            edits.push(PrefabFileEdit {
                asset: asset.to_owned(),
                path_hint,
                before,
                after: Some(after),
            });
            Ok(())
        };
        let edited = write_value(library, chosen, live, property, &self.scene)?;
        save(&mut files, &chosen.asset, &edited)?;
        for (asset, source) in cleared {
            let (source, _) = files.refresh_links(asset, source)?;
            save(&mut files, asset, &source)?;
        }
        let bytes: Vec<(&str, Arc<[u8]>)> = edits
            .iter()
            .filter_map(|edit| Some((edit.asset.as_str(), edit.after.clone()?)))
            .collect();
        library.check_saves(&bytes)?;

        if let PrefabProperty::Added(id) = property {
            // This instance keeps its own component as the prefab's new one.
            let components = |source: &PrefabSource| -> HashSet<String> {
                let objects = &source.scene().objects;
                objects
                    .iter()
                    .filter(|object| object.id == part)
                    .flat_map(|object| &object.components)
                    .map(|component| component.id.clone())
                    .collect()
            };
            let after = files.resolve(&instance.asset)?;
            let old = components(&before.source);
            let new = components(&after.source);
            if let (Some(new), Some(part)) = (
                new.difference(&old).next().cloned(),
                instance.parts.get_mut(&part),
            ) {
                part.components.insert(new, id.clone());
            }
        }
        let names: Vec<&str> = edits.iter().map(|edit| edit.asset.as_str()).collect();
        let root = root.clone();
        let (changes, dropped) =
            self.prefab_refresh_library(&files, &names, Some((&root, instance)))?;
        let mut after = (*self.scene).clone();
        apply_changes(changes.iter().cloned(), &mut after);
        if shown(&self.scene, object) != shown(&after, object) {
            return Err(invalid(format!(
                "{} would not keep its value, so nothing changed.",
                live.name
            )));
        }
        let revision = self.commit_with_files(changes, edits, publish, None, || Ok(()))?;
        self.prefab_drops.extend(dropped);
        Ok(revision)
    }
}

/// The prefab file as Prefab Mode opens it.
pub(super) fn open(library: &PrefabLibrary, asset: &str) -> Result<ComponentSession, SceneError> {
    let bytes = library
        .bytes(asset)
        .ok_or_else(|| invalid(format!("Prefab asset {asset:?} is unavailable.")))?;
    let (source, _) = library.refresh_links(asset, PrefabSource::read_json(bytes)?)?;
    Ok(ComponentSession::prefab_draft(source))
}

/// The prefab file as Prefab Mode saves it.
pub(super) fn close(draft: ComponentSession) -> Result<PrefabSource, SceneError> {
    PrefabSource::from_shared_document(Arc::new(draft.into_scene()))
}

/// The instance inside a prefab that holds `object`, and its part.
fn part_of<'a>(
    scene: &'a ComponentScene,
    object: &str,
) -> Result<(String, &'a PrefabPart), SceneError> {
    scene
        .prefabs
        .iter()
        .find_map(|(root, link)| {
            let part = link.parts.values().find(|part| part.object == object)?;
            Some((root.clone(), part))
        })
        .ok_or_else(|| invalid("The prefab source part is missing."))
}

/// `level`'s prefab with the value of `live`: on its own object, or as an
/// override where the object comes from a prefab inside it.
fn write_value(
    library: &PrefabLibrary,
    level: &PrefabApplyLevel,
    live: &ObjectNode,
    property: &PrefabProperty,
    scene: &ComponentScene,
) -> Result<PrefabSource, SceneError> {
    let mut draft = open(library, &level.asset)?;
    let mut own = level.property.clone();
    if let PrefabProperty::Added(id) = &mut own {
        // The prefab takes the component under an ID it has not used.
        let used: HashSet<&str> = draft
            .scene()
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .map(|component| component.id.as_str())
            .collect();
        *id = std::iter::once(id.clone())
            .chain((2..).map(|n| format!("{id}-{n}")))
            .find(|local| !used.contains(local.as_str()))
            .expect("an unused component ID");
    }
    let mut edited = draft.scene().clone();
    PrefabSource::copy_property(
        &mut edited,
        &level.object,
        own.clone(),
        live,
        property,
        &scene.materials,
    )?;
    if part_of(draft.scene(), &level.object).is_err() {
        return PrefabSource::from_shared_document(Arc::new(edited));
    }
    let object = edited
        .objects
        .into_iter()
        .find(|object| object.id == level.object)
        .expect("the edited object");
    let revision = draft.revision();
    if let PrefabProperty::Material(id) = &own {
        let material = object
            .components
            .iter()
            .find(|component| &component.id == id)
            .and_then(|component| component.kind.render_geometry()?.1.clone())
            .ok_or_else(|| invalid("The prefab material is missing."))?;
        let value = edited.materials[&material].clone();
        // An override the prefab already had is replaced, not kept unused.
        draft.set_unique_material(revision, &material, value, &level.object, id)?;
    } else {
        draft.put_object(revision, object)?;
    }
    close(draft)
}

/// Everything `object` shows, with each material by its content: which IDs
/// and order it has may change when a value moves into a prefab.
pub(super) fn shown(
    scene: &ComponentScene,
    object: &str,
) -> Option<(ObjectNode, BTreeSet<String>)> {
    let mut object = scene.objects.iter().find(|item| item.id == object)?.clone();
    let mut materials = BTreeSet::new();
    for component in &mut object.components {
        if let Component::MeshRenderer { material, .. } = &mut component.kind {
            if let Some(id) = material.take() {
                let content = serde_json::to_string(&scene.materials.get(&id)?).ok()?;
                materials.insert(format!("{} {content}", component.id));
            }
        }
    }
    object
        .components
        .sort_by(|a, b| (component_type(&a.kind), &a.id).cmp(&(component_type(&b.kind), &b.id)));
    Some((object, materials))
}
