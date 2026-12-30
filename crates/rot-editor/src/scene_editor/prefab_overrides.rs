//! The Overrides list under the Inspector's Prefab section: every value an
//! instance keeps apart from its prefab, by object and field, with Apply and
//! Revert per row and for all. Each row goes through
//! `change_prefab_override`, the path the per-field controls use, so their
//! rules hold: Apply is unavailable in Prefab Mode and for an object
//! reference. A value that several prefabs could own has an Apply menu
//! naming each instead (`prefab_levels.rs`). Apply All and Revert All join
//! their steps into one Undo step; Apply All first shows which saved files
//! use the prefab.
//!
//! The list shows exactly what the prefab link records: position,
//! rotation and scale of a part, Mesh Renderer tint and material, tags,
//! layer, Script property values, any other component field with the
//! prefab's value and the instance's, and components and child objects
//! added or removed. A prefab's own object stays under its parent until the
//! instance is unpacked, so nothing else can differ in the editor.
use super::ComponentWorkspace;
use crate::{editor_theme, strings::Text, ui_kit as kit};
use eframe::egui;
use rot_scene::component_scene::{
    component_field, names_scene_ids, Component, ComponentScene, HistoryOrigin, PrefabApplyLevel,
    PrefabFields, PrefabInstance, PrefabProperty, PrefabSource,
};
use rot_scene::SceneError;
use std::collections::HashMap;

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "prefab_overrides_tests.rs"]
mod tests;

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "prefab_changes_tests.rs"]
mod changes_tests;

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "prefab_children_tests.rs"]
mod children_tests;

/// One changed value.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
    /// The scene object that holds the value.
    pub(super) object: String,
    /// `Flame · Scale`.
    pub(super) label: String,
    /// `Scale`, for hover text.
    pub(super) field: String,
    pub(super) property: PrefabProperty,
    /// Why the plain Apply is unavailable for this row, if it is.
    pub(super) apply_blocked: Option<String>,
    /// The prefabs that could own the value, inner first.
    pub(super) apply_to: Vec<PrefabApplyLevel>,
}

enum Act {
    Row(usize, bool),
    /// Apply a row to the prefab with this asset ID.
    To(usize, String),
    ApplyAll,
    RevertAll,
}

/// Apply All waiting for the creator's answer.
pub(super) struct ApplyAll {
    root: String,
    asset: String,
    prefab: String,
    count: usize,
    revision: u64,
    #[cfg(any(target_os = "linux", windows))]
    uses: super::component_project_uses::Search,
}

/// What the cached rows were built for: revision, instance root, Prefab
/// Mode, the prefab file's length and the accepted prefab files.
type RowsKey = (u64, String, bool, usize, u64);

#[derive(Default)]
pub(super) struct State {
    /// Rows rebuilt when their key changes rather than every frame.
    rows: Option<(RowsKey, Vec<Row>)>,
    pub(super) apply_all: Option<ApplyAll>,
}

fn field(property: &PrefabProperty) -> String {
    match property {
        PrefabProperty::Transform(PrefabFields::Position) => Text::PrefabFieldPosition.plain(),
        PrefabProperty::Transform(PrefabFields::Rotation) => Text::PrefabFieldRotation.plain(),
        PrefabProperty::Transform(PrefabFields::Scale) => Text::PrefabFieldScale.plain(),
        PrefabProperty::Tint(_) => Text::PrefabFieldTint.plain(),
        PrefabProperty::Static(_) => Text::MeshStatic.plain(),
        PrefabProperty::Material(_) => Text::PrefabFieldMaterial.plain(),
        PrefabProperty::Tags => Text::PrefabFieldTags.plain(),
        PrefabProperty::Layer => Text::PrefabFieldLayer.plain(),
        PrefabProperty::Script(_, name) => {
            return Text::PrefabFieldScript.plain().replace("{name}", name)
        }
        PrefabProperty::Field(_, path) => return field_name(path),
        PrefabProperty::Added(_) | PrefabProperty::Removed(_) => Text::PrefabRowComponent.plain(),
        PrefabProperty::AddedObject(_) | PrefabProperty::RemovedObject(_) => {
            Text::PrefabRowObject.plain()
        }
    }
    .to_owned()
}

