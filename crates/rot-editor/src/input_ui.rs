//! Recoverable action working copies. The caller owns Session/history authority.
use crate::scene_editor::{mark_action, mark_for_tutorial, mark_form, wanted_axis, WantedAxis};
use crate::strings::Text;
use eframe::egui;
use rot_scene::input::{
    validate_action_map, ActionDefinition, ActionInteraction, ActionKind, ActionMap,
    ActionProcessors, GamepadAxis, GamepadButton, GamepadEvent, GamepadFrame, InputKey, MouseAxis,
    MouseButton, AXIS_CAPTURE_THRESHOLD,
};
use rot_scene::{SceneError, Session};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

mod options;

pub(super) trait ActionDocument {
    fn action_scene_id(&self) -> &str;
    fn supports_mouse(&self) -> bool {
        false
    }
    fn action_revision(&self) -> u64;
    fn action_map(&self) -> &ActionMap;
    fn contains_action_id(&self, id: &str) -> bool;
    fn allocate_action_ids(&self, count: usize) -> Result<Vec<String>, SceneError>;

    fn action(&self, id: &str) -> Option<&ActionDefinition> {
        self.action_map().get(id)
    }
}

impl ActionDocument for Session {
    fn action_scene_id(&self) -> &str {
        &self.scene().id
    }
    fn action_revision(&self) -> u64 {
        self.scene().revision
    }
    fn action_map(&self) -> &ActionMap {
        &self.authoring().actions
    }
    fn contains_action_id(&self, id: &str) -> bool {
        self.contains_action_id(id)
    }
    fn allocate_action_ids(&self, count: usize) -> Result<Vec<String>, SceneError> {
        self.allocate_action_ids(count)
    }
}

const RAW_BYTES: usize = 8192;

fn fingerprint(value: Option<&ActionDefinition>) -> String {
    format!(
        "{:x}",
        Sha256::digest(
            serde_json::to_vec(&value.map(rot_scene::input::action_identity_wire))
                .expect("action serializes")
        )
    )
}

fn keys(kind: &ActionKind) -> impl Iterator<Item = InputKey> + '_ {
    kind.keys()
}

fn axis2d() -> ActionKind {
    ActionKind::Axis2d {
        up: Vec::new(),
        down: Vec::new(),
        left: Vec::new(),
        right: Vec::new(),
        stick: None,
        mouse: false,
        sensitivity: 1.0,
    }
}

fn has_player_shortcut(kind: &ActionKind) -> bool {
    keys(kind).any(|key| key == InputKey::F11)
}

pub(super) fn with_binding_warnings(
    mut result: serde_json::Value,
    definition: Option<&ActionDefinition>,
) -> serde_json::Value {
    if definition.is_some_and(|definition| has_player_shortcut(&definition.kind)) {
        result["binding_warnings"] = serde_json::json!([{
            "code":"player_fullscreen_shortcut",
            "key":InputKey::F11,
            "platform":"linux",
            "message":Text::InputF11Conflict.plain(),
        }]);
    }
    result
}

