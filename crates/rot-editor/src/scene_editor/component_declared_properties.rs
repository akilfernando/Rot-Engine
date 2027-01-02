use std::collections::BTreeMap;
use std::sync::Arc;

use eframe::egui;
use rot_assets::{AssetKind, AssetStatus, AssetStore, MaterialFile, PrefabFile};
use rot_scene::component_scene::{Component, ObjectNode, ScriptSourceKind};
use rot_scene::PropertyValue;
use serde::{Deserialize, Serialize};

use super::{asset_panel::AssetDrag, ComponentWorkspace, HierarchyDrag};
use crate::scene_editor::{combo_focus, component_field, script_assets, toolbar_icons::Icon};
use crate::{editor_theme, strings::Text, ui_kit};

use rot_behavior::{fitted_property, PropertyHint, ScriptProperties};

#[path = "script_layout_rows.rs"]
mod script_layout_rows;
#[cfg(test)]
#[path = "script_layout_rows_tests.rs"]
mod script_layout_rows_tests;

pub(in crate::scene_editor) type Metadata =
    Arc<Result<Option<ScriptProperties>, rot_behavior::Diagnostic>>;

#[derive(Default)]
pub(in crate::scene_editor) struct Cache {
    revision: Option<u64>,
    entries: BTreeMap<String, Metadata>,
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn property_metadata(&self, asset: &str) -> Option<Metadata> {
        let store = self.assets.as_ref()?;
        let (info, text) = store.ready_script(asset)?;
        let mut cache = self.script_declarations.borrow_mut();
        if cache.revision != Some(store.revision()) {
            cache.revision = Some(store.revision());
            cache.entries.clear();
        }
        Some(
            cache
                .entries
                .entry(asset.to_owned())
                .or_insert_with(|| {
                    let file = script_assets::source(asset, &info.source, text.to_string());
                    let modules = script_assets::module_ids(store)
                        .filter_map(|id| {
                            let (info, text) = store.ready_script(id)?;
                            Some((
                                info.source.clone(),
                                script_assets::source(id, &info.source, text.to_string()),
                            ))
                        })
                        .collect();
                    Arc::new(rot_behavior::inspect_script_properties(&file, modules))
                })
                .clone(),
        )
    }

    pub(in crate::scene_editor) fn selected_script_metadata(&self) -> BTreeMap<String, Metadata> {
        self.script_metadata(self.draft.as_ref())
    }

    /// What each of `object`'s asset Scripts declares, by asset id.
    pub(in crate::scene_editor) fn script_metadata(
        &self,
        object: Option<&rot_scene::component_scene::ObjectNode>,
    ) -> BTreeMap<String, Metadata> {
        object
            .iter()
            .flat_map(|object| &object.components)
            .filter_map(|component| {
                let Component::Script {
                    binding,
                    source_kind: Some(ScriptSourceKind::Asset),
                    ..
                } = &component.kind
                else {
                    return None;
                };
                Some((
                    binding.source_id.clone(),
                    self.property_metadata(&binding.source_id)?,
                ))
            })
            .collect()
    }

    /// Declarations of the scripts the inspected objects run, for a
    /// multi-object Inspector.
    pub(in crate::scene_editor) fn multi_script_metadata(&self) -> BTreeMap<String, Metadata> {
        let inspected = self.inspected();
        self.session
            .scene()
            .objects
            .iter()
            .filter(|object| inspected.contains(&object.id))
            .flat_map(|object| &object.components)
            .filter_map(|component| match &component.kind {
                Component::Script {
                    binding,
                    source_kind: Some(ScriptSourceKind::Asset),
                    ..
                } => Some(binding.source_id.as_str()),
                _ => None,
            })
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .filter_map(|id| Some((id.to_owned(), self.property_metadata(id)?)))
            .collect()
    }

