//! Bounded embedded source/property working copies. Session owns authored data.
mod clip_cache;
#[cfg(test)]
mod command_catalog;
mod hud_activation;
mod input_recording;
mod open_parts;
mod play_start;
mod simulate;
use crate::strings::Text;
#[cfg(test)]
use command_catalog::{command_claim, command_clicked, command_field_focus, command_key};
pub(crate) use input_recording::RecordingArm;
use input_recording::{InputRecording, RecordingSettings};
pub(crate) use open_parts::OpenPart;
pub(crate) use play_start::PlayStart;
use simulate::StartFrom;
mod runtime_commands;
mod runtime_debug;
pub(crate) use runtime_debug::node_wire;
mod runtime_input;
mod runtime_state;
#[cfg(test)]
use command_catalog::CommandDraft;
#[cfg(test)]
mod kinematic;
mod spatial_feedback;
use eframe::egui;
use rot_scene::BindingTarget;
#[cfg(test)]
use rot_scene::{BehaviorBinding, BehaviorSource, PropertyValue, Session, StateValue};
#[cfg(test)]
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
#[cfg(test)]
use std::ops::Range;

#[cfg(test)]
fn fingerprint(value: &impl Serialize) -> String {
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(value).expect("finite authored values"))
    )
}
fn play_failure(operation: Operation) -> Text {
    match operation {
        Operation::Reset | Operation::Play => Text::PlayStartFailed,
        Operation::Pause => Text::PlayPauseFailed,
        Operation::Step => Text::PlayStepFailed,
        Operation::Invalidate => Text::PlayRefreshFailed,
        Operation::Stop => Text::PlayStopFailed,
        Operation::Command => Text::PlayCommandFailed,
    }
}