fn unbound(kind: &ActionKind) -> ActionKind {
    match kind {
        ActionKind::Button { .. } => ActionKind::Button {
            keys: Vec::new(),
            mouse_buttons: vec![],
            gamepad_buttons: vec![],
        },
        ActionKind::Axis1d { .. } => ActionKind::Axis1d {
            negative: Vec::new(),
            positive: Vec::new(),
            mouse: None,
            gamepad: None,
            sensitivity: 1.0,
        },
        ActionKind::Axis2d { .. } => axis2d(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Intent {
    Set,
    Remove,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Draft {
    scene_id: String,
    revision: u64,
    edited_id: Option<String>,
    base_hash: String,
    id: String,
    label: String,
    kind: ActionKind,
    intent: Intent,
    /// Control set; drafts saved before sets existed have none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    set: String,
    /// Button only. Drafts saved before interactions existed have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    interaction: Option<ActionInteraction>,
    /// Axis and 2D Axis only.
    #[serde(default, skip_serializing_if = "ActionProcessors::is_default")]
    processors: ActionProcessors,
}

impl Draft {
    fn new(
        session: &impl ActionDocument,
        edited_id: Option<&str>,
        kind: ActionKind,
    ) -> Result<Self, String> {
        let original = edited_id
            .map(|id| session.action(id).ok_or("Action no longer exists"))
            .transpose()?;
        let id = match edited_id {
            Some(id) => id.to_owned(),
            None => session
                .allocate_action_ids(1)
                .map_err(|error| error.to_string())?
                .into_iter()
                .next()
                .ok_or("No free action identity")?,
        };
        Ok(Self {
            scene_id: session.action_scene_id().to_owned(),
            revision: session.action_revision(),
            edited_id: edited_id.map(str::to_owned),
            base_hash: fingerprint(original),
            id,
            label: original
                .and_then(|action| action.label.clone())
                .unwrap_or_default(),
            kind: original.map(|action| action.kind.clone()).unwrap_or(kind),
            intent: Intent::Set,
            set: original
                .and_then(|action| action.set.clone())
                .unwrap_or_default(),
            interaction: original.and_then(|action| action.interaction),
            processors: original.map(|action| action.processors).unwrap_or_default(),
        })
    }

    pub(super) fn storage_valid(&self) -> bool {
        let kind_valid = validate_action_map(
            &[(
                "draft".into(),
                ActionDefinition {
                    set: None,
                    interaction: self.interaction,
                    processors: self.processors,
                    label: None,
                    kind: self.kind.clone(),
                },
            )]
            .into(),
        )
        .is_ok();
        self.id
            .len()
            .saturating_add(self.label.len())
            .saturating_add(self.set.len())
            <= RAW_BYTES
            && rot_scene::validate_id(&self.scene_id).is_ok()
            && self
                .edited_id
                .as_ref()
                .is_none_or(|id| rot_scene::validate_id(id).is_ok())
            && self.base_hash.len() == 64
            && self
                .base_hash
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            && (self.intent != Intent::Remove || self.edited_id.is_some())
            && kind_valid
    }

    pub(super) fn validate_recovery_storage(
        &self,
        session: &impl ActionDocument,
    ) -> Result<(), String> {
        if !self.storage_valid() {
            return Err(
                "Action draft has unsupported bounds or structure; record preserved.".into(),
            );
        }
        if self.scene_id != session.action_scene_id() || self.revision > session.action_revision() {
            return Err(
                "Action draft belongs to another scene or a future revision; record preserved."
                    .into(),
            );
        }
        Ok(())
    }

    pub(super) fn review_recovery(&self, session: &impl ActionDocument) -> Result<(), String> {
        self.validate_recovery_storage(session)?;
        if self.base_hash
            != fingerprint(self.edited_id.as_deref().and_then(|id| session.action(id)))
            || self
                .edited_id
                .as_ref()
                .is_some_and(|id| session.action(id).is_none())
        {
            return Err(Text::InputRecoveredActionChanged.plain().into());
        }
        Ok(())
    }

    pub(super) fn validate_snapshot(&self, session: &impl ActionDocument) -> Result<(), String> {
        self.review_recovery(session)?;
        if self.revision != session.action_revision() {
            return Err("Actions changed; cancel this draft and inspect again.".into());
        }
        Ok(())
    }

    /// What to do next for `want`. Apply comes last, when its keys are there.
    fn next(&self, session: &impl ActionDocument, want: &WantedAxis) -> Next {
        let mine = match &self.edited_id {
            Some(id) => id == want.id,
            None => !session.action_map().contains_key(want.id),
        };
        if self.intent == Intent::Remove || !mine {
            return Next::Cancel;
        }
        if self.id != want.id {
            return Next::Id;
        }
        let ActionKind::Axis1d {
            negative, positive, ..
        } = &self.kind
        else {
            return Next::Kind;
        };
        // A key that was saved is the creator's own; a new row is there to
        // be set.
        let saved = session.action(want.id);
        let saved: Vec<_> = saved.iter().flat_map(|action| keys(&action.kind)).collect();
        let sides = [
            (Side::Negative, negative, want.negative),
            (Side::Positive, positive, want.positive),
        ];
        for (at, (side, rows, key)) in sides.into_iter().enumerate() {
            if rows.contains(&key) {
                continue;
            }
            let (other, others, _) = sides[1 - at];
            if let Some(index) = others.iter().position(|row| *row == key) {
                return Next::Remove(other, index);
            }
            if let Some(index) = rows.iter().rposition(|row| !saved.contains(row)) {
                return Next::Capture(side, index);
            }
            if rows.len() + others.len() < ACTION_KEYS {
                return Next::Add(side);
            }
            for (side, rows, _) in sides {
                let spare = |row: &InputKey| ![want.negative, want.positive].contains(row);
                if let Some(index) = rows.iter().rposition(spare) {
                    return Next::Remove(side, index);
                }
            }
        }
        Next::Apply
    }

    fn edit(&self, session: &impl ActionDocument) -> Result<Edit, String> {
        self.validate_snapshot(session)?;
        rot_scene::validate_id(&self.id).map_err(|error| error.to_string())?;
        if self.edited_id.as_ref().is_some_and(|id| id != &self.id) {
            return Err(
                "An existing action's stable ID cannot change; edit its label instead.".into(),
            );
        }
        if self.intent == Intent::Remove {
            return Ok(Edit::Remove {
                revision: self.revision,
                id: self.id.clone(),
            });
        }
        if self.edited_id.is_none() && session.contains_action_id(&self.id) {
            return Err(
                "Action ID already exists or is reserved by Undo; choose a fresh ID.".into(),
            );
        }
        let definition = ActionDefinition {
            set: (!self.set.is_empty()).then(|| self.set.clone()),
            label: (!self.label.is_empty()).then(|| self.label.clone()),
            kind: self.kind.clone(),
            interaction: self.interaction,
            processors: self.processors,
        };
        let mut candidate = session.action_map().clone();
        candidate.insert(self.id.clone(), definition.clone());
        validate_action_map(&candidate).map_err(|error| error.to_string())?;
        Ok(Edit::Set {
            revision: self.revision,
            id: self.id.clone(),
            definition,
        })
    }
}

pub(super) enum Edit {
    Set {
        revision: u64,
        id: String,
        definition: ActionDefinition,
    },
    Remove {
        revision: u64,
        id: String,
    },
}

/// What is next in the form for the axis a tutorial asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    Id,
    Kind,
    Add(Side),
    /// The key row that is to get its key.
    Capture(Side, usize),
    Remove(Side, usize),
    /// Nothing is missing.
    Apply,
    /// The form is for something else.
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Button,
    Negative,
    Positive,
    Up,
    Down,
    Left,
    Right,
}

/// The key list a 2D direction row edits.
fn direction_keys(kind: &mut ActionKind, side: Side) -> Option<&mut Vec<InputKey>> {
    match (kind, side) {
        (ActionKind::Button { keys, .. }, Side::Button) => Some(keys),
        (ActionKind::Axis1d { negative, .. }, Side::Negative) => Some(negative),
        (ActionKind::Axis1d { positive, .. }, Side::Positive) => Some(positive),
        (ActionKind::Axis2d { up, .. }, Side::Up) => Some(up),
        (ActionKind::Axis2d { down, .. }, Side::Down) => Some(down),
        (ActionKind::Axis2d { left, .. }, Side::Left) => Some(left),
        (ActionKind::Axis2d { right, .. }, Side::Right) => Some(right),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct Capture {
    side: Side,
    index: usize,
    frame: u64,
    focus: egui::Id,
    owner: Option<egui::Id>,
    mouse_rect: Option<egui::Rect>,
    /// The time by which the prompt must have scrolled into view. None once
    /// it has been: from then on, scrolling it away ends the capture.
    reveal_by: Option<f64>,
}

#[derive(Clone, Copy, Default)]
struct CaptureInput {
    key: Option<(egui::Key, egui::Modifiers)>,
    modifier: Option<InputKey>,
    mouse: Option<MouseButton>,
    gamepad: Option<GamepadEvent>,
    arrow_navigation: bool,
}

#[derive(Default)]
pub(super) struct InputUi {
    draft: Option<Draft>,
    generation: u64,
    // Deliberately outside the serializable Draft: recovery never re-arms keys.
    capture: Option<Capture>,
    gamepad_capture: Option<GamepadEvent>,
    focus_first: bool,
    validation_focus: Option<egui::Id>,
    message: String,
    interaction_frame: Option<u64>,
    // Observed widget identity bridges egui clearing focus for Escape. It is
    // never authority without current or actual previous-frame focus.
    #[cfg_attr(not(test), allow(dead_code))]
    window_focus: Option<egui::Id>,
}

impl InputUi {
    fn claim_frame(&mut self, ctx: &egui::Context) -> bool {
        let frame = ctx.cumulative_frame_nr();
        if self.interaction_frame == Some(frame) {
            return false;
        }
        self.interaction_frame = Some(frame);
        true
    }
    #[cfg(test)]
    pub(super) fn generation(&self) -> u64 {
        self.generation
    }
    fn changed(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }
    fn replace_draft(&mut self, draft: Option<Draft>) {
        if self.draft != draft {
            self.changed();
        }
        self.draft = draft;
    }
    pub(super) fn pending(&self) -> bool {
        self.draft.is_some()
    }
    pub(super) fn observe_gamepad(&mut self, frame: &GamepadFrame) {
        let axis = self
            .capture
            .is_some_and(|capture| capture.side != Side::Button);
        self.gamepad_capture = frame.events.iter().copied().find(|event| match *event {
            GamepadEvent::Button(_, true) => !axis,
            GamepadEvent::Axis(_, value) => axis && value.abs() >= AXIS_CAPTURE_THRESHOLD,
            _ => false,
        });
    }

    pub(super) fn cancel_capture(&mut self) {
        self.capture = None;
    }
    pub(super) fn capturing(&self) -> bool {
        self.capture.is_some()
    }
    #[cfg(test)]
    pub(super) fn drafts(&self) -> Option<Draft> {
        self.draft.clone()
    }
    pub(super) fn clear(&mut self) {
        if self.draft.take().is_some() {
            self.changed();
        }
        self.capture = None;
        self.focus_first = true;
        self.validation_focus = None;
        self.message.clear();
    }
    #[cfg(test)]
    pub(super) fn restore_drafts(
        &mut self,
        draft: Option<Draft>,
        session: &impl ActionDocument,
    ) -> Result<(), String> {
        self.capture = None;
        if let Some(draft) = &draft {
            draft.validate_snapshot(session)?;
        }
        self.replace_draft(draft);
        self.focus_first = self.pending();
        self.validation_focus = None;
        self.message.clear();
        Ok(())
    }

    fn begin(
        &mut self,
        session: &impl ActionDocument,
        id: Option<&str>,
        kind: ActionKind,
        intent: Intent,
        clear: bool,
    ) {
        match Draft::new(session, id, kind) {
            Ok(mut draft) => {
                draft.intent = intent;
                if clear {
                    draft.kind = unbound(&draft.kind);
                }
                self.replace_draft(Some(draft));
                self.focus_first = true;
                self.validation_focus = None;
                self.message.clear();
            }
            Err(error) => self.message = error,
        }
    }

    fn capture_event(&mut self, ui: &egui::Ui, editable: bool) -> (bool, CaptureInput) {
        let gamepad = self.gamepad_capture.take();
        let Some(capture) = self.capture else {
            return (false, CaptureInput::default());
        };
        if !editable || !ui.input(|input| input.focused) || egui::Popup::is_any_open(ui.ctx()) {
            self.capture = None;
            self.claim_frame(ui.ctx());
            return (true, CaptureInput::default());
        }
        // A keyboard Enter which activated Capture belongs to that button,
        // including additional egui layout passes in the same frame.
        if ui.ctx().cumulative_frame_nr() <= capture.frame {
            return (true, CaptureInput::default());
        }
        // egui clears focus for Escape in begin_pass, including immediately
        // after Capture activation. This is cancellation by the prior real
        // owner, so return to its trigger without admitting a binding key.
        if self.interaction_frame != Some(ui.ctx().cumulative_frame_nr())
            && capture.owner.is_some_and(|owner| {
                ui.memory(|memory| {
                    memory.focused().is_none() && memory.had_focus_last_frame(owner)
                })
            })
            && !ui.input(|input| input.pointer.any_pressed())
            && ui.input_mut(|input| {
                input.events.iter().any(|event| matches!(event,
                    egui::Event::Key { key: egui::Key::Escape, pressed: true, repeat: false, modifiers, .. }
                        if !modifiers.any()
                )) && input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
            })
        {
            self.capture = None;
            self.claim_frame(ui.ctx());
            ui.memory_mut(|memory| memory.request_focus(capture.focus));
            return (true, CaptureInput::default());
        }
        // Capture is owned by the enabled Cancel capture button, not the
        // disabled source button. Never reclaim focus after the user moves it.
        let mouse = ui.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    ..
                } if capture.mouse_rect.is_some_and(|rect| rect.contains(*pos)) => {
                    rot_app::mouse_button(*button)
                }
                _ => None,
            })
        });
        if capture.owner.is_none()
            || ui.memory(|memory| memory.focused()) != capture.owner
            || (mouse.is_none() && ui.input(|input| input.pointer.any_pressed()))
        {
            self.capture = None;
            self.claim_frame(ui.ctx());
            return (true, CaptureInput::default());
        }
        if self.interaction_frame == Some(ui.ctx().cumulative_frame_nr()) {
            return (true, CaptureInput::default());
        }
        let modifier = rot_app::captured_modifier(ui.ctx());
        let input = ui.input_mut(|input| {
            let pressed = input.events.iter().enumerate().find_map(|(index, event)| match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } => Some((index, *key, *modifiers)),
                _ => None,
            });
            let arrow_navigation = input.events.iter().any(|event| matches!(event,
                egui::Event::Key { key: egui::Key::ArrowLeft | egui::Key::ArrowRight | egui::Key::ArrowUp | egui::Key::ArrowDown, pressed: true, modifiers, .. } if !modifiers.any()
            )) && !input.events.iter().any(|event| matches!(event,
                egui::Event::Key { key: egui::Key::Tab | egui::Key::Escape, pressed: true, .. }
            ));
            input.events.retain(|event| {
                !matches!(
                    event,
                    egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Paste(_)
                )
            });
            let modifier = modifier
                .filter(|(before, _)| pressed.is_none_or(|(index, _, _)| *before <= index))
                .map(|(_, key)| key);
            CaptureInput {
                key: pressed.map(|(_, key, mods)| (key, mods)),
                modifier,
                mouse,
                gamepad,
                arrow_navigation,
            }
        });
        // Consume before building buttons, but accept only after the current
        // enabled, focused and unclipped owner has been built.
        (true, input)
    }

    fn accept_capture(
        &mut self,
        ui: &egui::Ui,
        draft: &mut Draft,
        key: egui::Key,
        modifiers: egui::Modifiers,
    ) {
        let Some(capture) = self.capture else {
            return;
        };
        self.claim_frame(ui.ctx());
        if key == egui::Key::Escape {
            self.capture = None;
            ui.memory_mut(|memory| memory.request_focus(capture.focus));
            return;
        }
        if key == egui::Key::F11 {
            self.message = Text::InputF11CaptureConflict.plain().into();
            return;
        }
        let key = InputKey::from_logical_name(key.name());
        if modifiers.ctrl
            || modifiers.alt
            || modifiers.command
            || modifiers.mac_cmd
            || key.is_none()
            || matches!(key, Some(InputKey::Escape | InputKey::Tab))
        {
            self.message = Text::InputUiChooseASupportedKey.plain().into();
            return;
        }
        self.accept_captured_key(ui, draft, key.expect("checked supported key"));
    }

    fn accept_captured_key(&mut self, ui: &egui::Ui, draft: &mut Draft, key: InputKey) {
        let Some(capture) = self.capture else { return };
        self.claim_frame(ui.ctx());
        let current = direction_keys(&mut draft.kind, capture.side)
            .and_then(|keys| keys.get(capture.index).copied());
        if current != Some(key) && keys(&draft.kind).any(|existing| existing == key) {
            self.message = Text::InputUiThisActionAlreadyUses.plain().into();
            return;
        }
        let slot = direction_keys(&mut draft.kind, capture.side)
            .and_then(|keys| keys.get_mut(capture.index));
        let changed = slot.as_ref().is_some_and(|slot| **slot != key);
        if let Some(slot) = slot {
            *slot = key;
        }
        if changed {
            self.changed();
        }
        self.capture = None;
        self.message.clear();
        ui.memory_mut(|memory| memory.request_focus(capture.focus));
    }

    fn accept_captured_mouse(&mut self, ui: &egui::Ui, draft: &mut Draft, button: MouseButton) {
        let Some(capture) = self.capture else { return };
        let ActionKind::Button {
            keys,
            mouse_buttons,
            ..
        } = &mut draft.kind
        else {
            return;
        };
        self.claim_frame(ui.ctx());
        if mouse_buttons.contains(&button) {
            self.message = Text::InputUiThisActionAlreadyUses.plain().into();
            return;
        }
        mouse_buttons.push(button);
        keys.remove(capture.index);
        self.changed();
        self.capture = None;
        self.message.clear();
        self.focus_first = true;
    }

    fn accept_captured_gamepad(&mut self, ui: &egui::Ui, draft: &mut Draft, source: GamepadEvent) {
        let Some(capture) = self.capture else { return };
        self.claim_frame(ui.ctx());
        match (&mut draft.kind, source) {
            (
                ActionKind::Button {
                    keys,
                    gamepad_buttons,
                    ..
                },
                GamepadEvent::Button(button, true),
            ) => {
                if gamepad_buttons.contains(&button) {
                    self.message = Text::InputUiThisActionAlreadyUses.plain().into();
                    return;
                }
                gamepad_buttons.push(button);
                keys.remove(capture.index);
            }
            (
                ActionKind::Axis1d {
                    negative,
                    positive,
                    gamepad,
                    ..
                },
                GamepadEvent::Axis(axis, _),
            ) => {
                let keys = if capture.side == Side::Negative {
                    negative
                } else {
                    positive
                };
                keys.remove(capture.index);
                *gamepad = Some(axis);
            }
            (kind @ ActionKind::Axis2d { .. }, GamepadEvent::Axis(axis, _)) => {
                let Some(stick) = rot_scene::input::GamepadStick::of(axis) else {
                    self.message = Text::InputUiChooseASupportedKey.plain().into();
                    return;
                };
                if let Some(keys) = direction_keys(kind, capture.side) {
                    keys.remove(capture.index);
                }
                if let ActionKind::Axis2d { stick: slot, .. } = kind {
                    *slot = Some(stick);
                }
            }
            _ => return,
        }
        self.changed();
        self.capture = None;
        self.message.clear();
        self.focus_first = true;
    }

    // The standalone window, kept for its focus tests; the editor shows the
    // same content in Project Settings → Input Actions.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn window(
        &mut self,
        ctx: &egui::Context,
        session: &impl ActionDocument,
        editable: bool,
        opened: &mut bool,
    ) -> Option<Edit> {
        let pending_at_start = self.pending();
        let capture_at_start = self.capturing();
        let popup_at_start = egui::Popup::is_any_open(ctx);
        let previous_focus = self.window_focus;
        let mut close_requested = false;
        let mut edit = None;
        let window = egui::Window::new(Text::InputUiInputActions.plain())
            .open(opened)
            .default_size(egui::vec2(520.0, 680.0))
            .max_width((ctx.content_rect().width() - 32.0).clamp(240.0, 520.0))
            .max_height((ctx.content_rect().height() - 48.0).max(200.0))
            .show(ctx, |ui| {
                let footer_height =
                    ui.spacing().interact_size.y + 2.0 * ui.spacing().item_spacing.y;
                // Bound the scrolling body while reserving the title and the
                // persistent Close row within the existing screen-height cap.
                let body_height = (ctx.content_rect().height()
                    - 48.0
                    - ui.spacing().interact_size.y
                    - footer_height)
                    .max(64.0);
                egui::ScrollArea::vertical()
                    .id_salt("input-actions-window")
                    .animated(false)
                    .max_height(body_height)
                    .show(ui, |ui| {
                        edit = self.show(ui, session, editable);
                    });
                ui.add_space(ui.spacing().item_spacing.y);
                let close = ui.button(Text::InputActionsClose.plain());
                if self.focus_first && !self.pending() {
                    self.focus_first = false;
                    let focused = ctx.memory(|memory| memory.focused());
                    if ctx.input(|input| input.focused && !input.pointer.any_pressed())
                        && !popup_at_start
                        && !egui::Popup::is_any_open(ctx)
                        && ctx.memory(|memory| memory.top_modal_layer().is_none())
                        && (focused.is_none() || focused == previous_focus)
                    {
                        close.request_focus();
                    }
                }
                if close.clicked() && self.claim_frame(ctx) {
                    close_requested = true;
                }
            });
        if let Some(window) = &window {
            let layer = window.response.layer_id;
            let focused = ctx.memory(|memory| memory.focused());
            // egui read_response recomputes pointer interaction and can surrender
            // focus. Do not reread a field just focused by another control's
            // click; observe its real ownership on the next idle/key frame.
            let observe_focus =
                !ctx.input(|input| input.pointer.any_pressed() || input.pointer.any_released());
            let current_owner = if observe_focus {
                focused
                    .and_then(|id| ctx.read_response(id))
                    .filter(|response| response.layer_id == layer)
            } else {
                None
            };
            let previous_owner = observe_focus
                && focused.is_none()
                && previous_focus.is_some_and(|id| {
                    ctx.memory(|memory| memory.had_focus_last_frame(id))
                        && ctx
                            .read_response(id)
                            .is_some_and(|response| response.layer_id == layer)
                });
            let outside_press = ctx.input(|input| input.pointer.any_pressed())
                && !window.response.contains_pointer();
            let window_available = ctx.input(|input| input.focused)
                && !outside_press
                && ctx.memory(|memory| memory.top_modal_layer().is_none());
            if window_available
                && !pending_at_start && !self.pending()
                && !capture_at_start && !self.capturing()
                && !popup_at_start && !egui::Popup::is_any_open(ctx)
                && self.interaction_frame != Some(ctx.cumulative_frame_nr())
                && (current_owner.is_some() || previous_owner)
                && ctx.input_mut(|input| {
                    input.events.iter().any(|event| matches!(event,
                        egui::Event::Key { key: egui::Key::Escape, pressed: true, repeat: false, modifiers, .. }
                            if !modifiers.any()
                    )) && input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                })
            {
                self.claim_frame(ctx);
                close_requested = true;
            }
            self.window_focus = current_owner
                .map(|response| response.id)
                .filter(|_| window_available);
        } else {
            self.window_focus = None;
        }
        if close_requested {
            *opened = false;
            self.window_focus = None;
        }
        if !*opened
            || !ctx.input(|input| input.focused)
            || window.is_none_or(|window| window.inner.is_none())
        {
            self.cancel_capture();
        }
        edit
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        session: &impl ActionDocument,
        editable: bool,
    ) -> Option<Edit> {
        let pending_at_start = self.pending();
        if self.draft.as_ref().is_some_and(|draft| {
            draft.scene_id != session.action_scene_id()
                || draft.revision != session.action_revision()
        }) {
            self.capture = None;
        }
        let (capture_owned, candidate) = self.capture_event(ui, editable);
        let mut edit = None;
        let mut form_drawn = false;
        egui::CollapsingHeader::new(Text::InputUiInputActions.plain())
            .id_salt("input_actions")
            .default_open(true)
            .open(self.pending().then_some(true))
            .show(ui, |ui| {
                if !self.pending() {
                    ui.add_enabled_ui(editable, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(Text::AddButton.plain()).clicked()
                                && self.claim_frame(ui.ctx())
                            {
                                self.begin(
                                    session,
                                    None,
                                    ActionKind::default(),
                                    Intent::Set,
                                    false,
                                );
                            }
                            let add_axis = ui.button(Text::AddAxis.plain());
                            mark_for_tutorial(ui, Text::AddAxis.plain(), &add_axis);
                            if add_axis.clicked() && self.claim_frame(ui.ctx()) {
                                self.begin(
                                    session,
                                    None,
                                    ActionKind::Axis1d {
                                        negative: Vec::new(),
                                        positive: Vec::new(),
                                        mouse: None,
                                        gamepad: None,
                                        sensitivity: 1.0,
                                    },
                                    Intent::Set,
                                    false,
                                );
                            }
                            if session.supports_mouse()
                                && ui.button(Text::AddAxis2d.plain()).clicked()
                                && self.claim_frame(ui.ctx())
                            {
                                self.begin(session, None, axis2d(), Intent::Set, false);
                            }
                        });
                        {
                            if session.action_map().is_empty() {
                                ui.weak(Text::NoInputActions.plain());
                            }
                            for (id, action) in session.action_map() {
                                ui.separator();
                                let row_label = ui.strong(format!(
                                    "{} · {id}",
                                    action.label.as_deref().unwrap_or(id)
                                ));
                                ui.horizontal(|ui| {
                                    if action.kind.uses_gamepad() {
                                        gamepad_icon(ui);
                                    }
                                    ui.weak(binding_summary(&action.kind));
                                });
                                if let Some(set) = &action.set {
                                    ui.weak(Text::ControlSetSummary.plain().replace("{set}", set));
                                }
                                if has_player_shortcut(&action.kind) {
                                    ui.colored_label(
                                        ui.visuals().warn_fg_color,
                                        Text::InputF11Conflict.plain(),
                                    );
                                }
                                for conflict in
                                    conflicts(session, id, &action.kind, action.set.as_deref())
                                {
                                    ui.colored_label(ui.visuals().warn_fg_color, conflict);
                                }
                                ui.horizontal_wrapped(|ui| {
                                    let edit = ui.button(Text::ComponentEditMenu.plain());
                                    mark_action(ui, id, &edit);
                                    if edit.clicked() && self.claim_frame(ui.ctx()) {
                                        self.begin(
                                            session,
                                            Some(id),
                                            action.kind.clone(),
                                            Intent::Set,
                                            false,
                                        );
                                    }
                                    let clear = ui.button(Text::ClearInputs.plain());
                                    if clear.clicked() && self.claim_frame(ui.ctx()) {
                                        self.begin(
                                            session,
                                            Some(id),
                                            action.kind.clone(),
                                            Intent::Set,
                                            true,
                                        );
                                    }
                                    let delete = ui.button(Text::MaterialDelete.plain());
                                    if delete.clicked() && self.claim_frame(ui.ctx()) {
                                        self.begin(
                                            session,
                                            Some(id),
                                            action.kind.clone(),
                                            Intent::Remove,
                                            false,
                                        );
                                    }
                                    for button in [edit, clear, delete] {
                                        if button.gained_focus() {
                                            ui.scroll_to_rect(
                                                row_label.rect.union(button.rect),
                                                None,
                                            );
                                        }
                                    }
                                });
                            }
                        }
                    });
                }
                if self.pending() {
                    // Enter which opened a form belongs to its list button.
                    form_drawn = true;
                    edit = self.form(
                        ui,
                        session,
                        editable,
                        capture_owned || !pending_at_start,
                        candidate,
                    );
                }
                if !form_drawn && !self.message.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &self.message);
                }
            })
            .header_response
            .on_hover_text(Text::InputUiSharedKeysTriggerEvery.plain());
        if !form_drawn {
            self.cancel_capture();
        }
        edit
    }

    fn form(
        &mut self,
        ui: &mut egui::Ui,
        session: &impl ActionDocument,
        editable: bool,
        capture_owned: bool,
        candidate: CaptureInput,
    ) -> Option<Edit> {
        let mut draft = self.draft.take()?;
        let wanted = wanted_axis(ui);
        let next = wanted.as_ref().map(|want| draft.next(session, want));
        let mut changed = false;
        let popup_at_start = egui::Popup::is_any_open(ui.ctx());
        let mut text_owned = false;
        let mut text_focus = None;
        let mut owned_ids = Vec::new();
        let mut selected = false;
        let mut next_capture = None;
        let mut apply = false;
        let mut cancel = false;
        let capturing = self.capturing();
        let admit = self.interaction_frame != Some(ui.ctx().cumulative_frame_nr());
        ui.separator();
        ui.label(if draft.intent == Intent::Remove {
            Text::InputActionConfirmDelete.plain()
        } else {
            Text::InputActionPending.plain()
        });
        {
            ui.spacing_mut().text_edit_width = ui.available_width().min(440.0);
            ui.add_enabled_ui(editable && !capturing, |ui| {
                ui.label(Text::StableId.plain());
                let id = ui.add(
                    egui::TextEdit::singleline(&mut draft.id)
                        .id_salt("action_id")
                        .char_limit(1024)
                        .interactive(draft.edited_id.is_none() && draft.intent == Intent::Set),
                );
                mark_form(ui, next, Next::Id, &id);
                ui.label(Text::LabelOptional.plain());
                let label = ui.add(
                    egui::TextEdit::singleline(&mut draft.label)
                        .id_salt("action_label")
                        .char_limit(1024)
                        .interactive(draft.intent == Intent::Set),
                );
                let set = control_set_field(ui, &mut draft.set, draft.intent == Intent::Set);
                changed |= id.changed() || label.changed() || set.changed();
                let feedback = (!capturing && !self.message.is_empty()).then(|| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&self.message).color(ui.visuals().error_fg_color),
                        )
                        .wrap(),
                    )
                });
                if self.focus_first && editable && !capturing && draft.intent == Intent::Set {
                    let field = if self.validation_focus == Some(label.id) {
                        &label
                    } else if self.validation_focus == Some(id.id) || draft.edited_id.is_none() {
                        &id
                    } else {
                        &label
                    };
                    field.request_focus();
                    ui.scroll_to_rect(
                        feedback
                            .as_ref()
                            .map_or(field.rect, |feedback| field.rect.union(feedback.rect)),
                        Some(egui::Align::Center),
                    );
                    self.focus_first = false;
                }
                for response in [&id, &label, &set] {
                    if response.gained_focus() {
                        ui.scroll_to_rect(
                            feedback.as_ref().map_or(response.rect, |feedback| {
                                response.rect.union(feedback.rect)
                            }),
                            None,
                        );
                    }
                    if response.has_focus()
                        || response.lost_focus()
                        || ui.memory(|memory| {
                            memory.focused().is_none() && memory.had_focus_last_frame(response.id)
                        })
                    {
                        text_focus = Some(response.id);
                    }
                }
                text_owned = [&id, &label, &set].iter().any(|response| {
                    response.has_focus()
                        || response.lost_focus()
                        || ui.memory(|memory| {
                            memory.focused().is_none() && memory.had_focus_last_frame(response.id)
                        })
                });
                owned_ids.extend([id.id, label.id, set.id]);
                if draft.intent == Intent::Set {
                    // 0 Button, 1 Axis, 2 2D Axis.
                    let mut axis = match draft.kind {
                        ActionKind::Button { .. } => 0,
                        ActionKind::Axis1d { .. } => 1,
                        ActionKind::Axis2d { .. } => 2,
                    };
                    let before = axis;
                    let trigger = ui.make_persistent_id(egui::IdSalt::new("action_kind"));
                    let closing = closing_key(ui, trigger);
                    let kinds: &[(u8, &str)] = if session.supports_mouse() {
                        &[
                            (0, Text::Button.plain()),
                            (1, Text::InputAxis.plain()),
                            (2, Text::InputAxis2d.plain()),
                        ]
                    } else {
                        &[(0, Text::Button.plain()), (1, Text::InputAxis.plain())]
                    };
                    let response = egui::ComboBox::from_id_salt("action_kind")
                        .selected_text(binding_kind_label(&draft.kind).plain())
                        .show_ui(ui, |ui| {
                            for &(value, name) in kinds {
                                if ui.selectable_label(axis == value, name).clicked() && admit {
                                    axis = value;
                                    selected = true;
                                    ui.close();
                                }
                            }
                        });
                    restore_combo(ui, &response.response, selected || closing);
                    mark_form(ui, next, Next::Kind, &response.response);
                    if response.response.gained_focus() {
                        response.response.scroll_to_me(None);
                    }
                    owned_ids.push(response.response.id);
                    if axis != before {
                        let all: Vec<_> = keys(&draft.kind).collect();
                        draft.kind = match axis {
                            1 => ActionKind::Axis1d {
                                negative: Vec::new(),
                                positive: all,
                                mouse: None,
                                gamepad: None,
                                sensitivity: 1.0,
                            },
                            // Directions cannot be guessed: keep the keys as Up.
                            2 => ActionKind::Axis2d {
                                up: all,
                                down: Vec::new(),
                                left: Vec::new(),
                                right: Vec::new(),
                                stick: None,
                                mouse: false,
                                sensitivity: 1.0,
                            },
                            _ => ActionKind::Button {
                                keys: all,
                                mouse_buttons: vec![],
                                gamepad_buttons: vec![],
                            },
                        };
                        options::keep_applicable(
                            &draft.kind,
                            &mut draft.interaction,
                            &mut draft.processors,
                        );
                        changed = true;
                    }
                    let mut rows = Vec::new();
                    match &mut draft.kind {
                        ActionKind::Button {
                            keys,
                            mouse_buttons,
                            gamepad_buttons,
                        } => {
                            ui.strong(Text::ButtonKeys.plain());
                            let used = keys.clone();
                            rows.push(key_rows(ui, Side::Button, keys, &used, (admit, next)));
                            if session.supports_mouse() {
                                crate::ui_kit::property_row(ui, Text::MouseButtons.plain(), |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        for (button, label) in [
                                            (MouseButton::Left, Text::LeftMouse),
                                            (MouseButton::Right, Text::RightMouse),
                                            (MouseButton::Middle, Text::MiddleMouse),
                                        ] {
                                            let mut bound = mouse_buttons.contains(&button);
                                            let response = ui.add_enabled(
                                                admit,
                                                egui::Checkbox::new(&mut bound, label.plain()),
                                            );
                                            if response.changed() {
                                                if bound {
                                                    mouse_buttons.push(button);
                                                } else {
                                                    mouse_buttons.retain(|value| *value != button);
                                                }
                                                changed = true;
                                            }
                                            owned_ids.push(response.id);
                                        }
                                    });
                                });
                                let response = crate::ui_kit::property_row(
                                    ui,
                                    Text::GamepadButtons.plain(),
                                    |ui| gamepad_button_picker(ui, gamepad_buttons, admit),
                                );
                                changed |= response.changed();
                                owned_ids.push(response.id);
                            }
                        }
                        ActionKind::Axis1d {
                            negative,
                            positive,
                            mouse,
                            gamepad,
                            sensitivity,
                        } => {
                            if session.supports_mouse() {
                                let response = crate::ui_kit::property_row(
                                    ui,
                                    Text::GamepadAxis.plain(),
                                    |ui| {
                                        axis_picker(
                                            ui,
                                            "gamepad_axis",
                                            gamepad,
                                            GamepadAxis::ALL,
                                            GamepadAxis::label,
                                            admit,
                                            &mut selected,
                                        )
                                    },
                                );
                                changed |= response.changed();
                                owned_ids.push(response.id);
                                let response = crate::ui_kit::property_row(
                                    ui,
                                    Text::MouseAxis.plain(),
                                    |ui| {
                                        axis_picker(
                                            ui,
                                            "mouse_axis",
                                            mouse,
                                            &[MouseAxis::X, MouseAxis::Y, MouseAxis::Scroll],
                                            |axis| mouse_axis_text(Some(axis)),
                                            admit,
                                            &mut selected,
                                        )
                                    },
                                );
                                changed |= response.changed();
                                owned_ids.push(response.id);
                                if mouse.is_some() {
                                    let response = crate::ui_kit::property_row(
                                        ui,
                                        Text::InputSensitivity.plain(),
                                        |ui| {
                                            ui.add_enabled(
                                                admit,
                                                egui::DragValue::new(sensitivity).speed(0.01),
                                            )
                                            .on_hover_text(Text::InputSensitivityHelp.plain())
                                        },
                                    );
                                    changed |= response.changed();
                                    owned_ids.push(response.id);
                                }
                            }
                            ui.strong(Text::NegativeKeys1.plain());
                            let used: Vec<_> =
                                negative.iter().chain(positive.iter()).copied().collect();
                            rows.push(key_rows(ui, Side::Negative, negative, &used, (admit, next)));
                            ui.strong(Text::PositiveKeys1.plain());
                            let used: Vec<_> =
                                negative.iter().chain(positive.iter()).copied().collect();
                            rows.push(key_rows(ui, Side::Positive, positive, &used, (admit, next)));
                        }
                        kind @ ActionKind::Axis2d { .. } => {
                            let (row_changed, row_ids) =
                                axis2d_sources(ui, kind, admit, &mut selected);
                            changed |= row_changed;
                            owned_ids.extend(row_ids);
                            for (side, title) in [
                                (Side::Up, Text::UpKeys),
                                (Side::Down, Text::DownKeys),
                                (Side::Left, Text::LeftKeys),
                                (Side::Right, Text::RightKeys),
                            ] {
                                ui.strong(title.plain());
                                let used: Vec<_> = kind.keys().collect();
                                if let Some(values) = direction_keys(kind, side) {
                                    rows.push(key_rows_up_to(
                                        ui,
                                        side,
                                        values,
                                        &used,
                                        (admit, next),
                                        AXIS2D_KEYS,
                                    ));
                                }
                            }
                        }
                    }
                    if session.supports_mouse() {
                        let (row_changed, row_ids) = options::rows(
                            ui,
                            &draft.kind,
                            &mut draft.interaction,
                            &mut draft.processors,
                            admit,
                            &mut selected,
                        );
                        changed |= row_changed;
                        owned_ids.extend(row_ids);
                    }
                    for row in rows {
                        owned_ids.extend(row.ids);
                        selected |= row.selected;
                        changed |= row.changed;
                        if row.capture.is_some() {
                            next_capture = row.capture;
                        }
                    }
                    for conflict in conflicts(
                        session,
                        &draft.id,
                        &draft.kind,
                        (!draft.set.is_empty()).then_some(draft.set.as_str()),
                    ) {
                        ui.colored_label(ui.visuals().warn_fg_color, conflict);
                    }
                }
                let keys_available = admit
                    && !capture_owned
                    && next_capture.is_none()
                    && !popup_at_start
                    && !selected
                    && !egui::Popup::is_any_open(ui.ctx());
                if keys_available && text_owned {
                    apply = ui.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    let label = if draft.intent == Intent::Remove {
                        Text::DeleteAction.plain()
                    } else {
                        Text::ApplyAction.plain()
                    };
                    let submit = ui.button(label);
                    mark_form(ui, next, Next::Apply, &submit);
                    let revert = ui.button(Text::ComponentCancel.plain());
                    mark_form(ui, next, Next::Cancel, &revert);
                    if self.focus_first && editable && !capturing && draft.intent == Intent::Remove
                    {
                        submit.request_focus();
                        submit.scroll_to_me(Some(egui::Align::Center));
                        self.focus_first = false;
                    }
                    owned_ids.extend([submit.id, revert.id]);
                    for response in [&submit, &revert] {
                        if response.gained_focus() {
                            response.scroll_to_me(None);
                        }
                    }
                    if keys_available {
                        apply |= submit.clicked();
                        cancel = revert.clicked();
                    }
                });
                if keys_available
                    && ui.memory(|memory| {
                        owned_ids.iter().any(|id| {
                            memory.focused() == Some(*id)
                                || (memory.focused().is_none() && memory.had_focus_last_frame(*id))
                        })
                    })
                {
                    cancel |= ui.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                    });
                }
            });
            if capturing || next_capture.is_some() {
                let mouse_capture =
                    session.supports_mouse() && matches!(&draft.kind, ActionKind::Button { .. });
                let prompt = ui.label(if mouse_capture {
                    Text::PressKeyMouseOrGamepad.plain()
                } else if session.supports_mouse() {
                    Text::PressKeyOrGamepad.plain()
                } else {
                    Text::InputCaptureKey.plain()
                });
                let mouse_rect = mouse_capture.then(|| prompt.rect.intersect(ui.clip_rect()));
                let response =
                    ui.add_enabled(editable, egui::Button::new(Text::CancelKeyCapture.plain()));
                if let Some(capture) = &mut next_capture {
                    capture.owner = Some(response.id);
                    capture.mouse_rect = mouse_rect;
                    // Only a genuine activation may hand focus to capture.
                    response.request_focus();
                    response.scroll_to_me(Some(egui::Align::Center));
                } else if let Some(capture) = &mut self.capture {
                    capture.owner = Some(response.id);
                    capture.mouse_rect = mouse_rect;
                    let in_view = ui.clip_rect().contains_rect(response.rect)
                        && response.interact_rect.contains_rect(response.rect);
                    if in_view {
                        capture.reveal_by = None;
                    }
                    let now = ui.input(|input| input.time);
                    if !response.enabled()
                        || !response.has_focus()
                        || (!in_view && capture.reveal_by.is_none_or(|end| now > end))
                    {
                        self.capture = None;
                        self.claim_frame(ui.ctx());
                    } else {
                        // Raw key removal cannot undo navigation queued by
                        // egui begin_pass, including ignored arrow repeats.
                        if candidate.arrow_navigation {
                            ui.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
                        }
                        if !in_view {
                            // Still scrolling there; no key counts before the
                            // creator can see that one is asked for.
                            response.scroll_to_me(Some(egui::Align::Center));
                        } else if let Some(button) = candidate.mouse {
                            self.accept_captured_mouse(ui, &mut draft, button);
                        } else if let Some(key) = candidate.modifier {
                            self.accept_captured_key(ui, &mut draft, key);
                        } else if let Some((key, modifiers)) = candidate.key {
                            self.accept_capture(ui, &mut draft, key, modifiers);
                        } else if let Some(gamepad) = candidate.gamepad {
                            self.accept_captured_gamepad(ui, &mut draft, gamepad);
                        }
                    }
                }
                if response.clicked() && admit {
                    self.capture = None;
                    next_capture = None;
                    self.claim_frame(ui.ctx());
                }
                if self.capture.is_some() && !self.message.is_empty() {
                    let feedback = ui.add(
                        egui::Label::new(
                            egui::RichText::new(&self.message).color(ui.visuals().error_fg_color),
                        )
                        .wrap(),
                    );
                    if response.enabled() && response.has_focus() {
                        ui.scroll_to_rect(response.rect.union(feedback.rect), None);
                    }
                }
            }
        }
        if changed {
            self.changed();
            self.claim_frame(ui.ctx());
        }
        if let Some(capture) = next_capture {
            self.claim_frame(ui.ctx());
            self.capture = Some(capture);
            self.message.clear();
        }
        if cancel {
            self.claim_frame(ui.ctx());
            self.draft = Some(draft);
            self.clear();
            return None;
        }
        if next != wanted.as_ref().map(|want| draft.next(session, want)) {
            // The next control is marked where it is drawn again.
            ui.ctx().request_repaint();
        }
        let result = apply.then(|| draft.edit(session));
        if apply {
            self.claim_frame(ui.ctx());
        }
        self.draft = Some(draft);
        if let Some(result) = result {
            match result {
                Ok(edit) => {
                    self.message.clear();
                    return Some(edit);
                }
                Err(error) => {
                    self.message = error;
                    self.validation_focus = text_focus;
                    self.focus_first = true;
                }
            }
        }
        None
    }
}