    pub(in crate::scene_editor) fn reveal_script_reference(&mut self, target: Reveal) {
        match target {
            Reveal::Asset(id) => {
                if !self.asset_browser.reveal(&id) {
                    self.error = Some(Text::ScriptAssetUnavailable.plain().into());
                }
            }
            Reveal::Object(id) => {
                if self
                    .session
                    .scene()
                    .objects
                    .iter()
                    .any(|object| object.id == id)
                {
                    self.hierarchy_search = Default::default();
                    self.hierarchy_search_reveal = Some(id.clone());
                    self.select(Some(id));
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::scene_editor) enum ReferenceKind {
    Object,
    Asset,
    Prefab,
    Scene,
    Sound,
}

impl ReferenceKind {
    pub(in crate::scene_editor) fn value(
        self,
        id: Option<String>,
        existing: Option<&PropertyValue>,
    ) -> PropertyValue {
        match self {
            Self::Object => PropertyValue::ObjectRef(id),
            Self::Asset => PropertyValue::AssetRef(id),
            Self::Prefab => PropertyValue::PrefabRef(id),
            Self::Scene => PropertyValue::SceneRef(id),
            Self::Sound => {
                let (gain, playback) = match existing {
                    Some(PropertyValue::SoundRef(cue)) => (cue.gain, cue.playback),
                    _ => (1.0, Default::default()),
                };
                PropertyValue::SoundRef(rot_scene::SoundRef {
                    asset_id: id,
                    gain,
                    playback,
                })
            }
        }
    }

    pub(in crate::scene_editor) fn from_value(
        value: &PropertyValue,
    ) -> Option<(Self, Option<&str>)> {
        match value {
            PropertyValue::ObjectRef(id) => Some((Self::Object, id.as_deref())),
            PropertyValue::AssetRef(id) => Some((Self::Asset, id.as_deref())),
            PropertyValue::PrefabRef(id) => Some((Self::Prefab, id.as_deref())),
            PropertyValue::SceneRef(file) => Some((Self::Scene, file.as_deref())),
            PropertyValue::SoundRef(cue) => Some((Self::Sound, cue.asset_id.as_deref())),
            _ => None,
        }
    }

    /// The kind of each entry of a list of references.
    /// A list of this kind of reference; there are no lists of sounds.
    pub(in crate::scene_editor) fn list(
        self,
        entries: Vec<Option<String>>,
    ) -> Option<PropertyValue> {
        match self {
            Self::Object => Some(PropertyValue::ObjectList(entries)),
            Self::Asset => Some(PropertyValue::AssetList(entries)),
            Self::Prefab => Some(PropertyValue::PrefabList(entries)),
            Self::Scene => Some(PropertyValue::SceneList(entries)),
            Self::Sound => None,
        }
    }

    pub(in crate::scene_editor) fn of_list(value: &PropertyValue) -> Option<Self> {
        match value {
            PropertyValue::ObjectList(_) => Some(Self::Object),
            PropertyValue::AssetList(_) => Some(Self::Asset),
            PropertyValue::PrefabList(_) => Some(Self::Prefab),
            PropertyValue::SceneList(_) => Some(Self::Scene),
            _ => None,
        }
    }

    fn any_general_asset(self) -> bool {
        matches!(self, Self::Asset)
    }

    fn icon(self) -> Icon {
        match self {
            Self::Object | Self::Prefab | Self::Scene => Icon::Object,
            Self::Asset | Self::Sound => Icon::Mesh,
        }
    }

    fn empty(self) -> Text {
        match self {
            Self::Object => Text::ScriptNoneObject,
            Self::Asset => Text::ScriptNoneAsset,
            Self::Prefab => Text::ScriptNonePrefab,
            Self::Scene => Text::ScriptNoneScene,
            Self::Sound => Text::ScriptNoneSound,
        }
    }
}

/// The saved scene files in the project folder, read again at most every two
/// seconds, for the scene reference picker and MCP checks.
#[derive(Default)]
pub(in crate::scene_editor) struct SceneFiles {
    files: Vec<String>,
    read: Option<(std::path::PathBuf, std::time::Instant)>,
}

impl SceneFiles {
    pub(in crate::scene_editor) fn refresh(&mut self, root: Option<&std::path::Path>, force: bool) {
        let Some(root) = root else {
            self.files.clear();
            self.read = None;
            return;
        };
        if !force
            && self.read.as_ref().is_some_and(|(read, at)| {
                read == root && at.elapsed() < std::time::Duration::from_secs(2)
            })
        {
            return;
        }
        self.files = std::fs::read_dir(root)
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let file = entry.file_name().into_string().ok()?;
                let folded = file.to_ascii_lowercase();
                (folded.ends_with(".scene.json")
                    && rot_scene::validate_scene_file(&file).is_ok()
                    && entry.file_type().is_ok_and(|kind| kind.is_file()))
                .then_some(file)
            })
            .take(4_096)
            .collect();
        self.files.sort_unstable();
        self.read = Some((root.to_owned(), std::time::Instant::now()));
    }

    pub(in crate::scene_editor) fn files(&self) -> &[String] {
        &self.files
    }
}

pub(in crate::scene_editor) enum Reveal {
    Object(String),
    Asset(String),
}

pub(in crate::scene_editor) struct References<'a> {
    pub(in crate::scene_editor) revision: u64,
    pub(in crate::scene_editor) audio: &'a rot_scene::audio_mixer::AudioMixerSettings,
    pub(in crate::scene_editor) objects: &'a [ObjectNode],
    pub(in crate::scene_editor) assets: Option<&'a AssetStore>,
    pub(in crate::scene_editor) prefabs: &'a BTreeMap<String, PrefabFile>,
    pub(in crate::scene_editor) materials: &'a BTreeMap<String, MaterialFile>,
    /// Saved scene files in the project folder, for scene references.
    pub(in crate::scene_editor) scenes: &'a [String],
}

impl<'a> References<'a> {
    pub(in crate::scene_editor) fn label(&self, kind: ReferenceKind, id: &str) -> Option<&'a str> {
        match kind {
            ReferenceKind::Object => self
                .objects
                .iter()
                .find(|object| object.id == id)
                .map(|object| object.name.as_str()),
            ReferenceKind::Prefab => self.prefabs.get(id).map(|file| file.source.as_str()),
            ReferenceKind::Scene => self
                .scenes
                .iter()
                .find(|file| file.as_str() == id)
                .map(String::as_str),
            ReferenceKind::Asset | ReferenceKind::Sound => {
                let store = self.assets?;
                if let Some(info) = store.asset_info(id).filter(|info| {
                    info.status == AssetStatus::Ready
                        && (kind.any_general_asset() || info.kind == AssetKind::Sound)
                }) {
                    return Some(&info.source);
                }
                if kind.any_general_asset() {
                    self.materials
                        .get(id)
                        .map(|file| file.source.as_str())
                        .or_else(|| self.prefabs.get(id).map(|file| file.source.as_str()))
                        .or_else(|| store.model(id).map(|info| info.source.as_str()))
                } else {
                    None
                }
            }
        }
    }

    fn choices(&self, kind: ReferenceKind) -> Vec<(&'a str, &'a str)> {
        let mut rows = match kind {
            ReferenceKind::Object => self
                .objects
                .iter()
                .map(|object| (object.id.as_str(), object.name.as_str()))
                .collect(),
            ReferenceKind::Prefab => self
                .prefabs
                .values()
                .map(|file| (file.id.as_str(), file.source.as_str()))
                .collect(),
            ReferenceKind::Scene => self
                .scenes
                .iter()
                .map(|file| (file.as_str(), file.as_str()))
                .collect(),
            ReferenceKind::Asset | ReferenceKind::Sound => {
                let mut rows = Vec::new();
                if let Some(store) = self.assets {
                    rows.extend(
                        store
                            .infos()
                            .filter(|info| {
                                info.status == AssetStatus::Ready
                                    && (kind.any_general_asset() || info.kind == AssetKind::Sound)
                            })
                            .map(|info| (info.id.as_str(), info.source.as_str())),
                    );
                    if kind.any_general_asset() {
                        rows.extend(
                            self.materials
                                .values()
                                .map(|file| (file.id.as_str(), file.source.as_str())),
                        );
                        rows.extend(
                            self.prefabs
                                .values()
                                .map(|file| (file.id.as_str(), file.source.as_str())),
                        );
                        rows.extend(
                            store
                                .models()
                                .map(|model| (model.id.as_str(), model.source.as_str())),
                        );
                    }
                }
                rows
            }
        };
        rows.sort_unstable_by_key(|&(id, label)| (label, id));
        rows
    }
}

pub(in crate::scene_editor) struct Edits {
    pub(in crate::scene_editor) changed: bool,
    pub(in crate::scene_editor) reveal: Option<Reveal>,
    pub(in crate::scene_editor) sound: Option<String>,
    /// Saved group fields the script no longer declares, as `group.field`,
    /// left out when the group was written.
    pub(in crate::scene_editor) dropped: Vec<String>,
}