#[cfg(test)]
fn annotated_template(source_id: &str, api: u32, template: &str) -> Result<String, String> {
    let hint = crate::behavior_files::annotation_hint_for_api(source_id, api)
        .map_err(|error| error.to_string())?;
    let hint = if api == rot_behavior::LIFECYCLE_HOST_API_VERSION {
        hint.replace("@param transform ", "@param object ")
    } else {
        hint
    };
    let annotations = hint
        .lines()
        .map(|line| format!("    {line}\n"))
        .collect::<String>();
    let property_class =
        crate::behavior_files::source_class_name(source_id).map_err(|error| error.to_string())?;
    let template = if api == rot_behavior::LIFECYCLE_HOST_API_VERSION {
        template.replacen("    initialize = function",
            &format!("    ---@param props {property_class}\n    ---@param host RotLifecycleHost\n    ---@return RotLifecycleUpdate\n    initialize = function"),1)
            .replacen("    command = function",
            &format!("    ---@param name string\n    ---@param args table<string,RotStateValue>\n    ---@param props {property_class}\n    ---@param host RotLifecycleHost\n    ---@return RotLifecycleUpdate\n    command = function"),1)
    } else {
        template.to_owned()
    };
    Ok(template.replacen(
        "    update = function",
        &format!("{annotations}    update = function"),
        1,
    ))
}
// Reject a complete oversized insertion, restoring a selection replaced by it.
// Backups are allocated only for an actual deletion, never an idle source frame.
#[cfg(test)]
struct ByteBuffer<'a> {
    text: &'a mut String,
    limit: usize,
    rejected: &'a mut bool,
    removed: Option<(egui::text::CharIndex, String)>,
}
#[cfg(test)]
impl egui::TextBuffer for ByteBuffer<'_> {
    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<ByteBuffer<'static>>()
    }
    fn is_mutable(&self) -> bool {
        true
    }
    fn as_str(&self) -> &str {
        self.text
    }
    fn insert_text(&mut self, text: &str, index: egui::text::CharIndex) -> usize {
        if self.text.len().saturating_add(text.len()) > self.limit {
            if let Some((at, removed)) = self.removed.take() {
                egui::TextBuffer::insert_text(self.text, &removed, at);
            }
            *self.rejected = true;
            return 0;
        }
        self.removed = None;
        egui::TextBuffer::insert_text(self.text, text, index)
    }
    fn delete_char_range(&mut self, range: Range<egui::text::CharIndex>) {
        self.removed = Some((
            range.start,
            egui::TextBuffer::char_range(self.text, range.clone()).to_string(),
        ));
        egui::TextBuffer::delete_char_range(self.text, range);
    }
}
#[cfg(test)]
fn text(ui: &mut egui::Ui, value: &mut String, limit: usize) -> egui::Response {
    let id = ui.next_auto_id();
    text_with_id(ui, value, limit, id)
}
#[cfg(test)]
pub(super) fn text_with_id(
    ui: &mut egui::Ui,
    value: &mut String,
    limit: usize,
    id: egui::Id,
) -> egui::Response {
    let mut rejected = false;
    let response = ui.add(
        egui::TextEdit::singleline(&mut ByteBuffer {
            text: value,
            limit,
            rejected: &mut rejected,
            removed: None,
        })
        .id(id)
        .interactive(ui.is_enabled()),
    );
    if rejected {
        ui.colored_label(
            ui.visuals().error_fg_color,
            format!("Insertion rejected: maximum {limit} UTF-8 bytes; previous text preserved."),
        );
    }
    response
}
#[cfg(test)]
fn scroll_line(
    ui: &mut egui::Ui,
    output: &mut egui::text_edit::TextEditOutput,
    text: &str,
    line: u32,
) {
    let index = text
        .split_inclusive('\n')
        .take(line.saturating_sub(1) as usize)
        .map(|line| line.chars().count())
        .sum::<usize>();
    let cursor = egui::text::CCursor::new(egui::text::CharIndex(index));
    output
        .state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(cursor)));
    output.state.clone().store(ui.ctx(), output.response.id);
    ui.scroll_to_rect(
        output
            .galley
            .pos_from_cursor(cursor)
            .translate(output.galley_pos.to_vec2()),
        Some(egui::Align::Center),
    );
}
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(super) enum ValueDraft {
    Number(String),
    Bool(bool),
    Text(String),
    Vec3([String; 3]),
    ObjectRef(Option<String>),
    AssetRef(Option<String>),
    SoundRef {
        asset_id: Option<String>,
        gain: String,
    },
}
#[cfg(test)]
impl From<&PropertyValue> for ValueDraft {
    fn from(value: &PropertyValue) -> Self {
        match value {
            PropertyValue::Number(n) => Self::Number(n.to_string()),
            PropertyValue::Bool(b) => Self::Bool(*b),
            PropertyValue::Text(s) => Self::Text(s.clone()),
            // The legacy draft has no list editor: shown joined, read as text.
            PropertyValue::TextList(entries) => Self::Text(entries.join("\n")),
            PropertyValue::ObjectList(entries)
            | PropertyValue::AssetList(entries)
            | PropertyValue::PrefabList(entries)
            | PropertyValue::SceneList(entries) => Self::Text(
                entries
                    .iter()
                    .map(|entry| entry.as_deref().unwrap_or_default())
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            PropertyValue::NumberList(entries) => Self::Text(
                entries
                    .iter()
                    .map(f64::to_string)
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            PropertyValue::Vec3(v) => Self::Vec3(v.map(|n| n.to_string())),
            // The legacy draft has no curve editor: shown as its saved text.
            PropertyValue::Curve(curve) => {
                Self::Text(serde_json::to_string(curve).unwrap_or_default())
            }
            PropertyValue::Group(fields) => {
                Self::Text(serde_json::to_string(fields).unwrap_or_default())
            }
            PropertyValue::ObjectRef(id) => Self::ObjectRef(id.clone()),
            PropertyValue::SensorRef(id) => Self::ObjectRef(Some(id.clone())),
            PropertyValue::PrefabRef(id)
            | PropertyValue::AssetRef(id)
            | PropertyValue::SceneRef(id) => Self::AssetRef(id.clone()),
            PropertyValue::SoundRef(sound) => Self::SoundRef {
                asset_id: sound.asset_id.clone(),
                gain: sound.gain.to_string(),
            },
        }
    }
}
#[cfg(test)]
pub(super) fn state_property(value: &StateValue) -> PropertyValue {
    match value {
        StateValue::Number(value) => PropertyValue::Number(*value),
        StateValue::Bool(value) => PropertyValue::Bool(*value),
        StateValue::Text(value) => PropertyValue::Text(value.clone()),
        StateValue::Vec3(value) => PropertyValue::Vec3(*value),
    }
}
#[cfg(test)]
impl ValueDraft {
    pub(super) fn state(&self) -> Result<StateValue, String> {
        match self.parse()? {
            PropertyValue::Number(value) => Ok(StateValue::Number(value)),
            PropertyValue::Bool(value) => Ok(StateValue::Bool(value)),
            PropertyValue::Text(value) => Ok(StateValue::Text(value)),
            PropertyValue::Vec3(value) => Ok(StateValue::Vec3(value)),
            _ => Err("State fields support Number, Bool, Text and Vec3.".into()),
        }
    }
    fn parse(&self) -> Result<PropertyValue, String> {
        let number = |text: &str| {
            text.trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or_else(|| {
                    "Enter finite property numbers; unapplied text is preserved.".to_string()
                })
        };
        let value = match self {
            Self::Number(n) => PropertyValue::Number(number(n)?),
            Self::Bool(b) => PropertyValue::Bool(*b),
            Self::Text(s) => PropertyValue::Text(s.clone()),
            Self::Vec3(v) => PropertyValue::Vec3([number(&v[0])?, number(&v[1])?, number(&v[2])?]),
            Self::ObjectRef(id) => PropertyValue::ObjectRef(id.clone()),
            Self::AssetRef(id) => PropertyValue::AssetRef(id.clone()),
            Self::SoundRef { asset_id, gain } => PropertyValue::SoundRef(rot_scene::SoundRef {
                asset_id: asset_id.clone(),
                gain: number(gain)?,
                playback: Default::default(),
            }),
        };
        value.validate().map_err(|error| error.to_string())?;
        Ok(value)
    }
    pub(super) fn validate_draft(&self, original: &PropertyValue) -> bool {
        match (self, original) {
            (Self::Number(s), PropertyValue::Number(_)) => s.len() <= 128,
            (Self::Bool(_), PropertyValue::Bool(_)) => true,
            (Self::Text(s), PropertyValue::Text(_)) => {
                s.len() <= rot_scene::MAX_PROPERTY_TEXT_BYTES
            }
            (Self::Vec3(v), PropertyValue::Vec3(_)) => v.iter().all(|s| s.len() <= 128),
            (Self::ObjectRef(id), PropertyValue::ObjectRef(_))
            | (Self::AssetRef(id), PropertyValue::AssetRef(_)) => id.as_ref().is_none_or(|id| {
                !id.is_empty()
                    && id.len() <= 128
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
            }),
            (Self::SoundRef { asset_id, gain }, PropertyValue::SoundRef(_)) => {
                gain.len() <= 128
                    && Self::AssetRef(asset_id.clone())
                        .validate_draft(&PropertyValue::AssetRef(None))
            }
            _ => false,
        }
    }
}
#[cfg(test)]
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceDraft {
    id: String,
    base_hash: String,
    label: String,
    language: String,
    api: String,
    text: String,
}
#[cfg(test)]
impl SourceDraft {
    fn parsed(&self) -> Result<BehaviorSource, String> {
        let source = BehaviorSource {
            label: (!self.label.is_empty()).then(|| self.label.clone()),
            language_id: self.language.clone(),
            host_api_version: self.api.trim().parse().map_err(|_| {
                "Host API must be a positive integer; source draft preserved.".to_string()
            })?,
            text: self.text.clone(),
        };
        source.validate().map_err(|error| error.to_string())?;
        Ok(source)
    }
}
#[cfg(test)]
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PropertyDraft {
    binding: String,
    name: String,
    base_hash: String,
    value: ValueDraft,
    #[serde(default)]
    state_default: bool,
}
#[cfg(test)]
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StateAddDraft {
    binding: String,
    revision: u64,
    base_hash: String,
    source_hash: Option<String>,
    name: String,
    kind: usize,
}
#[cfg(test)]
impl StateAddDraft {
    fn value(&self) -> StateValue {
        match self.kind {
            0 => StateValue::Number(0.0),
            1 => StateValue::Bool(false),
            2 => StateValue::Text(String::new()),
            _ => StateValue::Vec3([0.0; 3]),
        }
    }
    fn matches(&self, session: &Session) -> bool {
        session.scene().revision == self.revision
            && self.kind <= 3
            && self.name.len() <= 128
            && session.binding(&self.binding).is_some_and(|binding| {
                fingerprint(binding) == self.base_hash
                    && session
                        .source(&binding.source_id)
                        .map(|source| rot_behavior::source_hash(&source.text))
                        == self.source_hash
            })
    }
}
#[cfg(test)]
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Drafts {
    source: Option<SourceDraft>,
    property: Option<PropertyDraft>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    state_add: Option<StateAddDraft>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    command: Option<CommandDraft>,
}
#[cfg(test)]
pub(super) enum Action {
    Create(String),
    CreateKinematic(String),
    CreateApplication,
    CreateGroup(String),
    EditCommand(String, Option<String>),
    ApplyCommand,
    CancelCommand,
    RemoveCommand(String, String),
    Attach {
        target: BindingTarget,
        source: String,
    },
    Detach(String),
    Enable(String, bool),
    OpenSource(String),
    EditProperty(String, String),
    EditState(String, String),
    AddState(String, String, StateValue),
    RemoveState(String, String),
    CancelStateAdd,
    ApplySource,
    RevertSource,
    ApplyProperty,
    RevertProperty,
    RemoveProperty(String, String),
    AddProperty(String, String, PropertyValue),
    Save,
}
#[cfg(test)]
#[derive(Clone)]
pub(super) struct ObjectDrag {
    pub generation: u64,
    pub revision: u64,
    pub id: String,
}
#[cfg(test)]
#[derive(Default)]
pub(super) struct BehaviorUi {
    source: Option<SourceDraft>,
    source_dirty: bool,
    pub source_open: bool,
    source_focus: bool,
    source_footer_ids: [Option<egui::Id>; 3],
    property_focus: bool,
    property: Option<PropertyDraft>,
    property_dirty: bool,
    generation: u64,
    cached_revision: Option<u64>,
    sources: Vec<(String, String)>,
    asset_key: Option<(std::path::PathBuf, u64)>,
    assets: Vec<(String, bool)>,
    property_rows_key: Option<(u64, String)>,
    property_rows: Vec<(String, String)>,
    new_property: String,
    new_type: usize,
    application: bool,
    state_add: Option<StateAddDraft>,
    state_add_dirty: bool,
    state_add_focus: bool,
    command: Option<CommandDraft>,
    command_focus: bool,
    command_action_frame: Option<u64>,
    pub error: String,
    source_line: Option<u32>,
    source_cursor: usize,
    captured_view: Option<CapturedSource>,
    #[cfg(test)]
    source_footer: Option<egui::Rect>,
    #[cfg(test)]
    state_add_name_response: Option<(egui::Id, egui::Rect)>,
    #[cfg(test)]
    command_name_response: Option<(egui::Id, egui::Rect)>,
    #[cfg(test)]
    command_apply_response: Option<(egui::Id, egui::Rect)>,
}
#[cfg(test)]
#[allow(dead_code)]
struct CapturedSource {
    id: String,
    hash: String,
    text: String,
    line: Option<u32>,
    scroll: bool,
}
#[cfg(test)]
impl BehaviorUi {
    pub fn active_source(&self) -> Option<&str> {
        self.source.as_ref().map(|source| source.id.as_str())
    }
    pub fn navigate_diagnostic(
        &mut self,
        session: &Session,
        diagnostic: &rot_behavior::Diagnostic,
        captured: Option<&rot_scene::Authoring>,
    ) -> Result<(), String> {
        let id = diagnostic
            .source_id
            .as_deref()
            .ok_or("Diagnostic has no source location.")?;
        let hash = diagnostic
            .source_hash
            .as_deref()
            .ok_or("Diagnostic has no captured source hash.")?;
        let current = session
            .source(id)
            .filter(|source| rot_behavior::source_hash(&source.text) == hash);
        let pending_other = self.source_dirty
            && self.source.as_ref().is_some_and(|source| {
                source.id != id || rot_behavior::source_hash(&source.text) != hash
            });
        if current.is_some() && !pending_other {
            if !self.source_dirty {
                self.load_source(session, id);
            }
            self.source_line = diagnostic.line;
            self.source_open = true;
            self.source_focus = true;
        } else {
            let source = captured
                .and_then(|authoring| authoring.sources.get(id))
                .filter(|source| rot_behavior::source_hash(&source.text) == hash)
                .ok_or(
                    "Captured source version is unavailable; current code was not highlighted.",
                )?;
            self.captured_view = Some(CapturedSource {
                id: id.into(),
                hash: hash.into(),
                text: source.text.clone(),
                line: diagnostic.line,
                scroll: true,
            });
        }
        Ok(())
    }
    pub fn pending(&self) -> bool {
        self.source_dirty || self.property_dirty || self.state_add_dirty || self.command.is_some()
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    fn changed(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }
    pub fn snapshot(&self) -> Drafts {
        Drafts {
            source: self.source_dirty.then(|| self.source.clone()).flatten(),
            property: self.property_dirty.then(|| self.property.clone()).flatten(),
            command: self.command.clone(),
            state_add: self
                .state_add_dirty
                .then(|| self.state_add.clone())
                .flatten(),
        }
    }
    pub fn restore(&mut self, session: &Session, drafts: Drafts) -> Result<(), String> {
        if drafts
            .command
            .as_ref()
            .is_some_and(|draft| !draft.matches(session))
        {
            return Err(Text::ScriptRecoveredCommandInvalid.plain().into());
        }
        if drafts.command.is_some()
            && (drafts.source.is_some() || drafts.property.is_some() || drafts.state_add.is_some())
        {
            return Err(
                "Recovered command draft cannot share another authored edit. Record preserved."
                    .into(),
            );
        }
        if drafts.state_add.is_some() && (drafts.source.is_some() || drafts.property.is_some()) {
            return Err(Text::ScriptRecoveredStateConflict.plain().into());
        }
        if drafts
            .state_add
            .as_ref()
            .is_some_and(|draft| !draft.matches(session))
        {
            return Err(Text::ScriptRecoveredStateInvalid.plain().into());
        }
        if let Some(source) = &drafts.source {
            let original = session
                .source(&source.id)
                .ok_or("Recovered source draft refers to an absent source; record preserved.")?;
            if source.base_hash != fingerprint(original)
                || source.text.len() > rot_scene::MAX_SOURCE_BYTES
                || source.label.len() > 128
                || source.language.len() > 128
                || source.api.len() > 10
            {
                return Err(Text::ScriptRecoveredSourceInvalid.plain().into());
            }
        }
        if let Some(property) = &drafts.property {
            let original = session
                .binding(&property.binding)
                .ok_or(Text::ScriptRecoveredPropertyMissing.plain())?;
            let value = if property.state_default {
                original
                    .state_defaults
                    .get(&property.name)
                    .map(state_property)
            } else {
                original.properties.get(&property.name).cloned()
            };
            if property.base_hash != fingerprint(original)
                || !value
                    .as_ref()
                    .is_some_and(|value| property.value.validate_draft(value))
            {
                return Err(Text::ScriptRecoveredPropertyInvalid.plain().into());
            }
        }
        self.command = drafts.command;
        self.command_focus = self.command.is_some();
        self.source = drafts.source;
        self.source_dirty = self.source.is_some();
        self.source_open = self.source_dirty;
        self.source_focus = self.source_dirty;
        self.property = drafts.property;
        self.property_dirty = self.property.is_some();
        self.property_focus = self.property_dirty;
        self.state_add = drafts.state_add;
        self.state_add_dirty = self.state_add.is_some();
        self.state_add_focus = self.state_add_dirty;
        self.application = self.command.is_some()
            || self
                .property
                .as_ref()
                .and_then(|draft| session.binding(&draft.binding))
                .is_some_and(|binding| binding.target == BindingTarget::Application)
            || self
                .state_add
                .as_ref()
                .and_then(|draft| session.binding(&draft.binding))
                .is_some_and(|binding| binding.target == BindingTarget::Application)
            || session.authoring().bindings.values().any(|binding| {
                binding.target == BindingTarget::Application
                    && Some(binding.source_id.as_str()) == self.active_source()
            });
        self.changed();
        Ok(())
    }
    fn refresh(&mut self, session: &Session) {
        if self.cached_revision == Some(session.scene().revision) {
            return;
        }
        self.cached_revision = Some(session.scene().revision);
        self.sources = session
            .authoring()
            .sources
            .iter()
            .map(|(id, source)| {
                (
                    id.clone(),
                    format!(
                        "{} · {}",
                        id,
                        source.label.as_deref().unwrap_or(&source.language_id)
                    ),
                )
            })
            .collect();
        if !self.source_dirty {
            if let Some(draft) = &self.source {
                let id = draft.id.clone();
                if let Some(source) = session.source(&id) {
                    if draft.base_hash != fingerprint(source) {
                        self.load_source(session, &id);
                    }
                } else {
                    self.source = None;
                    self.source_open = false;
                }
            }
        }
        if !self.property_dirty
            && self.property.as_ref().is_some_and(|property| {
                session
                    .binding(&property.binding)
                    .map(fingerprint)
                    .as_deref()
                    != Some(property.base_hash.as_str())
            })
        {
            self.property = None;
        }
    }
    fn load_source(&mut self, session: &Session, id: &str) {
        if let Some(source) = session.source(id) {
            self.source = Some(SourceDraft {
                id: id.into(),
                base_hash: fingerprint(source),
                label: source.label.clone().unwrap_or_default(),
                language: source.language_id.clone(),
                api: source.host_api_version.to_string(),
                text: source.text.clone(),
            });
            self.source_dirty = false;
        } else {
            self.source = None;
            self.source_dirty = false;
        }
    }
    pub fn apply_source(&mut self, session: &mut Session) -> Result<(), String> {
        if !self.source_dirty {
            return Ok(());
        }
        let draft = self.source.as_ref().ok_or("Missing source working copy.")?;
        if session.source(&draft.id).map(fingerprint).as_deref() != Some(draft.base_hash.as_str()) {
            return Err(Text::ScriptChangedWithDraft.plain().into());
        }
        let source = draft.parsed()?;
        let id = draft.id.clone();
        session
            .set_source(session.scene().revision, &id, Some(source))
            .map_err(|error| error.to_string())?;
        self.load_source(session, &id);
        self.changed();
        Ok(())
    }
    pub fn apply_property(&mut self, session: &mut Session) -> Result<(), String> {
        if !self.property_dirty {
            return Ok(());
        }
        let draft = self
            .property
            .as_ref()
            .ok_or("Missing property working copy.")?;
        let mut binding = session
            .binding(&draft.binding)
            .ok_or("Behavior attachment disappeared; property draft preserved.")?
            .clone();
        if fingerprint(&binding) != draft.base_hash {
            return Err(Text::ScriptAttachmentChanged.plain().into());
        }
        if draft.state_default {
            session
                .set_state_default(
                    session.scene().revision,
                    &draft.binding,
                    &draft.name,
                    Some(draft.value.state()?),
                )
                .map_err(|error| error.to_string())?;
        } else {
            binding
                .properties
                .insert(draft.name.clone(), draft.value.parse()?);
            session
                .set_binding(session.scene().revision, &draft.binding, Some(binding))
                .map_err(|error| error.to_string())?;
        }
        self.property = None;
        self.property_dirty = false;
        self.changed();
        Ok(())
    }
    pub fn apply_all(&mut self, session: &mut Session) -> Result<(), String> {
        // Parse both before admitting either; compilation is deliberately absent.
        if self.source_dirty {
            self.source.as_ref().unwrap().parsed()?;
        }
        if self.property_dirty {
            let draft = self.property.as_ref().unwrap();
            if draft.state_default {
                draft.value.state()?;
            } else {
                draft.value.parse()?;
            }
        }
        if self.command.is_some() {
            self.apply_command(session)?;
        }
        self.apply_source(session)?;
        self.apply_property(session)?;
        if self.state_add_dirty {
            let draft = self
                .state_add
                .as_ref()
                .ok_or("Missing state field draft")?
                .clone();
            self.execute(
                Action::AddState(draft.binding.clone(), draft.name.clone(), draft.value()),
                session,
            )?;
        }
        Ok(())
    }
    pub fn execute(&mut self, action: Action, session: &mut Session) -> Result<(), String> {
        if self.command.is_some()
            && !matches!(
                action,
                Action::ApplyCommand | Action::CancelCommand | Action::Save
            )
        {
            return Err(
                "Apply or Cancel the command definition draft before other behavior changes."
                    .into(),
            );
        }
        match action {
            Action::EditCommand(binding, command) => {
                if self.pending() {
                    return Err("Finish the current draft before editing a command.".into());
                }
                self.command = Some(CommandDraft::new(session, &binding, command.as_deref())?);
                self.command_focus = true;
            }
            Action::ApplyCommand => self.apply_command(session)?,
            Action::CancelCommand => {
                self.command = None;
                self.command_focus = false;
            }
            Action::RemoveCommand(binding, command) => {
                session
                    .set_command_definition(session.scene().revision, &binding, &command, None)
                    .map_err(|error| error.to_string())?;
            }
            Action::CreateKinematic(object) => self.create_kinematic(session, object)?,
            Action::CreateGroup(group) => {
                let source = session
                    .allocate_source_ids(1)
                    .map_err(|error| error.to_string())?
                    .remove(0);
                let binding = session
                    .allocate_binding_ids(1)
                    .map_err(|error| error.to_string())?
                    .remove(0);
                let api = rot_behavior::GROUP_ROTATION_HOST_API_VERSION;
                let template = r#"return {
    update = function(rotation, props, dt, host)
        rotation[3] = (rotation[3] + dt) % 6.283185307179586
        return rotation
    end
}
"#;
                session
                    .create_behavior(
                        session.scene().revision,
                        &source,
                        BehaviorSource {
                            label: Some("Group rotation".into()),
                            language_id: rot_behavior::LANGUAGE_ID.into(),
                            host_api_version: api,
                            text: annotated_template(&source, api, template)?,
                        },
                        &binding,
                        BehaviorBinding {
                            target: BindingTarget::Group(group),
                            source_id: source.clone(),
                            enabled: true,
                            properties: BTreeMap::new(),
                            commands: Default::default(),
                            state_defaults: BTreeMap::new(),
                        },
                    )
                    .map_err(|error| error.to_string())?;
                self.load_source(session, &source);
                self.source_open = true;
                self.source_focus = true;
            }
            Action::CreateApplication => {
                let source = session
                    .allocate_source_ids(1)
                    .map_err(|error| error.to_string())?
                    .remove(0);
                let binding = session
                    .allocate_binding_ids(1)
                    .map_err(|error| error.to_string())?
                    .remove(0);
                session
                    .create_behavior(
                        session.scene().revision,
                        &source,
                        BehaviorSource {
                            label: Some("Application".into()),
                            language_id: rot_behavior::LANGUAGE_ID.into(),
                            host_api_version: rot_behavior::LIFECYCLE_HOST_API_VERSION,
                            text: annotated_template(
                                &source,
                                rot_behavior::LIFECYCLE_HOST_API_VERSION,
                                rot_behavior::APPLICATION_TEMPLATE,
                            )?,
                        },
                        &binding,
                        BehaviorBinding {
                            target: BindingTarget::Application,
                            source_id: source.clone(),
                            enabled: true,
                            properties: BTreeMap::new(),
                            commands: Default::default(),
                            state_defaults: BTreeMap::new(),
                        },
                    )
                    .map_err(|error| error.to_string())?;
                self.load_source(session, &source);
                self.source_open = true;
                self.source_focus = true;
            }
            Action::Create(object) => {
                let source = session
                    .allocate_source_ids(1)
                    .map_err(|e| e.to_string())?
                    .remove(0);
                let binding = session
                    .allocate_binding_ids(1)
                    .map_err(|e| e.to_string())?
                    .remove(0);
                session
                    .create_behavior(
                        session.scene().revision,
                        &source,
                        BehaviorSource {
                            label: Some("Follower".into()),
                            language_id: rot_behavior::LANGUAGE_ID.into(),
                            host_api_version: rot_behavior::HOST_API_VERSION,
                            text: annotated_template(
                                &source,
                                rot_behavior::HOST_API_VERSION,
                                rot_behavior::FOLLOWER_TEMPLATE,
                            )?,
                        },
                        &binding,
                        BehaviorBinding {
                            target: rot_scene::BindingTarget::Object(object),
                            commands: Default::default(),
                            state_defaults: Default::default(),
                            source_id: source.clone(),
                            enabled: true,
                            properties: BTreeMap::from([
                                ("speed".into(), PropertyValue::Number(2.0)),
                                ("enabled".into(), PropertyValue::Bool(true)),
                                ("target".into(), PropertyValue::ObjectRef(None)),
                            ]),
                        },
                    )
                    .map_err(|e| e.to_string())?;
                self.load_source(session, &source);
                self.source_open = true;
                self.source_focus = true;
            }
            Action::Attach { target, source } => {
                let id = session
                    .allocate_binding_ids(1)
                    .map_err(|e| e.to_string())?
                    .remove(0);
                session
                    .set_binding(
                        session.scene().revision,
                        &id,
                        Some(BehaviorBinding {
                            target,
                            commands: Default::default(),
                            state_defaults: Default::default(),
                            source_id: source,
                            enabled: true,
                            properties: BTreeMap::new(),
                        }),
                    )
                    .map_err(|e| e.to_string())?;
            }
            Action::Detach(id) => {
                session
                    .set_binding(session.scene().revision, &id, None)
                    .map_err(|e| e.to_string())?;
            }
            Action::Enable(id, enabled) => {
                let mut b = session.binding(&id).ok_or("Attachment missing")?.clone();
                b.enabled = enabled;
                session
                    .set_binding(session.scene().revision, &id, Some(b))
                    .map_err(|e| e.to_string())?;
            }
            Action::OpenSource(id) => {
                if self.state_add_dirty {
                    return Err(
                        "Add or Cancel the pending state field before opening a source.".into(),
                    );
                }
                if self.source_dirty && self.source.as_ref().is_some_and(|source| source.id != id) {
                    return Err(Text::ScriptFinishBeforeOpening.plain().into());
                }
                if !self.source_dirty {
                    self.load_source(session, &id);
                }
                if self.source.is_none() {
                    return Err(Text::ScriptMissingAttachment.plain().into());
                }
                self.source_open = true;
                self.source_focus = true;
            }
            Action::EditProperty(binding, name) => {
                if self.state_add_dirty {
                    return Err("Add or Cancel the pending state field first.".into());
                }
                if self.property_dirty {
                    return Err(
                        "Apply or Revert the existing property draft first; text preserved.".into(),
                    );
                }
                let original = session.binding(&binding).ok_or("Attachment missing")?;
                let value = original.properties.get(&name).ok_or("Property missing")?;
                self.property = Some(PropertyDraft {
                    binding,
                    name,
                    base_hash: fingerprint(original),
                    value: ValueDraft::from(value),
                    state_default: false,
                });
                self.property_dirty = false;
                self.property_focus = true;
            }
            Action::EditState(binding, name) => {
                if self.state_add_dirty {
                    return Err("Add or Cancel the pending state field first.".into());
                }
                if self.property_dirty {
                    return Err(
                        "Apply or Revert the existing value draft first; text preserved.".into(),
                    );
                }
                let original = session.binding(&binding).ok_or("Attachment missing")?;
                let value = original
                    .state_defaults
                    .get(&name)
                    .ok_or("State field missing")?;
                self.property = Some(PropertyDraft {
                    binding,
                    name,
                    base_hash: fingerprint(original),
                    value: ValueDraft::from(&state_property(value)),
                    state_default: true,
                });
                self.property_dirty = false;
                self.property_focus = true;
            }
            Action::AddState(binding, name, value) => {
                self.state_add_focus = true;
                if self.source_dirty || self.property_dirty {
                    return Err("Apply or Revert the existing source/value draft before adding a state field.".into());
                }
                if self.state_add_dirty
                    && !self.state_add.as_ref().is_some_and(|draft| {
                        draft.matches(session)
                            && draft.binding == binding
                            && draft.name == name
                            && std::mem::discriminant(&draft.value())
                                == std::mem::discriminant(&value)
                    })
                {
                    return Err(Text::ScriptStateChanged.plain().into());
                }
                if session
                    .binding(&binding)
                    .is_some_and(|binding| binding.state_defaults.contains_key(&name))
                {
                    return Err("State field already exists; edit its default explicitly.".into());
                }
                session
                    .set_state_default(session.scene().revision, &binding, &name, Some(value))
                    .map_err(|error| error.to_string())?;
                self.state_add = None;
                self.state_add_dirty = false;
                self.state_add_focus = false;
            }
            Action::CancelStateAdd => {
                self.state_add = None;
                self.state_add_dirty = false;
                self.state_add_focus = false;
            }
            Action::RemoveState(binding, name) => {
                session
                    .set_state_default(session.scene().revision, &binding, &name, None)
                    .map_err(|error| error.to_string())?;
            }
            Action::ApplySource => self.apply_source(session)?,
            Action::ApplyProperty => {
                if let Err(error) = self.apply_property(session) {
                    self.property_focus = true;
                    return Err(error);
                }
            }
            Action::RevertSource => {
                if let Some(source) = &self.source {
                    let id = source.id.clone();
                    self.load_source(session, &id);
                }
                self.source_dirty = false;
            }
            Action::RevertProperty => {
                self.property = None;
                self.property_dirty = false;
            }
            Action::RemoveProperty(id, name) => {
                let mut binding = session.binding(&id).ok_or("Attachment missing")?.clone();
                binding.properties.remove(&name);
                session
                    .set_binding(session.scene().revision, &id, Some(binding))
                    .map_err(|e| e.to_string())?;
            }
            Action::AddProperty(id, name, value) => {
                let mut binding = session.binding(&id).ok_or("Attachment missing")?.clone();
                if binding.properties.contains_key(&name) {
                    return Err("Property already exists; edit it explicitly.".into());
                }
                binding.properties.insert(name, value);
                session
                    .set_binding(session.scene().revision, &id, Some(binding))
                    .map_err(|e| e.to_string())?;
                self.new_property.clear();
            }
            Action::Save => self.apply_all(session)?,
        }
        self.changed();
        self.error.clear();
        Ok(())
    }
    pub fn inspector(
        &mut self,
        ui: &mut egui::Ui,
        session: &Session,
        object: Option<&str>,
        assets: Option<&rot_assets::AssetStore>,
        generation: u64,
        editable: bool,
    ) -> Option<Action> {
        self.refresh(session);
        self.refresh_assets(assets);
        ui.separator();
        ui.strong(Text::ScriptSection.plain());
        let assembly = !session.scene().hierarchy.is_empty();
        if !assembly {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.application, false, Text::ObjectScriptTab.plain());
                ui.selectable_value(
                    &mut self.application,
                    true,
                    Text::ApplicationScriptTab.plain(),
                );
            });
        }
        let mut action = None;
        let mut property_changed = false;
        if self.source_dirty
            && !self.source_open
            && ui.button(Text::ShowUnappliedSourceDraft.plain()).clicked()
        {
            self.source_open = true;
            self.source_focus = true;
        }
        if let Some(property) = &mut self.property {
            let form_id = egui::Id::unique((
                "behavior-value-form",
                generation,
                property.binding.as_str(),
                property.name.as_str(),
                property.state_default,
            ));
            ui.scope_builder(egui::UiBuilder::new().scope_id(form_id), |ui| {
                ui.add_enabled_ui(editable, |ui| {
                    ui.group(|ui| {
                        ui.strong(format!(
                            "Edit {}{}",
                            if property.state_default {
                                "state default "
                            } else {
                                ""
                            },
                            property.name
                        ));
                        let popup_at_start = egui::Popup::is_any_open(ui.ctx());
                        let response = value_ui(
                            ui,
                            &mut property.value,
                            session,
                            &self.assets,
                            generation,
                            &mut self.property_focus,
                        );
                        property_changed = response.changed;
                        if editable
                            && !popup_at_start
                            && !egui::Popup::is_any_open(ui.ctx())
                            && response.focused
                            && ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                            })
                        {
                            action = Some(Action::ApplyProperty);
                        }
                        if editable
                            && !popup_at_start
                            && !egui::Popup::is_any_open(ui.ctx())
                            && response.focused
                            && ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                            })
                        {
                            action = Some(Action::RevertProperty);
                        }
                        if property_changed {
                            self.property_dirty = true;
                        }
                        ui.horizontal_wrapped(|ui| {
                            if crate::editor_theme::primary_button(
                                ui,
                                if property.state_default {
                                    "Apply state default"
                                } else {
                                    "Apply property value"
                                },
                            )
                            .clicked()
                            {
                                action = Some(Action::ApplyProperty);
                            }
                            if ui
                                .button(if property.state_default {
                                    Text::RevertStateDefault.plain()
                                } else {
                                    Text::RevertPropertyValue.plain()
                                })
                                .clicked()
                            {
                                action = Some(Action::RevertProperty);
                            }
                        });
                    });
                });
            });
        }
        if property_changed {
            self.changed();
        }
        if self.state_add_dirty {
            if let Some(draft) = &self.state_add {
                ui.label(format!("Unsaved state field for script {}", draft.binding));
            }
            if ui.button(Text::CancelPendingStateField.plain()).clicked() {
                action = Some(Action::CancelStateAdd);
            }
        }
        let target = if assembly {
            object
                .filter(|id| session.scene().hierarchy.groups.contains_key(*id))
                .map(|id| BindingTarget::Group(id.into()))
        } else if self.application {
            Some(BindingTarget::Application)
        } else {
            object.map(|id| BindingTarget::Object(id.into()))
        };
        let Some(target) = target else {
            if !self.pending() {
                ui.weak(if assembly {
                    Text::ScriptSelectGroup.plain()
                } else {
                    Text::ScriptSelectObject.plain()
                });
            }
            if !self.error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &self.error);
            }
            return action;
        };
        if assembly {
            ui.label(Text::GroupLocalRotationRadians.plain());
            ui.small(Text::BehaviorUiLuaApi6ReturnsX.plain());
        }
        let attached = session
            .authoring()
            .bindings
            .iter()
            .find(|(_, binding)| binding.target == target);
        if let Some((id, binding)) = attached {
            if !self
                .property_rows_key
                .as_ref()
                .is_some_and(|(revision, old)| *revision == session.scene().revision && old == id)
            {
                self.property_rows = binding
                    .properties
                    .iter()
                    .map(|(name, value)| (name.clone(), property_summary(value)))
                    .collect();
                self.property_rows_key = Some((session.scene().revision, id.clone()));
            }
        }
        if !editable {
            ui.label(Text::ScriptFinishOtherEdits.plain());
        }
        ui.add_enabled_ui(editable, |ui| {
            if let Some((id, binding)) = attached {
                if let Some(source) = session.source(&binding.source_id) {
                    ui.label(source.label.as_deref().unwrap_or(&binding.source_id));
                }
                let mut enabled = binding.enabled;
                if ui
                    .checkbox(&mut enabled, Text::ComponentEnabled.plain())
                    .changed()
                {
                    action = Some(Action::Enable(id.clone(), enabled));
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button(Text::ScriptEditSource.plain()).clicked() {
                        action = Some(Action::OpenSource(binding.source_id.clone()));
                    }
                    ui.menu_button(Text::Manage.plain(), |ui| {
                        if ui.button(Text::ScriptDetach.plain()).clicked() {
                            action = Some(Action::Detach(id.clone()));
                            ui.close();
                        }
                        ui.menu_button(Text::OtherSources.plain(), |ui| {
                            for (id, label) in &self.sources {
                                if ui.button(label).clicked() {
                                    action = Some(Action::OpenSource(id.clone()));
                                    ui.close();
                                }
                            }
                        });
                    });
                });
                if let Some(source) = session.source(&binding.source_id) {
                    if source.language_id != rot_behavior::LANGUAGE_ID
                        || ![
                            rot_behavior::HOST_API_VERSION,
                            rot_behavior::INPUT_HOST_API_VERSION,
                            rot_behavior::SPATIAL_HOST_API_VERSION,
                            rot_behavior::STATE_HOST_API_VERSION,
                            rot_behavior::LIFECYCLE_HOST_API_VERSION,
                            rot_behavior::GROUP_ROTATION_HOST_API_VERSION,
                            rot_behavior::KINEMATIC_HOST_API_VERSION,
                        ]
                        .contains(&source.host_api_version)
                    {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            Text::ScriptCompatibilityWarning.plain(),
                        );
                    }
                } else {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        Text::ScriptMissingSource.plain(),
                    );
                }
                ui.label(Text::Properties.plain());
                for (name, summary) in &self.property_rows {
                    ui.push_id((id, name), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(name);
                            ui.label(summary);
                            if ui
                                .add_enabled(
                                    !self.property_dirty,
                                    egui::Button::new(Text::EditValue.plain()),
                                )
                                .clicked()
                            {
                                action = Some(Action::EditProperty(id.clone(), name.clone()));
                            }
                            ui.menu_button("…", |ui| {
                                if ui.button(Text::RemoveValue.plain()).clicked() {
                                    action = Some(Action::RemoveProperty(id.clone(), name.clone()));
                                    ui.close();
                                }
                            })
                            .response
                            .on_hover_text(Text::PropertyActions.plain());
                        });
                    });
                }
                egui::CollapsingHeader::new(Text::ScriptAddProperty.plain())
                    .id_salt(("add_behavior_property", id))
                    .show(ui, |ui| {
                        let popup_at_start = egui::Popup::is_any_open(ui.ctx());
                        ui.label(Text::ComponentName.plain());
                        let name = text(ui, &mut self.new_property, 128);
                        egui::ComboBox::from_label(Text::PropertyType.plain())
                            .selected_text(
                                [
                                    "Number",
                                    "Bool",
                                    "Text",
                                    "Vec3",
                                    Text::ScriptObjectReference.plain(),
                                    Text::ScriptAssetReference.plain(),
                                    "Sound",
                                ][self.new_type],
                            )
                            .show_ui(ui, |ui| {
                                for (index, label) in [
                                    "Number",
                                    "Bool",
                                    "Text",
                                    "Vec3",
                                    Text::ScriptObjectReference.plain(),
                                    Text::ScriptAssetReference.plain(),
                                    "Sound",
                                ]
                                .into_iter()
                                .enumerate()
                                {
                                    if ui
                                        .selectable_value(&mut self.new_type, index, label)
                                        .clicked()
                                    {
                                        ui.close();
                                    }
                                }
                            });
                        let enter = ui.is_enabled()
                            && !popup_at_start
                            && !egui::Popup::is_any_open(ui.ctx())
                            && (name.has_focus()
                                || (name.lost_focus()
                                    && ui.memory(|memory| memory.focused().is_none())))
                            && ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                            });
                        if ui.button(Text::AddTypedProperty.plain()).clicked() || enter {
                            let value = match self.new_type {
                                0 => PropertyValue::Number(0.0),
                                1 => PropertyValue::Bool(false),
                                2 => PropertyValue::Text(String::new()),
                                3 => PropertyValue::Vec3([0.0; 3]),
                                4 => PropertyValue::ObjectRef(None),
                                5 => PropertyValue::AssetRef(None),
                                _ => PropertyValue::SoundRef(rot_scene::SoundRef {
                                    asset_id: None,
                                    gain: 1.0,
                                    playback: Default::default(),
                                }),
                            };
                            action = Some(Action::AddProperty(
                                id.clone(),
                                self.new_property.clone(),
                                value,
                            ));
                        }
                    });
                if !assembly {
                    ui.separator();
                    ui.strong(Text::ScriptStateDefaults.plain());
                    for (name, value) in &binding.state_defaults {
                        ui.push_id(("state", id, name), |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(name);
                                ui.label(property_summary(&state_property(value)));
                                if ui
                                    .add_enabled(
                                        !self.property_dirty,
                                        egui::Button::new(Text::EditDefault.plain()),
                                    )
                                    .clicked()
                                {
                                    action = Some(Action::EditState(id.clone(), name.clone()));
                                }
                                if ui.button(Text::RemoveField.plain()).clicked() {
                                    action = Some(Action::RemoveState(id.clone(), name.clone()));
                                }
                            });
                        });
                    }
                    let mut state_add_changed = false;
                    egui::CollapsingHeader::new(Text::AddStateField.plain())
                        .id_salt(("add_state", id))
                        .default_open(self.state_add_dirty)
                        .show(ui, |ui| {
                            if self.state_add_dirty
                                && self
                                    .state_add
                                    .as_ref()
                                    .is_some_and(|draft| draft.binding != *id)
                            {
                                ui.label(Text::BehaviorUiFinishOrCancelThe.plain());
                                return;
                            }
                            if !self.state_add_dirty
                                && self.state_add.as_ref().is_none_or(|draft| {
                                    draft.binding != *id
                                        || draft.revision != session.scene().revision
                                })
                            {
                                self.state_add = Some(StateAddDraft {
                                    binding: id.clone(),
                                    revision: session.scene().revision,
                                    base_hash: fingerprint(binding),
                                    source_hash: session
                                        .source(&binding.source_id)
                                        .map(|source| rot_behavior::source_hash(&source.text)),
                                    name: String::new(),
                                    kind: 0,
                                });
                            }
                            ui.add_enabled_ui(!self.source_dirty && !self.property_dirty, |ui| {
                                let draft =
                                    self.state_add.as_mut().expect("current state field form");
                                let popup_at_start = egui::Popup::is_any_open(ui.ctx());
                                ui.label(Text::FieldName.plain());
                                let name_id = egui::Id::unique((
                                    "behavior-state-add-name",
                                    generation,
                                    draft.binding.as_str(),
                                ));
                                let name = text_with_id(ui, &mut draft.name, 128, name_id);
                                #[cfg(test)]
                                {
                                    self.state_add_name_response = Some((name.id, name.rect));
                                }
                                if self.state_add_focus && ui.is_enabled() {
                                    name.request_focus();
                                    name.scroll_to_me(Some(egui::Align::Center));
                                    self.state_add_focus = false;
                                }
                                state_add_changed |= name.changed();
                                let kind = egui::ComboBox::from_label(Text::StateFieldType.plain())
                                    .selected_text(["Number", "Bool", "Text", "Vec3"][draft.kind])
                                    .show_ui(ui, |ui| {
                                        for (index, label) in ["Number", "Bool", "Text", "Vec3"]
                                            .into_iter()
                                            .enumerate()
                                        {
                                            state_add_changed |= ui
                                                .selectable_value(&mut draft.kind, index, label)
                                                .changed();
                                        }
                                    });
                                let owns_key = name.has_focus()
                                    || kind.response.has_focus()
                                    || (name.lost_focus()
                                        && ui.memory(|memory| memory.focused().is_none()));
                                let enter = owns_key
                                    && !popup_at_start
                                    && !egui::Popup::is_any_open(ui.ctx())
                                    && ui.input_mut(|input| {
                                        input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                                    });
                                if ui.button(Text::AddTypedStateField.plain()).clicked() || enter {
                                    name.surrender_focus();
                                    kind.response.surrender_focus();
                                    action = Some(Action::AddState(
                                        id.clone(),
                                        draft.name.clone(),
                                        draft.value(),
                                    ));
                                }
                                let escape = owns_key
                                    && !popup_at_start
                                    && !egui::Popup::is_any_open(ui.ctx())
                                    && ui.input_mut(|input| {
                                        input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                                    });
                                if ui.button(Text::CancelNewStateField.plain()).clicked() || escape
                                {
                                    name.surrender_focus();
                                    kind.response.surrender_focus();
                                    action = Some(Action::CancelStateAdd);
                                }
                            });
                        });
                    if state_add_changed {
                        self.state_add_dirty = true;
                        self.changed();
                    }
                    if let Some(command_action) =
                        self.command_catalog(ui, session, id, binding, generation)
                    {
                        action = Some(command_action);
                    }
                }
                egui::CollapsingHeader::new(Text::ScriptDetails.plain())
                    .id_salt(("behavior_details", id))
                    .show(ui, |ui| {
                        ui.label(format!("Attachment: {id}"));
                        ui.label(format!("Source: {}", binding.source_id));
                        if let Some(source) = session.source(&binding.source_id) {
                            ui.label(format!(
                                "Language {} · host API {}",
                                source.language_id, source.host_api_version
                            ));
                            if source.host_api_version == rot_behavior::KINEMATIC_HOST_API_VERSION {
                                ui.label(Text::KinematicMover.plain())
                                    .on_hover_text(Text::ScriptKinematicHint.plain());
                            }
                        }
                        ui.label(format!(
                            "{} / {} properties",
                            binding.properties.len(),
                            rot_scene::MAX_PROPERTIES
                        ));
                    });
            } else {
                ui.menu_button(Text::ScriptAdd.plain(), |ui| {
                    let create_label = match &target {
                        BindingTarget::Application => Text::ScriptLuaApplication.plain(),
                        BindingTarget::Object(_) => Text::ScriptLuaFollower.plain(),
                        BindingTarget::Group(_) => Text::ScriptLuaGroupRotation.plain(),
                    };
                    if ui.button(create_label).clicked() {
                        action = Some(match &target {
                            BindingTarget::Application => Action::CreateApplication,
                            BindingTarget::Object(id) => Action::Create(id.clone()),
                            BindingTarget::Group(id) => Action::CreateGroup(id.clone()),
                        });
                        ui.close();
                    }
                    if let BindingTarget::Object(id) = &target {
                        if ui
                            .button(Text::ScriptLuaKinematic.plain())
                            .on_hover_text(Text::ScriptKinematicHint.plain())
                            .clicked()
                        {
                            action = Some(Action::CreateKinematic(id.clone()));
                            ui.close();
                        }
                    }
                    ui.menu_button(Text::ScriptAttachExisting.plain(), |ui| {
                        let mut any = false;
                        for (id, label) in &self.sources {
                            if session.source(id).is_some_and(|source| {
                                (source.host_api_version
                                    == rot_behavior::GROUP_ROTATION_HOST_API_VERSION)
                                    == assembly
                                    && (source.host_api_version
                                        != rot_behavior::KINEMATIC_HOST_API_VERSION
                                        || matches!(target, BindingTarget::Object(_)))
                            }) {
                                any = true;
                                if ui.button(label).clicked() {
                                    action = Some(Action::Attach {
                                        target: target.clone(),
                                        source: id.clone(),
                                    });
                                    ui.close();
                                }
                            }
                        }
                        if !any {
                            ui.label(Text::BehaviorUiNoCompatibleSourcesIn.plain());
                        }
                    });
                    ui.menu_button(Text::BrowseEmbeddedSources.plain(), |ui| {
                        for (id, label) in &self.sources {
                            if ui.button(label).clicked() {
                                action = Some(Action::OpenSource(id.clone()));
                                ui.close();
                            }
                        }
                    });
                });
            }
        });
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
        action
    }
    fn refresh_assets(&mut self, store: Option<&rot_assets::AssetStore>) {
        let changed = match (&self.asset_key, store) {
            (Some((root, revision)), Some(store)) => {
                root != store.root() || *revision != store.revision()
            }
            (None, None) => false,
            _ => true,
        };
        if changed {
            self.assets = store
                .map(|store| {
                    store
                        .inspect()
                        .into_iter()
                        .map(|asset| (asset.id, asset.kind == rot_assets::AssetKind::Sound))
                        .collect()
                })
                .unwrap_or_default();
            self.asset_key = store.map(|store| (store.root().to_path_buf(), store.revision()));
        }
    }
    pub fn source_window(&mut self, ctx: &egui::Context, editable: bool) -> Option<Action> {
        let editable = editable && !self.state_add_dirty && self.command.is_none();
        if !self.source_open {
            return None;
        }
        let mut opened = true;
        let mut action = None;
        let mut changed = false;
        let field_ids = [
            "source-body",
            "source-label",
            "source-language",
            "source-api",
        ]
        .map(egui::Id::unique);
        let owns_keyboard = ctx.memory(|memory| {
            field_ids
                .iter()
                .chain(self.source_footer_ids.iter().flatten())
                .any(|id| memory.focused() == Some(*id))
        });
        let owned_last_frame = ctx.memory(|memory| {
            field_ids
                .iter()
                .chain(self.source_footer_ids.iter().flatten())
                .any(|id| memory.had_focus_last_frame(*id))
        });
        let save = editable
            && owns_keyboard
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::S));
        let apply = editable
            && owns_keyboard
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Enter));
        let hide = editable
            && (owns_keyboard || owned_last_frame)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        egui::Window::new(Text::ScriptEditor.plain())
            .id(egui::Id::unique("behavior_source_window"))
            .open(&mut opened)
            .default_width(640.0)
            .max_width((ctx.content_rect().width() - 32.0).max(240.0))
            .resizable(true)
            .show(ctx, |ui| {
                ui.set_max_height((ctx.content_rect().height() - 64.0).max(160.0));
                let Some(source) = &mut self.source else {
                    ui.label(Text::ScriptNoneSelected.plain());
                    return;
                };
                ui.add(
                    egui::Label::new(if source.label.is_empty() {
                        &source.id
                    } else {
                        &source.label
                    })
                    .truncate(),
                )
                .on_hover_text(format!("{} · {}", source.id, source.base_hash));
                if let Some(line) = self.source_line {
                    ui.weak(format!("Diagnostic line {line}"));
                }
                egui::ScrollArea::vertical()
                    .id_salt("embedded_source_scroll")
                    .max_height((ctx.content_rect().height() - 250.0).max(48.0))
                    .show(ui, |ui| {
                        ui.add_enabled_ui(editable, |ui| {
                            ui.label(Text::ScriptDisplayName.plain());
                            let mut rejected = false;
                            changed |= ui
                                .add(
                                    egui::TextEdit::singleline(&mut ByteBuffer {
                                        text: &mut source.label,
                                        limit: 128,
                                        rejected: &mut rejected,
                                        removed: None,
                                    })
                                    .id(field_ids[1])
                                    .interactive(ui.is_enabled()),
                                )
                                .changed();
                            ui.label(Text::ScriptLanguage.plain());
                            changed |= ui
                                .add(
                                    egui::TextEdit::singleline(&mut ByteBuffer {
                                        text: &mut source.language,
                                        limit: 128,
                                        rejected: &mut rejected,
                                        removed: None,
                                    })
                                    .id(field_ids[2])
                                    .interactive(ui.is_enabled()),
                                )
                                .changed();
                            ui.label(Text::ScriptApiVersion.plain());
                            changed |= ui
                                .add(
                                    egui::TextEdit::singleline(&mut ByteBuffer {
                                        text: &mut source.api,
                                        limit: 10,
                                        rejected: &mut rejected,
                                        removed: None,
                                    })
                                    .id(field_ids[3])
                                    .interactive(ui.is_enabled()),
                                )
                                .changed();
                            ui.label(Text::ScriptCode.plain()).on_hover_text(format!(
                                "{} / {} UTF-8 bytes",
                                source.text.len(),
                                rot_scene::MAX_SOURCE_BYTES
                            ));
                            let mut output = egui::TextEdit::multiline(&mut ByteBuffer {
                                text: &mut source.text,
                                limit: rot_scene::MAX_SOURCE_BYTES,
                                rejected: &mut rejected,
                                removed: None,
                            })
                            .align(egui::Align2::LEFT_TOP)
                            .id(field_ids[0])
                            .interactive(ui.is_enabled())
                            .code_editor()
                            .desired_rows(14)
                            .desired_width(f32::INFINITY)
                            .show(ui);
                            if self.source_focus {
                                output.response.request_focus();
                                output.response.scroll_to_me(Some(egui::Align::Min));
                                self.source_focus = false;
                            }
                            if let Some(line) = self.source_line.take() {
                                scroll_line(ui, &mut output, &source.text, line);
                            }
                            if let Some(cursor) = output.cursor_range {
                                self.source_cursor = cursor.primary.index.0;
                            }
                            changed |= output.response.changed();
                            if rejected {
                                ui.colored_label(
                                    ui.visuals().error_fg_color,
                                    Text::ScriptTextTooLong.plain(),
                                );
                            }
                        });
                    });
                if !self.error.is_empty() {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&self.error).color(ui.visuals().error_fg_color),
                        )
                        .truncate(),
                    )
                    .on_hover_text(&self.error);
                }
                ui.horizontal_wrapped(|ui| {
                    let apply_button = ui
                        .add_enabled(editable, egui::Button::new(Text::ScriptApply.plain()))
                        .on_hover_text(Text::ScriptEditorShortcuts.plain());
                    self.source_footer_ids[0] = Some(apply_button.id);
                    if apply_button.clicked() || apply {
                        action = Some(Action::ApplySource);
                    }
                    let revert =
                        ui.add_enabled(editable, egui::Button::new(Text::ScriptRevert.plain()));
                    self.source_footer_ids[1] = Some(revert.id);
                    if revert.clicked() {
                        action = Some(Action::RevertSource);
                    }
                    let close = ui.button(Text::ScriptCloseKeepDraft.plain());
                    self.source_footer_ids[2] = Some(close.id);
                    if close.clicked() || hide {
                        self.source_open = false;
                    }
                    #[cfg(test)]
                    {
                        self.source_footer = Some(close.rect);
                    }
                });
            });
        if changed {
            self.source_dirty = true;
            self.changed();
        }
        if !opened {
            self.source_open = false;
        }
        if !self.source_open {
            ctx.memory_mut(|memory| {
                for id in field_ids
                    .iter()
                    .chain(self.source_footer_ids.iter().flatten())
                {
                    memory.surrender_focus(*id);
                }
            });
        }
        if save {
            action = Some(Action::Save);
        }
        action
    }
}
#[cfg(test)]
fn property_summary(value: &PropertyValue) -> String {
    match value {
        PropertyValue::Number(n) => format!("Number: {n}"),
        PropertyValue::Bool(b) => format!("Bool: {b}"),
        PropertyValue::Text(s) => format!("Text: {}", s.chars().take(48).collect::<String>()),
        PropertyValue::Vec3(v) => format!("Vec3: {}, {}, {}", v[0], v[1], v[2]),
        PropertyValue::TextList(entries) => format!("List: {} entries", entries.len()),
        PropertyValue::NumberList(entries) => format!("Numbers: {} entries", entries.len()),
        PropertyValue::Curve(curve) => format!("Curve: {} keys", curve.keys.len()),
        PropertyValue::Group(fields) => format!("Group: {} fields", fields.len()),
        PropertyValue::ObjectList(entries)
        | PropertyValue::AssetList(entries)
        | PropertyValue::PrefabList(entries)
        | PropertyValue::SceneList(entries) => format!("References: {} entries", entries.len()),
        PropertyValue::SensorRef(id) => format!("Sensor: {id}"),
        PropertyValue::ObjectRef(id) => format!("Object: {}", id.as_deref().unwrap_or("None")),
        PropertyValue::PrefabRef(id) | PropertyValue::AssetRef(id) => {
            format!("Asset: {}", id.as_deref().unwrap_or("None"))
        }
        PropertyValue::SceneRef(file) => {
            format!("Scene: {}", file.as_deref().unwrap_or("None"))
        }
        PropertyValue::SoundRef(sound) => format!(
            "Sound: {} · gain {}",
            sound.asset_id.as_deref().unwrap_or("None"),
            sound.gain
        ),
    }
}
#[cfg(test)]
#[derive(Default)]
pub(super) struct ValueResponse {
    pub(super) changed: bool,
    pub(super) focused: bool,
    pub(super) focus_id: Option<egui::Id>,
}
#[cfg(test)]
impl ValueResponse {
    fn field(&mut self, response: egui::Response, focus: &mut bool) {
        if *focus && response.enabled() {
            response.request_focus();
            response.scroll_to_me(Some(egui::Align::Center));
            *focus = false;
        }
        self.changed |= response.changed();
        self.focused |= response.has_focus() || response.lost_focus();
        if response.has_focus() || response.lost_focus() {
            self.focus_id = Some(response.id);
        }
    }
}
#[cfg(test)]
pub(super) fn value_ui(
    ui: &mut egui::Ui,
    value: &mut ValueDraft,
    session: &Session,
    assets: &[(String, bool)],
    generation: u64,
    focus: &mut bool,
) -> ValueResponse {
    let mut result = ValueResponse::default();
    let id = ui.make_persistent_id("behavior-value");
    match value {
        ValueDraft::Number(value) => {
            result.field(text_with_id(ui, value, 128, id.with("number")), focus)
        }
        ValueDraft::Bool(value) => result.field(ui.checkbox(value, Text::Value.plain()), focus),
        ValueDraft::Text(value) => result.field(
            text_with_id(
                ui,
                value,
                rot_scene::MAX_PROPERTY_TEXT_BYTES,
                id.with("text"),
            ),
            focus,
        ),
        ValueDraft::Vec3(value) => {
            for (axis, value) in ["X", "Y", "Z"].into_iter().zip(value) {
                ui.label(axis);
                result.field(text_with_id(ui, value, 128, id.with(axis)), focus);
            }
        }
        ValueDraft::ObjectRef(value) => {
            let response = egui::ComboBox::from_label(Text::ScriptObjectReference.plain())
                .selected_text(value.as_deref().unwrap_or("None"))
                .show_ui(ui, |ui| {
                    result.changed |= ui
                        .selectable_value(value, None, Text::ComponentNoMaterial.plain())
                        .changed();
                    for object in &session.scene().objects {
                        result.changed |= ui
                            .selectable_value(
                                value,
                                Some(object.id.clone()),
                                format!("{} ({})", object.display_name(), object.id),
                            )
                            .changed();
                    }
                })
                .response;
            if ui.is_enabled() {
                if let Some(payload) = response.dnd_release_payload::<ObjectDrag>() {
                    if payload.generation == generation
                        && payload.revision == session.scene().revision
                        && session
                            .scene()
                            .objects
                            .iter()
                            .any(|object| object.id == payload.id)
                    {
                        *value = Some(payload.id.clone());
                        result.changed = true;
                    } else {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            Text::ScriptObjectDragInvalid.plain(),
                        );
                    }
                }
            }
            result.field(
                response.on_hover_text(Text::ScriptObjectDropHint.plain()),
                focus,
            );
            if value.as_ref().is_some_and(|id| {
                !session
                    .scene()
                    .objects
                    .iter()
                    .any(|object| &object.id == id)
            }) {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    Text::ScriptObjectMissing.plain(),
                );
            }
        }
        ValueDraft::SoundRef { asset_id, gain } => {
            let response = egui::ComboBox::from_label(Text::ScriptSoundAsset.plain())
                .selected_text(asset_id.as_deref().unwrap_or("None"))
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_value(asset_id, None, Text::ComponentNoMaterial.plain())
                        .clicked()
                    {
                        result.changed = true;
                        ui.close();
                    }
                    for (id, is_sound) in assets {
                        if *is_sound
                            && ui
                                .selectable_value(asset_id, Some(id.clone()), id)
                                .clicked()
                        {
                            result.changed = true;
                            ui.close();
                        }
                    }
                })
                .response;
            result.field(response, &mut false);
            ui.label(Text::Gain01.plain());
            result.field(text_with_id(ui, gain, 128, id.with("gain")), focus);
            if asset_id.as_ref().is_some_and(|id| {
                !assets
                    .iter()
                    .any(|(asset, is_sound)| asset == id && *is_sound)
            }) {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    Text::ScriptSoundUnavailable.plain(),
                );
            }
        }
        ValueDraft::AssetRef(value) => {
            let response = egui::ComboBox::from_label(Text::ScriptAssetReference.plain())
                .selected_text(value.as_deref().unwrap_or("None"))
                .show_ui(ui, |ui| {
                    result.changed |= ui
                        .selectable_value(value, None, Text::ComponentNoMaterial.plain())
                        .changed();
                    for (id, _) in assets {
                        result.changed |=
                            ui.selectable_value(value, Some(id.clone()), id).changed();
                    }
                })
                .response;
            result.field(response, focus);
            if value
                .as_ref()
                .is_some_and(|id| !assets.iter().any(|(asset, _)| asset == id))
            {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    Text::ScriptAssetUnavailable.plain(),
                );
            }
        }
    }
    result
}