/// What Apply and Revert do to a row, as hover text.
fn hovers(property: &PrefabProperty) -> (Text, Text) {
    match property {
        PrefabProperty::AddedObject(_) => {
            (Text::PrefabAddedApplyHover, Text::PrefabAddedRevertHover)
        }
        PrefabProperty::RemovedObject(_) => (
            Text::PrefabRemovedApplyHover,
            Text::PrefabRemovedRevertHover,
        ),
        _ => (
            Text::PrefabOverrideApplyHover,
            Text::PrefabOverrideRevertHover,
        ),
    }
}

/// The rows of the objects an instance added, in scene order, and of the
/// prefab's that it removed.
fn object_rows(
    scene: &ComponentScene,
    instance: &PrefabInstance,
    base: Option<&ComponentScene>,
) -> Vec<Row> {
    let row = |object: &str, name: &str, state: Text, property| Row {
        object: object.to_owned(),
        label: state.plain().replace("{component}", name),
        field: name.to_owned(),
        property,
        apply_blocked: None,
        apply_to: Vec::new(),
    };
    let mut rows = Vec::new();
    if !instance.added_objects.is_empty() {
        let added = scene
            .objects
            .iter()
            .filter(|object| instance.added_objects.contains(&object.id));
        rows.extend(added.filter_map(|object| {
            let property = PrefabProperty::AddedObject(object.id.clone());
            let parent = object.parent.as_deref()?;
            Some(row(parent, &object.name, Text::PrefabRowAdded, property))
        }));
    }
    let Some(root) = instance.parts.get(&instance.source_root) else {
        return rows;
    };
    for source in instance.removed_objects.keys() {
        let name = base
            .and_then(|base| base.objects.iter().find(|item| &item.id == source))
            .map_or(Text::PrefabRowObject.plain(), |item| &item.name);
        let property = PrefabProperty::RemovedObject(source.clone());
        rows.push(row(&root.object, name, Text::PrefabRowRemoved, property));
    }
    rows
}