fn mouse_axis_text(axis: Option<MouseAxis>) -> &'static str {
    match axis {
        None => Text::InputUnbound.plain(),
        Some(MouseAxis::X) => Text::MouseX.plain(),
        Some(MouseAxis::Y) => Text::MouseY.plain(),
        Some(MouseAxis::Scroll) => Text::ScrollWheel.plain(),
    }
}

fn axis_picker<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: &'static str,
    axis: &mut Option<T>,
    axes: &[T],
    label: impl Fn(T) -> &'static str,
    admit: bool,
    selected: &mut bool,
) -> egui::Response {
    let trigger = ui.make_persistent_id(egui::IdSalt::new(id));
    let closing = closing_key(ui, trigger);
    let before = *axis;
    let mut chose_axis = false;
    let name = |value: Option<T>| value.map_or(Text::InputUnbound.plain(), &label);
    let mut response = egui::ComboBox::from_id_salt(id)
        .selected_text(name(*axis))
        .show_ui(ui, |ui| {
            for value in std::iter::once(None).chain(axes.iter().copied().map(Some)) {
                if ui.selectable_label(*axis == value, name(value)).clicked() && admit {
                    *axis = value;
                    chose_axis = true;
                    ui.close();
                }
            }
        })
        .response;
    restore_combo(ui, &response, chose_axis || closing);
    *selected |= chose_axis;
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    if before != *axis {
        response.mark_changed();
    }
    response
}