// Only immutable authored/reset snapshots and owned DTOs cross this boundary.
use crate::behavior_worker::{
    Command as VmCommand, Event as VmEvent, Frame, Operation, RequestErrorKind, RunKey, State,
    Worker as VmWorker,
};
use runtime_commands::InvocationDraft;
use std::sync::Arc;
#[derive(Clone)]
enum Request {
    #[cfg(test)]
    Reset {
        key: RunKey,
        scene: Arc<rot_scene::Scene>,
        authoring: Arc<rot_scene::Authoring>,
        sounds: rot_app::audio::Sounds,
        clips: Arc<rot_behavior::Clips>,
    },
    ResetComponent {
        key: RunKey,
        scene: Arc<rot_scene::component_scene::ComponentScene>,
        sounds: rot_app::audio::Sounds,
        clips: Arc<rot_behavior::Clips>,
        meshes: rot_behavior::CollisionMeshes,
        physics: Arc<rot_scene::physics_settings::PhysicsSettings>,
    },
    Play(RunKey),
    RecordPlay {
        key: RunKey,
        settings: RecordingSettings,
    },
    Pause(RunKey),
    Step(RunKey),
    ProgramStep {
        key: RunKey,
        expected_tick: u64,
        map_identity: crate::behavior_worker::InputMapIdentity,
        expected_input_epoch: u64,
        frame: rot_scene::input::ActionFrame,
    },
    Dispatch {
        key: RunKey,
        binding_id: String,
        expected_commit_revision: u64,
        command_id: String,
        arguments: rot_scene::StateFields,
    },
    Invalidate(RunKey),
    Stop {
        key: RunKey,
        recorded_run: Option<RunKey>,
    },
}
impl Request {
    fn command(&self) -> VmCommand {
        match self {
            #[cfg(test)]
            Self::Reset {
                key,
                scene,
                authoring,
                sounds,
                clips,
            } => VmCommand::Reset {
                key: *key,
                scene: scene.clone(),
                authoring: authoring.clone(),
                sounds: sounds.clone(),
                clips: clips.clone(),
            },
            Self::ResetComponent {
                key,
                scene,
                sounds,
                clips,
                meshes,
                physics,
            } => VmCommand::ResetComponent {
                key: *key,
                scene: Arc::clone(scene),
                sounds: sounds.clone(),
                clips: clips.clone(),
                meshes: Arc::clone(meshes),
                physics: Arc::clone(physics),
            },
            Self::Play(key) => VmCommand::Play { key: *key },
            Self::RecordPlay { key, settings } => VmCommand::RecordPlay {
                key: *key,
                case_bytes: settings.case_bytes,
                expected_physics: Arc::clone(&settings.expected_physics),
            },
            Self::Pause(key) => VmCommand::Pause { key: *key },
            Self::Step(key) => VmCommand::Step { key: *key },
            Self::ProgramStep {
                key,
                expected_tick,
                map_identity,
                expected_input_epoch,
                frame,
            } => VmCommand::ProgramStep {
                key: *key,
                expected_tick: *expected_tick,
                map_identity: *map_identity,
                expected_input_epoch: *expected_input_epoch,
                frame: frame.clone(),
            },
            Self::Dispatch {
                key,
                binding_id,
                expected_commit_revision,
                command_id,
                arguments,
            } => VmCommand::Dispatch {
                key: *key,
                binding_id: binding_id.clone(),
                expected_commit_revision: *expected_commit_revision,
                command_id: command_id.clone(),
                arguments: arguments.clone(),
            },
            Self::Invalidate(key) => VmCommand::Invalidate { key: *key },
            Self::Stop { key, recorded_run } => VmCommand::Stop {
                key: *key,
                recorded_run: *recorded_run,
            },
        }
    }
}
#[derive(Clone, Copy)]
struct ControlFocus {
    id: egui::Id,
    key: RunKey,
    operation: Operation,
}
#[derive(Default)]
pub(super) struct RuntimeUi {
    pub focus_controls: bool,
    control_focus: Option<ControlFocus>,
    debug: runtime_debug::DebugUi,
    input_control: runtime_input::InputControl,
    audio_settings: rot_scene::audio_mixer::AudioMixerSettings,
    /// Mute Audio on the Game view, given to each new worker.
    audio_muted: bool,
    /// A test's Play renders its sound into memory.
    #[cfg(test)]
    offline_audio: bool,
    /// Players beside Play (0 reads as 1), given to each new worker; the
    /// editor's game is player 1 of them.
    play_players: u8,
    /// The Connection beside Players, given to each new worker.
    net_conditions: Option<rot_app::NetConditions>,
    /// The Game view's Language preview, given to each new Play.
    preview_language: Option<String>,
    /// The Game view's Test: Long Text, given to each new Play: the base
    /// language's strings lengthened, read when Play starts.
    preview_long_text: bool,
    /// The Audio Mixer pane's Mute and Solo, given to each new worker.
    bus_monitor: rot_app::audio::BusMonitor,
    transition_source: Option<String>,
    project_sources: crate::scene_editor::script_assets::ProjectSources,
    /// Clips decoded for Play, kept until their assets change.
    clip_cache: clip_cache::ClipCache,