/// `kind.range` reads `Range`; `shape.half_extents` reads `Half Extents`.
pub(in crate::scene_editor) fn field_name(path: &str) -> String {
    let last = path.rsplit('.').next().unwrap_or(path);
    last.split('_')
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(letters).collect()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A field value as the list shows it, short: `9`, `[2, 1, 1]`, `point`.
fn value_text(value: Option<&serde_json::Value>) -> String {
    use serde_json::Value;
    fn text(value: &Value) -> String {
        match value {
            Value::Number(number) => number.as_f64().map_or_else(
                || number.to_string(),
                |value| {
                    let text = format!("{value:.3}");
                    text.trim_end_matches('0').trim_end_matches('.').to_owned()
                },
            ),
            Value::String(text) => text.clone(),
            Value::Bool(value) => value.to_string(),
            Value::Null => Text::PrefabFieldDefault.plain().to_owned(),
            Value::Array(items) => {
                let items: Vec<_> = items.iter().map(text).collect();
                format!("[{}]", items.join(", "))
            }
            Value::Object(fields) => fields
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("…")
                .to_owned(),
        }
    }
    let text = value.map_or_else(|| Text::PrefabFieldDefault.plain().to_owned(), text);
    if text.chars().count() > 32 {
        text.chars().take(31).chain(['…']).collect()
    } else {
        text
    }
}

/// The objects of a prefab file that come from prefabs inside it, with the
/// inner prefab's asset ID. Apply refuses their values.
pub(super) fn inner_objects(bytes: &[u8]) -> HashMap<String, String> {
    let Ok(source) = PrefabSource::read_json(bytes) else {
        return HashMap::new();
    };
    source
        .scene()
        .prefabs
        .values()
        .flat_map(|link| {
            link.parts
                .values()
                .map(|part| (part.object.clone(), link.asset.clone()))
        })
        .collect()
}

/// Every tracked override of `instance`, in scene order of its objects.
/// `inner` maps prefab object IDs from inner prefabs to that prefab's name.
/// `base` is the prefab as resolved now, for the values a changed field
/// had there and the kind of a removed component.
pub(super) fn rows(
    scene: &ComponentScene,
    instance: &PrefabInstance,
    inner: &HashMap<String, String>,
    base: Option<&ComponentScene>,
) -> Vec<Row> {
    let parts: HashMap<&str, _> = instance
        .parts
        .iter()
        .filter(|(_, part)| super::prefab_marks::override_count(part) > 0)
        .map(|(source, part)| (part.object.as_str(), (source, part)))
        .collect();
    let mut rows = Vec::new();
    let objects = object_rows(scene, instance, base);
    if parts.is_empty() {
        return objects;
    }
    for object in &scene.objects {
        let Some(&(source, part)) = parts.get(object.id.as_str()) else {
            continue;
        };
        let inner = inner
            .get(source)
            .map(|name| Text::PrefabOverrideInner.plain().replace("{name}", name));
        let mut push_row = |property: PrefabProperty, field: String, label: String, blocked| {
            rows.push(Row {
                object: object.id.clone(),
                label: format!("{} · {label}", object.name),
                field,
                property,
                apply_blocked: inner.clone().or(blocked),
                apply_to: Vec::new(),
            });
        };
        let mut push = |property: PrefabProperty, blocked: Option<String>| {
            let field = field(&property);
            push_row(property, field.clone(), field, blocked);
        };
        for &transform in &part.transform_overrides {
            push(PrefabProperty::Transform(transform), None);
        }
        for source in &part.tint_overrides {
            if let Some(id) = part.components.get(source) {
                push(PrefabProperty::Tint(id.clone()), None);
            }
        }
        for source in &part.static_overrides {
            if let Some(id) = part.components.get(source) {
                push(PrefabProperty::Static(id.clone()), None);
            }
        }
        for source in part.material_overrides.keys() {
            if let Some(id) = part.components.get(source) {
                push(PrefabProperty::Material(id.clone()), None);
            }
        }
        if part.tag_override.is_some() {
            push(PrefabProperty::Tags, None);
        }
        if part.layer_override.is_some() {
            push(PrefabProperty::Layer, None);
        }
        for (source, values) in &part.script_overrides {
            let Some(id) = part.components.get(source) else {
                continue;
            };
            let properties = object
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::Script { binding, .. } if &component.id == id => {
                        Some(&binding.properties)
                    }
                    _ => None,
                });
            for name in values.keys() {
                let reference = properties
                    .and_then(|values| values.get(name))
                    .is_some_and(|value| value.object_ids().next().is_some());
                push(
                    PrefabProperty::Script(id.clone(), name.clone()),
                    reference.then(|| Text::PrefabOverrideReference.plain().to_owned()),
                );
            }
        }
        let base_object = base.and_then(|base| base.objects.iter().find(|item| &item.id == source));
        let base_component = |source: &str| {
            base_object.and_then(|object| object.components.iter().find(|c| c.id == source))
        };
        let reference = |property: &PrefabProperty| {
            names_scene_ids(scene, object, property)
                .then(|| Text::PrefabOverrideReference.plain().to_owned())
        };
        for (source, paths) in &part.field_overrides {
            let Some(component) = part
                .components
                .get(source)
                .and_then(|id| object.components.iter().find(|c| &c.id == id))
            else {
                continue;
            };
            let name = super::component_inspector::component_label(&component.kind).plain();
            for path in paths {
                let property = PrefabProperty::Field(component.id.clone(), path.clone());
                let field = format!("{name} {}", field_name(path));
                let was = base_component(source).and_then(|item| component_field(item, path));
                let label = Text::PrefabFieldChange
                    .plain()
                    .replace("{field}", &field)
                    .replace("{base}", &value_text(was.as_ref()))
                    .replace(
                        "{value}",
                        &value_text(component_field(component, path).as_ref()),
                    );
                let blocked = reference(&property);
                push_row(property, field, label, blocked);
            }
        }
        for id in &part.added_components {
            let Some(component) = object.components.iter().find(|c| &c.id == id) else {
                continue;
            };
            let name = super::component_inspector::component_label(&component.kind).plain();
            let property = PrefabProperty::Added(id.clone());
            let label = Text::PrefabRowAdded.plain().replace("{component}", name);
            let blocked = reference(&property);
            push_row(property, label.clone(), label, blocked);
        }
        for source in &part.removed_components {
            let Some(id) = part.components.get(source) else {
                continue;
            };
            let name = base_component(source).map_or(Text::PrefabRowComponent.plain(), |item| {
                super::component_inspector::component_label(&item.kind).plain()
            });
            let label = Text::PrefabRowRemoved.plain().replace("{component}", name);
            push_row(
                PrefabProperty::Removed(id.clone()),
                label.clone(),
                label,
                None,
            );
        }
    }
    rows.extend(objects);
    rows
}

