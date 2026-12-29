//! Prefab changes beyond the eight fixed kinds: any field of a base
//! component, by its dotted name in the file (`kind.range`), and components
//! added to or removed from a part. As with the fixed kinds, a changed value
//! lives in the instance's own object; the part records only which fields
//! and which components, so a base edit still reaches every field the
//! instance left alone.
use super::{ComponentScene, ObjectNode, PrefabPart, PrefabProperty};
use crate::component_scene::ComponentInstance;
use crate::timeline_property::component_type;
use crate::SceneError;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;

#[cfg(test)]
#[path = "component_prefab_changes_tests.rs"]
mod tests;

/// Longest field path a part records, in bytes.
const MAX_FIELD_PATH: usize = 256;

fn catalog() -> &'static Value {
    static CATALOG: OnceLock<Value> = OnceLock::new();
    CATALOG.get_or_init(crate::component_catalog::catalog)
}

/// Whether the component catalog lists `name` as a field of `kind`.
fn catalog_field(kind: &str, name: &str) -> bool {
    !matches!(name, "id" | "type")
        && catalog()
            .get(kind)
            .and_then(|fields| fields.get(name))
            .is_some()
}

/// Fields a part records through a fixed kind, or not at all: a Mesh
/// Renderer's tint, Static flag and material, and a Script's source and
/// property values.
fn kept_apart(kind: &str, path: &str) -> bool {
    match kind {
        "mesh_renderer" => matches!(path, "tint" | "static" | "material"),
        "script" => {
            path == "source_kind" || (path.starts_with("binding") && path != "binding.enabled")
        }
        _ => false,
    }
}

fn wire(component: &ComponentInstance) -> Result<Value, SceneError> {
    let mut value = serde_json::to_value(component).map_err(SceneError::Format)?;
    // The file leaves out blend shapes at rest. Here each is a field of its
    // own, so an instance keeps the ones it set when the base's come to rest.
    if component_type(&component.kind) == "mesh_renderer" && value.get("shapes").is_none() {
        value["shapes"] = Value::Object(Default::default());
    }
    Ok(value)
}

/// The value at a dotted path; `None` where the file leaves it out.
pub(super) fn at_path<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(value, |at, part| at.get(part))
}

/// The value of `path` on a component as the file writes it, or `None`
/// where the file leaves it out.
pub fn component_field(component: &ComponentInstance, path: &str) -> Option<Value> {
    serde_json::to_value(component)
        .ok()
        .and_then(|value| at_path(&value, path).cloned())
}

/// Each differing leaf below `path`. Objects of the same `type` are
/// compared field by field; anything else differs as a whole.
fn diff(old: Option<&Value>, new: Option<&Value>, path: String, out: &mut Vec<String>) {
    if old == new {
        return;
    }
    if let (Some(Value::Object(a)), Some(Value::Object(b))) = (old, new) {
        if a.get("type") == b.get("type") && a.keys().chain(b.keys()).all(|key| !key.contains('.'))
        {
            let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            for key in keys {
                diff(a.get(key), b.get(key), format!("{path}.{key}"), out);
            }
            return;
        }
    }
    out.push(path);
}

/// The catalog fields that differ between two components of one kind, as
/// dotted paths, without the ones kept apart.
fn changed_fields(kind: &str, old: &Value, new: &Value) -> Vec<String> {
    let (Some(a), Some(b)) = (old.as_object(), new.as_object()) else {
        return Vec::new();
    };
    let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    let mut out = Vec::new();
    for key in keys {
        if catalog_field(kind, key) {
            diff(a.get(key), b.get(key), key.clone(), &mut out);
        }
    }
    out.retain(|path| !kept_apart(kind, path));
    out
}