/// The declared fields of the Script component `component`, in the order
/// and groups the script's layout gives them, then any saved values the
/// script no longer reads.
pub(in crate::scene_editor) fn controls(
    ui: &mut egui::Ui,
    component: &str,
    declared: Option<&ScriptProperties>,
    properties: &mut BTreeMap<String, PropertyValue>,
    references: &References<'_>,
    allow_edits: bool,
) -> Edits {
    let mut edits = Edits {
        changed: false,
        reveal: None,
        sound: None,
        dropped: Vec::new(),
    };
    ui.add_enabled_ui(allow_edits, |ui| {
        if let Some(declared) = declared {
            let fields = &declared.fields;
            if let Some(warning) = &declared.layout_warning {
                ui_kit::status_warning(ui, warning).on_hover_text(warning);
            }
            match declared.layout.as_ref() {
                Some(layout) => script_layout_rows::show(
                    ui,
                    component,
                    declared,
                    layout,
                    properties,
                    &mut |ui: &mut egui::Ui,
                          field: usize,
                          row: &rot_behavior::LayoutRow,
                          properties: &mut BTreeMap<String, PropertyValue>| {
                        declared_row(
                            ui,
                            declared,
                            field,
                            Some(row),
                            properties,
                            references,
                            &mut edits,
                        );
                    },
                ),
                None => {
                    for field in 0..fields.len() {
                        declared_row(ui, declared, field, None, properties, references, &mut edits);
                    }
                }
            }
            let unused: Vec<_> = properties
                .iter()
                .filter(|(name, value)| {
                    !matches!(value, PropertyValue::SensorRef(_))
                        && !fields.iter().any(|(field, default)| {
                            field == *name
                                && fitted_property(Some(value), default, declared.hint(field))
                                    .is_some()
                        })
                })
                .map(|(name, value)| (name.clone(), unused_value(value)))
                .collect();
            if !unused.is_empty() {
                egui::CollapsingHeader::new(Text::ScriptUnused.plain()).show(ui, |ui| {
                    for (name, value) in unused {
                        ui.push_id(("unused-property", &name), |ui| {
                            ui_kit::property_row(ui, &name, |ui| {
                                if ui.button(Text::Remove.plain()).clicked() {
                                    properties.remove(&name);
                                    edits.changed = true;
                                }
                                ui.add(egui::Label::new(&value).truncate())
                                    .on_hover_text(&value);
                            });
                        });
                    }
                });
            }
        } else {
            for (name, value) in properties.iter_mut().filter(|(_, value)| {
                matches!(
                    value,
                    PropertyValue::Text(_)
                        | PropertyValue::ObjectRef(_)
                        | PropertyValue::AssetRef(_)
                        | PropertyValue::PrefabRef(_)
                        | PropertyValue::SceneRef(_)
                )
            }) {
                let before = value.clone();
                ui.push_id(("typed-property", name), |ui| {
                    field(ui, name, value, None, references, &mut edits);
                });
                edits.changed |= *value != before;
            }
        }
    });
    if edits.changed {
        component_field::note(ui, Text::ScriptPropertyValue);
    }
    edits
}

/// One declared field, with its layout tip as the label's hover text. Only
/// a value the creator changed is written.
fn declared_row(
    ui: &mut egui::Ui,
    declared: &ScriptProperties,
    field_index: usize,
    row: Option<&rot_behavior::LayoutRow>,
    properties: &mut BTreeMap<String, PropertyValue>,
    references: &References<'_>,
    edits: &mut Edits,
) {
    let (name, default) = &declared.fields[field_index];
    let hint = declared.hint(name);
    // A saved number outside the range shows clamped; the file keeps it
    // until the creator edits the field.
    let value = fitted_property(properties.get(name), default, hint)
        .map_or_else(|| default.clone(), std::borrow::Cow::into_owned);
    let mut edited = value.clone();
    let tip = row.and_then(|row| row.tip.as_deref());
    // `read_only = true` in the layout: shown, never edited here.
    let editable = !declared.read_only(field_index);
    ui.push_id(("declared-property", name), |ui| {
        ui.add_enabled_ui(editable, |ui| {
            ui_kit::with_row_tip(ui, tip, |ui| {
                field(ui, name, &mut edited, hint, references, edits);
            });
        });
    });
    if edited != value && editable {
        edits
            .dropped
            .extend(dropped_fields(name, properties.get(name), default));
        if &edited == default {
            properties.remove(name);
        } else {
            properties.insert(name.clone(), edited);
        }
        edits.changed = true;
    }
}

/// The saved fields of group `name` its declaration no longer has, as
/// `name.field`: writing the group leaves them out.
pub(in crate::scene_editor) fn dropped_fields(
    name: &str,
    saved: Option<&PropertyValue>,
    default: &PropertyValue,
) -> Vec<String> {
    match (saved, default) {
        (Some(PropertyValue::Group(saved)), PropertyValue::Group(declared)) => saved
            .keys()
            .filter(|field| !declared.contains_key(*field))
            .map(|field| format!("{name}.{field}"))
            .collect(),
        _ => Vec::new(),
    }
}

/// A group: a foldout with each field drawn as it is on its own, in the
/// order the script declares them.
fn group_field(
    ui: &mut egui::Ui,
    name: &str,
    fields: &mut BTreeMap<String, PropertyValue>,
    order: &[String],
    hints: &BTreeMap<String, PropertyHint>,
    references: &References<'_>,
    edits: &mut Edits,
) {
    let header = egui::CollapsingHeader::new(name)
        .id_salt(("script-group", name))
        .default_open(true)
        .show(ui, |ui| {
            for field_name in order {
                let Some(value) = fields.get_mut(field_name) else {
                    continue;
                };
                ui.push_id(("group-field", field_name), |ui| {
                    field(
                        ui,
                        field_name,
                        value,
                        hints.get(field_name),
                        references,
                        edits,
                    );
                });
            }
        });
    header
        .header_response
        .on_hover_text(Text::ScriptGroupTip.plain().replace("{name}", name));
}

fn unused_value(value: &PropertyValue) -> String {
    match value {
        PropertyValue::Number(value) => value.to_string(),
        PropertyValue::Bool(value) => value.to_string(),
        PropertyValue::Text(value) => value.clone(),
        PropertyValue::Vec3([x, y, z]) => format!("({x}, {y}, {z})"),
        PropertyValue::SensorRef(id) => id.clone(),
        PropertyValue::TextList(entries) => entries.join(", "),
        PropertyValue::NumberList(entries) => entries
            .iter()
            .map(f64::to_string)
            .collect::<Vec<_>>()
            .join(", "),
        PropertyValue::Curve(curve) => curve
            .keys
            .iter()
            .map(|key| format!("({}, {})", key.time, key.value))
            .collect::<Vec<_>>()
            .join(", "),
        PropertyValue::Group(fields) => fields
            .iter()
            .map(|(name, value)| format!("{name}: {}", unused_value(value)))
            .collect::<Vec<_>>()
            .join(", "),
        PropertyValue::ObjectList(entries)
        | PropertyValue::AssetList(entries)
        | PropertyValue::PrefabList(entries)
        | PropertyValue::SceneList(entries) => {
            let kind = ReferenceKind::of_list(value).expect("reference list");
            entries
                .iter()
                .map(|entry| entry.as_deref().unwrap_or_else(|| kind.empty().plain()))
                .collect::<Vec<_>>()
                .join(", ")
        }
        _ => {
            let (kind, id) = ReferenceKind::from_value(value).expect("reference value");
            id.unwrap_or_else(|| kind.empty().plain()).to_owned()
        }
    }
}