impl ComponentWorkspace {
    /// The instance root and prefab asset of the object `id`, if linked.
    fn instance_of(&self, id: &str) -> Option<(String, String)> {
        self.session
            .scene()
            .prefabs
            .iter()
            .find(|(_, link)| link.parts.values().any(|part| part.object == id))
            .map(|(root, link)| (root.clone(), link.asset.clone()))
    }

    /// The instance's overrides for MCP, `None` when it has none: object,
    /// property as scene_prefab names it (plus tags, layer and script) and
    /// why Apply is unavailable, if it is. At most 64 rows.
    pub(super) fn override_facts(&self, root: &str) -> Option<serde_json::Value> {
        use serde_json::json;
        const MAX: usize = 64;
        let rows = self.override_rows(root);
        if rows.is_empty() {
            return None;
        }
        let in_stage = self
            .session
            .scene()
            .prefabs
            .get(root)
            .and_then(|link| self.prefab_files.get(&link.asset))
            .filter(|_| self.prefab_stage.is_some())
            .map(|file| {
                let name = file
                    .source
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(&file.source);
                Text::PrefabApplyInStage.plain().replace("{name}", name)
            });
        let list: Vec<_> = rows
            .iter()
            .take(MAX)
            .map(|row| {
                let (property, component, name) = match &row.property {
                    PrefabProperty::Transform(PrefabFields::Position) => ("position", None, None),
                    PrefabProperty::Transform(PrefabFields::Rotation) => ("rotation", None, None),
                    PrefabProperty::Transform(PrefabFields::Scale) => ("scale", None, None),
                    PrefabProperty::Tint(id) => ("tint", Some(id), None),
                    PrefabProperty::Static(id) => ("static", Some(id), None),
                    PrefabProperty::Material(id) => ("material", Some(id), None),
                    PrefabProperty::Tags => ("tags", None, None),
                    PrefabProperty::Layer => ("layer", None, None),
                    PrefabProperty::Script(id, name) => ("script", Some(id), Some(name)),
                    PrefabProperty::Field(id, path) => ("field", Some(id), Some(path)),
                    PrefabProperty::Added(id) => ("added", Some(id), None),
                    PrefabProperty::Removed(id) => ("removed", Some(id), None),
                    PrefabProperty::AddedObject(_) => ("added_object", None, None),
                    PrefabProperty::RemovedObject(_) => ("removed_object", None, None),
                };
                let mut item = json!({"object_id": row.object, "property": property});
                match &row.property {
                    PrefabProperty::AddedObject(id) => {
                        item["object_id"] = json!(id);
                        item["name"] = json!(row.field);
                    }
                    PrefabProperty::RemovedObject(source) => {
                        item["removed_id"] = json!(source);
                        item["name"] = json!(row.field);
                    }
                    _ => {}
                }
                if let Some(component) = component {
                    item["component_id"] = json!(component);
                }
                match (&row.property, name) {
                    (PrefabProperty::Field(..), Some(path)) => item["field"] = json!(path),
                    (_, Some(name)) => item["script_property"] = json!(name),
                    _ => {}
                }
                if let Some(reason) = row.apply_blocked.as_ref().or(in_stage.as_ref()) {
                    item["apply_unavailable"] = json!(reason);
                }
                // A prefab_id for apply, inner first, where there is a choice.
                if in_stage.is_none() && super::prefab_levels::has_menu(row) {
                    item["apply_to"] = row
                        .apply_to
                        .iter()
                        .map(|level| {
                            let name = self.prefab_display_name(&level.asset);
                            json!({"prefab_id": level.asset, "name": name})
                        })
                        .collect();
                }
                item
            })
            .collect();
        let mut facts = json!({"count": rows.len(), "values": list});
        if rows.len() > MAX {
            facts["truncated"] = json!(true);
        }
        Some(facts)
    }

    /// The part and the property that name an added child `object`, or the
    /// object `removed` that the instance holding `object` removed.
    pub(super) fn child_override(
        &self,
        object: &str,
        removed: Option<&str>,
    ) -> Option<(String, PrefabProperty)> {
        if let Some(removed) = removed {
            let property = PrefabProperty::RemovedObject(removed.to_owned());
            return Some((object.to_owned(), property));
        }
        let mut objects = self.session.scene().objects.iter();
        let parent = objects.find(|item| item.id == object)?.parent.clone()?;
        Some((parent, PrefabProperty::AddedObject(object.to_owned())))
    }