/// Copy `path` from `from` into `to`. Refused when `to` has no object to
/// hold it, or an object on the way is of another `type` than in `from`.
fn copy_field(to: &mut Value, from: &Value, path: &str) -> bool {
    let parts: Vec<&str> = path.split('.').collect();
    let (last, parents) = parts.split_last().expect("split yields one part");
    let mut target = to;
    let mut source = Some(from);
    for (depth, part) in std::iter::once(&"").chain(parents).enumerate() {
        if depth > 0 {
            target = match target.get_mut(*part) {
                Some(next) => next,
                None => return false,
            };
            source = source.and_then(|value| value.get(*part));
        }
        let (Some(object), Some(Value::Object(from))) = (target.as_object(), source) else {
            return false;
        };
        if object.get("type") != from.get("type") {
            return false;
        }
    }
    let value = source.and_then(|value| value.get(*last)).cloned();
    let object = target.as_object_mut().expect("checked above");
    match value {
        Some(value) => object.insert((*last).to_owned(), value),
        None => object.remove(*last),
    };
    true
}

/// Whether a part may record this field path.
pub(super) fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_FIELD_PATH
        && path
            .split('.')
            .all(|part| !part.is_empty() && !part.chars().any(char::is_control))
}

/// Record on `part` the component changes from `allowed` (the object as the
/// part already permits it) to `new`: changed fields of base components,
/// and added or removed components. `allowed`'s components become what the
/// part holds of `new`. Anything else is left for the caller to refuse:
/// a base component of another kind or moved among the others, an added
/// one placed above them, or a changed field kept apart.
pub(super) fn record(
    part: &mut PrefabPart,
    allowed: &mut ObjectNode,
    new: &ObjectNode,
) -> Result<bool, SceneError> {
    if allowed.components == new.components {
        return Ok(false);
    }
    let base: HashMap<&str, &str> = part
        .components
        .iter()
        .map(|(source, id)| (id.as_str(), source.as_str()))
        .collect();
    let is_base = |component: &&ComponentInstance| base.contains_key(component.id.as_str());
    let kept: Vec<&str> = new
        .components
        .iter()
        .filter(is_base)
        .map(|component| component.id.as_str())
        .collect();
    let before: Vec<&str> = allowed
        .components
        .iter()
        .filter(is_base)
        .map(|component| component.id.as_str())
        .filter(|id| kept.contains(id))
        .collect();
    let first_added = new.components.iter().position(|c| !is_base(&c));
    let last_base = new.components.iter().rposition(|c| is_base(&c));
    if kept != before
        || first_added
            .zip(last_base)
            .is_some_and(|(added, base)| added < base)
        || new.components.iter().any(|component| {
            base.get(component.id.as_str())
                .is_some_and(|source| part.removed_components.contains(*source))
        })
    {
        return Ok(false);
    }
    let mut changed = false;
    let mut components = Vec::with_capacity(new.components.len());
    let mut removed = Vec::new();
    for old in &allowed.components {
        if new.components.iter().any(|c| c.id == old.id) {
            continue;
        }
        match base.get(old.id.as_str()) {
            Some(source) => removed.push((*source).to_owned()),
            None => changed |= part.added_components.remove(&old.id),
        }
    }
    for component in &new.components {
        let Some(old) = allowed.components.iter().find(|old| old.id == component.id) else {
            part.added_components.insert(component.id.clone());
            components.push(component.clone());
            changed = true;
            continue;
        };
        let Some(source) = base.get(component.id.as_str()) else {
            // An added component is the instance's own: any value holds.
            components.push(component.clone());
            continue;
        };
        let kind = component_type(&old.kind);
        if old == component || component_type(&component.kind) != kind {
            components.push(old.clone());
            continue;
        }
        let (mut before, after) = (wire(old)?, wire(component)?);
        let paths = changed_fields(kind, &before, &after);
        if paths.is_empty() {
            components.push(old.clone());
            continue;
        }
        for path in &paths {
            copy_field(&mut before, &after, path);
        }
        let entry = part
            .field_overrides
            .entry((*source).to_owned())
            .or_default();
        for path in paths {
            changed |= entry.insert(path);
        }
        components.push(serde_json::from_value(before).map_err(SceneError::Format)?);
    }
    for source in removed {
        part.field_overrides.remove(&source);
        part.tint_overrides.remove(&source);
        part.static_overrides.remove(&source);
        part.material_overrides.remove(&source);
        part.script_overrides.remove(&source);
        part.removed_components.insert(source);
        changed = true;
    }
    allowed.components = components;
    Ok(changed)
}