/// One declared field. A `hint` draws a range as a slider and a choice as a
/// dropdown.
pub(in crate::scene_editor) fn field(
    ui: &mut egui::Ui,
    name: &str,
    value: &mut PropertyValue,
    hint: Option<&PropertyHint>,
    references: &References<'_>,
    edits: &mut Edits,
) {
    match (value, hint) {
        (PropertyValue::Number(number), Some(&PropertyHint::Range { min, max })) => {
            ui_kit::property_row_with_label(ui, name, |ui, label| {
                range_field(ui, name, number, min, max).labelled_by(label);
            });
        }
        (PropertyValue::Text(text), Some(PropertyHint::Options(options))) => {
            ui_kit::property_row_with_label(ui, name, |ui, label| {
                choice_field(ui, name, text, options).labelled_by(label);
            });
        }
        (PropertyValue::Group(fields), Some(PropertyHint::Group { order, hints })) => {
            group_field(ui, name, fields, order, hints, references, edits);
        }
        (value, _) => plain_field(ui, name, value, references, edits),
    }
}

/// A number with a range: a slider with the number field beside it, both
/// limited to the range. A drag is stored once, when it ends, and Escape
/// during the drag puts the value back.
fn range_field(
    ui: &mut egui::Ui,
    name: &str,
    number: &mut f64,
    min: f64,
    max: f64,
) -> egui::Response {
    let id = ui.make_persistent_id(("script-range", name));
    let stored = ui
        .data_mut(|data| data.remove_temp::<(f64, f64, bool)>(id))
        .filter(|(baseline, _, _)| *baseline == *number);
    let dragging = stored.is_some();
    let (baseline, mut shown, mut cancelled) = stored.unwrap_or((*number, *number, false));
    let typed_width = 64.0;
    ui.spacing_mut().slider_width =
        (ui.available_width() - typed_width - ui.spacing().item_spacing.x).max(40.0);
    let slider = ui.add(
        egui::Slider::new(&mut shown, min..=max)
            .show_value(false)
            .text(""),
    );
    slider.widget_info(|| egui::WidgetInfo::slider(slider.enabled(), shown, name));
    component_field::remember_input(&slider);
    #[cfg(test)]
    component_field::remember_test_field(ui, Text::ScriptRangeSlider, slider.id);
    let pointer = slider.is_pointer_button_down_on();
    // egui ends a drag on Escape before the slider sees it, so a drag that
    // was under way last frame also counts.
    if (pointer || dragging)
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        cancelled = true;
    }
    if pointer {
        ui.data_mut(|data| {
            data.insert_temp(
                id,
                (
                    baseline,
                    if cancelled { baseline } else { shown },
                    cancelled,
                ),
            )
        });
    }
    let mut typed = *number;
    let speed = (max - min) / 200.0;
    let response = component_field::number(ui, &mut typed, Text::Value, speed, min..=max);
    if typed != *number {
        *number = typed;
    } else if !pointer && !cancelled && shown != *number {
        *number = shown;
    }
    response.union(slider)
}

/// A text with a fixed set of options: a dropdown.
fn choice_field(
    ui: &mut egui::Ui,
    name: &str,
    text: &mut String,
    options: &[String],
) -> egui::Response {
    let salt = format!("script-choice-{name}");
    let focus = combo_focus::ComboFocus::capture(ui, &salt);
    let mut selected = false;
    let response = egui::ComboBox::from_id_salt(&salt)
        .selected_text(text.as_str())
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for option in options {
                if ui
                    .selectable_label(text == option, option.as_str())
                    .clicked()
                {
                    if text != option {
                        text.clone_from(option);
                    }
                    selected = true;
                    ui.close();
                }
            }
        })
        .response;
    #[cfg(test)]
    component_field::remember_test_field(ui, Text::ScriptChoice, response.id);
    focus.restore(ui, &response, selected);
    response
}

fn plain_field(
    ui: &mut egui::Ui,
    name: &str,
    value: &mut PropertyValue,
    references: &References<'_>,
    edits: &mut Edits,
) {
    match value {
        PropertyValue::Number(number) => {
            ui_kit::property_row_with_label(ui, name, |ui, label| {
                component_field::number(ui, number, Text::Value, 0.1, -f64::MAX..=f64::MAX)
                    .labelled_by(label);
            });
        }
        PropertyValue::Bool(value) => {
            ui_kit::property_row_with_label(ui, name, |ui, label| {
                ui.checkbox(value, "").labelled_by(label);
            });
        }
        PropertyValue::Text(value) => {
            ui_kit::property_row_with_label(ui, name, |ui, label| {
                let width = ui.available_width();
                component_field::text(ui, value, |edit| {
                    edit.char_limit(rot_scene::MAX_PROPERTY_TEXT_BYTES)
                        .desired_width(width)
                })
                .labelled_by(label);
            });
        }
        PropertyValue::Vec3(values) => {
            ui_kit::vector_row(ui, name, |ui, axis, _| {
                let label = ui.label(["X", "Y", "Z"][axis]);
                component_field::number(
                    ui,
                    &mut values[axis],
                    Text::Value,
                    0.1,
                    -f64::MAX..=f64::MAX,
                )
                .labelled_by(label.id);
            });
        }
        PropertyValue::ObjectRef(_)
        | PropertyValue::AssetRef(_)
        | PropertyValue::PrefabRef(_)
        | PropertyValue::SceneRef(_)
        | PropertyValue::SoundRef(_) => {
            let (kind, id) = ReferenceKind::from_value(value).expect("reference value");
            let (chosen, reveal, sound) = ui_kit::property_row_with_label(ui, name, |ui, label| {
                reference_field(ui, (name, label), kind, id, references, true)
            });
            if let Some(id) = chosen {
                *value = kind.value(id, Some(value));
            }
            if let Some(reveal) = reveal {
                edits.reveal = Some(reveal);
            }
            if sound {
                edits.sound = Some(name.to_owned());
            }
        }
        // A group draws through its declaration's hint in `field`.
        PropertyValue::SensorRef(_) | PropertyValue::Group(_) => {}
        PropertyValue::TextList(entries) => list_field(ui, name, entries),
        PropertyValue::NumberList(entries) => number_list_field(ui, name, entries),
        PropertyValue::Curve(curve) => super::script_curve_field::curve_field(ui, name, curve),
        PropertyValue::ObjectList(_)
        | PropertyValue::AssetList(_)
        | PropertyValue::PrefabList(_)
        | PropertyValue::SceneList(_) => reference_list_field(ui, name, value, references, edits),
    }
}

/// A list of text: a row per entry with its text, Move Up, Move Down and
/// Remove Entry, then Add Entry.
fn list_field(ui: &mut egui::Ui, name: &str, entries: &mut Vec<String>) {
    list_rows(
        ui,
        name,
        None,
        entries,
        String::new,
        |ui, index, entry, label| {
            let width = ui.available_width();
            // Its own ID per entry: the rows are laid out alike, and a
            // shared ID would let one row drop another's typing.
            let id = ui.make_persistent_id(("list-entry", index));
            component_field::text_with_id(ui, id, entry, |edit| {
                edit.char_limit(rot_scene::MAX_PROPERTY_TEXT_BYTES)
                    .desired_width(width)
            })
            .labelled_by(label);
        },
    );
}