    reload_asset_revision: Option<u64>,
    reload_observed: BTreeMap<String, String>,
    reload_error_source: Option<(String, crate::scene_editor::script_assets::ProjectSource)>,
    #[cfg(target_os = "linux")]
    pub(super) open_project_error: Option<(String, String, Option<u32>)>,
    hud_activation: hud_activation::HudActivationControl,
    spatial_feedback_index: usize,
    #[cfg_attr(not(test), allow(dead_code))]
    invocation: InvocationDraft,
    #[cfg(test)]
    command_action_frame: Option<u64>,
    context: Option<egui::Context>,
    awaiting: Option<(RunKey, Operation)>,
    worker: Option<VmWorker>,
    script_profile_epoch: u64,
    physics_debug_epoch: u64,
    pending: Option<Request>,
    identity: Option<(u64, u64, Option<u64>, u64)>,
    pub frame: Option<Frame>,
    pub visible: bool,
    pub stale: bool,
    ready: bool,
    playing: bool,
    pub status: String,
    pub diagnostic: Option<rot_behavior::Diagnostic>,
    #[cfg(any(target_os = "linux", windows))]
    authored_fault_run: Option<RunKey>,
    pub captured: Option<Arc<rot_scene::Authoring>>,
    shutdown: bool,
    stop_logs: Vec<rot_behavior::ScriptLog>,
    reset_key: Option<RunKey>,
    reset_ack: Option<RunKey>,
    reset_frame: Option<Frame>,
    pub reset_succeeded: Option<RunKey>,
    /// Play or Step pressed while the run was not ready: Play resets from
    /// the current scene first, then runs this once the reset completes.
    after_reset: Option<(RunKey, Operation)>,
    input_recording: Option<InputRecording>,
    recording_result: Option<Result<crate::behavior_worker::RecordedPlay, &'static str>>,
    /// The scene changed during Play: Play restarts from the new scene.
    restart_play: bool,
    play_view_from_editor: bool,
    // A Stop or a fresh entry can happen between two dock frames.
    play_view_boundary: bool,
    /// Last component scene snapshot synced to the active Play session for live edits.
    synced_scene: Option<Arc<rot_scene::component_scene::ComponentScene>>,
    synced_revision: Option<u64>,
    /// A Play, Pause or Step shortcut waiting for the next toolbar frame.
    shortcut: Option<PlayShortcut>,
    /// Play From Scene View: queued, then kept for restarts until Stop.
    play_start_request: Option<play_start::PlayStart>,
    play_start: Option<play_start::PlayStart>,
    open_parts: open_parts::OpenParts,
    /// The run is Simulate's. Read it through `simulating`.
    simulate: bool,
}
/// Play-mode shortcuts (Ctrl+P, Ctrl+Shift+P, Ctrl+Alt+P), as in Unity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayShortcut {
    /// Enter Play mode, or Stop when already in it.
    Play,
    /// Pause, or resume when paused.
    Pause,
    Step,
    /// Enter Play mode with no player input, or Stop when in it.
    Simulate,
}
#[derive(Clone, Copy)]
pub(super) enum RuntimeSource<'a> {
    #[cfg(test)]
    Legacy(&'a Session),
    /// The open scene, its project and file name when it has one, and the
    /// project's Input Actions, which Play gives every scene.
    Components(
        &'a rot_scene::component_scene::ComponentSession,
        Option<(
            &'a crate::scene_editor::project_startup::ProjectDirectory,
            &'a std::path::Path,
        )>,
        &'a rot_scene::input::ActionMap,
    ),
}

impl<'a> RuntimeSource<'a> {
    fn revision(self) -> u64 {
        match self {
            #[cfg(test)]
            Self::Legacy(session) => session.scene().revision,
            Self::Components(session, ..) => session.revision(),
        }
    }

    fn actions(self) -> &'a rot_scene::input::ActionMap {
        match self {
            #[cfg(test)]
            Self::Legacy(session) => &session.authoring().actions,
            Self::Components(_, _, actions) => actions,
        }
    }

    fn bindings_match(self, _captured: &rot_scene::Authoring) -> bool {
        match self {
            #[cfg(test)]
            Self::Legacy(session) => session.authoring().bindings == _captured.bindings,
            // The component session advances its revision for every edit.
            Self::Components(..) => true,
        }
    }
}

/// The Console's line for a localization file Play cannot read.
fn continues_without(message: &str) -> rot_behavior::ScriptLog {
    rot_behavior::ScriptLog {
        binding_id: String::new(),
        object_id: String::new(),
        level: rot_behavior::ScriptLogLevel::Warning,
        message: format!("{message} Play continues without it."),
        location: None,
    }
}

pub(crate) fn prepare_start_target(
    scene: &rot_scene::component_scene::ComponentScene,
    open: &[OpenPart],
    actions: &rot_scene::input::ActionMap,
    assets: Option<&rot_assets::AssetStore>,
) -> Result<
    (
        crate::behavior_worker::StartTarget,
        crate::scene_editor::script_assets::ProjectSources,
    ),
    String,
> {
    let (resolved, provenance) =
        crate::scene_editor::script_assets::resolved_with_open_scenes(scene, open, assets)?;
    let mut runtime_scene = resolved.unwrap_or_else(|| scene.clone());
    runtime_scene.actions.clone_from(actions);
    let runtime = rot_app::creation::RuntimeScene::from_components(Box::new(runtime_scene))?;
    let dependencies = runtime.draw_dependencies()?;
    for id in &dependencies.meshes {
        if assets.and_then(|store| store.mesh(id)).is_none() {
            return Err(format!("Import destination mesh {id}."));
        }
    }
    for (id, role) in &dependencies.texture_roles {
        if !assets
            .and_then(|store| store.texture(id))
            .is_some_and(|texture| texture.role == *role)
        {
            return Err(format!(
                "Import destination texture {id} with the required role."
            ));
        }
    }
    let sounds = runtime.sound_asset_references();
    let sound_snapshots = if sounds.uses_sound {
        let accepted = assets
            .map(rot_assets::AssetStore::sound_snapshots)
            .unwrap_or_default();
        for id in &sounds.assets {
            if !accepted.contains_key(id) {
                return Err(format!("Import destination sound {id}."));
            }
        }
        accepted
    } else {
        Default::default()
    };
    let clips = if runtime
        .active_animation_clip_ids()
        .map_err(|error| error.to_string())?
        .is_empty()
    {
        Default::default()
    } else {
        let accepted = assets
            .ok_or("Import destination animations.")?
            .clip_snapshots();
        rot_behavior::decode_clips(&accepted)?
    };
    Ok((
        crate::behavior_worker::StartTarget {
            runtime,
            sounds: sound_snapshots,
            clips,
            meshes: Arc::new(
                assets
                    .map(rot_assets::AssetStore::mesh_snapshots)
                    .unwrap_or_default(),
            ),
        },
        provenance,
    ))
}

impl RuntimeUi {
    pub(crate) fn project_script_source(
        &self,
        id: &str,
    ) -> Option<&crate::scene_editor::script_assets::ProjectSource> {
        self.project_sources.get(id)
    }

    pub(super) fn project_error_source(
        &self,
    ) -> Option<&crate::scene_editor::script_assets::ProjectSource> {
        let diagnostic = self.diagnostic.as_ref()?;
        let id = diagnostic.source_id.as_deref()?;
        let hash = diagnostic.source_hash.as_deref()?;
        if let Some((reloaded_id, source)) = &self.reload_error_source {
            if id == reloaded_id && hash == source.accepted_hash {
                return Some(source);
            }
        }
        let source = self.project_sources.get(id)?;
        (hash == source.accepted_hash).then_some(source)
    }