    /// The rows of the instance at `root`, read fresh.
    pub(super) fn override_rows(&self, root: &str) -> Vec<Row> {
        let Some(link) = self.session.scene().prefabs.get(root) else {
            return Vec::new();
        };
        let file = self.prefab_files.get(&link.asset);
        let mut inner = file
            .map(|file| inner_objects(&file.bytes))
            .unwrap_or_default();
        for asset in inner.values_mut() {
            if let Some(file) = self.prefab_files.get(asset.as_str()) {
                *asset = super::prefab_marks::display_name(&file.source).to_owned();
            }
        }
        let library = self.prefab_library();
        let base = library.resolve(&link.asset).ok();
        let base = base.as_ref().map(|base| base.source.scene());
        let mut rows = rows(self.session.scene(), link, &inner, base);
        // Apply never reaches through a Prefab Variant to its base.
        if let Some(file) = file.filter(|file| {
            PrefabSource::read_json(&file.bytes).is_ok_and(|source| source.variant_base().is_some())
        }) {
            let name = super::prefab_marks::display_name(&file.source);
            let blocked = Text::PrefabVariantApply.plain().replace("{name}", name);
            for row in &mut rows {
                row.apply_blocked = Some(blocked.clone());
            }
        }
        let levels = self.session.prefab_apply_levels_of(
            &library,
            rows.iter().map(|row| (row.object.as_str(), &row.property)),
        );
        for (row, levels) in rows.iter_mut().zip(levels) {
            row.apply_to = levels;
            if row.apply_to.is_empty() && matches!(row.property, PrefabProperty::AddedObject(_)) {
                let why = &self.session;
                row.apply_blocked = why
                    .prefab_child_refusal(&library, &row.object, &row.property)
                    .or(row.apply_blocked.take());
            }
        }
        rows
    }

    /// The rows of the inspected object's instance.
    pub(super) fn selected_override_rows(&mut self) -> Vec<Row> {
        self.draft
            .as_ref()
            .and_then(|object| self.instance_of(&object.id))
            .map(|(root, _)| self.cached_override_rows(&root))
            .unwrap_or_default()
    }

    fn cached_override_rows(&mut self, root: &str) -> Vec<Row> {
        let file = self
            .session
            .scene()
            .prefabs
            .get(root)
            .and_then(|link| self.prefab_files.get(&link.asset))
            .map_or(0, |file| file.bytes.len());
        let key = (
            self.session.revision(),
            root.to_owned(),
            self.prefab_stage.is_some(),
            file,
            self.prefab_generation,
        );
        if let Some((cached, rows)) = &self.prefab_overrides.rows {
            if cached == &key {
                return rows.clone();
            }
        }
        let rows = self.override_rows(root);
        self.prefab_overrides.rows = Some((key, rows.clone()));
        rows
    }

    /// Apply or revert one row, as the per-field controls do.
    fn change_override_row(&mut self, row: &Row, apply: bool) -> Result<(), SceneError> {
        let hash = matches!(row.property, PrefabProperty::Material(_))
            .then(|| self.instance_of(&row.object))
            .flatten()
            .and_then(|(root, _)| self.session.scene().prefabs.get(&root))
            .map(|link| link.source_hash.clone());
        self.change_prefab_override(&row.object, &row.property, apply, hash.as_deref())
    }

    /// Apply or revert every row of the instance at `root` as one Undo
    /// step. Apply leaves rows it cannot apply and returns how many. A
    /// failure undoes the steps already taken.
    pub(super) fn change_all_overrides(
        &mut self,
        root: &str,
        apply: bool,
    ) -> Result<usize, SceneError> {
        let rows = self.override_rows(root);
        let start = self.session.history_position().0;
        self.session.hold_redo();
        let mut skipped = 0;
        for row in rows {
            if apply && row.apply_blocked.is_some() {
                skipped += 1;
                continue;
            }
            // An earlier row can take a later one with it, as a removed
            // object takes the ones removed below it.
            let link = self.session.scene().prefabs.get(root);
            let gone = link.is_some_and(|link| match &row.property {
                PrefabProperty::AddedObject(id) => !link.added_objects.contains(id),
                PrefabProperty::RemovedObject(id) => !link.removed_objects.contains_key(id),
                _ => false,
            });
            if gone {
                continue;
            }
            if let Err(error) = self.change_override_row(&row, apply) {
                self.roll_back_overrides(start);
                return Err(error);
            }
        }
        if self.session.history_position().0 > start {
            let label = if apply {
                Text::PrefabApplyAllTitle
            } else {
                Text::PrefabRevertAllHistory
            };
            self.session
                .squash_history_since(start, label.plain(), HistoryOrigin::Editor);
        }
        self.session.release_redo();
        self.refresh();
        Ok(skipped)
    }