/// A list of numbers, with the same rows and buttons as a list of text.
fn number_list_field(ui: &mut egui::Ui, name: &str, entries: &mut Vec<f64>) {
    list_rows(
        ui,
        name,
        None,
        entries,
        || 0.0,
        |ui, _, entry, label| {
            component_field::number(ui, entry, Text::Value, 0.1, -f64::MAX..=f64::MAX)
                .labelled_by(label);
        },
    );
}

/// A list of references: each row has the picker a single reference of the
/// same kind uses; Add Entry appends an empty one.
fn reference_list_field(
    ui: &mut egui::Ui,
    name: &str,
    value: &mut PropertyValue,
    references: &References<'_>,
    edits: &mut Edits,
) {
    let Some(kind) = ReferenceKind::of_list(value) else {
        return;
    };
    let (PropertyValue::ObjectList(entries)
    | PropertyValue::AssetList(entries)
    | PropertyValue::PrefabList(entries)
    | PropertyValue::SceneList(entries)) = value
    else {
        return;
    };
    let label_width = (!entries.is_empty()).then(|| {
        let title = format!("{name} {}", entries.len());
        let font = egui::FontSelection::Default.resolve(ui.style());
        let measured = ui
            .painter()
            .layout_no_wrap(title, font, egui::Color32::PLACEHOLDER)
            .size()
            .x;
        (measured + ui_kit::tokens::SPACE_XS).min(ui_kit::label_column(ui))
    });
    list_rows(
        ui,
        name,
        label_width,
        entries,
        || None,
        |ui, index, entry, label| {
            let title = format!("{name} {}", index + 1);
            let (chosen, reveal, _) = reference_field_with(
                ui,
                (&title, label),
                kind,
                entry.as_deref(),
                references,
                false,
                (false, false, true),
            );
            if let Some(id) = chosen {
                *entry = id;
            }
            if reveal.is_some() {
                edits.reveal = reveal;
            }
        },
    );
}

/// The rows of a list property: per entry, its title (`name 1`, `name 2`),
/// Remove Entry, Move Down, Move Up and the field `entry` draws; then Add
/// Entry, which appends `new()`, up to the list limit.
fn list_rows<T>(
    ui: &mut egui::Ui,
    name: &str,
    label_width: Option<f32>,
    entries: &mut Vec<T>,
    new: impl FnOnce() -> T,
    mut entry: impl FnMut(&mut egui::Ui, usize, &mut T, egui::Id),
) {
    // A small button whose name for assistive tools is its action.
    let action = |ui: &mut egui::Ui, enabled: bool, glyph: &str, label: Text| {
        let response = ui
            .add_enabled(enabled, egui::Button::new(glyph).small())
            .on_hover_text(label.plain());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label.plain()));
        response.clicked()
    };
    let count = entries.len();
    let mut change = None;
    for (index, value) in entries.iter_mut().enumerate() {
        let title = format!("{name} {}", index + 1);
        let column = label_width.unwrap_or_else(|| ui_kit::label_column(ui));
        ui_kit::property_row_with_label_width(ui, &title, column, |ui, label| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if action(ui, true, "\u{00d7}", Text::ListRemoveEntry) {
                    change = Some((index, None));
                }
                if action(ui, index + 1 < count, "\u{2193}", Text::ListMoveDown) {
                    change = Some((index, Some(index + 1)));
                }
                if action(ui, index > 0, "\u{2191}", Text::ListMoveUp) {
                    change = Some((index, Some(index - 1)));
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.push_id(("list-entry-field", index), |ui| {
                        entry(ui, index, value, label);
                    });
                });
            });
        });
    }
    match change {
        Some((index, Some(other))) => entries.swap(index, other),
        Some((index, None)) => {
            entries.remove(index);
        }
        None => {}
    }
    let room = count < rot_scene::MAX_PROPERTY_LIST_ENTRIES;
    if ui
        .add_enabled(
            room,
            egui::Button::new(format!("{} ({name})", Text::ListAddEntry.plain())),
        )
        .on_disabled_hover_text(Text::ListFull.plain())
        .clicked()
    {
        entries.push(new());
    }
    if change.is_some() || entries.len() != count {
        component_field::note(ui, Text::Value);
    }
}

pub(in crate::scene_editor) fn reference_field(
    ui: &mut egui::Ui,
    (name, label): (&str, egui::Id),
    kind: ReferenceKind,
    current: Option<&str>,
    references: &References<'_>,
    allow_edit_sound: bool,
) -> (Option<Option<String>>, Option<Reveal>, bool) {
    reference_field_with(
        ui,
        (name, label),
        kind,
        current,
        references,
        allow_edit_sound,
        (true, false, true),
    )
}

/// A reference field for several objects: `current` is `None` while their
/// targets differ, which the field shows as Mixed. Returns the pick.
pub(in crate::scene_editor) fn shared_reference_field(
    ui: &mut egui::Ui,
    (name, label): (&str, egui::Id),
    kind: ReferenceKind,
    current: Option<Option<&str>>,
    references: &References<'_>,
) -> Option<Option<String>> {
    let (chosen, _, _) = reference_field_with(
        ui,
        (name, label),
        kind,
        current.flatten(),
        references,
        false,
        (true, current.is_none(), true),
    );
    chosen
}

/// A reference that is always set, so the picker has no empty choice.
/// `current` is `None` while several objects differ. Returns the pick and
/// what to reveal.
pub(in crate::scene_editor) fn required_reference_field(
    ui: &mut egui::Ui,
    (name, label): (&str, egui::Id),
    kind: ReferenceKind,
    current: Option<&str>,
    references: &References<'_>,
) -> (Option<String>, Option<Reveal>) {
    let (chosen, reveal, _) = reference_field_with(
        ui,
        (name, label),
        kind,
        current,
        references,
        false,
        (true, current.is_none(), false),
    );
    (chosen.flatten(), reveal)
}

/// The object a Play Check looks at. It starts unset and has no empty choice;
/// an ID that is not in `references` shows as Missing and stays until another
/// object is chosen.
pub(in crate::scene_editor) fn checked_object_field(
    ui: &mut egui::Ui,
    (name, label): (&str, egui::Id),
    current: Option<&str>,
    references: &References<'_>,
) -> (Option<String>, Option<Reveal>) {
    let (chosen, reveal, _) = reference_field_with(
        ui,
        (name, label),
        ReferenceKind::Object,
        current,
        references,
        false,
        (true, false, false),
    );
    (chosen.flatten(), reveal)
}