    pub(super) fn reload_scripts(
        &mut self,
        ctx: &egui::Context,
        assets: Option<&rot_assets::AssetStore>,
    ) {
        let (Some(worker), Some(frame), Some(assets)) = (&self.worker, &self.frame, assets) else {
            return;
        };
        if !self.ready
            || self.stale
            || self.project_sources.is_empty()
            || self.reload_asset_revision == Some(assets.revision())
            || !worker.accepts(frame.key)
        {
            return;
        }
        for (source_id, captured) in &self.project_sources {
            let observed = self
                .reload_observed
                .get(source_id)
                .unwrap_or(&captured.accepted_hash);
            let Some((provenance, source)) = crate::scene_editor::script_assets::reload_candidate(
                assets,
                &captured.asset_id,
                observed,
            ) else {
                continue;
            };
            let hash = provenance.accepted_hash.clone();
            let command = VmCommand::ReloadScript {
                key: frame.key,
                scene_id: frame.scene.id.clone(),
                source_id: source_id.clone(),
                provenance,
                source,
            };
            match worker.try_request(command) {
                Ok(()) => {
                    self.reload_observed.insert(source_id.clone(), hash);
                }
                Err(error) if error.kind == RequestErrorKind::Busy => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(20));
                    return;
                }
                Err(_) => return,
            }
        }
        self.reload_asset_revision = Some(assets.revision());
    }

    fn clear_script_reload(&mut self) {
        self.reload_asset_revision = None;
        self.reload_observed.clear();
        self.reload_error_source = None;
    }

    pub fn queue_shortcut(&mut self, shortcut: PlayShortcut) {
        self.shortcut = Some(shortcut);
    }
    /// Play mode: the game view is showing a run that has not been stopped.
    pub fn in_play_mode(&self) -> bool {
        self.visible && self.worker.is_some() && (self.ready || self.playing)
            || self.after_reset.is_some()
    }
    /// Keep an existing Play layout while its frame is temporarily unavailable.
    pub(super) fn play_view_continues(&self) -> bool {
        self.in_play_mode() || self.visible && (self.reset_key.is_some() || self.restart_play)
    }
    pub(super) fn native_play_view(&self) -> bool {
        self.play_view_from_editor
    }
    pub(super) fn take_play_view_boundary(&mut self) -> bool {
        std::mem::take(&mut self.play_view_boundary)
    }
    #[cfg(any(unix, windows))]
    pub(crate) fn play_transition_pending(&self) -> bool {
        self.reset_key.is_some()
            || self.pending.is_some()
            || self.awaiting.is_some()
            || self.after_reset.is_some()
    }

    pub fn play_save_data_idle(&self) -> bool {
        !self.in_play_mode()
            && self.reset_key.is_none()
            && !matches!(self.awaiting, Some((_, Operation::Stop)))
            && !matches!(self.pending, Some(Request::Stop { .. }))
    }

    pub fn cancel_control_focus(&mut self) {
        self.control_focus = None;
    }
    fn arm_control_focus(&mut self, response: &egui::Response, key: RunKey, operation: Operation) {
        self.control_focus = response.has_focus().then_some(ControlFocus {
            id: response.id,
            key,
            operation,
        });
    }
    fn maintain_control_focus(&mut self, ctx: &egui::Context) {
        let Some(request) = self.control_focus else {
            return;
        };
        let new_intent = ctx.input(|input| {
            !input.focused
                || input.pointer.any_pressed()
                || input.events.iter().enumerate().any(|(index, event)| {
                    // Winit emits printable text immediately after its key.
                    // A repeated Space remains the same held button gesture.
                    if request.operation == Operation::Command
                        && matches!(event, egui::Event::Text(text) if text == " ")
                        && matches!(input.events[..index].last(),
                            Some(egui::Event::Key { key: egui::Key::Space, pressed: true,
                                repeat: true, modifiers, .. }) if !modifiers.any())
                    {
                        return false;
                    }
                    if request.operation == Operation::Command
                        && matches!(event,
                        egui::Event::MouseWheel { delta, .. } if *delta != egui::Vec2::ZERO)
                    {
                        return true;
                    }
                    if request.operation == Operation::Command
                        && matches!(event,
                        egui::Event::Key { key: egui::Key::Enter | egui::Key::Space,
                            pressed: true, repeat: true, modifiers, .. } if !modifiers.any())
                    {
                        return false;
                    }
                    matches!(
                        event,
                        egui::Event::Key { pressed: true, .. }
                            | egui::Event::Text(_)
                            | egui::Event::Paste(_)
                    )
                })
        });
        if new_intent
            || ctx.text_edit_focused()
            || egui::Popup::is_any_open(ctx)
            || ctx.memory(|memory| {
                memory.top_modal_layer().is_some()
                    || memory.focused().is_some_and(|id| id != request.id)
            })
            || self.input_owned()
            || self.shutdown
            || self.current_run() != Some(request.key)
            || self.debug_snapshot().is_some()
        {
            self.cancel_control_focus();
        }
    }
    fn restore_control_focus(&mut self, response: &egui::Response) {
        let Some(request) = self.control_focus else {
            return;
        };
        if request.id != response.id
            || !response.enabled()
            || self.pending.is_some()
            || self.awaiting.is_some()
        {
            return;
        }
        let frame_ready = self.ready
            && self
                .frame
                .as_ref()
                .is_some_and(|frame| frame.key == request.key);
        let complete = match request.operation {
            Operation::Reset | Operation::Pause | Operation::Step | Operation::Command => {
                frame_ready && !self.playing
            }
            Operation::Play => frame_ready && self.playing,
            Operation::Stop => !self.ready && !self.playing,
            Operation::Invalidate => false,
        };
        if complete {
            response.request_focus();
            if request.operation == Operation::Command {
                response.scroll_to_me(None);
            }
            self.cancel_control_focus();
        }
    }
    pub(super) fn paint_play_border(&self, ui: &egui::Ui, rect: egui::Rect) {
        if self.in_play_mode() {
            let painter = ui.painter().with_clip_rect(rect);
            let paused = self.displayed_frame().is_some() && !self.is_playing();
            let border = if paused {
                ui.visuals().warn_fg_color
            } else {
                crate::editor_theme::ROT_RED
            };
            painter.rect_stroke(
                rect,
                0.0,
                egui::Stroke::new(2.0, border),
                egui::StrokeKind::Inside,
            );
            if paused || self.simulating() {
                let badge = painter.layout_no_wrap(
                    if paused {
                        "Paused"
                    } else {
                        Text::Simulating.plain()
                    }
                    .into(),
                    egui::TextStyle::Body.resolve(ui.style()),
                    ui.visuals().text_color(),
                );
                let padding = egui::vec2(8.0, 4.0);
                let size = badge.size() + padding * 2.0;
                let rect = egui::Rect::from_min_size(
                    rect.right_bottom() - size - egui::vec2(8.0, 8.0),
                    size,
                );
                painter.rect_filled(rect, 4, ui.visuals().extreme_bg_color);
                painter.galley(rect.min + padding, badge, ui.visuals().text_color());
            }
        }
    }

    pub fn is_playing(&self) -> bool {
        self.playing && self.debug_snapshot().is_none()
    }
    /// Retained frame currently selected for display, including stale frames.
    /// Callers classify currency separately without replacing its shown pose.
    pub(crate) fn displayed_frame(&self) -> Option<&Frame> {
        self.frame.as_ref().filter(|_| self.visible)
    }
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn authored_fault_frame(&self) -> Option<&Frame> {
        self.frame.as_ref().filter(|frame| {
            self.authored_fault_run == Some(frame.key) && frame.scene_visit.is_none()
        })
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn invalidate_authored_fault_run(&mut self) {
        self.authored_fault_run = None;
    }

    pub(crate) fn present_audio(&self, frame: &Frame) {
        if self.is_playing() && frame.audio_enabled {
            if let Some(worker) = &self.worker {
                worker.present_audio(frame.key, std::time::Instant::now());
            }
        }
    }

    pub fn observe(
        &mut self,
        generation: u64,
        revision: u64,
        asset_revision: Option<u64>,
        shader_revision: u64,
    ) {
        let next = (generation, revision, asset_revision, shader_revision);
        if self.identity == Some(next) {
            return;
        }
        let previous = self.identity.replace(next);
        self.synced_scene = None;
        self.synced_revision = None;
        self.supersede_hud_activation("Authored scene/content changed");
        self.invocation = InvocationDraft::default();
        self.supersede_operation();
        let was_playing = self.playing
            || self.restart_play
            || matches!(self.after_reset, Some((_, Operation::Play)));
        self.clear_reset();
        if let Some(worker) = &mut self.worker {
            if self.shutdown {
                return;
            }
            match worker.advance(generation, revision) {
                Ok(key) => self.pending = Some(Request::Invalidate(key)),
                Err(error) => self.status = error.to_string(),
            }
            // An edit during Play applies to the scene and restarts Play.
            self.restart_play = was_playing;
            self.stale = self.frame.is_some();
            self.ready = false;
            self.playing = false;
            self.visible = was_playing;
            self.status = if was_playing {
                Text::SceneChangedRestartingPlay.plain().into()
            } else {
                Text::BehaviorUiSceneChangedPressPlay.plain().into()
            };
        }
        if previous.is_some_and(|old| old.0 != generation) {
            self.clear_debug_document();
            self.frame = None;
            self.captured = None;
            self.diagnostic = None;
            self.project_sources.clear();
        }
    }
    /// Sync component-scene edits live into an active Play session when non-structural,
    /// falling back to a clean Play restart when structural or script-source changes occur.
    pub fn observe_component(
        &mut self,
        generation: u64,
        revision: u64,
        asset_revision: Option<u64>,
        scene: &rot_scene::component_scene::ComponentScene,
    ) {
        let next = (generation, revision, asset_revision, 0);
        if self.identity == Some(next) {
            return;
        }
        let same_assets_and_gen = self.identity.is_some_and(|(old_gen, _, old_assets, _)| {
            old_gen == generation && old_assets == asset_revision
        });
        let live_eligible = same_assets_and_gen
            && self.in_play_mode()
            && self.ready
            && !self.stale
            && self.pending.is_none()
            && self.awaiting.is_none()
            && !self.shutdown
            && self.debug_snapshot().is_none()
            && self
                .frame
                .as_ref()
                .is_some_and(|frame| frame.scene.id == scene.id);
        if live_eligible {
            if let (Some(prev_scene), Some(worker)) = (&self.synced_scene, &self.worker) {
                if let Some(patch) =
                    rot_behavior::LiveComponentPatch::from_scene_diff(prev_scene, scene)
                {
                    let key = worker.current_key();
                    let visit = self.displayed_frame().and_then(Frame::visit_number);
                    if patch.is_empty() || worker.submit_live_patch(key, visit, patch) {
                        self.identity = Some(next);
                        self.synced_scene = Some(Arc::new(scene.clone()));
                        self.synced_revision = Some(revision);
                        return;
                    }
                }
            }
        }
        self.observe(generation, revision, asset_revision, 0);
    }

    pub fn submit_live_patch(&mut self, patch: rot_behavior::LiveComponentPatch) -> bool {
        if patch.is_empty()
            || !self.in_play_mode()
            || !self.ready
            || self.stale
            || self.shutdown
            || self.debug_snapshot().is_some()
        {
            return false;
        }
        let visit = self.displayed_frame().and_then(Frame::visit_number);
        self.worker
            .as_ref()
            .is_some_and(|worker| worker.submit_live_patch(worker.current_key(), visit, patch))
    }

    /// A project settings transaction advances the document revision without
    /// editing an authored scene or changing the scene running in Play.
    pub(crate) fn observe_physics_settings(
        &mut self,
        generation: u64,
        revision: u64,
        asset_revision: Option<u64>,
        settings: rot_scene::physics_settings::PhysicsSettings,
    ) {
        let next = (generation, revision, asset_revision, 0);
        let previous_matches = revision.checked_sub(1).is_some_and(|previous| {
            self.identity == Some((generation, previous, asset_revision, 0))
        });
        if previous_matches && !self.shutdown {
            if let Some(worker) = &self.worker {
                let key = worker.current_key();
                if key.generation == generation
                    && (self.ready || self.reset_key == Some(key))
                    && worker.submit_physics_settings(key, revision, settings)
                {
                    self.identity = Some(next);
                    return;
                }
            }
        }
        self.observe(generation, revision, asset_revision, 0);
    }

    pub(super) fn frame_is_current(&self, frame: &Frame, authored_revision: u64) -> bool {
        !self.stale
            && self.ready
            && self.current_run() == Some(frame.key)
            && (frame.key.authored_revision == authored_revision
                || self.synced_revision == Some(authored_revision)
                || self.synced_scene.is_some() && frame.physics_revision == Some(authored_revision))
    }

    /// Whether the running Play's worker has Mute Audio, and its audio
    /// output too when the scene uses sound.
    #[cfg(test)]
    pub(super) fn game_audio_muted_in_play(&self) -> Option<bool> {
        let worker = self.worker.as_ref()?;
        let muted = worker.audio_muted();
        match worker.audio_report(worker.current_key()) {
            Some(report) if report.muted != muted => None,
            _ => Some(muted),
        }
    }

    /// Mute Audio: silence Play from now on, without changing any volume.
    pub(super) fn set_game_audio_muted(&mut self, muted: bool) {
        if self.audio_muted == muted {
            return;
        }
        self.audio_muted = muted;
        if let Some(worker) = &self.worker {
            worker.set_audio_muted(muted);
        }
    }

    /// Players beside Play: scripts in the editor's game read it as
    /// `host.net.play_players`. A change while stopped makes the next Play
    /// start from a fresh Reset, which reads it.
    pub(super) fn set_play_players(&mut self, players: u8) {
        let players = players.max(1);
        if self.play_players.max(1) == players {
            return;
        }
        self.play_players = players;
        if let Some(worker) = &self.worker {
            worker.set_play_players(players);
        }
        if !self.in_play_mode() && !self.playing {
            self.ready = false;
        }
    }

    /// The Connection beside Players: the editor's game in the next Play
    /// sends slowly and unevenly, or as normal with `None`.
    pub(super) fn set_net_conditions(&mut self, conditions: Option<rot_app::NetConditions>) {
        if self.net_conditions == conditions {
            return;
        }
        self.net_conditions = conditions;
        if let Some(worker) = &self.worker {
            worker.set_net_conditions(conditions);
        }
        if !self.in_play_mode() && !self.playing {
            self.ready = false;
        }
    }

    /// The conditions the next Play's game gets, and those its worker holds.
    #[cfg(test)]
    pub(super) fn net_conditions(
        &self,
    ) -> (
        Option<rot_app::NetConditions>,
        Option<Option<rot_app::NetConditions>>,
    ) {
        (
            self.net_conditions,
            self.worker.as_ref().map(|worker| worker.net_conditions()),
        )
    }

    /// The Game view's Language preview: the next Play starts in this column
    /// over the saved choice. `None` is the project's normal start.
    pub(super) fn set_preview_language(&mut self, language: Option<String>, long_text: bool) {
        self.preview_language = language;
        self.preview_long_text = long_text;
    }

    pub(super) fn bus_monitor(&self) -> &rot_app::audio::BusMonitor {
        &self.bus_monitor
    }

    /// The Audio Mixer pane's Mute and Solo: change what Play lets through
    /// from now on, without changing any volume.
    pub(super) fn set_bus_monitor(&mut self, monitor: rot_app::audio::BusMonitor) {
        if self.bus_monitor == monitor {
            return;
        }
        if let Some(worker) = &self.worker {
            worker.set_audio_monitor(monitor.clone());
        }
        self.bus_monitor = monitor;
    }

    /// The Mute and Solo the running Play's worker has, and its audio
    /// output too when the scene uses sound.
    #[cfg(test)]
    pub(super) fn bus_monitor_in_play(&self) -> Option<rot_app::audio::BusMonitor> {
        let worker = self.worker.as_ref()?;
        let monitor = worker.audio_monitor();
        match worker.audio_report(worker.current_key()) {
            Some(report) if report.monitor != monitor => None,
            _ => Some(monitor),
        }
    }

    /// Have Play render its sound into memory, a tick each time it
    /// publishes, so the test hears nothing and can read each voice.
    #[cfg(test)]
    pub(super) fn render_audio_offline(&mut self) {
        self.offline_audio = true;
        if let Some(worker) = &self.worker {
            worker.render_audio_offline();
        }
    }

    /// Each Audio Source voice the running Play holds: seconds into its
    /// clip, and paused.
    #[cfg(test)]
    pub(super) fn audio_sources_in_play(
        &self,
    ) -> Option<std::collections::BTreeMap<String, (f64, bool)>> {
        let worker = self.worker.as_ref()?;
        Some(worker.audio_report(worker.current_key())?.sources)
    }

    #[cfg(test)]
    pub(super) fn inject_audio_peaks(&self, peaks: std::collections::BTreeMap<String, f32>) {
        if let Some(worker) = &self.worker {
            worker.inject_audio_peaks(peaks);
        }
    }

    #[cfg(test)]
    pub(super) fn inject_audio_reductions(
        &self,
        reductions: std::collections::BTreeMap<String, f32>,
    ) {
        if let Some(worker) = &self.worker {
            worker.inject_audio_reductions(reductions);
        }
    }

    #[cfg(test)]
    pub(super) fn inject_audio_ducks(&self, ducks: std::collections::BTreeMap<String, f32>) {
        if let Some(worker) = &self.worker {
            worker.inject_audio_ducks(ducks);
        }
    }

    pub(super) fn set_audio_settings(
        &mut self,
        settings: rot_scene::audio_mixer::AudioMixerSettings,
    ) {
        if let Some(worker) = &self.worker {
            worker.set_audio_settings(settings.clone());
        }
        self.audio_settings = settings;
    }

    pub(super) fn configure_physics_debug(&mut self, epoch: u64) {
        if self.physics_debug_epoch != epoch {
            self.physics_debug_epoch = epoch;
            if let Some(worker) = &self.worker {
                worker.configure_physics_debug(epoch);
            }
        }
    }

    pub(super) fn configure_script_profile(&mut self, epoch: u64) {
        if self.script_profile_epoch != epoch {
            self.script_profile_epoch = epoch;
            if let Some(worker) = &self.worker {
                worker.configure_script_profile(epoch);
            }
        }
    }

    /// Queue a Console command line for Play's next tick.
    pub(super) fn type_command(&self, line: &str) -> Result<(), &'static str> {
        match &self.worker {
            Some(worker) if self.in_play_mode() => worker.type_command(line),
            _ => Err("Commands run while the game plays"),
        }
    }

    /// Ask Play for its Lua heap and clips; None when Play has no worker.
    pub(super) fn request_memory(&self) -> Option<u64> {
        Some(self.worker.as_ref()?.request_memory())
    }

    pub(super) fn take_memory(
        &self,
        request: u64,
    ) -> Option<Vec<rot_render::profiler::memory::MemoryRow>> {
        self.worker.as_ref()?.take_memory(request)
    }

    pub(super) fn take_script_profile_failure(
        &self,
        epoch: u64,
    ) -> Option<Arc<crate::behavior_worker::PlayProfile>> {
        (epoch != 0)
            .then(|| self.worker.as_ref()?.take_script_profile_failure(epoch))
            .flatten()
    }

    fn ensure_worker(&mut self, ctx: &egui::Context) -> Result<(), String> {
        if self.worker.is_none() {
            let ctx = ctx.clone();
            let worker = VmWorker::start(Some(Arc::new(move || ctx.request_repaint())))?;
            worker.set_input_settings(self.input_settings());
            worker.set_audio_settings(self.audio_settings.clone());
            worker.configure_script_profile(self.script_profile_epoch);
            worker.configure_physics_debug(self.physics_debug_epoch);
            worker.observe_gamepad(self.input_control.gamepad_connected);
            worker.observe_pad_slots(self.input_control.pad_slots);
            worker.set_audio_muted(self.audio_muted);
            worker.set_play_players(self.play_players.max(1));
            worker.set_net_conditions(self.net_conditions);
            worker.set_simulate(self.simulate);
            worker.set_audio_monitor(self.bus_monitor.clone());
            #[cfg(test)]
            if self.offline_audio {
                worker.render_audio_offline();
            }
            self.worker = Some(worker);
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn reset(
        &mut self,
        ctx: &egui::Context,
        session: &Session,
        generation: u64,
    ) -> Result<RunKey, String> {
        self.reset_source(ctx, RuntimeSource::Legacy(session), generation, None)
    }

    /// Reset from accepted sounds and clips. Decode failures leave the worker unchanged.
    fn reset_source(
        &mut self,
        ctx: &egui::Context,
        source: RuntimeSource<'_>,
        generation: u64,
        assets: Option<&rot_assets::AssetStore>,
    ) -> Result<RunKey, String> {
        let sounds = assets
            .map(rot_assets::AssetStore::sound_snapshots)
            .unwrap_or_default();
        let mut decode_clips = |has_animations: bool| -> Result<Arc<rot_behavior::Clips>, String> {
            match assets {
                Some(store) if has_animations => self.clip_cache.decoded(store),
                _ => Ok(Arc::default()),
            }
        };
        let revision = source.revision();
        match source {
            #[cfg(test)]
            RuntimeSource::Legacy(session) => {
                let mut scene = session.scene().clone();
                scene.revision = revision;
                let clips = decode_clips(!scene.animations.is_empty())?;
                let key = self.new_run(ctx, generation, revision)?;
                self.project_sources.clear();
                self.transition_source = None;
                let worker = self.worker.as_mut().unwrap();
                worker.set_start_transition(key, None);
                let authoring = Arc::new(session.authoring().clone());
                self.captured = Some(authoring.clone());
                self.pending = Some(Request::Reset {
                    key,
                    scene: Arc::new(scene),
                    authoring,
                    sounds,
                    clips,
                });
                self.finish_reset_submission(key);
                Ok(key)
            }
            RuntimeSource::Components(session, project_route, actions) => {
                let scene = session.scene();
                let (resolved, project_sources) =
                    crate::scene_editor::script_assets::resolved_with_open_scenes(
                        scene,
                        self.open_parts.next(),
                        assets,
                    )?;
                // Play gives the scene the project's Input Actions.
                let mut runtime_scene = resolved.unwrap_or_else(|| scene.clone()).without_folders();
                runtime_scene.actions.clone_from(actions);
                let component_scene = Arc::new(play_start::with_play_start(
                    &mut self.play_start,
                    &mut self.stop_logs,
                    runtime_scene,
                ));
                let clips = decode_clips(!component_scene.all_animation_clip_ids().is_empty())?;
                let addressed = match (project_route, assets) {
                    (Some(_), Some(store)) => crate::scene_editor::PlayAddressed::capture(store)?,
                    _ => None,
                };
                let mut project_sources = project_sources;
                for (key, source) in addressed.iter().flat_map(|all| &all.sources) {
                    let source = || source.clone();
                    project_sources.entry(key.clone()).or_insert_with(source);
                }
                let key = self.new_run(ctx, generation, revision)?;
                self.project_sources = project_sources;
                self.synced_scene = Some(Arc::new(scene.clone()));
                self.synced_revision = Some(revision);
                let mut physics = rot_scene::physics_settings::PhysicsSettings::default();
                let play_scenes = match project_route {
                    Some((project, path)) => {
                        let observation = Arc::new(project.observe_chosen()?);
                        self.set_audio_settings(observation.audio_settings()?);
                        physics = observation.physics_settings()?;
                        let entries = observation.play_scene_list()?;
                        let saves = project.play_save_store()?.with_rules(
                            observation
                                .player_window()?
                                .saves
                                .rules(&project.play_save_rule_name()),
                        );
                        let strings = match observation.string_table() {
                            Ok(found) => found.map(|(_, table)| table),
                            Err(message) => {
                                self.stop_logs.push(continues_without(&message));
                                None
                            }
                        };
                        let language_assets = match observation.language_assets() {
                            Ok(found) => found.map(|(_, table)| table),
                            Err(message) => {
                                self.stop_logs.push(continues_without(&message));
                                None
                            }
                        };
                        let mut preview_language = self.preview_language.clone();
                        let strings = match strings {
                            // Test: Long Text: a lengthened copy of the base
                            // column, which Play starts in. Nothing is saved.
                            Some(table) if self.preview_long_text => {
                                use rot_scene::localization::pseudo;
                                let settings = observation
                                    .player_window()
                                    .map(|player| player.localization.clone())
                                    .unwrap_or_default();
                                preview_language =
                                    pseudo::base_language(&settings, &table.languages);
                                Some(Arc::new(match &preview_language {
                                    Some(base) => pseudo::lengthen_column(&table, base),
                                    None => (*table).clone(),
                                }))
                            }
                            strings => strings,
                        };
                        path.file_name().and_then(|name| name.to_str()).map(|name| {
                            crate::behavior_worker::PlayScenes {
                                project: project.clone(),
                                saves,
                                strings,
                                language_assets,
                                preview_language,
                                entries,
                                observation,
                                initial_file: name.to_owned(),
                                initial_scene: self.synced_scene.as_ref().unwrap().clone(),
                                open_parts: self.open_parts.next().to_vec(),
                                actions: Arc::new(actions.clone()),
                                assets: assets.map(rot_assets::AssetStore::play_snapshot),
                                addressed,
                            }
                        })
                    }
                    None => None,
                };
                self.transition_source = play_scenes.as_ref().map(|_| component_scene.id.clone());
                self.worker
                    .as_mut()
                    .unwrap()
                    .set_play_scenes(key, play_scenes);
                self.captured = Some(Arc::new(rot_scene::Authoring {
                    sources: component_scene.script_sources_snapshot(),
                    actions: component_scene.actions.clone(),
                    hud: component_scene.hud.clone(),
                    ..Default::default()
                }));
                self.pending = Some(Request::ResetComponent {
                    key,
                    scene: component_scene,
                    sounds,
                    clips,
                    physics: Arc::new(physics),
                    meshes: Arc::new(
                        assets
                            .map(rot_assets::AssetStore::mesh_snapshots)
                            .unwrap_or_default(),
                    ),
                });
                self.open_parts.started();
                self.finish_reset_submission(key);
                Ok(key)
            }
        }
    }

    fn new_run(
        &mut self,
        ctx: &egui::Context,
        generation: u64,
        revision: u64,
    ) -> Result<RunKey, String> {
        self.ensure_worker(ctx)?;
        self.interrupt_input_recording(Text::PlayCheckRecordingInterrupted.plain());
        self.supersede_hud_activation("Runtime Reset superseded HUD activation");
        self.supersede_operation();
        let key = self
            .worker
            .as_mut()
            .unwrap()
            .advance(generation, revision)
            .map_err(|error| error.to_string())?;
        // The earlier run has ended, so only this one reads the choice.
        self.worker.as_ref().unwrap().set_simulate(self.simulate);
        #[cfg(any(target_os = "linux", windows))]
        self.invalidate_authored_fault_run();
        Ok(key)
    }

    fn finish_reset_submission(&mut self, key: RunKey) {
        self.begin_reset(key);
        self.diagnostic = None;
        self.status = Text::StartingPlay.plain().into();
        self.flush();
    }
    fn clear_reset(&mut self) {
        self.reset_key = None;
        self.reset_ack = None;
        self.reset_frame = None;
        self.reset_succeeded = None;
        self.after_reset = None;
    }
    fn begin_reset(&mut self, key: RunKey) {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.authored_fault_run = Some(key);
        }
        self.clear_script_reload();
        self.invocation = InvocationDraft::default();
        self.spatial_feedback_index = 0;
        self.clear_reset();
        self.reset_key = Some(key);
        self.ready = false;
        self.stale = self.frame.is_some();
        self.playing = false;
    }
    fn acknowledge_reset(&mut self, key: RunKey, tick: u64) {
        if self.reset_key == Some(key) {
            self.status = format!("Waiting for the viewport at tick {tick}…");
            self.reset_ack = Some(key);
            self.complete_reset();
        }
    }
    fn accept_frame(&mut self, frame: Frame) {
        if let Some(key) = self.reset_key {
            if frame.key == key {
                self.reset_frame = Some(frame);
                self.complete_reset();
            }
        } else if self.ready {
            if let Some(visit) = &frame.scene_visit {
                if self
                    .frame
                    .as_ref()
                    .and_then(|old| old.scene_visit.as_ref())
                    .is_none_or(|old| old.number != visit.number)
                {
                    self.supersede_hud_activation("Scene visit superseded HUD activation");
                    self.status = format!("Started {}.", frame.scene.id);
                    self.project_sources = visit.sources.clone().unwrap_or_default();
                    self.clear_script_reload();
                    self.diagnostic = None;
                    self.synced_scene = None;
                    self.synced_revision = None;
                }
                self.captured = Some(frame.authoring.clone());
            }
            self.frame = Some(frame);
        }
    }
    fn complete_reset(&mut self) {
        if let Some(key) = self.reset_key {
            if self.reset_ack == Some(key)
                && self
                    .reset_frame
                    .as_ref()
                    .is_some_and(|frame| frame.key == key)
            {
                self.frame = self.reset_frame.take();
                self.reset_key = None;
                self.reset_ack = None;
                self.ready = true;
                self.stale = false;
                self.visible = true;
                self.reset_succeeded = Some(key);
                self.status = Text::ReadyToPlay.plain().into();
                if let Some((after, operation)) = self.after_reset.take() {
                    if after == key && self.pending.is_none() {
                        self.pending = Some(if operation == Operation::Step {
                            Request::Step(key)
                        } else {
                            self.recorded_play_request(key)
                        });
                        self.flush();
                    }
                }
            }
        }
    }
    fn flush(&mut self) {
        let (Some(worker), Some(request)) = (&self.worker, &self.pending) else {
            return;
        };
        let command = request.command();
        let key = command.key();
        if self.reset_key == Some(key) {
            if worker
                .set_debug_actions(self.debugger_actions().to_vec())
                .is_err()
            {
                return;
            }
            match worker.set_breakpoints(key, self.resolved_debugger_points()) {
                Ok(_) => {}
                Err(crate::behavior_worker::DebugRequestError::Busy) => return,
                Err(error) => {
                    self.status = error.to_string();
                    self.fail_operation();
                    self.pending = None;
                    self.clear_reset();
                    return;
                }
            }
        }
        match worker.try_request(command) {
            Ok(()) => {
                self.awaiting = Some((
                    key,
                    match request {
                        #[cfg(test)]
                        Request::Reset { .. } => Operation::Reset,
                        Request::ResetComponent { .. } => Operation::Reset,
                        Request::Play(_) | Request::RecordPlay { .. } => Operation::Play,
                        Request::Pause(_) => Operation::Pause,
                        Request::Step(_) | Request::ProgramStep { .. } => Operation::Step,
                        Request::Dispatch { .. } => Operation::Command,
                        Request::Invalidate(_) => Operation::Invalidate,
                        Request::Stop { .. } => Operation::Stop,
                    },
                ));
                self.pending = None;
            }
            Err(error) if error.kind == RequestErrorKind::Busy => {}
            Err(error) => {
                self.status = error.to_string();
                self.fail_operation();
                self.interrupt_input_recording(Text::PlayCheckRecordingInterrupted.plain());
                self.pending = None;
                if self.reset_key == Some(key) {
                    self.clear_reset();
                }
                self.ready = false;
                self.playing = false;
            }
        }
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        self.context = Some(ctx.clone());
        loop {
            let event = self.worker.as_ref().map(VmWorker::poll_event);
            match event {
                Some(Ok(event)) => {
                    if !self.worker.as_ref().unwrap().accepts(event.key()) {
                        continue;
                    }
                    let program_step_pending = self.program_step_pending();
                    if !matches!(
                        &event,
                        VmEvent::HudActivation { .. } | VmEvent::ScriptReload { .. }
                    ) {
                        self.accept_operation(&event);
                    }
                    match event {
                        VmEvent::ScriptReload {
                            scene_id,
                            source_id,
                            provenance,
                            result,
                            ..
                        } => {
                            if self
                                .frame
                                .as_ref()
                                .is_none_or(|frame| frame.scene.id != scene_id)
                            {
                                continue;
                            }
                            match result {
                                Ok(true) => {
                                    self.project_sources.insert(source_id.clone(), provenance);
                                    if self.reload_error_source.is_some()
                                        && self.diagnostic.as_ref().is_some_and(|diagnostic| {
                                            diagnostic.source_id.as_deref() == Some(&source_id)
                                        })
                                    {
                                        self.reload_error_source = None;
                                        self.diagnostic = None;
                                        self.status = if self.playing {
                                            Text::Playing
                                        } else {
                                            Text::ReadyToPlay
                                        }
                                        .plain()
                                        .into();
                                    }
                                }
                                Ok(false) => {}
                                Err(diagnostic) => {
                                    let path = &provenance.source;
                                    let location = diagnostic.line.map_or_else(
                                        || path.clone(),
                                        |line| format!("{path}:{line}"),
                                    );
                                    self.status =
                                        format!("{} {location}", Text::PlayRefreshFailed.plain());
                                    self.reload_error_source = Some((source_id, provenance));
                                    self.diagnostic = Some(diagnostic);
                                }
                            }
                        }
                        VmEvent::HudActivation {
                            key,
                            activation_id,
                            button_id,
                            result,
                        } => {
                            self.accept_hud_activation(key, activation_id, button_id, result);
                        }
                        VmEvent::Reset { key, run } => self.acknowledge_reset(key, run.tick),
                        VmEvent::Command { receipt, .. } => {
                            self.status =
                                format!("Ran {} at tick {}.", receipt.command_id, receipt.tick);
                        }
                        VmEvent::Step { run, .. } => {
                            self.playing = false;
                            self.status = format!("Advanced to tick {}.", run.tick)
                        }
                        VmEvent::State {
                            key,
                            state,
                            last_good,
                            stop_output,
                            ..
                        } => match state {
                            State::Playing => {
                                self.playing = true;
                                self.status = Text::Playing.plain().into();
                            }
                            State::Paused => {
                                self.playing = false;
                                self.status = format!(
                                    "Paused at tick {}",
                                    last_good
                                        .map(|run| run.tick.to_string())
                                        .as_deref()
                                        .unwrap_or("none")
                                );
                            }
                            State::Invalidated => {
                                self.interrupt_input_recording(
                                    Text::PlayCheckRecordingInterrupted.plain(),
                                );
                                self.ready = false;
                                self.playing = false;
                                self.stale = self.frame.is_some();
                                self.status = Text::SceneChangedStartPlayAgain.plain().into();
                            }
                            State::Stopped => {
                                self.ready = false;
                                self.playing = false;
                                self.visible = false;
                                self.stale = self.frame.is_some();
                                self.status = format!(
                                    "Stopped at tick {}.",
                                    last_good
                                        .map(|run| run.tick.to_string())
                                        .as_deref()
                                        .unwrap_or("none")
                                );
                                let recorded = stop_output.and_then(|output| {
                                    self.stop_logs.extend(output.logs);
                                    self.reload_error_source = None;
                                    self.diagnostic = output.diagnostic;
                                    output.recording
                                });
                                self.acknowledge_recording_stop(key, recorded);
                            }
                        },
                        VmEvent::Error {
                            operation,
                            diagnostic,
                            last_good,
                            ..
                        } => {
                            // The transition may already have published its new frame
                            // when a destination Step reports its first error.
                            if self.transition_source.is_some() {
                                self.accept_latest_frame();
                            }
                            self.playing = false;
                            self.interrupt_input_recording(
                                Text::PlayCheckRecordingInterrupted.plain(),
                            );
                            if operation == Operation::Reset {
                                self.clear_reset();
                                self.ready = false;
                                self.stale = self.frame.is_some();
                            }
                            let summary = play_failure(operation).plain();
                            let file = diagnostic.source_id.as_deref().and_then(|id| {
                                self.project_sources
                                    .get(id)
                                    .map(|source| source.source.as_str())
                                    .or_else(|| {
                                        id.starts_with("asset-lua-")
                                            .then_some(id)
                                            .and_then(|id| self.captured.as_ref()?.sources.get(id))
                                            .and_then(|source| source.label.as_deref())
                                            .filter(|path| path.ends_with(".lua"))
                                    })
                            });
                            let summary = file.map_or_else(
                                || summary.to_owned(),
                                |path| format!("{summary} {path}"),
                            );
                            self.status = if let Some(run) = last_good {
                                format!(
                                    "{summary}\n{} {}",
                                    Text::PlayLastGoodTick.plain(),
                                    run.tick
                                )
                            } else {
                                summary
                            };
                            self.reload_error_source = None;
                            self.diagnostic = Some(diagnostic);
                        }
                        VmEvent::Rejected {
                            operation,
                            message,
                            last_good,
                            ..
                        } => {
                            if operation != Operation::Step || !program_step_pending {
                                self.playing = false;
                            }
                            if matches!(
                                operation,
                                Operation::Play | Operation::Reset | Operation::Stop
                            ) {
                                self.interrupt_input_recording(
                                    Text::PlayCheckRecordingInterrupted.plain(),
                                );
                            }
                            if last_good.is_none() {
                                self.ready = false;
                            }
                            if operation == Operation::Reset {
                                self.clear_reset();
                                self.ready = false;
                                self.stale = self.frame.is_some();
                            }
                            self.status = format!("{}\n{message}", play_failure(operation).plain());
                        }
                    }
                }
                Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                    self.fail_operation();
                    self.interrupt_input_recording(Text::PlayCheckRecordingInterrupted.plain());
                    self.supersede_hud_activation("Behavior worker disconnected");
                    self.clear_reset();
                    self.restart_play = false;
                    self.pending = None;
                    self.awaiting = None;
                    if !self.shutdown {
                        self.status = Text::BehaviorUiPlayStoppedStartPlay.plain().into();
                        self.ready = false;
                        self.playing = false;
                    }
                    break;
                }
                _ => break,
            }
        }
        self.accept_latest_frame();
        self.flush();
        self.flush_editor_debugger(ctx);
        self.show_new_debug_stop(ctx);
        if self.pending.is_some() || self.reset_ack.is_some() || self.hud_activation_busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }
    fn accept_latest_frame(&mut self) {
        let frame = self.worker.as_ref().and_then(VmWorker::take_latest);
        if let Some(frame) = frame {
            if self
                .worker
                .as_ref()
                .is_some_and(|worker| worker.accepts(frame.key))
            {
                self.accept_frame(frame);
            }
        }
    }
    pub(super) fn take_script_logs(&mut self) -> impl Iterator<Item = rot_behavior::ScriptLog> {
        let committed = self
            .worker
            .as_ref()
            .map(|worker| worker.take_script_logs())
            .unwrap_or_default();
        committed
            .into_iter()
            .chain(std::mem::take(&mut self.stop_logs))
    }
    pub fn stop(&mut self, generation: u64, revision: u64) {
        self.stop_with_recording(generation, revision, None);
    }

    fn stop_from_editor(&mut self, generation: u64, revision: u64) {
        let recorded_run = match self.input_recording {
            Some(InputRecording::Running(key)) => Some(key),
            Some(InputRecording::Stopping { .. }) => return,
            _ => None,
        };
        self.stop_with_recording(generation, revision, recorded_run);
    }

    fn stop_with_recording(
        &mut self,
        generation: u64,
        revision: u64,
        recorded_run: Option<RunKey>,
    ) {
        if recorded_run.is_none() {
            self.interrupt_input_recording(Text::PlayCheckRecordingInterrupted.plain());
        }
        self.supersede_hud_activation("Runtime Stop superseded HUD activation");
        self.invocation = InvocationDraft::default();
        self.supersede_operation();
        self.clear_reset();
        if self.shutdown {
            return;
        }
        self.restart_play = false;
        self.simulate = false;
        self.play_view_from_editor = false;
        self.play_view_boundary = true;
        self.clear_play_start();
        if let Some(worker) = &mut self.worker {
            match worker.stop_immediate(generation, revision, recorded_run) {
                Ok(key) => {
                    if let Some(run) = recorded_run {
                        self.input_recording = Some(InputRecording::Stopping {
                            run,
                            acknowledgement: key,
                        });
                    }
                    self.pending = None;
                    self.awaiting = Some((key, Operation::Stop));
                }
                Err(error) if error.kind == RequestErrorKind::Busy => {
                    if let Some(run) = recorded_run {
                        self.input_recording = Some(InputRecording::Stopping {
                            run,
                            acknowledgement: error.key,
                        });
                    }
                    self.pending = Some(Request::Stop {
                        key: error.key,
                        recorded_run,
                    });
                }
                Err(error) => {
                    self.interrupt_input_recording(Text::PlayCheckRecordingInterrupted.plain());
                    self.pending = None;
                    self.status = error.to_string();
                }
            }
        }
        self.visible = false;
        self.ready = false;
        self.playing = false;
        self.stale = self.frame.is_some();
        self.synced_scene = None;
        self.synced_revision = None;
        self.flush();
    }
    #[cfg(test)]
    pub fn shutdown(&mut self) {
        self.supersede_hud_activation("Runtime shutdown superseded HUD activation");
        self.invocation = InvocationDraft::default();
        if self.shutdown {
            return;
        }
        self.shutdown = true;
        self.clear_reset();
        self.pending = None;
        self.ready = false;
        self.playing = false;
        if let Some(worker) = &mut self.worker {
            if let Err(error) = worker.request_shutdown() {
                self.status = error.to_string();
            }
        }
    }
    #[cfg(test)]
    pub fn finished(&mut self) -> bool {
        self.worker.as_mut().is_none_or(VmWorker::finished)
    }
    #[cfg(test)]
    pub fn controls(
        &mut self,
        ui: &mut egui::Ui,
        session: &Session,
        generation: u64,
        blocked: bool,
        focus_shortcut: &str,
    ) -> Option<RunKey> {
        self.controls_with_sounds(ui, session, generation, blocked, focus_shortcut, None)
    }
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub fn controls_with_sounds(
        &mut self,
        ui: &mut egui::Ui,
        session: &Session,
        generation: u64,
        blocked: bool,
        _focus_shortcut: &str,
        assets: Option<&rot_assets::AssetStore>,
    ) -> Option<RunKey> {
        self.controls_for_source(
            ui,
            RuntimeSource::Legacy(session),
            generation,
            blocked,
            assets,
            None,
            |_, _, _| {},
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn controls_for_source(
        &mut self,
        ui: &mut egui::Ui,
        source: RuntimeSource<'_>,
        generation: u64,
        blocked: bool,
        assets: Option<&rot_assets::AssetStore>,
        workspace: Option<&crate::workspace::Workspace>,
        mut before_start: impl FnMut(Operation, bool, bool),
    ) -> Option<RunKey> {
        let mut reset = None;
        let focus_controls = std::mem::take(&mut self.focus_controls);
        self.maintain_control_focus(ui.ctx());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().button_padding.x = 6.0;
            let stopped = self.debug_snapshot().is_some();
            let idle = !blocked
                && self.pending.is_none()
                && self.awaiting.is_none()
                && !self.hud_activation_busy()
                && !stopped
                && !self.shutdown;
            let fresh = self.ready && !self.stale && self.open_parts.is_current();
            // Play and Step run the current scene in one action: when the run
            // is not ready for it, they reset from the scene first.
            let ctx = ui.ctx().clone();
            let mut start = |runtime: &mut Self, operation: Operation, from: StartFrom| {
                let enters_play = !runtime.play_view_continues();
                let from_editor = from != StartFrom::Restart;
                let simulate = from == StartFrom::Simulate;
                if from_editor && enters_play {
                    runtime.simulate = simulate;
                }
                let recording =
                    if from == StartFrom::Play && enters_play && operation == Operation::Play {
                        runtime.take_recording_arm(source, assets)
                    } else {
                        None
                    };
                before_start(operation, !runtime.in_play_mode(), runtime.simulate);
                // Simulate never runs on from a run that was reset for Play.
                let moved = from_editor
                    && enters_play
                    && (runtime.take_play_start(recording.is_some() || simulate) || simulate);
                runtime.open_parts.set_alone(recording.is_some());
                let key = if let Some(key) = runtime
                    .worker
                    .as_ref()
                    .filter(|_| fresh && recording.is_none() && !moved)
                    .map(VmWorker::current_key)
                {
                    runtime.pending = Some(match operation {
                        Operation::Step => Request::Step(key),
                        _ => Request::Play(key),
                    });
                    key
                } else {
                    match runtime.reset_source(&ctx, source, generation, assets) {
                        Ok(key) if runtime.reset_key == Some(key) => {
                            reset = Some(key);
                            runtime.after_reset = Some((key, operation));
                            if let Some(settings) = recording {
                                runtime.input_recording =
                                    Some(InputRecording::Resetting { key, settings });
                            }
                            key
                        }
                        Ok(_) => {
                            if recording.is_some() {
                                runtime.recording_result =
                                    Some(Err(Text::PlayCheckRecordingInterrupted.plain()));
                            }
                            return None;
                        }
                        Err(error) => {
                            runtime.status = error;
                            if recording.is_some() {
                                runtime.recording_result =
                                    Some(Err(Text::PlayCheckRecordingInterrupted.plain()));
                            }
                            return None;
                        }
                    }
                };
                runtime.visible = true;
                if from_editor && enters_play {
                    runtime.play_view_from_editor = !simulate;
                    runtime.play_view_boundary = true;
                }
                Some(key)
            };
            let shortcut = if idle { self.shortcut.take() } else { None };
            if idle && std::mem::take(&mut self.restart_play) {
                start(self, Operation::Play, StartFrom::Restart);
            }
            use crate::{editor_theme::PlaybackIcon, workspace::Action};
            let hint = |action| workspace.map_or_else(String::new, |w| w.shortcut_hint(action));
            let in_play_mode = self.in_play_mode();
            let simulating = self.simulating();
            let play_hint = hint(Action::Play);
            let play_button = crate::editor_theme::playback_button(
                ui,
                idle,
                PlaybackIcon::Play,
                in_play_mode && !simulating,
                &play_hint,
            );
            self.restore_control_focus(&play_button);
            if focus_controls && play_button.enabled() {
                play_button.request_focus();
                play_button.scroll_to_me(Some(egui::Align::Center));
            }
            let simulate_button = crate::editor_theme::playback_button(
                ui,
                idle && (!in_play_mode || simulating),
                PlaybackIcon::Simulate,
                simulating,
                &hint(Action::Simulate),
            );
            self.restore_control_focus(&simulate_button);
            let pause_button = crate::editor_theme::playback_button(
                ui,
                idle && in_play_mode,
                PlaybackIcon::Pause,
                in_play_mode && (!self.playing || stopped),
                &hint(Action::Pause),
            );
            self.restore_control_focus(&pause_button);
            let toggle_pause =
                pause_button.clicked() || shortcut == Some(PlayShortcut::Pause) && in_play_mode;
            if shortcut == Some(PlayShortcut::Play) && in_play_mode
                || play_button.clicked() && self.playing
            {
                self.stop_from_editor(generation, source.revision());
                if let Some(key) = self.current_run() {
                    self.arm_control_focus(&play_button, key, Operation::Stop);
                }
            } else if play_button.clicked() || toggle_pause || shortcut == Some(PlayShortcut::Play)
            {
                let response = if toggle_pause {
                    &pause_button
                } else {
                    &play_button
                };
                if self.playing {
                    let key = self.worker.as_ref().unwrap().current_key();
                    self.pending = Some(Request::Pause(key));
                    self.arm_control_focus(response, key, Operation::Pause);
                } else if let Some(key) = start(self, Operation::Play, StartFrom::Play) {
                    self.arm_control_focus(response, key, Operation::Play);
                }
            }
            let simulate = shortcut == Some(PlayShortcut::Simulate);
            if simulating && (simulate || simulate_button.clicked() && self.playing) {
                self.stop_from_editor(generation, source.revision());
                if let Some(key) = self.current_run() {
                    self.arm_control_focus(&simulate_button, key, Operation::Stop);
                }
            } else if simulate && !in_play_mode || simulate_button.clicked() {
                if let Some(key) = start(self, Operation::Play, StartFrom::Simulate) {
                    self.arm_control_focus(&simulate_button, key, Operation::Play);
                }
            }
            let step_button = crate::editor_theme::playback_button(
                ui,
                idle && !self.playing,
                PlaybackIcon::Step,
                false,
                &hint(Action::Step),
            );
            self.restore_control_focus(&step_button);
            if step_button.clicked() || (shortcut == Some(PlayShortcut::Step) && !self.playing) {
                if let Some(key) = start(self, Operation::Step, StartFrom::Play) {
                    self.arm_control_focus(&step_button, key, Operation::Step);
                }
            }
            let stop_button = crate::editor_theme::playback_button(
                ui,
                self.worker.is_some() && !self.shutdown,
                PlaybackIcon::Stop,
                false,
                &play_hint,
            );
            self.restore_control_focus(&stop_button);
            if stop_button.clicked() {
                self.stop_from_editor(generation, source.revision());
                let key = self
                    .awaiting
                    .filter(|(_, operation)| *operation == Operation::Stop)
                    .map(|(key, _)| key)
                    .or(match &self.pending {
                        Some(Request::Stop { key, .. }) => Some(*key),
                        _ => None,
                    });
                if let Some(key) = key {
                    self.arm_control_focus(&stop_button, key, Operation::Stop);
                }
            }
        });
        self.flush();
        self.input_help_window(ui.ctx(), source, generation);
        reset
    }

    pub(super) fn game_controls_menu_item(&mut self, ui: &mut egui::Ui) -> egui::Response {
        let button = ui.button(Text::LabelGameControls.plain());
        if button.clicked() {
            self.open_input_help(ui.ctx());
            ui.close();
        }
        button
    }

    pub(super) fn play_options_menu(
        &mut self,
        ui: &mut egui::Ui,
        #[cfg_attr(not(target_os = "linux"), allow(unused_variables))] blocked: bool,
        assets: Option<&rot_assets::AssetStore>,
        #[cfg_attr(not(target_os = "linux"), allow(unused_variables))] code_editor: Option<
            &crate::behavior_files::LaunchSpec,
        >,
    ) {
        ui.menu_button(Text::PlayOptions.plain(), |ui| {
            ui.add_enabled(
                self.frame.is_some(),
                egui::Checkbox::new(
                    &mut self.visible,
                    if self.stale {
                        "Show Last Game Frame"
                    } else {
                        "Show Game"
                    },
                ),
            );
            self.spatial_feedback_menu(ui);
            self.spatial_feedback_summary(ui);
            if let Some(report) = self
                .worker
                .as_ref()
                .and_then(|worker| worker.audio_report(worker.current_key()))
            {
                use rot_app::audio::OutputStatus;
                ui.label(match report.status {
                    OutputStatus::Idle => Text::AudioReadyForFirstCue.plain(),
                    OutputStatus::Ready => Text::AudioOutputReady.plain(),
                    OutputStatus::Paused => Text::AudioPausedStepIsSilent.plain(),
                    OutputStatus::Unavailable => Text::BehaviorUiAudioUnavailableNoUsable.plain(),
                    OutputStatus::MissingAsset => Text::AudioReferencedSoundIsMissing.plain(),
                    OutputStatus::VoiceLimit => Text::AudioVoiceLimitReached.plain(),
                });
                if let Some(batch) = &report.last_batch {
                    ui.label(format!(
                        "Last committed audio batch: {} cue{}",
                        batch.cues.len(),
                        if batch.cues.len() == 1 { "" } else { "s" }
                    ));
                }
            }
            if let Some(frame) = &self.frame {
                ui.label(format!("Committed tick {}", frame.tick));
            }
            if !self.status.is_empty() {
                ui.label(self.status.lines().next().unwrap_or(&self.status))
                    .on_hover_text(&self.status);
            }
            if let Some(diagnostic) = &self.diagnostic {
                #[cfg(target_os = "linux")]
                let mut open = None;
                let details = ui.collapsing(Text::ErrorDetails.plain(), |ui| {
                    ui.set_max_width(360.0);
                    if let Some(project) = self.project_error_source() {
                        use crate::scene_editor::script_assets::SourceStatus;
                        let source = project.observe(assets);
                        ui.label(source.current_source.unwrap_or(&project.source));
                        let problem = match source.status {
                            SourceStatus::Ready => None,
                            SourceStatus::Changed => Some(Text::LuaErrorSourceChanged),
                            SourceStatus::Unavailable => Some(Text::LuaErrorSourceUnavailable),
                        };
                        if let Some(problem) = problem {
                            ui.label(problem.plain());
                        }
                        #[cfg(target_os = "linux")]
                        if let Some(launch) = code_editor.filter(|_| problem.is_none()) {
                            let line = diagnostic
                                .line
                                .filter(|line| *line > 0 && launch.has_line_argument());
                            if ui
                                .add_enabled(
                                    !blocked,
                                    egui::Button::new(if line.is_some() {
                                        Text::OpenErrorLine.plain()
                                    } else {
                                        Text::OpenFile.plain()
                                    }),
                                )
                                .clicked()
                            {
                                open = Some((
                                    project.asset_id.clone(),
                                    project.accepted_hash.clone(),
                                    line,
                                ));
                            }
                        }
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("runtime_diagnostic_details")
                        .max_height(160.0)
                        .show(ui, |ui| {
                            ui.colored_label(ui.visuals().error_fg_color, &diagnostic.message);
                            ui.label(format!(
                                "Script {} · hash {} · line {} · object {} · instance {}",
                                diagnostic.source_id.as_deref().unwrap_or("—"),
                                diagnostic.source_hash.as_deref().unwrap_or("—"),
                                diagnostic
                                    .line
                                    .map(|line| line.to_string())
                                    .as_deref()
                                    .unwrap_or("—"),
                                diagnostic.object_id.as_deref().unwrap_or("—"),
                                diagnostic.binding_id.as_deref().unwrap_or("—")
                            ));
                        });
                });
                if self.project_error_source().is_some() && details.header_response.clicked() {
                    details.header_response.request_focus();
                }
                #[cfg(target_os = "linux")]
                if open.is_some() {
                    self.open_project_error = open;
                }
            }
        });
    }
}