fn gamepad_button_picker(
    ui: &mut egui::Ui,
    buttons: &mut Vec<GamepadButton>,
    admit: bool,
) -> egui::Response {
    let trigger = ui.make_persistent_id(egui::IdSalt::new("gamepad_buttons"));
    let closing = closing_key(ui, trigger);
    let mut changed = false;
    let label = if buttons.is_empty() {
        Text::InputUnbound.plain().to_owned()
    } else {
        buttons
            .iter()
            .map(|button| button.label())
            .collect::<Vec<_>>()
            .join(" / ")
    };
    let mut response = egui::ComboBox::from_id_salt("gamepad_buttons")
        .selected_text(label)
        .show_ui(ui, |ui| {
            for &button in GamepadButton::ALL {
                let mut bound = buttons.contains(&button);
                if ui
                    .add_enabled(admit, egui::Checkbox::new(&mut bound, button.label()))
                    .changed()
                {
                    if bound {
                        buttons.push(button);
                    } else {
                        buttons.retain(|candidate| *candidate != button);
                    }
                    changed = true;
                }
            }
        })
        .response;
    restore_combo(ui, &response, closing);
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    if changed {
        response.mark_changed();
    }
    response
}

fn gamepad_icon(ui: &mut egui::Ui) {
    let size = egui::vec2(crate::ui_kit::tokens::ICON, crate::ui_kit::tokens::ICON);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let center = rect.center();
    let color = ui.visuals().weak_text_color();
    let outline = egui::Rect::from_center_size(center, egui::vec2(14.0, 9.0));
    ui.painter().rect_stroke(
        outline,
        4,
        egui::Stroke::new(1.0, color),
        egui::StrokeKind::Inside,
    );
    let left = center - egui::vec2(3.5, 0.0);
    ui.painter().line_segment(
        [left - egui::vec2(2.0, 0.0), left + egui::vec2(2.0, 0.0)],
        (1.0, color),
    );
    ui.painter().line_segment(
        [left - egui::vec2(0.0, 2.0), left + egui::vec2(0.0, 2.0)],
        (1.0, color),
    );
    ui.painter()
        .circle_filled(center + egui::vec2(3.5, 0.0), 1.0, color);
}