/// A reference field; a list row leaves out the kind icon, which its
/// heading row already implies, to leave room for the target's name
/// beside the row's buttons.
fn reference_field_with(
    ui: &mut egui::Ui,
    (name, label): (&str, egui::Id),
    kind: ReferenceKind,
    current: Option<&str>,
    references: &References<'_>,
    allow_edit_sound: bool,
    (icon, mixed, can_be_empty): (bool, bool, bool),
) -> (Option<Option<String>>, Option<Reveal>, bool) {
    let display = current.and_then(|id| references.label(kind, id));
    let missing = current
        .filter(|_| display.is_none())
        .map(|id| format!("{} ({id})", Text::AssetMissing.plain()));
    let title = if mixed {
        Text::ComponentMixed.plain()
    } else {
        display
            .map(|name| leaf(kind, name))
            .or(missing.as_deref())
            .unwrap_or_else(|| kind.empty().plain())
    };
    if icon {
        let icon_size = ui_kit::tokens::ICON;
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(icon_size, icon_size), egui::Sense::hover());
        kind.icon().paint(
            ui.painter(),
            rect.center(),
            egui::Stroke::new(1.0, editor_theme::colors(ui).secondary),
        );
    }
    let picker_width = ui_kit::tokens::CONTROL_HEIGHT;
    let reserved = picker_width + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x;
    let width = (ui.available_width() - reserved).max(1.0);
    let target = ui
        .add_sized(
            egui::vec2(width, picker_width),
            egui::Button::new(title).truncate(),
        )
        .labelled_by(label);
    let reveal_name = display.map(|display| {
        Text::ScriptRevealReference
            .plain()
            .replace("{name}", leaf(kind, display))
    });
    if let Some(name) = reveal_name.as_deref().or(missing.as_deref()) {
        target
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, target.enabled(), name));
    }
    let target = if let Some(hover) = display.or(missing.as_deref()) {
        target.on_hover_text(hover)
    } else {
        target
    };
    let reveal = if target.clicked() && display.is_some() {
        current.and_then(|id| match kind {
            ReferenceKind::Object => Some(Reveal::Object(id.into())),
            // A scene is a project file, not an asset in the Assets panel.
            ReferenceKind::Scene => None,
            _ => Some(Reveal::Asset(id.into())),
        })
    } else {
        None
    };

    let mut chosen = drop_reference(ui, &target, kind, references).map(Some);
    let mut edit_sound = false;
    let combo_focus = combo_focus::ComboFocus::capture(ui, "reference-picker");
    let picker = egui::ComboBox::from_id_salt("reference-picker")
        .width(picker_width)
        .selected_text("")
        .show_ui(ui, |ui| {
            if can_be_empty
                && ui
                    .selectable_label(!mixed && current.is_none(), kind.empty().plain())
                    .clicked()
            {
                chosen = Some(None);
                ui.close();
            }
            if allow_edit_sound
                && matches!(kind, ReferenceKind::Sound)
                && current.is_some()
                && ui.button(Text::ScriptEditCue.plain()).clicked()
            {
                edit_sound = true;
                ui.close();
            }
            let id = ui.scope_id().with("reference-search");
            let mut filter = ui
                .data(|data| data.get_temp::<String>(id))
                .unwrap_or_default();
            let width = ui.available_width();
            ui.add(
                egui::TextEdit::singleline(&mut filter)
                    .hint_text(Text::ScriptSearchReferences.plain())
                    .desired_width(width),
            );
            egui::ScrollArea::vertical()
                .max_height(280.0)
                .show(ui, |ui| {
                    let filter = filter.to_lowercase();
                    for (id, label) in references.choices(kind) {
                        if (label.to_lowercase().contains(&filter) || id.contains(&filter))
                            && ui
                                .selectable_label(current == Some(id), label)
                                .on_hover_text(id)
                                .clicked()
                        {
                            chosen = Some(Some(id.to_owned()));
                            ui.close();
                        }
                    }
                });
            ui.data_mut(|data| data.insert_temp(id, filter));
        })
        .response;
    combo_focus.restore(ui, &picker, chosen.is_some() || edit_sound);
    let picker_label = Text::ScriptPickReference.plain().replace("{name}", name);
    picker.on_hover_text(&picker_label).widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::ComboBox, ui.is_enabled(), &picker_label)
    });
    (chosen, reveal, edit_sound)
}

fn leaf(kind: ReferenceKind, label: &str) -> &str {
    if matches!(kind, ReferenceKind::Object) {
        label
    } else {
        label.rsplit('/').next().unwrap_or(label)
    }
}

fn drop_reference(
    ui: &egui::Ui,
    target: &egui::Response,
    kind: ReferenceKind,
    references: &References<'_>,
) -> Option<String> {
    if !target.enabled() {
        return None;
    }
    if matches!(kind, ReferenceKind::Object) {
        let hovered = target.dnd_hover_payload::<HierarchyDrag>()?;
        if hovered.revision != references.revision
            || references.label(kind, &hovered.object_id).is_none()
        {
            return None;
        }
        ui.painter().rect_stroke(
            target.rect,
            3.0,
            egui::Stroke::new(1.0, editor_theme::colors(ui).accent),
            egui::StrokeKind::Inside,
        );
        return target
            .dnd_release_payload::<HierarchyDrag>()
            .map(|drag| drag.object_id.clone());
    }
    let hovered = target.dnd_hover_payload::<AssetDrag>()?;
    let id = hovered.reference_id(references.assets, kind)?;
    references.label(kind, id)?;
    AssetDrag::released(ui, target).map(|_| id.to_owned())
}