    fn roll_back_overrides(&mut self, start: usize) {
        let mut undone = 0;
        while self.session.history_position().0 > start {
            if self.history_step(self.session.revision(), true).is_err() {
                break;
            }
            undone += 1;
        }
        self.session.discard_redo(undone);
        self.session.release_redo();
        self.refresh();
    }

    /// Ask before Apply All: list the saved files that use the prefab.
    pub(super) fn begin_apply_all_overrides(&mut self, _ctx: &egui::Context, root: &str) {
        let Some(link) = self.session.scene().prefabs.get(root) else {
            return;
        };
        let asset = link.asset.clone();
        let Some(source) = self
            .prefab_files
            .get(&asset)
            .map(|file| file.source.clone())
        else {
            return;
        };
        let count = self
            .override_rows(root)
            .iter()
            .filter(|row| row.apply_blocked.is_none())
            .count();
        #[cfg(any(target_os = "linux", windows))]
        let uses = self.uses_search(_ctx, asset.clone(), source.clone(), false);
        self.prefab_overrides.apply_all = Some(ApplyAll {
            root: root.to_owned(),
            asset,
            prefab: super::prefab_marks::display_name(&source).to_owned(),
            count,
            revision: self.session.revision(),
            #[cfg(any(target_os = "linux", windows))]
            uses,
        });
    }