fn binding_kind_label(kind: &ActionKind) -> Text {
    match kind {
        ActionKind::Button { .. } => Text::Button,
        ActionKind::Axis1d { .. } => Text::InputAxis,
        ActionKind::Axis2d { .. } => Text::InputAxis2d,
    }
}

pub(crate) fn binding_summary(kind: &ActionKind) -> String {
    format!(
        "{} · {}",
        binding_kind_label(kind).plain(),
        rot_app::action_source_hint(kind)
    )
}

/// Keys shared with another action. Actions in two different control sets
/// may share keys: a script turns one set off while the other is on.
fn conflicts(
    session: &impl ActionDocument,
    id: &str,
    kind: &ActionKind,
    set: Option<&str>,
) -> Vec<String> {
    let mut result = Vec::new();
    for (other, action) in session.action_map() {
        let separate_sets = set
            .zip(action.set.as_deref())
            .is_some_and(|(set, other_set)| set != other_set);
        if other == id || separate_sets {
            continue;
        }
        for key in keys(kind) {
            if keys(&action.kind).any(|shared| shared == key) {
                result.push(format!(
                    "{} also drives {} ({other})",
                    key.logical_name(),
                    action.label.as_deref().unwrap_or(other)
                ));
            }
        }
    }
    result
}

fn closing_key(ui: &egui::Ui, trigger: egui::Id) -> bool {
    egui::ComboBox::is_open(ui.ctx(), trigger)
        && ui.input(|input| {
            input.key_pressed(egui::Key::Enter) || input.key_pressed(egui::Key::Escape)
        })
}
fn restore_combo(ui: &egui::Ui, response: &egui::Response, restore: bool) {
    if restore && !egui::ComboBox::is_open(ui.ctx(), response.id) {
        response.request_focus();
    }
}

#[derive(Default)]
struct KeyRows {
    ids: Vec<egui::Id>,
    capture: Option<Capture>,
    selected: bool,
    changed: bool,
}

fn key_choice_allowed(choice: InputKey, current: Option<InputKey>) -> bool {
    match choice {
        InputKey::Escape | InputKey::Tab => false,
        InputKey::F11 => current == Some(InputKey::F11),
        _ => true,
    }
}

fn key_rows(
    ui: &mut egui::Ui,
    side: Side,
    values: &mut Vec<InputKey>,
    used: &[InputKey],
    admit: (bool, Option<Next>),
) -> KeyRows {
    key_rows_up_to(ui, side, values, used, admit, ACTION_KEYS)
}

/// Keys a Button or an Axis may hold in all.
const ACTION_KEYS: usize = 4;

/// Keys a 2D action may hold in all, so that WASD and the arrows fit.
const AXIS2D_KEYS: usize = 8;

/// A 2D action's stick, mouse and sensitivity rows. Returns whether one
/// changed and the ids of the controls drawn.
fn axis2d_sources(
    ui: &mut egui::Ui,
    kind: &mut ActionKind,
    admit: bool,
    selected: &mut bool,
) -> (bool, Vec<egui::Id>) {
    let ActionKind::Axis2d {
        stick,
        mouse,
        sensitivity,
        ..
    } = kind
    else {
        return (false, Vec::new());
    };
    let mut changed = false;
    let mut ids = Vec::new();
    let response = crate::ui_kit::property_row(ui, Text::GamepadStick.plain(), |ui| {
        axis_picker(
            ui,
            "gamepad_stick",
            stick,
            rot_scene::input::GamepadStick::ALL,
            rot_scene::input::GamepadStick::label,
            admit,
            selected,
        )
    });
    changed |= response.changed();
    ids.push(response.id);
    let response = crate::ui_kit::property_row(ui, Text::MouseMotion.plain(), |ui| {
        ui.add_enabled(admit, egui::Checkbox::without_text(mouse))
            .on_hover_text(Text::MouseMotionHelp.plain())
    });
    changed |= response.changed();
    ids.push(response.id);
    if *mouse {
        let response = crate::ui_kit::property_row(ui, Text::InputSensitivity.plain(), |ui| {
            ui.add_enabled(admit, egui::DragValue::new(sensitivity).speed(0.01))
                .on_hover_text(Text::InputSensitivityHelp.plain())
        });
        changed |= response.changed();
        ids.push(response.id);
    }
    (changed, ids)
}

fn key_rows_up_to(
    ui: &mut egui::Ui,
    side: Side,
    values: &mut Vec<InputKey>,
    used: &[InputKey],
    (admit, next): (bool, Option<Next>),
    limit: usize,
) -> KeyRows {
    let mut result = KeyRows::default();
    let mut remove = None;
    let mut occupied = used.to_vec();
    // Capture returns to a real button across conditional validation feedback.
    // A child salt alone leaves auto IDs dependent on preceding widget count.
    let scope = ui.make_persistent_id(egui::IdSalt::new(format!("action-key-rows-{side:?}")));
    ui.scope_builder(egui::UiBuilder::new().scope_id(scope), |ui| {
        for (index, key) in values.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let trigger = ui.make_persistent_id(egui::IdSalt::new("key"));
                    let closing = closing_key(ui, trigger);
                    let mut selected = false;
                    let before = *key;
                    let response = egui::ComboBox::from_id_salt("key")
                        .width(92.0)
                        .selected_text(key.logical_name())
                        .show_ui(ui, |ui| {
                            for choice in InputKey::ALL {
                                if !key_choice_allowed(*choice, Some(*key))
                                    || (occupied.contains(choice) && *choice != *key)
                                {
                                    continue;
                                }
                                if ui
                                    .selectable_label(*key == *choice, choice.logical_name())
                                    .clicked()
                                    && admit
                                {
                                    *key = *choice;
                                    selected = true;
                                    ui.close();
                                }
                            }
                        });
                    restore_combo(ui, &response.response, selected || closing);
                    if before != *key {
                        occupied.retain(|value| *value != before);
                        occupied.push(*key);
                        result.changed = true;
                    }
                    result.selected |= selected;
                    let capture = ui.button(Text::Capture.plain());
                    let unbind = ui.button(Text::RemoveKey.plain());
                    mark_form(ui, next, Next::Capture(side, index), &capture);
                    mark_form(ui, next, Next::Remove(side, index), &unbind);
                    for response in [&response.response, &capture, &unbind] {
                        if response.gained_focus() {
                            response.scroll_to_me(None);
                        }
                    }
                    result
                        .ids
                        .extend([response.response.id, capture.id, unbind.id]);
                    if capture.clicked() && admit {
                        result.capture = Some(Capture {
                            side,
                            index,
                            frame: ui.ctx().cumulative_frame_nr(),
                            focus: capture.id,
                            owner: None,
                            mouse_rect: None,
                            // Longer than any smooth scroll of a list takes.
                            reveal_by: Some(ui.input(|input| input.time) + 1.0),
                        });
                    }
                    if unbind.clicked() && admit {
                        remove = Some(index);
                    }
                });
                if *key == InputKey::F11 {
                    ui.colored_label(ui.visuals().warn_fg_color, Text::InputF11Conflict.plain());
                }
            });
        }
        // Its own ID, so focus stays on it when it adds a row above itself.
        let add = egui::UiBuilder::new().scope_id(scope.with("add"));
        let add = ui.scope_builder(add, |ui| {
            ui.add_enabled(
                occupied.len() < limit,
                egui::Button::new(Text::AddKey.plain()),
            )
        });
        let add = add.inner;
        mark_form(ui, next, Next::Add(side), &add);
        result.ids.push(add.id);
        if add.gained_focus() {
            add.scroll_to_me(None);
        }
        if add.clicked() && admit {
            if let Some(key) = InputKey::ALL
                .iter()
                .find(|key| key_choice_allowed(**key, None) && !occupied.contains(key))
            {
                values.push(*key);
                result.changed = true;
            }
        }
    });
    if let Some(index) = remove {
        values.remove(index);
        result.changed = true;
    }
    result
}