/// Give `component`, built from the base, the instance's values of the
/// changed fields `paths` from `live`. Returns the paths it could not keep:
/// the base no longer has them.
pub(super) fn apply_fields(
    component: &mut ComponentInstance,
    live: Option<&ComponentInstance>,
    paths: &BTreeSet<String>,
) -> Result<Vec<String>, SceneError> {
    let kind = component_type(&component.kind);
    let Some(live) = live.filter(|live| component_type(&live.kind) == kind) else {
        return Ok(paths.iter().cloned().collect());
    };
    let base = wire(component)?;
    let live = wire(live)?;
    let mut value = base.clone();
    let mut lost = Vec::new();
    let mut kept = Vec::new();
    for path in paths {
        let first = path.split('.').next().unwrap_or_default();
        if catalog_field(kind, first) && copy_field(&mut value, &live, path) {
            kept.push(path);
        } else {
            lost.push(path.clone());
        }
    }
    if let Ok(applied) = serde_json::from_value(value) {
        *component = applied;
        return Ok(lost);
    }
    // Together they do not fit the base: keep each that still does.
    let mut value = base;
    for path in kept {
        let mut trial = value.clone();
        copy_field(&mut trial, &live, path);
        if serde_json::from_value::<ComponentInstance>(trial.clone()).is_ok() {
            value = trial;
        } else {
            lost.push(path.clone());
        }
    }
    *component = serde_json::from_value(value).map_err(SceneError::Format)?;
    Ok(lost)
}

/// The message for a changed field a base no longer has.
pub(super) fn dropped(object: &str, kind: &str, path: &str) -> String {
    format!("The base no longer has {path} of {object}'s {kind}. The change is dropped.")
}

/// Copy `path` of `from` onto `to`, as Apply does. Refused when `to` cannot
/// hold it.
pub(super) fn copy_component_field(
    to: &mut ComponentInstance,
    from: &ComponentInstance,
    path: &str,
) -> Result<(), SceneError> {
    let mut value = wire(to)?;
    if component_type(&to.kind) != component_type(&from.kind)
        || !copy_field(&mut value, &wire(from)?, path)
    {
        return Err(SceneError::Invalid(format!(
            "The prefab no longer has {path}. Revert it instead."
        )));
    }
    *to = serde_json::from_value(value).map_err(SceneError::Format)?;
    Ok(())
}

/// Every string inside a value, for finding object references.
fn strings<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => out.push(text),
        Value::Array(items) => items.iter().for_each(|item| strings(item, out)),
        Value::Object(fields) => fields.values().for_each(|item| strings(item, out)),
        _ => {}
    }
}

/// Whether the value Apply would copy from `object` for `property` names
/// an object, component, material or script source of `scene`. Such an ID
/// means nothing inside the prefab file.
pub fn names_scene_ids(
    scene: &ComponentScene,
    object: &ObjectNode,
    property: &PrefabProperty,
) -> bool {
    let (id, path) = match property {
        PrefabProperty::Field(id, path) => (id, Some(path.as_str())),
        PrefabProperty::Added(id) => (id, None),
        _ => return false,
    };
    let Some(mut value) = object
        .components
        .iter()
        .find(|component| &component.id == id)
        .and_then(|component| serde_json::to_value(component).ok())
    else {
        return false;
    };
    let value = match path {
        Some(path) => match at_path(&value, path) {
            Some(value) => value,
            None => return false,
        },
        None => {
            if let Some(fields) = value.as_object_mut() {
                fields.remove("id");
            }
            &value
        }
    };
    let mut found = Vec::new();
    strings(value, &mut found);
    found.into_iter().any(|text| {
        scene.materials.contains_key(text)
            || scene.sources.contains_key(text)
            || scene
                .objects
                .iter()
                .any(|object| object.id == text || object.components.iter().any(|c| c.id == text))
    })
}