    pub(super) fn show_apply_all_overrides(&mut self, ctx: &egui::Context) {
        let Some(draft) = self.prefab_overrides.apply_all.take() else {
            return;
        };
        #[cfg(any(target_os = "linux", windows))]
        if !draft.uses.current(self) {
            self.error = Some(Text::ProjectUsesChanged.plain().into());
            return;
        }
        // An edit since the question was asked: ask again from the Inspector.
        if draft.revision != self.session.revision()
            || !self
                .session
                .scene()
                .prefabs
                .get(&draft.root)
                .is_some_and(|link| link.asset == draft.asset)
        {
            return;
        }
        let modal = egui::Modal::new(egui::Id::unique("apply_all_prefab_overrides"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 48.0).clamp(260.0, 520.0));
                kit::dialog_heading(ui, Text::PrefabApplyAllTitle.plain());
                let effect = if draft.count == 1 {
                    Text::PrefabApplyAllEffectOne
                } else {
                    Text::PrefabApplyAllEffect
                };
                ui.label(
                    effect
                        .plain()
                        .replace("{count}", &draft.count.to_string())
                        .replace("{prefab}", &draft.prefab),
                );
                #[cfg(any(target_os = "linux", windows))]
                {
                    // The list is for reading here. Its rows open nothing.
                    let _ = draft.uses.list_ui(ui);
                }
                let cancel = Text::ComponentCancel.plain();
                let apply = Text::PrefabOverridesApplyAll.plain();
                kit::dialog_footer(ui, &[cancel, apply], |ui| {
                    let cancel = kit::button(ui, cancel).clicked();
                    let apply = kit::primary_button(ui, apply).clicked();
                    (cancel, apply)
                })
            });
        let (cancel, apply) = modal.inner;
        let escape = modal.is_top_modal
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let enter = modal.is_top_modal
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        if cancel || escape {
            return;
        }
        if apply || enter {
            let result = self.change_all_overrides(&draft.root, true);
            // Rows Apply cannot take stay listed with their reason.
            self.report_prefab_result(Text::PrefabApply, result);
            return;
        }
        self.prefab_overrides.apply_all = Some(draft);
    }

    /// The Overrides list for the selected object's instance.
    pub(super) fn prefab_overrides_ui(&mut self, ui: &mut egui::Ui, blocked: bool) {
        let Some(id) = self.draft.as_ref().map(|object| object.id.clone()) else {
            return;
        };
        let Some((root, asset)) = self.instance_of(&id) else {
            return;
        };
        let rows = self.cached_override_rows(&root);
        let missing = !self.prefab_files.contains_key(&asset);
        let in_stage = self.prefab_stage.is_some();
        let can_edit = !blocked
            && self.inspector_scrub.is_none()
            && !self.runtime.in_play_mode()
            && !self.authored_edit_pending();
        let stage_block = self.prefab_files.get(&asset).map(|file| {
            let name = file
                .source
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(&file.source);
            Text::PrefabApplyInStage.plain().replace("{name}", name)
        });
        let apply_block = |row: &Row| {
            if missing {
                Some(Text::PrefabOverridesMissing.plain().to_owned())
            } else if in_stage {
                stage_block.clone()
            } else {
                row.apply_blocked.clone()
            }
        };
        let about = format!(
            "{} {}",
            Text::PrefabOverridesKinds.plain(),
            Text::PrefabOverridesOther.plain()
        );
        let mut action = None;
        let header = egui::CollapsingHeader::new(Text::PrefabOverrides.plain())
            .id_salt("prefab_overrides")
            .default_open(true)
            .show(ui, |ui| {
                if rows.is_empty() {
                    ui.weak(Text::PrefabOverridesNone.plain())
                        .on_hover_text(&about);
                    return;
                }
                for (index, row) in rows.iter().enumerate() {
                    let (apply_hover, revert_hover) = hovers(&row.property);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(&row.label);
                        let mut blocked = apply_block(row);
                        if super::prefab_levels::has_menu(row) {
                            if !missing && !in_stage {
                                blocked = None;
                            }
                            let chosen = self.apply_menu(
                                ui,
                                Text::PrefabOverrideApply.plain(),
                                row,
                                blocked.as_deref(),
                                can_edit,
                            );
                            if let Some(asset) = chosen {
                                action = Some(Act::To(index, asset));
                            }
                        } else if ui
                            .add_enabled(
                                can_edit && blocked.is_none(),
                                egui::Button::new(Text::PrefabOverrideApply.plain()),
                            )
                            .on_hover_text(apply_hover.plain().replace("{field}", &row.field))
                            .on_disabled_hover_text(blocked.unwrap_or_default())
                            .clicked()
                        {
                            action = Some(Act::Row(index, true));
                        }
                        let revert = ui
                            .add_enabled(
                                can_edit && !missing,
                                egui::Button::new(Text::PrefabOverrideRevert.plain()),
                            )
                            .on_hover_text(revert_hover.plain().replace("{field}", &row.field))
                            .on_disabled_hover_text(if missing {
                                Text::PrefabOverridesMissing.plain()
                            } else {
                                ""
                            });
                        if revert.clicked() {
                            action = Some(Act::Row(index, false));
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    let any_apply = rows.iter().any(|row| apply_block(row).is_none());
                    if ui
                        .add_enabled(
                            can_edit && any_apply,
                            egui::Button::new(Text::PrefabOverridesApplyAll.plain()),
                        )
                        .on_disabled_hover_text(
                            rows.first().and_then(apply_block).unwrap_or_default(),
                        )
                        .clicked()
                    {
                        action = Some(Act::ApplyAll);
                    }
                    if ui
                        .add_enabled(
                            can_edit && !missing,
                            egui::Button::new(Text::PrefabOverridesRevertAll.plain()),
                        )
                        .clicked()
                    {
                        action = Some(Act::RevertAll);
                    }
                });
            });
        header.header_response.on_hover_text(&about);
        match action {
            Some(Act::Row(index, apply)) => {
                let result = self.change_override_row(&rows[index], apply);
                let label = if apply {
                    Text::PrefabApply
                } else {
                    Text::PrefabRevert
                };
                self.report_prefab_result(label, result);
            }
            Some(Act::To(index, asset)) => {
                let row = &rows[index];
                let result = self.apply_override_to(&row.object, &row.property, &asset);
                self.report_prefab_result(Text::PrefabApply, result);
            }
            Some(Act::ApplyAll) => self.begin_apply_all_overrides(ui.ctx(), &root),
            Some(Act::RevertAll) => {
                let result = self.change_all_overrides(&root, false);
                self.report_prefab_result(Text::PrefabRevert, result);
            }
            None => {}
        }
    }
}