/// The optional control set name under the label.
fn control_set_field(ui: &mut egui::Ui, set: &mut String, interactive: bool) -> egui::Response {
    ui.label(Text::ControlSetOptional.plain())
        .on_hover_text(Text::ControlSetHelp.plain());
    ui.add(
        egui::TextEdit::singleline(set)
            .id_salt("action_control_set")
            .char_limit(128)
            .interactive(interactive),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A form that cannot do the step leads out, and a full one makes room.
    #[test]
    fn the_next_part_for_a_tutorial_follows_the_draft() {
        struct Project(ActionMap);
        impl ActionDocument for Project {
            fn action_scene_id(&self) -> &str {
                "level"
            }
            fn action_revision(&self) -> u64 {
                0
            }
            fn action_map(&self) -> &ActionMap {
                &self.0
            }
            fn contains_action_id(&self, id: &str) -> bool {
                self.0.contains_key(id)
            }
            fn allocate_action_ids(&self, _: usize) -> Result<Vec<String>, SceneError> {
                Ok(vec!["action-1".into()])
            }
        }
        let axis = |negative: &[InputKey], positive: &[InputKey]| ActionKind::Axis1d {
            negative: negative.to_vec(),
            positive: positive.to_vec(),
            mouse: None,
            gamepad: None,
            sensitivity: 1.0,
        };
        let want = WantedAxis {
            id: "move_x",
            negative: InputKey::A,
            positive: InputKey::D,
        };
        let arrows = [InputKey::ArrowLeft, InputKey::ArrowRight];
        let more = [InputKey::J, InputKey::L];
        let full = ActionDefinition {
            kind: axis(&arrows, &more),
            ..ActionDefinition::default()
        };
        let none = Project(ActionMap::new());
        let new = Draft::new(&none, None, axis(&[], &[])).unwrap();
        assert_eq!(new.next(&none, &want), Next::Id);

        let project = Project(ActionMap::from([
            ("jump".to_owned(), ActionDefinition::default()),
            ("move_x".to_owned(), full.clone()),
        ]));
        let next = |id, kind: ActionKind| {
            let mut draft = Draft::new(&project, id, kind.clone()).unwrap();
            draft.kind = kind;
            draft.next(&project, &want)
        };
        assert_eq!(next(None, axis(&[], &[])), Next::Cancel);
        assert_eq!(next(Some("jump"), ActionKind::default()), Next::Cancel);
        assert_eq!(next(Some("move_x"), ActionKind::default()), Next::Kind);
        let last = Next::Remove(Side::Negative, 1);
        assert_eq!(next(Some("move_x"), full.kind.clone()), last);
        let room = axis(&arrows[..1], &more);
        assert_eq!(next(Some("move_x"), room), Next::Add(Side::Negative));
        let done = axis(&[InputKey::A], &[InputKey::L, InputKey::D]);
        assert_eq!(next(Some("move_x"), done.clone()), Next::Apply);
        let mut delete = Draft::new(&project, Some("move_x"), done).unwrap();
        delete.intent = Intent::Remove;
        assert_eq!(delete.next(&project, &want), Next::Cancel);
    }

    #[test]
    fn action_window_retained_list_geometry_keeps_draft_and_capture_visible() {
        fn frame(
            ctx: &egui::Context,
            editor: &mut InputUi,
            session: &Session,
            size: egui::Vec2,
            events: Vec<egui::Event>,
        ) -> Vec<egui::epaint::ClippedShape> {
            let mut opened = true;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::Panel::right("capture-competing-inspector")
                        .default_size(120.0)
                        .show(ui, |ui| {
                            let _ = ui.button("Other control");
                        });
                    assert!(editor.window(ctx, session, true, &mut opened).is_none());
                },
            );
            assert!(opened);
            output.textures_delta.clear();
            output.shapes
        }
        fn visible_text(shapes: &[egui::epaint::ClippedShape], label: &str) -> Option<egui::Pos2> {
            fn find(
                shape: &egui::epaint::Shape,
                clip: egui::Rect,
                label: &str,
            ) -> Option<egui::Pos2> {
                match shape {
                    egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                        let rect = text.galley.rect.translate(text.pos.to_vec2());
                        clip.contains_rect(rect).then_some(rect.center())
                    }
                    egui::epaint::Shape::Vec(shapes) => {
                        shapes.iter().find_map(|shape| find(shape, clip, label))
                    }
                    _ => None,
                }
            }
            shapes
                .iter()
                .find_map(|shape| find(&shape.shape, shape.clip_rect, label))
        }
        fn click(pos: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        }
        fn key(key: egui::Key) -> Vec<egui::Event> {
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect()
        }
        for size in [egui::vec2(1280.0, 800.0), egui::vec2(640.0, 480.0)] {
            let ctx = egui::Context::default();
            crate::editor_theme::configure(&ctx);
            let mut session = Session::new(rot_scene::Scene::demo()).unwrap();
            for (id, kind) in [
                (
                    "home",
                    ActionKind::Button {
                        keys: vec![InputKey::Space, InputKey::Home],
                        mouse_buttons: vec![],
                        gamepad_buttons: vec![],
                    },
                ),
                (
                    "traverse",
                    ActionKind::Axis1d {
                        negative: vec![InputKey::ArrowLeft],
                        positive: vec![InputKey::ArrowRight],
                        mouse: None,
                        gamepad: None,
                        sensitivity: 1.0,
                    },
                ),
            ] {
                session
                    .set_action(
                        session.scene().revision,
                        id,
                        Some(ActionDefinition {
                            set: None,
                            interaction: None,
                            processors: Default::default(),
                            label: Some(id.into()),
                            kind,
                        }),
                    )
                    .unwrap();
            }
            let original = session.snapshot_bytes().unwrap();
            let mut editor = InputUi::default();
            let mut shapes = Vec::new();
            // Retain the actual list window's small geometry before opening Edit.
            for _ in 0..3 {
                shapes = frame(&ctx, &mut editor, &session, size, vec![]);
            }
            let edit = visible_text(&shapes, "Edit").expect("list Edit is visible");
            frame(&ctx, &mut editor, &session, size, click(edit, true));
            frame(&ctx, &mut editor, &session, size, click(edit, false));
            assert!(
                editor.pending(),
                "visible Edit must begin the actual draft at {size:?}; clicked={edit:?}, focus={:?}, observed_window_focus={:?}, frame={}",
                ctx.memory(|memory| memory.focused()),
                editor.window_focus,
                ctx.cumulative_frame_nr()
            );
            for _ in 0..3 {
                shapes = frame(&ctx, &mut editor, &session, size, vec![]);
            }
            let focused = ctx
                .memory(|memory| memory.focused())
                .and_then(|id| ctx.read_response(id))
                .unwrap();
            assert!(focused.enabled() && focused.has_focus());
            assert!(
                focused.interact_rect.contains_rect(focused.rect),
                "autofocused draft field must be fully inside the current window clip at {size:?}"
            );
            let label_focus = focused.id;
            let replace_label = |value: &str| {
                vec![
                    egui::Event::Key {
                        key: egui::Key::A,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers {
                            ctrl: true,
                            command: true,
                            ..Default::default()
                        },
                    },
                    egui::Event::Text(value.into()),
                ]
            };
            frame(&ctx, &mut editor, &session, size, replace_label(" home "));
            frame(&ctx, &mut editor, &session, size, key(egui::Key::Enter));
            for _ in 0..3 {
                shapes = frame(&ctx, &mut editor, &session, size, vec![]);
            }
            assert_eq!(editor.draft.as_ref().unwrap().label, " home ");
            assert!(
                !editor.message.is_empty(),
                "invalid label produces validation feedback"
            );
            let focused = ctx.read_response(label_focus).unwrap();
            assert!(
                focused.enabled()
                    && focused.has_focus()
                    && focused.interact_rect.contains_rect(focused.rect),
                "invalid label keeps its real editable field visibly focused at {size:?}"
            );
            assert!(
                visible_text(&shapes, &editor.message).is_some(),
                "the entire validation feedback must be visible together with the focused invalid label at {size:?}"
            );
            assert_eq!(session.snapshot_bytes().unwrap(), original);
            frame(&ctx, &mut editor, &session, size, replace_label("home"));
            assert_eq!(editor.draft.as_ref().unwrap().label, "home");
            assert!(editor.draft.as_ref().unwrap().edit(&session).is_ok());
            shapes = frame(&ctx, &mut editor, &session, size, vec![]);
            // Reach Capture by genuine keyboard traversal, allowing the scroll
            // owner to reveal each newly focused control.
            for _ in 0..16 {
                let focused = ctx
                    .memory(|memory| memory.focused())
                    .and_then(|id| ctx.read_response(id))
                    .unwrap();
                if visible_text(&shapes, "Capture")
                    .is_some_and(|point| focused.rect.contains(point))
                {
                    break;
                }
                frame(&ctx, &mut editor, &session, size, key(egui::Key::Tab));
                shapes = frame(&ctx, &mut editor, &session, size, vec![]);
            }
            let capture = visible_text(&shapes, "Capture")
                .expect("Capture is revealed in the retained window");
            let focused = ctx
                .memory(|memory| memory.focused())
                .and_then(|id| ctx.read_response(id))
                .unwrap();
            assert!(focused.rect.contains(capture));
            // A key held before capture must not become a fresh binding or
            // navigate to another editor control when the platform repeats it.
            let mut held_arrow = key(egui::Key::ArrowRight);
            held_arrow.truncate(1);
            if let egui::Event::Key { modifiers, .. } = &mut held_arrow[0] {
                *modifiers = egui::Modifiers::CTRL;
            }
            frame(&ctx, &mut editor, &session, size, held_arrow);
            frame(&ctx, &mut editor, &session, size, key(egui::Key::Enter));
            for _ in 0..3 {
                frame(&ctx, &mut editor, &session, size, vec![]);
            }
            let owner = ctx
                .read_response(editor.capture.expect("capture armed").owner.unwrap())
                .unwrap();
            assert!(
                owner.enabled()
                    && owner.has_focus()
                    && owner.interact_rect.contains_rect(owner.rect),
                "current Cancel capture must be visible before accepting a key"
            );
            let before_repeat = editor.drafts();
            let mut repeated_arrow = key(egui::Key::ArrowRight);
            repeated_arrow.truncate(1);
            if let egui::Event::Key { repeat, .. } = &mut repeated_arrow[0] {
                *repeat = true;
            }
            frame(&ctx, &mut editor, &session, size, repeated_arrow);
            assert_eq!(editor.drafts(), before_repeat);
            assert_eq!(
                ctx.memory(|memory| memory.focused()),
                Some(owner.id),
                "ignored arrow repeat must not navigate out of capture"
            );
            let mut released_arrow = key(egui::Key::ArrowRight);
            released_arrow.remove(0);
            frame(&ctx, &mut editor, &session, size, released_arrow);
            let mut modified_key = key(egui::Key::K);
            for event in &mut modified_key {
                if let egui::Event::Key { modifiers, .. } = event {
                    *modifiers = egui::Modifiers::CTRL;
                }
            }
            frame(&ctx, &mut editor, &session, size, modified_key);
            for _ in 0..3 {
                shapes = frame(&ctx, &mut editor, &session, size, vec![]);
            }
            assert_eq!(
                editor.drafts(),
                before_repeat,
                "unsupported modified key preserves raw bindings"
            );
            let capture_owner = ctx
                .read_response(
                    editor
                        .capture
                        .expect("rejected key leaves capture active")
                        .owner
                        .unwrap(),
                )
                .unwrap();
            assert_eq!(capture_owner.id, owner.id);
            assert!(
                capture_owner.enabled()
                    && capture_owner.has_focus()
                    && capture_owner
                        .interact_rect
                        .contains_rect(capture_owner.rect)
            );
            assert!(
                !editor.message.is_empty() && visible_text(&shapes, &editor.message).is_some(),
                "capture feedback must remain fully visible beside its genuine focused owner at {size:?}"
            );
            assert_eq!(session.snapshot_bytes().unwrap(), original);
            let trigger = editor.capture.unwrap().focus;
            frame(
                &ctx,
                &mut editor,
                &session,
                size,
                key(egui::Key::ArrowRight),
            );
            assert!(!editor.capturing());
            assert_eq!(
                keys(&editor.draft.as_ref().unwrap().kind).next(),
                Some(InputKey::ArrowRight)
            );
            assert_eq!(
                ctx.memory(|memory| memory.focused()),
                Some(trigger),
                "a captured arrow must not also navigate to another control"
            );
            let retained = editor.drafts();
            frame(&ctx, &mut editor, &session, size, key(egui::Key::Enter));
            assert!(editor.capturing());
            // No eventless frame between activation and Escape. egui clears
            // ordinary keyboard focus during begin_pass for this Escape.
            frame(&ctx, &mut editor, &session, size, key(egui::Key::Escape));
            assert!(!editor.capturing());
            assert_eq!(editor.drafts(), retained);
            assert_eq!(
                ctx.memory(|memory| memory.focused()),
                Some(trigger),
                "capture Escape returns focus to its genuine trigger"
            );
            frame(&ctx, &mut editor, &session, size, vec![]);
            let returned = ctx.read_response(trigger).unwrap();
            assert!(
                returned.enabled()
                    && returned.has_focus()
                    && returned.interact_rect.contains_rect(returned.rect)
            );
            frame(&ctx, &mut editor, &session, size, key(egui::Key::Escape));
            assert!(!editor.pending(), "the next Escape cancels the raw form");
            assert_eq!(session.snapshot_bytes().unwrap(), original);

            // The same failed Enter must retain the actual Label owner in a
            // new action, where initial autofocus legitimately starts at ID.
            for _ in 0..3 {
                shapes = frame(&ctx, &mut editor, &session, size, vec![]);
            }
            let add = visible_text(&shapes, "Add Button").expect("Add Button is visible");
            frame(&ctx, &mut editor, &session, size, click(add, true));
            frame(&ctx, &mut editor, &session, size, click(add, false));
            for _ in 0..2 {
                frame(&ctx, &mut editor, &session, size, vec![]);
            }
            frame(&ctx, &mut editor, &session, size, key(egui::Key::Tab));
            frame(&ctx, &mut editor, &session, size, vec![]);
            let label_focus = ctx.memory(|memory| memory.focused()).unwrap();
            frame(
                &ctx,
                &mut editor,
                &session,
                size,
                replace_label(" new label "),
            );
            frame(&ctx, &mut editor, &session, size, key(egui::Key::Enter));
            for _ in 0..3 {
                shapes = frame(&ctx, &mut editor, &session, size, vec![]);
            }
            assert!(editor.draft.as_ref().unwrap().edited_id.is_none());
            assert_eq!(editor.draft.as_ref().unwrap().label, " new label ");
            let label = ctx.read_response(label_focus).unwrap();
            assert!(
                label.enabled()
                    && label.has_focus()
                    && label.interact_rect.contains_rect(label.rect),
                "new-action invalid Label retains its actual visible field instead of returning to ID"
            );
            assert!(
                !editor.message.is_empty() && visible_text(&shapes, &editor.message).is_some(),
                "new-action feedback is fully visible beside its submitting field at {size:?}"
            );
            assert_eq!(session.snapshot_bytes().unwrap(), original);
            frame(&ctx, &mut editor, &session, size, key(egui::Key::Escape));
            assert!(
                !editor.pending(),
                "Escape cancels the invalid new-action draft"
            );

            // Reopen through the actual list to retain the existing clipped
            // owner/candidate regression after exercising form cancellation.
            shapes = frame(&ctx, &mut editor, &session, size, vec![]);
            let edit = visible_text(&shapes, "Edit").expect("list returns after cancellation");
            frame(&ctx, &mut editor, &session, size, click(edit, true));
            frame(&ctx, &mut editor, &session, size, click(edit, false));
            for _ in 0..3 {
                shapes = frame(&ctx, &mut editor, &session, size, vec![]);
            }
            let capture = visible_text(&shapes, "Capture").expect("reopened Capture is visible");
            frame(&ctx, &mut editor, &session, size, click(capture, true));
            frame(&ctx, &mut editor, &session, size, click(capture, false));
            frame(&ctx, &mut editor, &session, size, key(egui::Key::F2));
            frame(&ctx, &mut editor, &session, size, key(egui::Key::Enter));
            for _ in 0..3 {
                frame(&ctx, &mut editor, &session, size, vec![]);
            }
            assert!(editor.capturing());
            let retained = editor.drafts();
            let owner = ctx
                .read_response(editor.capture.unwrap().owner.unwrap())
                .unwrap();
            // Constrain the real Window further, then scroll away from its
            // capture owner. The candidate must see that frame's current clip.
            let constrained = egui::vec2(size.x, 320.0);
            let events = vec![
                egui::Event::PointerMoved(egui::pos2(owner.rect.center().x, 180.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, 10000.0),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                },
            ];
            frame(&ctx, &mut editor, &session, constrained, events);
            frame(&ctx, &mut editor, &session, constrained, key(egui::Key::F3));
            assert!(!editor.capturing(), "clipped capture owner cancels capture");
            assert_eq!(
                editor.drafts(),
                retained,
                "clipped owner cannot accept the staged key"
            );
            assert_eq!(session.snapshot_bytes().unwrap(), original);

            // Parent Apply clears the working copy. The visible Close button
            // receives a one-shot handoff, never an invisible retained owner.
            editor.clear();
            frame(&ctx, &mut editor, &session, size, vec![]);
            let immediate_focus = ctx
                .memory(|memory| memory.focused())
                .and_then(|id| ctx.read_response(id))
                .expect("Apply/Cancel immediately hands off to a real visible widget");
            assert!(
                immediate_focus.has_focus()
                    && immediate_focus
                        .interact_rect
                        .contains_rect(immediate_focus.rect),
                "the immediate footer focus must fit its actual interaction clip"
            );
            // As with the form transitions above, let the restored viewport and
            // retained Window settle before inspecting painted text geometry.
            for _ in 0..2 {
                shapes = frame(&ctx, &mut editor, &session, size, vec![]);
            }
            let close = visible_text(&shapes, "Close Input Actions")
                .expect("Close remains outside the scrolling body");
            let focused = ctx
                .memory(|memory| memory.focused())
                .and_then(|id| ctx.read_response(id));
            assert!(
                focused
                    .is_some_and(|response| response.has_focus() && response.rect.contains(close)),
                "Apply/Cancel handoff must reach the genuine visible Close button"
            );
            let mut opened = true;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: false,
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events: key(egui::Key::Escape),
                    ..Default::default()
                },
                |_| {
                    assert!(editor.window(&ctx, &session, true, &mut opened).is_none());
                },
            );
            output.textures_delta.clear();
            assert!(opened, "an unfocused OS window cannot own Escape dismissal");

            // A genuine focus transfer outside Input actions revokes its
            // dismissal authority, even when Escape clears that outside focus.
            shapes = frame(&ctx, &mut editor, &session, size, vec![]);
            let other = visible_text(&shapes, "Other control")
                .expect("competing Inspector control is visible");
            frame(&ctx, &mut editor, &session, size, click(other, true));
            frame(&ctx, &mut editor, &session, size, click(other, false));
            frame(&ctx, &mut editor, &session, size, key(egui::Key::Escape));
            assert!(editor.window_focus.is_none());

            // Cancel owns its Escape and keeps the window. Only a subsequent
            // Escape from the handed-off footer dismisses the clean window.
            shapes = frame(&ctx, &mut editor, &session, size, vec![]);
            let add = visible_text(&shapes, "Add Button").unwrap();
            frame(&ctx, &mut editor, &session, size, click(add, true));
            frame(&ctx, &mut editor, &session, size, click(add, false));
            frame(&ctx, &mut editor, &session, size, vec![]);
            assert!(editor.pending());
            frame(&ctx, &mut editor, &session, size, key(egui::Key::Escape));
            assert!(!editor.pending());
            frame(&ctx, &mut editor, &session, size, vec![]);
            let mut escaped = false;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events: key(egui::Key::Escape),
                    ..Default::default()
                },
                |ui| {
                    assert!(editor.window(&ctx, &session, true, &mut opened).is_none());
                    escaped |= ui.input(|input| input.key_pressed(egui::Key::Escape));
                },
            );
            output.textures_delta.clear();
            assert!(
                !opened,
                "clean Input actions must dismiss from its genuine keyboard owner"
            );
            assert!(
                !escaped,
                "dismissal consumes Escape before any later global action"
            );
            assert_eq!(session.snapshot_bytes().unwrap(), original);
        }
    }

    #[test]
    fn action_form_capture_owns_real_focus_and_does_not_replay_discarded_passes() {
        fn point(shapes: &[egui::epaint::ClippedShape], label: &str) -> egui::Pos2 {
            fn find(shape: &egui::epaint::Shape, label: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    egui::epaint::Shape::Vec(shapes) => {
                        shapes.iter().find_map(|shape| find(shape, label))
                    }
                    _ => None,
                }
            }
            shapes
                .iter()
                .find_map(|shape| find(&shape.shape, label))
                .unwrap_or_else(|| panic!("visible action control {label:?}"))
        }
        fn key(key: egui::Key) -> Vec<egui::Event> {
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect()
        }
        fn pointer(pos: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        }
        fn frame(
            ctx: &egui::Context,
            editor: &mut InputUi,
            session: &impl ActionDocument,
            events: Vec<egui::Event>,
            discard: bool,
        ) -> (Vec<egui::epaint::ClippedShape>, usize, usize, egui::Id) {
            let mut edits = 0;
            let mut passes = 0;
            let mut other = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 1000.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    passes += 1;
                    let mut other_text = "Other control".to_owned();
                    other = Some(ui.text_edit_singleline(&mut other_text).id);
                    edits += usize::from(editor.show(ui, session, true).is_some());
                    if discard && ctx.current_pass_index() == 0 {
                        ctx.request_discard(
                            "action ownership must survive a discarded layout pass",
                        );
                    }
                },
            );
            output.textures_delta.clear();
            (output.shapes, edits, passes, other.unwrap())
        }
        let ctx = egui::Context::default();
        ctx.options_mut(|options| options.max_passes = 2.try_into().unwrap());
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let session = Session::new(rot_scene::Scene::demo()).unwrap();
        let original = session.snapshot_bytes().unwrap();
        let mut editor = InputUi::default();
        let (shapes, _, _, _) = frame(&ctx, &mut editor, &session, vec![], false);
        let add = point(&shapes, "Add Button");
        // Traverse real controls; do not assign egui focus or capture flags.
        for _ in 0..12 {
            if ctx
                .memory(|memory| memory.focused())
                .and_then(|id| ctx.read_response(id))
                .is_some_and(|response| response.has_focus() && response.rect.contains(add))
            {
                break;
            }
            frame(&ctx, &mut editor, &session, key(egui::Key::Tab), false);
        }
        let focused = ctx
            .memory(|memory| memory.focused())
            .and_then(|id| ctx.read_response(id))
            .unwrap();
        assert!(focused.has_focus() && focused.rect.contains(add));
        let (_, edits, passes, _) = frame(&ctx, &mut editor, &session, key(egui::Key::Enter), true);
        assert!(passes >= 2);
        assert_eq!(edits, 0, "opening Enter must not apply in another pass");
        assert!(editor.pending());
        assert_eq!(editor.generation(), 1);
        let (shapes, _, _, _) = frame(&ctx, &mut editor, &session, vec![], false);
        let add_key = point(&shapes, "Add Key");
        frame(&ctx, &mut editor, &session, pointer(add_key, true), false);
        let (_, edits, passes, _) =
            frame(&ctx, &mut editor, &session, pointer(add_key, false), true);
        assert!(passes >= 2);
        assert_eq!(edits, 0);
        assert_eq!(keys(&editor.draft.as_ref().unwrap().kind).count(), 1);
        let (shapes, _, _, _) = frame(&ctx, &mut editor, &session, vec![], false);
        let capture = point(&shapes, "Capture");
        frame(&ctx, &mut editor, &session, pointer(capture, true), false);
        let (_, edits, passes, _) =
            frame(&ctx, &mut editor, &session, pointer(capture, false), true);
        assert!(passes >= 2);
        assert_eq!(edits, 0);
        assert!(editor.capturing());
        let owner = ctx
            .read_response(editor.capture.unwrap().owner.unwrap())
            .unwrap();
        assert!(
            owner.enabled() && owner.has_focus(),
            "enabled Cancel capture owns keyboard focus"
        );
        let before = editor.generation();
        let (_, edits, passes, _) = frame(&ctx, &mut editor, &session, key(egui::Key::F11), true);
        assert!(passes >= 2);
        assert_eq!(edits, 0);
        assert!(editor.capturing(), "F11 leaves capture active");
        assert_eq!(editor.message, Text::InputF11CaptureConflict.plain());
        assert_eq!(editor.generation(), before);
        assert!(!key_choice_allowed(InputKey::F11, None));
        assert!(!key_choice_allowed(InputKey::F11, Some(InputKey::A)));
        assert!(key_choice_allowed(InputKey::F11, Some(InputKey::F11)));
        assert!(key_choice_allowed(InputKey::F12, Some(InputKey::F11)));

        let (_, edits, passes, _) = frame(&ctx, &mut editor, &session, key(egui::Key::Enter), true);
        assert!(passes >= 2);
        assert_eq!(edits, 0);
        assert!(
            !editor.capturing(),
            "completion Enter must not re-arm Capture"
        );
        assert_eq!(
            keys(&editor.draft.as_ref().unwrap().kind).collect::<Vec<_>>(),
            [InputKey::Enter]
        );
        assert_eq!(editor.generation(), before.wrapping_add(1));
        // Completion returned focus to its genuine source button. Its next
        // Enter opens capture; that activation must not become the captured key.
        let (_, edits, passes, _) = frame(&ctx, &mut editor, &session, key(egui::Key::Enter), true);
        assert!(passes >= 2);
        assert_eq!(edits, 0);
        assert!(editor.capturing());
        let retained = editor.drafts();
        let before = editor.generation();
        let (shapes, _, _, other) = frame(&ctx, &mut editor, &session, vec![], false);
        let elsewhere = point(&shapes, "Other control");
        frame(&ctx, &mut editor, &session, pointer(elsewhere, true), false);
        frame(
            &ctx,
            &mut editor,
            &session,
            pointer(elsewhere, false),
            false,
        );
        assert!(!editor.capturing());
        assert!(ctx.read_response(other).unwrap().has_focus());
        assert_eq!(editor.drafts(), retained);
        assert_eq!(editor.generation(), before);
        // Root's hidden/closed-panel hook releases capture without losing raw edits.
        let (shapes, _, _, _) = frame(&ctx, &mut editor, &session, vec![], false);
        let capture = point(&shapes, "Capture");
        frame(&ctx, &mut editor, &session, pointer(capture, true), false);
        frame(&ctx, &mut editor, &session, pointer(capture, false), false);
        assert!(editor.capturing());
        editor.cancel_capture();
        assert!(!editor.capturing());
        assert_eq!(editor.drafts(), retained);
        assert_eq!(editor.generation(), before);
        assert_eq!(session.snapshot_bytes().unwrap(), original);

        // A project Button can capture a mouse source through the same
        // focused editor. A secondary click replaces the selected key.
        struct Project(ActionMap);
        impl ActionDocument for Project {
            fn supports_mouse(&self) -> bool {
                true
            }
            fn action_scene_id(&self) -> &str {
                "level"
            }
            fn action_revision(&self) -> u64 {
                0
            }
            fn action_map(&self) -> &ActionMap {
                &self.0
            }
            fn contains_action_id(&self, id: &str) -> bool {
                self.0.contains_key(id)
            }
            fn allocate_action_ids(&self, _: usize) -> Result<Vec<String>, SceneError> {
                Ok(vec!["action-1".into()])
            }
        }
        let component = Project(ActionMap::new());
        let mut editor = InputUi::default();
        editor.begin(
            &component,
            None,
            ActionKind::Button {
                keys: vec![InputKey::Space],
                mouse_buttons: vec![],
                gamepad_buttons: vec![],
            },
            Intent::Set,
            false,
        );
        let (shapes, _, _, _) = frame(&ctx, &mut editor, &component, vec![], false);
        let capture = point(&shapes, "Capture");
        frame(&ctx, &mut editor, &component, pointer(capture, true), false);
        frame(&ctx, &mut editor, &component, pointer(capture, false), true);
        let (shapes, _, _, _) = frame(&ctx, &mut editor, &component, vec![], false);
        assert!(editor.capturing());
        let prompt = point(&shapes, Text::PressKeyMouseOrGamepad.plain());
        let mut click = pointer(prompt, true);
        if let egui::Event::PointerButton { button, .. } = &mut click[1] {
            *button = egui::PointerButton::Secondary;
        }
        let (_, edits, _, _) = frame(&ctx, &mut editor, &component, click, true);
        assert_eq!(edits, 0);
        assert!(!editor.capturing());
        assert_eq!(
            editor.draft.as_ref().unwrap().kind,
            ActionKind::Button {
                keys: vec![],
                mouse_buttons: vec![MouseButton::Right],
                gamepad_buttons: vec![],
            }
        );
    }

    #[test]
    fn action_draft_carries_an_interaction_and_drops_what_a_new_kind_cannot_use() {
        use rot_scene::input::InteractionKind;
        let mut session = Session::new(rot_scene::Scene::demo()).unwrap();
        let charge = ActionDefinition {
            kind: ActionKind::Button {
                keys: vec![InputKey::E],
                mouse_buttons: vec![],
                gamepad_buttons: vec![],
            },
            interaction: Some(ActionInteraction::new(InteractionKind::Hold)),
            ..Default::default()
        };
        session
            .set_action(0, "charge", Some(charge.clone()))
            .unwrap();
        let mut draft = Draft::new(&session, Some("charge"), ActionKind::default()).unwrap();
        assert_eq!(draft.interaction, charge.interaction);
        assert_eq!(
            draft.interaction.unwrap().seconds,
            0.4,
            "Hold starts at 0.4 s"
        );
        // Recovery storage keeps it, and drafts saved before it still load.
        let text = serde_json::to_value(&draft).unwrap();
        assert_eq!(text["interaction"]["type"], "hold");
        let recovered: Draft = serde_json::from_value(text.clone()).unwrap();
        assert_eq!(recovered, draft);
        let mut old = text;
        old.as_object_mut().unwrap().remove("interaction");
        assert_eq!(
            serde_json::from_value::<Draft>(old).unwrap().interaction,
            None
        );
        let Ok(Edit::Set { definition, .. }) = draft.edit(&session) else {
            panic!("the draft applies");
        };
        assert_eq!(definition, charge);
        // A Button turned into an Axis loses its interaction; an Axis turned
        // into a Button loses its processors; 1D loses invert_y.
        draft.kind = axis2d();
        draft.processors.invert_y = true;
        draft.processors.scale = 2.0;
        options::keep_applicable(&draft.kind, &mut draft.interaction, &mut draft.processors);
        assert_eq!(draft.interaction, None);
        assert!(draft.processors.invert_y);
        draft.kind = unbound(&ActionKind::Axis1d {
            negative: vec![],
            positive: vec![],
            mouse: None,
            gamepad: None,
            sensitivity: 1.0,
        });
        options::keep_applicable(&draft.kind, &mut draft.interaction, &mut draft.processors);
        assert!(!draft.processors.invert_y && draft.processors.scale == 2.0);
        assert!(draft.edit(&session).is_ok());
        draft.kind = ActionKind::default();
        options::keep_applicable(&draft.kind, &mut draft.interaction, &mut draft.processors);
        assert!(draft.processors.is_default());
    }

    #[test]
    fn action_draft_recovery_keeps_invalid_raw_text_but_rejects_stale_or_oversized_structure() {
        let mut session = Session::new(rot_scene::Scene::demo()).unwrap();
        let mut draft = Draft::new(&session, None, ActionKind::default()).unwrap();
        draft.id = "unfinished id".into();
        draft.label = " unfinished label ".into();
        assert!(draft.storage_valid());
        assert!(draft.edit(&session).is_err());
        let recovered = serde_json::from_slice(&serde_json::to_vec(&draft).unwrap()).unwrap();
        let mut ui = InputUi::default();
        assert_eq!(ui.generation(), 0);
        ui.capture = Some(Capture {
            side: Side::Button,
            index: 0,
            frame: 0,
            focus: egui::Id::unique("capture"),
            owner: None,
            mouse_rect: None,
            reveal_by: None,
        });
        assert_eq!(ui.generation(), 0, "capture is not serialized draft state");
        ui.restore_drafts(Some(recovered), &session).unwrap();
        assert_eq!(ui.generation(), 1);
        ui.restore_drafts(Some(draft.clone()), &session).unwrap();
        assert_eq!(
            ui.generation(),
            1,
            "identical restore is not a draft change"
        );
        let mut raw_edit = draft.clone();
        raw_edit.label.push('x');
        ui.restore_drafts(Some(raw_edit), &session).unwrap();
        assert_eq!(ui.generation(), 2);
        ui.restore_drafts(Some(draft.clone()), &session).unwrap();
        assert_eq!(ui.generation(), 3);
        assert_eq!(ui.drafts(), Some(draft.clone()));
        assert!(ui.pending());
        assert!(!ui.capturing());
        let mut oversized = draft.clone();
        oversized.label = "x".repeat(RAW_BYTES + 1);
        assert!(ui.restore_drafts(Some(oversized), &session).is_err());
        assert_eq!(
            ui.generation(),
            3,
            "rejected restore does not change the draft"
        );
        assert_eq!(ui.drafts(), Some(draft.clone()));
        let mut invalid = draft.clone();
        invalid.kind = ActionKind::Button {
            keys: vec![InputKey::Escape],
            mouse_buttons: vec![],
            gamepad_buttons: vec![],
        };
        assert!(ui.restore_drafts(Some(invalid), &session).is_err());
        invalid = draft.clone();
        invalid.kind = ActionKind::Button {
            keys: InputKey::ALL
                .iter()
                .copied()
                .filter(|key| !matches!(key, InputKey::Escape | InputKey::Tab))
                .take(rot_scene::input::MAX_KEYS_PER_ACTION + 1)
                .collect(),
            mouse_buttons: vec![],
            gamepad_buttons: vec![],
        };
        assert!(ui.restore_drafts(Some(invalid), &session).is_err());
        session
            .set_action(0, "other", Some(ActionDefinition::default()))
            .unwrap();
        assert!(ui.restore_drafts(Some(draft), &session).is_err());
        let edit = Draft::new(&session, Some("other"), ActionKind::default()).unwrap();
        let mut wrong_hash = edit.clone();
        wrong_hash.base_hash = "0".repeat(64);
        assert!(wrong_hash.validate_snapshot(&session).is_err());
        assert!(matches!(
            edit.edit(&session),
            Ok(Edit::Set { revision: 1, .. })
        ));
        let before_clear = ui.generation();
        ui.clear();
        assert_eq!(ui.generation(), before_clear.wrapping_add(1));
        ui.clear();
        assert_eq!(ui.generation(), before_clear.wrapping_add(1));
        assert!(!ui.pending());
        ui.generation = u64::MAX;
        ui.begin(&session, None, ActionKind::default(), Intent::Set, false);
        assert_eq!(ui.generation(), 0);
    }
}