pub(in crate::scene_editor) fn tags(ui: &mut egui::Ui, object: &mut ObjectNode) {
    ui_kit::property_row_with_label(ui, Text::ObjectTags.plain(), |ui, label| {
        let mut added = String::new();
        let width = ui.available_width();
        component_field::text(ui, &mut added, |edit| {
            edit.hint_text(Text::ObjectAddTag.plain())
                .char_limit(128)
                .desired_width(width)
        })
        .labelled_by(label)
        .on_hover_text(Text::ObjectTagsTip.plain());
        let added = added.trim();
        if !added.is_empty() && !object.tags.iter().any(|tag| tag == added) {
            object.tags.push(added.to_owned());
            component_field::note(ui, Text::ObjectTags);
        }
    });
    if !object.tags.is_empty() {
        ui.horizontal_wrapped(|ui| {
            let mut remove = None;
            for (index, tag) in object.tags.iter().enumerate() {
                let action = Text::ObjectRemoveTag.plain().replace("{tag}", tag);
                if ui
                    .button(format!("{tag} ×"))
                    .on_hover_text(action)
                    .clicked()
                {
                    remove = Some(index);
                }
            }
            if let Some(index) = remove {
                object.tags.remove(index);
                component_field::note(ui, Text::ObjectTags);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One focused frame of the list editor with these events.
    fn frame(ctx: &egui::Context, entries: &mut Vec<String>, events: Vec<egui::Event>) {
        let mut output = ctx.run_ui(
            egui::RawInput {
                events,
                focused: true,
                ..Default::default()
            },
            |ui| list_field(ui, "lines", entries),
        );
        output.textures_delta.clear();
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn typing_in_one_list_entry_changes_only_that_entry() {
        let original = vec!["Hello".to_owned(), "Mind the gap".to_owned(), String::new()];
        // Walk focus through the editor. Wherever a text field has it, typing
        // and Enter must change exactly that entry; a button may add, remove
        // or reorder, which is not what this test is about.
        let mut typed_into = Vec::new();
        for stops in 1..=16 {
            let ctx = egui::Context::default();
            let mut entries = original.clone();
            frame(&ctx, &mut entries, Vec::new());
            for _ in 0..stops {
                frame(&ctx, &mut entries, vec![key(egui::Key::Tab)]);
            }
            if !ctx.text_edit_focused() {
                continue;
            }
            frame(&ctx, &mut entries, vec![egui::Event::Text("Z".into())]);
            frame(&ctx, &mut entries, vec![egui::Event::Text("z".into())]);
            assert_eq!(
                entries, original,
                "nothing is stored before the field is left"
            );
            frame(&ctx, &mut entries, vec![key(egui::Key::Enter)]);
            frame(&ctx, &mut entries, Vec::new());
            let changed: Vec<_> = (0..3)
                .filter(|&index| entries[index] != original[index])
                .collect();
            assert_eq!(changed.len(), 1, "stop {stops}: {entries:?}");
            assert!(
                entries[changed[0]].contains("Zz"),
                "stop {stops}: {entries:?}"
            );
            typed_into.push(changed[0]);
        }
        typed_into.sort_unstable();
        typed_into.dedup();
        assert_eq!(typed_into, [0, 1, 2], "every entry can be typed into");
    }

    #[test]
    fn the_scene_picker_lists_the_project_s_saved_scenes() {
        let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        let project = tempfile::Builder::new()
            .prefix("scene-picker-")
            .tempdir_in(tmp.canonicalize().unwrap())
            .unwrap();
        for file in [
            "hub.scene.json",
            "Room B.scene.json",
            "notes.json",
            ".hidden.scene.json",
        ] {
            std::fs::write(project.path().join(file), "{}").unwrap();
        }
        std::fs::create_dir(project.path().join("folder.scene.json")).unwrap();
        let mut scenes = SceneFiles::default();
        scenes.refresh(Some(project.path()), false);
        assert_eq!(scenes.files(), ["Room B.scene.json", "hub.scene.json"]);
        std::fs::write(project.path().join("added.scene.json"), "{}").unwrap();
        scenes.refresh(Some(project.path()), false);
        assert_eq!(
            scenes.files().len(),
            2,
            "read again at most every two seconds"
        );
        scenes.refresh(Some(project.path()), true);
        assert_eq!(scenes.files().len(), 3);

        let audio = Default::default();
        let references = References {
            revision: 0,
            audio: &audio,
            objects: &[],
            assets: None,
            prefabs: &BTreeMap::new(),
            materials: &BTreeMap::new(),
            scenes: scenes.files(),
        };
        assert_eq!(
            references.choices(ReferenceKind::Scene),
            [
                ("Room B.scene.json", "Room B.scene.json"),
                ("added.scene.json", "added.scene.json"),
                ("hub.scene.json", "hub.scene.json"),
            ]
        );
        assert_eq!(
            references.label(ReferenceKind::Scene, "hub.scene.json"),
            Some("hub.scene.json")
        );
        assert_eq!(
            references.label(ReferenceKind::Scene, "gone.scene.json"),
            None
        );
        let value = PropertyValue::SceneRef(None);
        assert!(matches!(
            ReferenceKind::from_value(&value),
            Some((ReferenceKind::Scene, None))
        ));
        assert_eq!(
            ReferenceKind::Scene.value(Some("hub.scene.json".into()), None),
            PropertyValue::SceneRef(Some("hub.scene.json".into()))
        );
        assert_eq!(ReferenceKind::Scene.empty().plain(), "None (Scene)");
    }

    #[test]
    fn a_number_list_has_the_same_rows_buttons_and_limit() {
        let draw = |ctx: &egui::Context, entries: &mut Vec<f64>, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    let mut value = PropertyValue::NumberList(entries.clone());
                    let mut edits = Edits {
                        changed: false,
                        reveal: None,
                        sound: None,
                        dropped: Vec::new(),
                    };
                    let audio = Default::default();
                    let references = References {
                        revision: 0,
                        audio: &audio,
                        objects: &[],
                        assets: None,
                        prefabs: &BTreeMap::new(),
                        materials: &BTreeMap::new(),
                        scenes: &[],
                    };
                    field(ui, "steps", &mut value, None, &references, &mut edits);
                    let PropertyValue::NumberList(edited) = value else {
                        panic!("a number list stays a number list");
                    };
                    *entries = edited;
                },
            );
            output.textures_delta.clear();
            output
        };
        let ctx = egui::Context::default();
        let mut entries = vec![1.0, 2.0, 3.0];
        let output = draw(&ctx, &mut entries, Vec::new());
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect();
        for label in ["steps 1", "steps 2", "steps 3", "Add Entry (steps)"] {
            assert!(
                labels.iter().any(|text| text == label),
                "{label}: {labels:?}"
            );
        }
        // Enter on each button in turn, from a fresh list each time.
        let mut outcomes = std::collections::BTreeSet::new();
        for stops in 1..=16 {
            let ctx = egui::Context::default();
            let mut entries = vec![1.0, 2.0, 3.0];
            draw(&ctx, &mut entries, Vec::new());
            for _ in 0..stops {
                draw(&ctx, &mut entries, vec![key(egui::Key::Tab)]);
            }
            if ctx.text_edit_focused() {
                continue;
            }
            draw(&ctx, &mut entries, vec![key(egui::Key::Enter)]);
            draw(&ctx, &mut entries, Vec::new());
            outcomes.insert(format!("{entries:?}"));
        }
        for expected in [
            "[1.0, 2.0, 3.0, 0.0]",
            "[2.0, 3.0]",
            "[1.0, 3.0]",
            "[1.0, 2.0]",
            "[2.0, 1.0, 3.0]",
            "[1.0, 3.0, 2.0]",
        ] {
            assert!(
                outcomes.contains(expected),
                "{expected} missing from {outcomes:?}"
            );
        }
        let ctx = egui::Context::default();
        let mut full = vec![0.0; rot_scene::MAX_PROPERTY_LIST_ENTRIES];
        for _ in 0..(rot_scene::MAX_PROPERTY_LIST_ENTRIES * 4 + 4) {
            draw(&ctx, &mut full, vec![key(egui::Key::Tab)]);
            if !ctx.text_edit_focused() {
                draw(&ctx, &mut full, vec![key(egui::Key::Enter)]);
            }
            assert!(full.len() <= rot_scene::MAX_PROPERTY_LIST_ENTRIES);
        }
        assert_eq!(
            unused_value(&PropertyValue::NumberList(vec![0.5, 2.0])),
            "0.5, 2"
        );
    }

    #[test]
    fn a_reference_list_shows_a_picker_per_entry_and_adds_empty_entries() {
        let object: ObjectNode = serde_json::from_value(serde_json::json!({
            "id": "a", "name": "Alpha", "enabled": true, "parent": null,
            "transform": {"translation":[0.0,0.0,0.0],"rotation":[0.0,0.0,0.0],"scale":[1.0,1.0,1.0]},
            "components": []
        }))
        .unwrap();
        let objects = [object];
        let audio = Default::default();
        let references = References {
            revision: 0,
            audio: &audio,
            objects: &objects,
            assets: None,
            prefabs: &BTreeMap::new(),
            materials: &BTreeMap::new(),
            scenes: &[],
        };
        let draw = |ctx: &egui::Context, value: &mut PropertyValue, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    let mut edits = Edits {
                        changed: false,
                        reveal: None,
                        sound: None,
                        dropped: Vec::new(),
                    };
                    field(ui, "stops", value, None, &references, &mut edits);
                },
            );
            output.textures_delta.clear();
            output
        };
        let ctx = egui::Context::default();
        let mut value = PropertyValue::ObjectList(vec![Some("a".into()), None]);
        let output = draw(&ctx, &mut value, Vec::new());
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect();
        for label in [
            "stops 1",
            "Alpha",
            "stops 2",
            Text::ScriptNoneObject.plain(),
            "Add Entry (stops)",
        ] {
            assert!(
                labels.iter().any(|text| text == label),
                "{label}: {labels:?}"
            );
        }
        // Enter on each button in turn adds, removes and reorders.
        let mut outcomes = std::collections::BTreeSet::new();
        for stops in 1..=20 {
            let ctx = egui::Context::default();
            let mut value = PropertyValue::ObjectList(vec![Some("a".into()), None]);
            draw(&ctx, &mut value, Vec::new());
            for _ in 0..stops {
                draw(&ctx, &mut value, vec![key(egui::Key::Tab)]);
            }
            if ctx.text_edit_focused() {
                continue;
            }
            draw(&ctx, &mut value, vec![key(egui::Key::Enter)]);
            draw(&ctx, &mut value, Vec::new());
            outcomes.insert(format!("{value:?}"));
        }
        for expected in [
            r#"ObjectList([Some("a"), None, None])"#,
            r#"ObjectList([None])"#,
            r#"ObjectList([Some("a")])"#,
            r#"ObjectList([None, Some("a")])"#,
        ] {
            assert!(
                outcomes.contains(expected),
                "{expected} missing from {outcomes:?}"
            );
        }
        assert_eq!(
            unused_value(&PropertyValue::ObjectList(vec![Some("a".into()), None])),
            format!("a, {}", Text::ScriptNoneObject.plain())
        );
    }

    #[test]
    fn reference_list_leaves_room_for_short_target_names() {
        let long = "The waypoint beyond the long narrow gallery on the far side of the courtyard";
        let targets = [
            ("west", "West Post"),
            ("north", "North Post"),
            ("east", "East Post"),
            ("south", "South Post"),
            ("gallery", long),
        ];
        let objects: [ObjectNode; 5] = targets.map(|(id, name)| {
            serde_json::from_value(serde_json::json!({
                "id":id,"name":name,"enabled":true,"parent":null,
                "transform":{"translation":[0.0,0.0,0.0],"rotation":[0.0,0.0,0.0],"scale":[1.0,1.0,1.0]},
                "components":[]
            })).unwrap()
        });
        let references = References {
            revision: 0,
            audio: &Default::default(),
            objects: &objects,
            assets: None,
            prefabs: &BTreeMap::new(),
            materials: &BTreeMap::new(),
            scenes: &[],
        };
        let original = PropertyValue::ObjectList(
            targets
                .iter()
                .map(|(id, _)| Some((*id).into()))
                .chain([Some("removed-authored-waypoint".into())])
                .collect(),
        );
        let missing = format!("{} (removed-authored-waypoint)", Text::AssetMissing.plain());
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.enable_accesskit();
        for (width, expect_full_names) in [(320.0, true), (250.0, false)] {
            let mut value = original.clone();
            let mut right = 0.0;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 320.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    ui.set_width(width);
                    right = ui.max_rect().right();
                    let mut edits = Edits {
                        changed: false,
                        reveal: None,
                        sound: None,
                        dropped: Vec::new(),
                    };
                    field(ui, "stops", &mut value, None, &references, &mut edits);
                    assert!(!edits.changed);
                },
            );
            output.textures_delta.clear();
            let text = |name: &str| {
                output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if text.galley.text() == name => Some(text),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing {name:?} at width {width}"))
            };
            for (_, name) in targets {
                let text = text(name);
                assert!(
                    text.pos.x + text.galley.rect.right() <= right + 1.0,
                    "{name:?} overflows at width {width}"
                );
                if expect_full_names && name != long {
                    assert!(
                        !text.galley.elided,
                        "{name} should fit at row width {width}, with {} available to its text",
                        text.galley.job.wrap.max_width,
                    );
                }
            }
            let missing_text = text(&missing);
            assert!(missing_text.pos.x + missing_text.galley.rect.right() <= right + 1.0);
            let accessibility = output.platform_output.accesskit_update.unwrap();
            assert!(accessibility.nodes.iter().any(|(_, node)| {
                node.role() == egui::accesskit::Role::Button
                    && node.label() == Some(missing.as_str())
            }));
            assert!(text(long).galley.elided);
            assert_eq!(value, original);
        }
    }

    #[test]
    fn the_list_buttons_add_remove_and_reorder() {
        // Enter on each button in turn, from a fresh list each time.
        let original = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        let mut outcomes = std::collections::BTreeSet::new();
        for stops in 1..=16 {
            let ctx = egui::Context::default();
            let mut entries = original.clone();
            frame(&ctx, &mut entries, Vec::new());
            for _ in 0..stops {
                frame(&ctx, &mut entries, vec![key(egui::Key::Tab)]);
            }
            if ctx.text_edit_focused() {
                continue;
            }
            frame(&ctx, &mut entries, vec![key(egui::Key::Enter)]);
            frame(&ctx, &mut entries, Vec::new());
            outcomes.insert(entries.join(""));
        }
        for expected in ["abc", "bc", "ac", "ab", "bac", "acb"] {
            assert!(
                outcomes.contains(expected),
                "{expected} missing from {outcomes:?}"
            );
        }
        // Add Entry appends an empty one; a full list cannot grow.
        assert!(outcomes.iter().all(|list| list.len() <= 3), "{outcomes:?}");
        let ctx = egui::Context::default();
        let mut full = vec![String::new(); rot_scene::MAX_PROPERTY_LIST_ENTRIES];
        for _ in 0..(rot_scene::MAX_PROPERTY_LIST_ENTRIES * 4 + 4) {
            frame(&ctx, &mut full, vec![key(egui::Key::Tab)]);
            if !ctx.text_edit_focused() {
                frame(&ctx, &mut full, vec![key(egui::Key::Enter)]);
            }
            assert!(full.len() <= rot_scene::MAX_PROPERTY_LIST_ENTRIES);
        }
    }
}