pub(crate) fn transform_camera_observation(
    camera: rot_scene::component_scene::TransformCameraPose,
) -> serde_json::Value {
    use serde_json::json;
    let matrices: Vec<_> = [[960, 720], [1280, 720]].into_iter()
        .filter_map(|output| rot_render::transform_camera_output_projection(camera, output)
            .map(|(projection, content)|
                json!({"aspect": output[0] as f32 / output[1] as f32, "output_pixels":output, "content_rect":content, "eye":projection.eye, "view":projection.view, "projection":projection.projection})))
        .collect();
    json!({"resolved":camera, "matrices":matrices})
}

#[cfg(test)]
mod tests {
    use super::*;

    /// S-05: Play runs the current scene in one action, an edit during Play
    /// restarts it from the edited scene, and Ctrl+P again stops.
    #[test]
    fn play_runs_the_current_scene_and_an_edit_restarts_play() {
        let mut session = Session::new(rot_scene::Scene::demo()).unwrap();
        let ctx = egui::Context::default();
        let mut runtime = RuntimeUi::default();
        let frame = |runtime: &mut RuntimeUi, session: &Session| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    runtime.observe(1, session.scene().revision, None, 0);
                    runtime.poll(ui.ctx());
                    runtime.controls(ui, session, 1, false, "");
                },
            );
            output.textures_delta.clear();
        };
        let until =
            |runtime: &mut RuntimeUi, session: &Session, done: &dyn Fn(&RuntimeUi) -> bool| {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                while !done(runtime) {
                    assert!(std::time::Instant::now() < deadline, "{}", runtime.status);
                    frame(runtime, session);
                    std::thread::yield_now();
                }
            };
        frame(&mut runtime, &session);
        assert!(!runtime.in_play_mode());
        runtime.queue_shortcut(PlayShortcut::Play);
        until(&mut runtime, &session, &|r| r.playing);
        assert!(runtime.in_play_mode() && runtime.visible);
        assert!(runtime.native_play_view());
        assert!(runtime.take_play_view_boundary());
        let first = runtime.worker.as_ref().unwrap().current_key();
        session
            .set_action(session.scene().revision, "jump", Some(Default::default()))
            .unwrap();
        runtime.observe(1, session.scene().revision, None, 0);
        assert!(runtime.play_view_continues());
        session
            .set_action(session.scene().revision, "run", Some(Default::default()))
            .unwrap();
        runtime.observe(1, session.scene().revision, None, 0);
        assert!(runtime.play_view_continues());
        until(&mut runtime, &session, &|r| {
            r.playing && r.worker.as_ref().unwrap().current_key() != first
        });
        assert!(!runtime.stale, "the restarted run uses the edited scene");
        assert!(runtime.native_play_view());
        assert!(!runtime.take_play_view_boundary());

        session
            .set_action(session.scene().revision, "look", Some(Default::default()))
            .unwrap();
        runtime.observe(1, session.scene().revision, None, 0);
        assert!(runtime.restart_play);
        runtime
            .runtime_api_for_source(
                "behavior_runtime_reset",
                &serde_json::json!({}),
                RuntimeSource::Legacy(&session),
                1,
                None,
            )
            .unwrap();
        assert!(!runtime.restart_play);
        until(&mut runtime, &session, &|r| r.ready);
        assert!(!runtime.playing, "the new Reset stays paused");
        assert!(runtime.native_play_view());

        runtime.queue_shortcut(PlayShortcut::Play);
        until(&mut runtime, &session, &|r| !r.in_play_mode());
        assert!(!runtime.visible, "Stop returns to the edit view");
        runtime.shutdown();
    }
    fn key(key: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
        vec![
            egui::Event::ModifiersChanged(modifiers),
            egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            },
        ]
    }
    fn source_frame(
        ctx: &egui::Context,
        editor: &mut BehaviorUi,
        events: Vec<egui::Event>,
    ) -> Option<Action> {
        let mut action = None;
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100.0, 800.0),
                )),
                events,
                ..Default::default()
            },
            |_| action = editor.source_window(ctx, true),
        );
        output.textures_delta.clear();
        action
    }
    #[test]
    fn ordinary_group_authoring_keeps_local_api_and_invalid_source_repairable() {
        let mut session = Session::new(rot_scene::Scene::demo()).unwrap();
        session
            .create_group(0, "hinge", Some("Hinge".into()))
            .unwrap();
        let mut editor = BehaviorUi::default();
        editor
            .execute(Action::CreateGroup("hinge".into()), &mut session)
            .unwrap();
        let binding = session.authoring().bindings.values().next().unwrap();
        assert_eq!(binding.target, BindingTarget::Group("hinge".into()));
        let source_id = binding.source_id.clone();
        let initial = session.source(&source_id).unwrap().clone();
        assert_eq!(
            initial.host_api_version,
            rot_behavior::GROUP_ROTATION_HOST_API_VERSION
        );
        let mut runtime = rot_behavior::Engine::new(Default::default()).unwrap();
        let mut running = runtime.reset(session.scene(), session.authoring()).unwrap();
        runtime.step(&mut running).unwrap();
        assert!(running.scene().hierarchy.groups["hinge"].transform.rotation[2] > 0.);
        let ctx = egui::Context::default();
        source_frame(&ctx, &mut editor, vec![]);
        source_frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Text("\nreturn {update = function(".into())],
        );
        assert!(editor.pending());
        assert_eq!(session.source(&source_id).unwrap(), &initial);
        let action = source_frame(
            &ctx,
            &mut editor,
            key(egui::Key::Enter, egui::Modifiers::CTRL),
        )
        .unwrap();
        assert!(matches!(action, Action::ApplySource));
        editor.execute(action, &mut session).unwrap();
        assert!(runtime.reset(session.scene(), session.authoring()).is_err());
        session.undo(session.scene().revision).unwrap();
        assert_eq!(session.source(&source_id).unwrap(), &initial);
        assert!(runtime.reset(session.scene(), session.authoring()).is_ok());
    }

    #[test]
    fn embedded_source_focus_applies_unfinished_data_and_recovery_preserves_typed_drafts() {
        let mut session = Session::new(rot_scene::Scene::demo()).unwrap();
        let mut editor = BehaviorUi::default();
        editor
            .execute(Action::Create("left".into()), &mut session)
            .unwrap();
        assert_eq!(session.undo_len(), 1);
        let binding_id = session.authoring().bindings.keys().next().unwrap().clone();
        let source_id = session.binding(&binding_id).unwrap().source_id.clone();
        assert_eq!(
            session.binding(&binding_id).unwrap().properties["speed"],
            PropertyValue::Number(2.0)
        );
        let ctx = egui::Context::default();
        source_frame(&ctx, &mut editor, vec![]);
        source_frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Text("\nreturn { update = function(".into())],
        );
        assert!(editor.pending());
        assert_eq!(session.scene().revision, 1);
        let generation = editor.generation();
        source_frame(&ctx, &mut editor, vec![]);
        assert_eq!(
            editor.generation(),
            generation,
            "idle source rendering must not manufacture draft changes"
        );
        source_frame(
            &ctx,
            &mut editor,
            key(egui::Key::Escape, egui::Modifiers::NONE),
        );
        assert!(!editor.source_open);
        assert!(
            ctx.memory(|memory| memory.focused().is_none()),
            "hidden source fields must release global shortcut ownership"
        );
        assert!(editor.pending());
        editor
            .execute(
                Action::EditProperty(binding_id.clone(), "speed".into()),
                &mut session,
            )
            .unwrap();
        editor.property.as_mut().unwrap().value = ValueDraft::Number("-".into());
        editor.property_dirty = true;
        editor.changed();
        let drafts =
            serde_json::from_slice(&serde_json::to_vec(&editor.snapshot()).unwrap()).unwrap();
        let mut recovered = BehaviorUi::default();
        recovered.restore(&session, drafts).unwrap();
        assert!(recovered.source_open);
        assert_eq!(
            recovered
                .property
                .as_ref()
                .unwrap()
                .value
                .parse()
                .unwrap_err(),
            "Enter finite property numbers; unapplied text is preserved."
        );
        let unchanged = session.snapshot_bytes().unwrap();
        assert!(recovered.apply_all(&mut session).is_err());
        assert_eq!(
            session.snapshot_bytes().unwrap(),
            unchanged,
            "preflight preserves all drafts when a numeric property is incomplete"
        );
        recovered
            .execute(Action::RevertProperty, &mut session)
            .unwrap();
        let fresh = egui::Context::default();
        source_frame(&fresh, &mut recovered, vec![]);
        let action = source_frame(
            &fresh,
            &mut recovered,
            key(egui::Key::Enter, egui::Modifiers::CTRL),
        )
        .unwrap();
        assert!(matches!(action, Action::ApplySource));
        recovered.execute(action, &mut session).unwrap();
        assert_eq!(session.undo_len(), 2);
        assert!(session
            .source(&source_id)
            .unwrap()
            .text
            .contains("return { update = function("));
        assert!(
            !recovered.pending(),
            "invalid syntax is still valid authored source data"
        );
        source_frame(
            &fresh,
            &mut recovered,
            vec![egui::Event::Text("\n-- retained save draft".into())],
        );
        assert!(matches!(
            source_frame(
                &fresh,
                &mut recovered,
                key(egui::Key::S, egui::Modifiers::CTRL)
            ),
            Some(Action::Save)
        ));
        let captured = session.authoring().clone();
        let diagnostic = rot_behavior::Diagnostic {
            code: rot_behavior::DiagnosticCode::Compile,
            source_id: Some(source_id.clone().into_boxed_str()),
            source_hash: Some(
                rot_behavior::source_hash(&session.source(&source_id).unwrap().text)
                    .into_boxed_str(),
            ),
            binding_id: Some(binding_id.into_boxed_str()),
            object_id: Some("left".into()),
            phase: rot_behavior::Phase::Compile,
            message: "captured error".into(),
            line: Some(2),
        };
        recovered
            .navigate_diagnostic(&session, &diagnostic, Some(&captured))
            .unwrap();
        assert!(
            recovered.captured_view.is_some(),
            "a changed working copy must not receive an old diagnostic location"
        );
        assert!(recovered.pending());
        // The same raw-value owner preserves invalid Application state defaults.
        let mut application = Session::new(rot_scene::Scene::empty("application-drafts")).unwrap();
        let mut state_editor = BehaviorUi::default();
        state_editor
            .execute(Action::CreateApplication, &mut application)
            .unwrap();
        assert!(application.scene().objects.is_empty());
        let binding = application
            .authoring()
            .bindings
            .keys()
            .next()
            .unwrap()
            .clone();
        assert_eq!(
            application.binding(&binding).unwrap().target,
            BindingTarget::Application
        );
        state_editor
            .execute(
                Action::AddState(binding.clone(), "elapsed".into(), StateValue::Number(0.0)),
                &mut application,
            )
            .unwrap();
        state_editor
            .execute(
                Action::EditState(binding.clone(), "elapsed".into()),
                &mut application,
            )
            .unwrap();
        state_editor.property.as_mut().unwrap().value = ValueDraft::Number("-".into());
        state_editor.property_dirty = true;
        let drafts =
            serde_json::from_value(serde_json::to_value(state_editor.snapshot()).unwrap()).unwrap();
        let mut restored = BehaviorUi::default();
        restored.restore(&application, drafts).unwrap();
        let before = application.snapshot_bytes().unwrap();
        assert!(restored.apply_all(&mut application).is_err());
        assert_eq!(application.snapshot_bytes().unwrap(), before);
        restored.property.as_mut().unwrap().value = ValueDraft::Number("7.5".into());
        restored.apply_property(&mut application).unwrap();
        assert_eq!(
            application.binding(&binding).unwrap().state_defaults["elapsed"],
            StateValue::Number(7.5)
        );
        application.undo(application.scene().revision).unwrap();
        assert_eq!(
            application.binding(&binding).unwrap().state_defaults["elapsed"],
            StateValue::Number(0.0)
        );
        let mut state_editor = BehaviorUi::default();
        let owner = application.binding(&binding).unwrap();
        state_editor.state_add = Some(StateAddDraft {
            binding: binding.clone(),
            revision: application.scene().revision,
            base_hash: fingerprint(owner),
            source_hash: application
                .source(&owner.source_id)
                .map(|source| rot_behavior::source_hash(&source.text)),
            name: "mode".into(),
            kind: 2,
        });
        state_editor.state_add_dirty = true;
        let drafts =
            serde_json::from_value(serde_json::to_value(state_editor.snapshot()).unwrap()).unwrap();
        let mut restored = BehaviorUi::default();
        restored.restore(&application, drafts).unwrap();
        assert!(restored.pending() && restored.application);
        assert_eq!(restored.state_add.as_ref().unwrap().name, "mode");
        assert_eq!(restored.state_add.as_ref().unwrap().kind, 2);
        let stale = restored.snapshot();
        restored.apply_all(&mut application).unwrap();
        assert!(!restored.pending());
        assert_eq!(
            application.binding(&binding).unwrap().state_defaults["mode"],
            StateValue::Text(String::new())
        );
        assert!(BehaviorUi::default().restore(&application, stale).is_err());
        // Catalog drafts preserve invalid typed raw values and their exact authored baseline.
        restored
            .execute(Action::EditCommand(binding.clone(), None), &mut application)
            .unwrap();
        let raw = restored.command.as_mut().unwrap();
        raw.command_id = "adjust".into();
        raw.arguments
            .insert("amount".into(), ValueDraft::Number("-".into()));
        let checkpoint = serde_json::to_value(restored.snapshot()).unwrap();
        let mut recovered = BehaviorUi::default();
        recovered
            .restore(
                &application,
                serde_json::from_value(checkpoint.clone()).unwrap(),
            )
            .unwrap();
        let original = application.snapshot_bytes().unwrap();
        assert!(recovered
            .execute(Action::ApplyCommand, &mut application)
            .is_err());
        assert_eq!(application.snapshot_bytes().unwrap(), original);
        assert!(recovered.pending());
        recovered
            .command
            .as_mut()
            .unwrap()
            .arguments
            .insert("amount".into(), ValueDraft::Number("2.5".into()));
        recovered
            .execute(Action::ApplyCommand, &mut application)
            .unwrap();
        assert_eq!(
            application
                .command_definition(&binding, "adjust")
                .unwrap()
                .arguments["amount"],
            StateValue::Number(2.5)
        );
        assert!(!recovered.pending());
        assert!(BehaviorUi::default()
            .restore(&application, serde_json::from_value(checkpoint).unwrap())
            .is_err());
        application.undo(application.scene().revision).unwrap();
        assert!(application.command_definition(&binding, "adjust").is_none());
    }
    #[test]
    fn bounded_editor_preserves_replaced_selection_and_footer_at_two_times_scale() {
        let mut value = "kept text".to_string();
        let mut rejected = false;
        let mut buffer = ByteBuffer {
            text: &mut value,
            limit: 16,
            rejected: &mut rejected,
            removed: None,
        };
        egui::TextBuffer::delete_char_range(
            &mut buffer,
            egui::text::CharIndex(0)..egui::text::CharIndex(4),
        );
        assert_eq!(
            egui::TextBuffer::insert_text(
                &mut buffer,
                "oversized multibyte 🦀🦀🦀",
                egui::text::CharIndex(0)
            ),
            0
        );
        assert_eq!(value, "kept text");
        assert!(rejected);
        let mut session = Session::new(rot_scene::Scene::demo()).unwrap();
        let mut editor = BehaviorUi::default();
        editor
            .execute(Action::Create("left".into()), &mut session)
            .unwrap();
        editor.error = "Long recoverable diagnostic ".repeat(60);
        let ctx = egui::Context::default();
        let physical = egui::vec2(960.0, 640.0);
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, physical)),
                ..Default::default()
            },
            |_| {},
        );
        output.textures_delta.clear();
        ctx.set_zoom_factor(2.0);
        for _ in 0..4 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, physical / 2.0)),
                    ..Default::default()
                },
                |_| {
                    editor.source_window(&ctx, true);
                },
            );
            output.textures_delta.clear();
        }
        let footer = editor.source_footer.unwrap();
        assert!(
            ctx.content_rect().contains_rect(footer),
            "source footer {footer:?} must remain reachable at supported minimum2x viewport {:?}",
            ctx.content_rect()
        );
    }
    #[test]
    fn runtime_arc_frames_are_separate_and_failed_reset_retains_explicit_stale_code() {
        use std::sync::mpsc;
        let mut session = Session::new(rot_scene::Scene::demo()).unwrap();
        let mut editor = BehaviorUi::default();
        editor
            .execute(Action::Create("left".into()), &mut session)
            .unwrap();
        let binding_id = session.authoring().bindings.keys().next().unwrap().clone();
        let mut binding = session.binding(&binding_id).unwrap().clone();
        binding.properties.insert(
            "target".into(),
            PropertyValue::ObjectRef(Some("right".into())),
        );
        session
            .set_binding(session.scene().revision, &binding_id, Some(binding.clone()))
            .unwrap();
        let authored = session.snapshot_bytes().unwrap();
        let ctx = egui::Context::default();
        let (notify, pulses) = mpsc::sync_channel(1);
        let mut runtime = RuntimeUi::default();
        runtime.observe(10, session.scene().revision, None, 0);
        runtime.worker = Some(
            VmWorker::start(Some(Arc::new(move || {
                let _ = notify.try_send(());
            })))
            .unwrap(),
        );
        let drive = |runtime: &mut RuntimeUi, predicate: fn(&RuntimeUi) -> bool| {
            for _ in 0..32 {
                runtime.poll(&ctx);
                if predicate(runtime) {
                    return;
                }
                pulses
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .expect("VM UI notification deadline");
            }
            panic!("VM UI did not reach expected state");
        };
        runtime.reset(&ctx, &session, 10).unwrap();
        drive(&mut runtime, |runtime| {
            runtime.ready && runtime.frame.is_some()
        });
        runtime.pending = Some(Request::Step(
            runtime.worker.as_ref().unwrap().current_key(),
        ));
        runtime.flush();
        drive(&mut runtime, |runtime| {
            runtime.frame.as_ref().is_some_and(|frame| frame.tick == 1)
        });
        let frame = runtime.frame.as_ref().unwrap().scene.clone();
        assert!(
            frame.objects[0].transform.translation[0]
                > session.scene().objects[0].transform.translation[0]
        );
        assert_eq!(
            session.snapshot_bytes().unwrap(),
            authored,
            "runtime transforms must never enter authored history/save"
        );
        let mut source = session.source(&binding.source_id).unwrap().clone();
        source.text = "return {update=function(".into();
        session
            .set_source(session.scene().revision, &binding.source_id, Some(source))
            .unwrap();
        runtime.observe(10, session.scene().revision, None, 0);
        assert!(runtime.stale);
        assert!(!runtime.visible);
        assert!(!runtime.ready);
        runtime.reset(&ctx, &session, 10).unwrap();
        drive(&mut runtime, |runtime| runtime.diagnostic.is_some());
        assert!(runtime.stale);
        assert!(!runtime.ready);
        assert!(Arc::ptr_eq(&runtime.frame.as_ref().unwrap().scene, &frame));
        let diagnostic = runtime.diagnostic.as_ref().unwrap();
        assert_eq!(
            diagnostic.source_id.as_deref(),
            Some(binding.source_id.as_str())
        );
        assert_eq!(
            diagnostic.source_hash.as_deref(),
            Some(
                rot_behavior::source_hash(&session.source(&binding.source_id).unwrap().text)
                    .as_str()
            )
        );
        runtime.stop(10, session.scene().revision);
        assert!(!runtime.visible);
        runtime.shutdown();
        assert!(runtime.shutdown);
    }
    #[test]
    fn property_fields_own_enter_escape_and_respect_other_field_ownership() {
        let mut session = Session::new(rot_scene::Scene::demo()).unwrap();
        let mut editor = BehaviorUi::default();
        editor
            .execute(Action::Create("left".into()), &mut session)
            .unwrap();
        let binding = session.authoring().bindings.keys().next().unwrap().clone();
        let ctx = egui::Context::default();
        let shapes = std::cell::RefCell::new(Vec::new());
        let frame =
            |editor: &mut BehaviorUi, session: &Session, editable, events: Vec<egui::Event>| {
                let mut action = None;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        focused: true,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1000.0, 800.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| action = editor.inspector(ui, session, Some("left"), None, 5, editable),
                );
                output.textures_delta.clear();
                *shapes.borrow_mut() = output.shapes;
                action
            };
        let visible_text = |label: &str| {
            shapes
                .borrow()
                .iter()
                .find_map(|shape: &egui::epaint::ClippedShape| {
                    let egui::epaint::Shape::Text(text) = &shape.shape else {
                        return None;
                    };
                    let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                    (text.galley.job.text == label && shape.clip_rect.contains_rect(rect))
                        .then_some(rect.center())
                })
                .unwrap_or_else(|| panic!("Expected visible production inspector text {label:?}"))
        };
        let click = |editor: &mut BehaviorUi, session: &Session, position| {
            let mut action = None;
            for pressed in [true, false] {
                let current = frame(
                    editor,
                    session,
                    true,
                    vec![
                        egui::Event::PointerMoved(position),
                        egui::Event::PointerButton {
                            pos: position,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                if current.is_some() {
                    assert!(action.is_none(), "One click admits at most one action");
                    action = current;
                }
            }
            action
        };
        // Exercise the actual Add property controls, including a real click
        // into the Name field. No requested/fabricated text focus is used.
        editor.new_property = "indicator_floor".into();
        editor.new_type = 0;
        frame(&mut editor, &session, true, vec![]);
        assert!(click(&mut editor, &session, visible_text("Add Property")).is_none());
        // Let the real collapsing-header animation finish before requiring a
        // fully visible click target. This bounded settle precedes the Name
        // interaction and does not repair or delay Enter admission.
        for _ in 0..12 {
            frame(&mut editor, &session, true, vec![]);
        }
        assert!(click(&mut editor, &session, visible_text("indicator_floor")).is_none());
        let unchanged = session.snapshot_bytes().unwrap();
        assert!(click(&mut editor, &session, visible_text("Number")).is_none());
        assert!(egui::Popup::is_any_open(&ctx));
        assert!(
            frame(
                &mut editor,
                &session,
                true,
                key(egui::Key::Enter, egui::Modifiers::NONE),
            )
            .is_none(),
            "Enter in the property-type popup must not add a property"
        );
        assert_eq!(session.snapshot_bytes().unwrap(), unchanged);
        for key in [egui::Key::Enter, egui::Key::Escape] {
            if key == egui::Key::Escape && egui::Popup::is_any_open(&ctx) {
                frame(
                    &mut editor,
                    &session,
                    true,
                    self::key(key, egui::Modifiers::NONE),
                );
            }
            frame(
                &mut editor,
                &session,
                true,
                vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert!(click(&mut editor, &session, visible_text("indicator_floor")).is_none());
        let before_add = session.binding(&binding).unwrap().clone();
        let revision = session.scene().revision;
        let action = frame(
            &mut editor,
            &session,
            true,
            key(egui::Key::Enter, egui::Modifiers::NONE),
        )
        .expect("Enter in the focused Add property Name must submit the typed property");
        assert!(
            matches!(&action, Action::AddProperty(id, name, PropertyValue::Number(value))
            if id == &binding && name == "indicator_floor" && *value == 0.0)
        );
        editor.execute(action, &mut session).unwrap();
        assert_eq!(session.scene().revision, revision + 1);
        assert_eq!(
            session.binding(&binding).unwrap().properties["indicator_floor"],
            PropertyValue::Number(0.0)
        );
        assert!(editor.new_property.is_empty());
        frame(
            &mut editor,
            &session,
            true,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        session.undo(session.scene().revision).unwrap();
        assert_eq!(session.binding(&binding), Some(&before_add));
        session.redo(session.scene().revision).unwrap();
        assert_eq!(
            session.binding(&binding).unwrap().properties["indicator_floor"],
            PropertyValue::Number(0.0)
        );

        // The existing visible button remains an independent single admission.
        editor.new_property = "button_property".into();
        frame(&mut editor, &session, true, vec![]);
        let revision = session.scene().revision;
        let action = click(&mut editor, &session, visible_text("Add Typed Property"))
            .expect("The existing Add typed property button still submits");
        editor.execute(action, &mut session).unwrap();
        assert_eq!(session.scene().revision, revision + 1);
        assert_eq!(
            session.binding(&binding).unwrap().properties["button_property"],
            PropertyValue::Number(0.0)
        );

        editor
            .execute(
                Action::EditProperty(binding.clone(), "speed".into()),
                &mut session,
            )
            .unwrap();
        frame(&mut editor, &session, true, vec![]);
        assert!(editor.property.is_some());
        let generation = editor.generation();
        let before = session.snapshot_bytes().unwrap();
        frame(
            &mut editor,
            &session,
            false,
            vec![egui::Event::Text("-".into())],
        );
        assert!(
            !editor.property_dirty,
            "disabled property fields must not create compound transform/behavior drafts"
        );
        assert_eq!(editor.generation(), generation);
        for (name, value, insertion, valid) in [
            ("number", PropertyValue::Number(2.0), "-", false),
            ("vector", PropertyValue::Vec3([0.0; 3]), "-", false),
            ("text", PropertyValue::Text("start".into()), " edit", true),
            (
                "sound",
                PropertyValue::SoundRef(rot_scene::SoundRef {
                    asset_id: None,
                    gain: 1.0,
                    playback: Default::default(),
                }),
                "-",
                false,
            ),
        ] {
            editor
                .execute(
                    Action::AddProperty(binding.clone(), name.into(), value),
                    &mut session,
                )
                .unwrap();
            editor
                .execute(
                    Action::EditProperty(binding.clone(), name.into()),
                    &mut session,
                )
                .unwrap();
            frame(&mut editor, &session, true, vec![]);
            frame(
                &mut editor,
                &session,
                true,
                vec![egui::Event::Text(insertion.into())],
            );
            assert!(editor.property_dirty);
            let unchanged = session.snapshot_bytes().unwrap();
            let action = frame(
                &mut editor,
                &session,
                true,
                key(egui::Key::Enter, egui::Modifiers::NONE),
            )
            .unwrap();
            assert!(matches!(action, Action::ApplyProperty));
            let result = editor.execute(action, &mut session);
            assert_eq!(result.is_ok(), valid);
            if !valid {
                assert_eq!(session.snapshot_bytes().unwrap(), unchanged);
                assert!(editor.property_dirty);
                editor.property_focus = true;
                frame(&mut editor, &session, true, vec![]);
                let action = frame(
                    &mut editor,
                    &session,
                    true,
                    key(egui::Key::Escape, egui::Modifiers::NONE),
                )
                .unwrap();
                assert!(matches!(action, Action::RevertProperty));
                editor.execute(action, &mut session).unwrap();
                assert!(!editor.pending());
            }
        }
        assert_ne!(session.snapshot_bytes().unwrap(), before);

        // The pending-state banner appears on the frame after the first text
        // insertion. Its layout change must preserve actual clicked-field focus.
        let mut application = Session::new(rot_scene::Scene::empty("state-field-focus")).unwrap();
        let mut state_editor = BehaviorUi::default();
        state_editor
            .execute(Action::CreateApplication, &mut application)
            .unwrap();
        let binding = application
            .authoring()
            .bindings
            .keys()
            .next()
            .unwrap()
            .clone();
        frame(
            &mut state_editor,
            &application,
            true,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(click(
            &mut state_editor,
            &application,
            visible_text("Application Script")
        )
        .is_none());
        assert!(click(
            &mut state_editor,
            &application,
            visible_text("Add State Field")
        )
        .is_none());
        for _ in 0..12 {
            frame(&mut state_editor, &application, true, vec![]);
        }
        let (name_id, name_rect) = state_editor
            .state_add_name_response
            .expect("visible state Name response");
        assert!(ctx.content_rect().contains_rect(name_rect));
        assert!(click(&mut state_editor, &application, name_rect.center()).is_none());
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(name_id));
        let before_add = application.snapshot_bytes().unwrap();
        frame(
            &mut state_editor,
            &application,
            true,
            vec![egui::Event::Text("cou".into())],
        );
        assert!(state_editor.state_add_dirty);
        frame(&mut state_editor, &application, true, vec![]);
        assert_eq!(
            state_editor.state_add_name_response.unwrap().0,
            name_id,
            "the new pending banner must not change the production Name widget ID"
        );
        assert_eq!(
            ctx.memory(|memory| memory.focused()),
            Some(name_id),
            "typing must keep the clicked Name field focused across the banner transition"
        );
        frame(
            &mut state_editor,
            &application,
            true,
            vec![egui::Event::Text("nt".into())],
        );
        assert_eq!(state_editor.state_add.as_ref().unwrap().name, "count");
        assert_eq!(application.snapshot_bytes().unwrap(), before_add);
        let action = frame(
            &mut state_editor,
            &application,
            true,
            key(egui::Key::Enter, egui::Modifiers::NONE),
        )
        .expect("Enter submits the typed state Name");
        assert!(
            matches!(&action, Action::AddState(id, name, StateValue::Number(value))
            if id == &binding && name == "count" && *value == 0.0)
        );
        state_editor.execute(action, &mut application).unwrap();
        assert_eq!(
            application.binding(&binding).unwrap().state_defaults["count"],
            StateValue::Number(0.0)
        );
        assert!(!state_editor.pending());

        frame(
            &mut state_editor,
            &application,
            true,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let name_rect = state_editor.state_add_name_response.unwrap().1;
        assert!(click(&mut state_editor, &application, name_rect.center()).is_none());
        frame(
            &mut state_editor,
            &application,
            true,
            vec![egui::Event::Text("cancelled".into())],
        );
        frame(&mut state_editor, &application, true, vec![]);
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(name_id));
        let before_cancel = application.snapshot_bytes().unwrap();
        let action = frame(
            &mut state_editor,
            &application,
            true,
            key(egui::Key::Escape, egui::Modifiers::NONE),
        )
        .expect("Escape cancels the typed state Name");
        assert!(matches!(action, Action::CancelStateAdd));
        state_editor.execute(action, &mut application).unwrap();
        assert!(!state_editor.pending());
        assert_eq!(application.snapshot_bytes().unwrap(), before_cancel);

        frame(
            &mut state_editor,
            &application,
            true,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let name_rect = state_editor.state_add_name_response.unwrap().1;
        assert!(click(&mut state_editor, &application, name_rect.center()).is_none());
        frame(
            &mut state_editor,
            &application,
            true,
            vec![egui::Event::Text("recovered".into())],
        );
        frame(&mut state_editor, &application, true, vec![]);
        let drafts =
            serde_json::from_value(serde_json::to_value(state_editor.snapshot()).unwrap()).unwrap();
        assert!(click(
            &mut state_editor,
            &application,
            visible_text("Application Script")
        )
        .is_none());
        assert_ne!(ctx.memory(|memory| memory.focused()), Some(name_id));
        let mut recovered = BehaviorUi::default();
        recovered.restore(&application, drafts).unwrap();
        frame(&mut recovered, &application, true, vec![]);
        frame(&mut recovered, &application, true, vec![]);
        assert_eq!(
            ctx.memory(|memory| memory.focused()),
            Some(name_id),
            "the production recovery focus request must reach the stable Name field"
        );
        let action = frame(
            &mut recovered,
            &application,
            true,
            key(egui::Key::Enter, egui::Modifiers::NONE),
        )
        .expect("Enter submits the recovered state Name");
        recovered.execute(action, &mut application).unwrap();
        assert_eq!(
            application.binding(&binding).unwrap().state_defaults["recovered"],
            StateValue::Number(0.0)
        );
        recovered
            .execute(Action::EditCommand(binding.clone(), None), &mut application)
            .unwrap();
        frame(&mut recovered, &application, true, vec![]);
        let command_id = recovered.command_name_response.unwrap().0;
        frame(
            &mut recovered,
            &application,
            true,
            vec![egui::Event::Text("re".into())],
        );
        frame(&mut recovered, &application, true, vec![]);
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(command_id));
        frame(
            &mut recovered,
            &application,
            true,
            vec![egui::Event::Text("set".into())],
        );
        assert_eq!(recovered.command.as_ref().unwrap().command_id, "reset");
        let mut held_enter = key(egui::Key::Enter, egui::Modifiers::NONE);
        for event in &mut held_enter {
            if let egui::Event::Key { repeat, .. } = event {
                *repeat = true;
            }
        }
        assert!(
            frame(&mut recovered, &application, true, held_enter).is_none(),
            "held Enter cannot apply a command definition"
        );
        assert!(application.command_definition(&binding, "reset").is_none());
        assert_eq!(
            ctx.memory(|memory| memory.focused()),
            Some(command_id),
            "rejected held Enter retains the actual command field"
        );
        let release = |key| {
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        frame(
            &mut recovered,
            &application,
            true,
            release(egui::Key::Enter),
        );
        frame(
            &mut recovered,
            &application,
            true,
            vec![egui::Event::Text(" ".into())],
        );
        let unchanged = application.snapshot_bytes().unwrap();
        let invalid = frame(
            &mut recovered,
            &application,
            true,
            key(egui::Key::Enter, egui::Modifiers::NONE),
        )
        .expect("fresh Enter reaches validation");
        assert!(recovered.execute(invalid, &mut application).is_err());
        assert_eq!(application.snapshot_bytes().unwrap(), unchanged);
        assert_eq!(
            ctx.memory(|memory| memory.focused()),
            Some(command_id),
            "invalid Enter keeps the actual submitting field ready for repair or Escape"
        );
        frame(
            &mut recovered,
            &application,
            true,
            release(egui::Key::Enter),
        );
        let cancel = frame(
            &mut recovered,
            &application,
            true,
            key(egui::Key::Escape, egui::Modifiers::NONE),
        )
        .expect("Escape cancels the invalid command field");
        assert!(matches!(cancel, Action::CancelCommand));
        recovered.execute(cancel, &mut application).unwrap();
        frame(
            &mut recovered,
            &application,
            true,
            release(egui::Key::Escape),
        );
        recovered
            .execute(Action::EditCommand(binding.clone(), None), &mut application)
            .unwrap();
        frame(&mut recovered, &application, true, vec![]);
        frame(
            &mut recovered,
            &application,
            true,
            vec![egui::Event::Text("reset".into())],
        );
        let action = frame(
            &mut recovered,
            &application,
            true,
            key(egui::Key::Enter, egui::Modifiers::NONE),
        )
        .expect("Enter submits the actual focused command name");
        assert!(matches!(action, Action::ApplyCommand));
        recovered.execute(action, &mut application).unwrap();
        assert!(application.command_definition(&binding, "reset").is_some());
        assert!(!recovered.pending());

        // Actual command footer, isolated from unrelated Inspector height: pointer
        // activation and keyboard activation share one semantic owner. Failed
        // validation leaves the same footer available across later frames.
        recovered
            .execute(
                Action::EditCommand(binding.clone(), Some("reset".into())),
                &mut application,
            )
            .unwrap();
        let catalog_frame = |editor: &mut BehaviorUi, session: &Session, events| {
            let mut action = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(640.0, 480.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    action = editor.command_catalog(
                        ui,
                        session,
                        &binding,
                        session.binding(&binding).unwrap(),
                        5,
                    );
                },
            );
            output.textures_delta.clear();
            action
        };
        catalog_frame(&mut recovered, &application, release(egui::Key::Enter));
        catalog_frame(
            &mut recovered,
            &application,
            vec![egui::Event::Text(" ".into())],
        );
        let (apply_id, apply_rect) = recovered.command_apply_response.unwrap();
        assert!(ctx.content_rect().contains_rect(apply_rect));
        for pressed in [true, false] {
            let action = catalog_frame(
                &mut recovered,
                &application,
                vec![
                    egui::Event::PointerMoved(apply_rect.center()),
                    egui::Event::PointerButton {
                        pos: apply_rect.center(),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            if !pressed {
                assert!(matches!(action, Some(Action::ApplyCommand)));
                assert!(recovered
                    .execute(action.unwrap(), &mut application)
                    .is_err());
            }
        }
        // Pointer activation does not promise keyboard focus in egui. Traverse
        // the real focus chain before testing keyboard activation of this button.
        for _ in 0..16 {
            if ctx.memory(|memory| memory.focused()) == Some(apply_id) {
                break;
            }
            assert!(catalog_frame(
                &mut recovered,
                &application,
                key(egui::Key::Tab, egui::Modifiers::NONE),
            )
            .is_none());
            catalog_frame(&mut recovered, &application, release(egui::Key::Tab));
        }
        assert_eq!(
            ctx.memory(|memory| memory.focused()),
            Some(apply_id),
            "the actual Apply button is reachable through Tab navigation"
        );
        for key_code in [egui::Key::Enter, egui::Key::Space] {
            let held = key(key_code, egui::Modifiers::NONE);
            let action = catalog_frame(&mut recovered, &application, held.clone());
            assert!(matches!(action, Some(Action::ApplyCommand)));
            assert!(recovered
                .execute(action.unwrap(), &mut application)
                .is_err());
            for _ in 0..3 {
                assert!(
                    catalog_frame(&mut recovered, &application, held.clone()).is_none(),
                    "a genuinely held footer key cannot submit again"
                );
            }
            catalog_frame(&mut recovered, &application, release(key_code));
            let action = catalog_frame(
                &mut recovered,
                &application,
                key(key_code, egui::Modifiers::NONE),
            );
            assert!(matches!(action, Some(Action::ApplyCommand)));
            assert!(recovered
                .execute(action.unwrap(), &mut application)
                .is_err());
            catalog_frame(&mut recovered, &application, release(key_code));
        }
        assert!(matches!(
            catalog_frame(
                &mut recovered,
                &application,
                key(egui::Key::Escape, egui::Modifiers::NONE)
            ),
            Some(Action::CancelCommand)
        ));
    }
    #[test]
    fn project_diagnostic_source_matches_script_id_as_well_as_digest() {
        use crate::scene_editor::script_assets::ProjectSource;

        let source = |name: &str| ProjectSource {
            asset_id: name.to_owned(),
            source: format!("Assets/{name}.lua"),
            accepted_hash: "same-digest".into(),
        };
        let mut runtime = RuntimeUi {
            reload_error_source: Some(("reload-source".into(), source("Reload"))),
            project_sources: BTreeMap::from([("play-source".into(), source("Play"))]),
            diagnostic: Some(rot_behavior::Diagnostic {
                code: rot_behavior::DiagnosticCode::Runtime,
                source_id: Some("play-source".into()),
                source_hash: Some("same-digest".into()),
                binding_id: None,
                object_id: None,
                phase: rot_behavior::Phase::Update,
                message: "fault".into(),
                line: Some(1),
            }),
            ..Default::default()
        };
        assert_eq!(runtime.project_error_source().unwrap().asset_id, "Play");
        runtime.diagnostic.as_mut().unwrap().source_id = Some("reload-source".into());
        assert_eq!(runtime.project_error_source().unwrap().asset_id, "Reload");
        runtime.diagnostic.as_mut().unwrap().source_hash = Some("different-digest".into());
        assert!(runtime.project_error_source().is_none());
    }

    #[test]
    fn reset_ack_waits_for_matching_frame_and_superseding_reset_discards_old_pair() {
        let old = RunKey {
            generation: 1,
            reset_epoch: 1,
            authored_revision: 1,
        };
        let first = RunKey {
            reset_epoch: 2,
            ..old
        };
        let second = RunKey {
            reset_epoch: 3,
            ..old
        };
        let old_scene = Arc::new(rot_scene::Scene::empty("old-assets"));
        let mut runtime = RuntimeUi {
            frame: Some(Frame {
                variables: Default::default(),
                scene_visit: None,
                commit_revision: 0,
                last_step_commit_revision: None,
                physics_revision: None,
                commit_revision_required: false,
                draw_frame: None,
                audio_enabled: false,
                audio_sources: None,
                audio_mix: None,
                component_scene: None,
                component_transforms: None,
                component_world_matrices: None,
                component_visual_overrides: None,
                component_animators: None,
                component_ai_controller_states: None,
                component_behavior_tree_states: None,
                component_sprite_states: None,
                net_owners: None,
                net_row: None,
                quality: None,
                window_request: None,
                resolved_transform_camera: None,
                command_schema_hash: None,
                authoring: Arc::new(Default::default()),
                state: std::sync::Arc::new(rot_behavior::RuntimeState::default()),
                query_observations: None,
                script_profile: None,
                physics_debug: None,
                key: old,
                tick: 7,
                scene: old_scene.clone(),
                input: None,
                recording: None,
                cursor: Default::default(),
                ui_session: Default::default(),
                capture_active: false,
                active_bindings: None,
            }),
            visible: true,
            ready: true,
            ..Default::default()
        };
        runtime.begin_reset(first);
        #[cfg(any(target_os = "linux", windows))]
        assert!(runtime.authored_fault_frame().is_none());
        runtime.acknowledge_reset(first, 0);
        #[cfg(any(unix, windows))]
        assert!(runtime.play_transition_pending());
        assert!(!runtime.ready);
        assert!(runtime.stale);
        assert!(runtime.reset_succeeded.is_none());
        assert!(Arc::ptr_eq(
            &runtime.frame.as_ref().unwrap().scene,
            &old_scene
        ));
        runtime.begin_reset(second);
        runtime.acknowledge_reset(first, 0);
        runtime.accept_frame(Frame {
            variables: Default::default(),
            scene_visit: None,
            commit_revision: 0,
            last_step_commit_revision: None,
            physics_revision: None,
            commit_revision_required: false,
            draw_frame: None,
            audio_enabled: false,
            audio_sources: None,
            audio_mix: None,
            component_scene: None,
            component_transforms: None,
            component_world_matrices: None,
            component_visual_overrides: None,
            component_animators: None,
            component_ai_controller_states: None,
            component_behavior_tree_states: None,
            component_sprite_states: None,
            net_owners: None,
            net_row: None,
            quality: None,
            window_request: None,
            resolved_transform_camera: None,
            command_schema_hash: None,
            authoring: Arc::new(Default::default()),
            state: std::sync::Arc::new(rot_behavior::RuntimeState::default()),
            query_observations: None,
            script_profile: None,
            physics_debug: None,
            key: first,
            tick: 0,
            scene: Arc::new(rot_scene::Scene::empty("obsolete-assets")),
            input: None,
            recording: None,
            cursor: Default::default(),
            ui_session: Default::default(),
            capture_active: false,
            active_bindings: None,
        });
        assert!(runtime.reset_succeeded.is_none());
        assert!(Arc::ptr_eq(
            &runtime.frame.as_ref().unwrap().scene,
            &old_scene
        ));
        runtime.acknowledge_reset(second, 0);
        assert!(runtime.reset_succeeded.is_none());
        #[cfg(any(unix, windows))]
        assert!(runtime.play_transition_pending());
        runtime.accept_frame(Frame {
            variables: Default::default(),
            scene_visit: None,
            commit_revision: 0,
            last_step_commit_revision: None,
            physics_revision: None,
            commit_revision_required: false,
            draw_frame: None,
            audio_enabled: false,
            audio_sources: None,
            audio_mix: None,
            component_scene: None,
            component_transforms: None,
            component_world_matrices: None,
            component_visual_overrides: None,
            component_animators: None,
            component_ai_controller_states: None,
            component_behavior_tree_states: None,
            component_sprite_states: None,
            net_owners: None,
            net_row: None,
            quality: None,
            window_request: None,
            resolved_transform_camera: None,
            command_schema_hash: None,
            authoring: Arc::new(Default::default()),
            state: std::sync::Arc::new(rot_behavior::RuntimeState::default()),
            query_observations: None,
            script_profile: None,
            physics_debug: None,
            key: second,
            tick: 0,
            scene: Arc::new(rot_scene::Scene::empty("new-assets")),
            input: None,
            recording: None,
            cursor: Default::default(),
            ui_session: Default::default(),
            capture_active: false,
            active_bindings: None,
        });
        assert_eq!(runtime.reset_succeeded, Some(second));
        assert_eq!(runtime.frame.as_ref().unwrap().key, second);
        assert_eq!(runtime.frame.as_ref().unwrap().scene.id, "new-assets");
        assert!(runtime.ready);
        assert!(!runtime.stale);
        #[cfg(any(target_os = "linux", windows))]
        {
            let frame = runtime.authored_fault_frame().unwrap().clone();
            assert_eq!(frame.key, second);
            let mut visited = frame.clone();
            visited.scene_visit = Some(Arc::new(crate::behavior_worker::SceneVisit {
                number: 1,
                sources: None,
            }));
            runtime.accept_frame(visited);
            assert!(runtime.authored_fault_frame().is_none());

            runtime.invalidate_authored_fault_run();
            runtime.accept_frame(frame);
            assert_eq!(runtime.frame.as_ref().unwrap().key, second);
            assert!(runtime.authored_fault_frame().is_none());
        }
        #[cfg(any(unix, windows))]
        assert!(!runtime.play_transition_pending());
    }
}
