//! The Visual Script editor: a dialog over a `.vscript` file with its
//! variables and its events, each with its ordered actions. Every control is
//! drawn from the field kinds in `rot_assets::visual_script`, so a new action
//! needs no code here. The creator never sees the file's JSON or the Lua.

use super::ComponentWorkspace;
use crate::scene_editor::component_field;
use crate::ui_kit::tokens::{SPACE_S, SPACE_XS, TEXT_TITLE};
use crate::workspace::{Action, Workspace};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_assets::visual_script::{
    field_components, fields_of, runtime_field, Arg, Calc, CalcOp, Condition, Expr, FieldKind,
    Function, FunctionInput, Get, InputValue, Node, Op, PropertyRead, RuntimeField, Shape, Spec,
    ValueKind, Variable, VariableType, VariableValue, VisualScript, ACTIONS, CURRENT_OBJECT_TARGET,
    EVENTS, MAX_FUNCTIONS, MAX_INPUTS,
};
use rot_scene::game_variables::{GameVariable, GameVariableType};
use std::collections::VecDeque;

#[path = "component_visual_script/call.rs"]
mod call;
#[path = "component_visual_script/debug.rs"]
mod debug;
#[path = "component_visual_script/dialog.rs"]
mod dialog;

const MAX_DRAFT_UNDO: usize = 128;
// Use the canonical JSON sizes already available when a draft changes.
const MAX_DRAFT_UNDO_BYTES: usize = 2 * 1024 * 1024;

struct DraftSnapshot {
    draft: VisualScript,
    bytes: usize,
}

#[derive(Default)]
struct DraftHistory {
    current: Option<DraftSnapshot>,
    undo: VecDeque<DraftSnapshot>,
    redo: VecDeque<DraftSnapshot>,
}

impl DraftHistory {
    fn observe(&mut self, draft: &VisualScript, bytes: usize) {
        if self
            .current
            .as_ref()
            .is_some_and(|current| current.draft == *draft)
        {
            return;
        }
        if let Some(previous) = self.current.replace(DraftSnapshot {
            draft: draft.clone(),
            bytes,
        }) {
            let mut stored = previous.bytes
                + self
                    .undo
                    .iter()
                    .map(|snapshot| snapshot.bytes)
                    .sum::<usize>();
            self.undo.push_back(previous);
            // Even a very large draft keeps its most recent Undo.
            while self.undo.len() > 1
                && (self.undo.len() > MAX_DRAFT_UNDO || stored > MAX_DRAFT_UNDO_BYTES)
            {
                stored -= self.undo.pop_front().expect("nonempty history").bytes;
            }
        }
        self.redo.clear();
    }

    fn step(&mut self, redo: bool) -> Option<VisualScript> {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let next = from.pop_back()?;
        let draft = next.draft.clone();
        if let Some(previous) = self.current.replace(next) {
            to.push_back(previous);
        }
        Some(draft)
    }
}

/// What the creator chose this frame.
#[derive(Debug, PartialEq)]
pub(super) enum Outcome {
    /// Write this text to the file.
    Save(String),
    Reload,
    Close,
    OpenInCodeEditor,
    /// Continue or step the stopped game.
    Debug(Action),
}

pub(super) struct Editor {
    pub(super) id: String,
    pub(super) source: String,
    file: String,
    /// The lists being edited, or why the file could not be shown as lists.
    draft: Result<VisualScript, String>,
    /// The file as it was opened, written back by `to_json`.
    saved: String,
    opened_digest: String,
    saving: bool,
    /// The last checked text and the compiler's message for it.
    checked: Option<(String, Option<String>)>,
    history: DraftHistory,
    /// Asking whether to save changes before closing.
    confirm: bool,
    opened: bool,
    body_focus: Option<egui::Id>,
    body_clip_size: egui::Vec2,
    close_after_edit: bool,
    save_error: Option<String>,
    /// The open scene's Input actions, for the Input Action menus.
    pub(super) inputs: InputNames,
    /// The project's Game Variables, for the Game Variable menus.
    pub(super) games: Vec<GameVariable>,
    /// The open scene's objects this script is on, for the warning on a
    /// component property the object lacks.
    pub(super) owners: Vec<Owner>,
    /// The functions the known targets' Lua scripts offer.
    pub(super) offers: call::Offers,
    debug: debug::Debug,
}

/// An object the script is on: its name and its components' types.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Owner {
    pub(super) name: String,
    pub(super) components: Vec<&'static str>,
}

impl Owner {
    /// The objects in `scene` whose Script component uses the asset `id`.
    fn of(scene: &rot_scene::component_scene::ComponentScene, id: &str) -> Vec<Self> {
        use rot_scene::component_scene::Component;
        scene
            .objects
            .iter()
            .filter(|object| {
                object.components.iter().any(|component| {
                    matches!(&component.kind, Component::Script { binding, source_kind: Some(_), .. }
                        if binding.source_id == id)
                })
            })
            .map(|object| Self {
                name: object.name.clone(),
                components: object
                    .components
                    .iter()
                    .map(|component| rot_scene::timeline_property::component_type(&component.kind))
                    .collect(),
            })
            .collect()
    }
}

/// The warning for a component property on the script's own object, when an
/// object the script is on lacks the component.
fn component_warning(component: &str, owners: &[Owner]) -> Option<String> {
    let (_, title) = field_components()
        .into_iter()
        .find(|(known, _)| *known == component)?;
    let owner = owners
        .iter()
        .find(|owner| !owner.components.contains(&component))?;
    Some(
        Text::VisualScriptComponentMissing
            .plain()
            .replace("{object}", &owner.name)
            .replace("{component}", title),
    )
}

impl Editor {
    pub(super) fn open(id: String, source: String, text: Result<String, String>) -> Self {
        let file = source.rsplit('/').next().unwrap_or(&source).to_owned();
        let opened_digest = text
            .as_deref()
            .map(rot_assets::visual_script::source_digest)
            .unwrap_or_default();
        let draft =
            text.and_then(|text| VisualScript::parse(&text).map_err(|error| error.to_string()));
        let saved = draft
            .as_ref()
            .map(VisualScript::to_json)
            .unwrap_or_default();
        let debug = debug::Debug::open(draft.as_ref().ok());
        Self {
            id,
            source,
            file,
            draft,
            saved,
            opened_digest,
            saving: false,
            checked: None,
            history: Default::default(),
            confirm: false,
            opened: false,
            body_focus: None,
            body_clip_size: egui::Vec2::ZERO,
            close_after_edit: false,
            save_error: None,
            inputs: InputNames::default(),
            games: Vec::new(),
            owners: Vec::new(),
            offers: call::Offers::default(),
            debug,
        }
    }

    pub(super) fn saving(&self) -> bool {
        self.saving
    }

    /// Whether a stop in another file may take the dialog's place.
    pub(super) fn can_switch(&self) -> bool {
        !self.saving && !self.confirm && !self.dirty()
    }

    pub(super) fn opened_by_stop(&mut self) {
        self.debug.from_stop = true;
    }

    fn dirty(&self) -> bool {
        self.draft
            .as_ref()
            .is_ok_and(|draft| draft.to_json() != self.saved)
    }

    /// A window-close request can arrive before the active field has drawn.
    pub(super) fn request_close(&mut self, ctx: &egui::Context) -> Option<Outcome> {
        if !self.saving
            && !self.confirm
            && self.body_focus.is_some_and(|id| {
                ctx.memory(|memory| memory.has_focus(id) || memory.had_focus_last_frame(id))
            })
            && component_field::owns_input(ctx)
        {
            self.close_after_edit = true;
            return None;
        }
        self.finish_close()
    }

    /// Close at once, or ask first when there are unsaved changes.
    fn finish_close(&mut self) -> Option<Outcome> {
        if self.saving {
            return None;
        }
        if self.dirty() {
            self.confirm = true;
            None
        } else {
            Some(Outcome::Close)
        }
    }

    pub(super) fn save_failed(&mut self, error: String) {
        self.save_error = Some(error);
    }

    pub(super) fn apply_history_shortcut(&mut self, workspace: &Workspace, ctx: &egui::Context) {
        if self.confirm || component_field::owns_input(ctx) || self.draft.is_err() {
            return;
        }
        let Some(action) = workspace.history_shortcut(ctx) else {
            return;
        };
        // The previous frame may have made an edit immediately before the shortcut.
        self.check();
        if let Some(draft) = self.history.step(action == Action::Redo) {
            self.draft = Ok(draft);
            ctx.request_repaint();
        }
    }

    /// The text to save and the compiler's message when it does not compile.
    fn check(&mut self) -> Option<(String, Option<String>)> {
        let draft = self.draft.as_ref().ok()?;
        let json = draft.to_json();
        if self
            .checked
            .as_ref()
            .is_none_or(|(checked, _)| *checked != json)
        {
            self.history.observe(draft, json.len());
            let error = draft
                .compile()
                .err()
                .map(|error| describe(draft, &error.to_string()));
            self.checked = Some((json, error));
        }
        self.checked.clone()
    }
}

// ---------------------------------------------------------------------------
// The workspace: open, show, save
// ---------------------------------------------------------------------------

impl ComponentWorkspace {
    pub(super) fn begin_visual_script(&mut self, id: String, source: String) {
        if self.visual_script.is_some() {
            return;
        }
        let text = self
            .assets
            .as_ref()
            .ok_or_else(|| Text::AssetProjectUnavailable.plain().to_owned())
            .and_then(|store| {
                rot_assets::visual_script::read_project_visual_script(store.root(), &source)
                    .map_err(|error| error.to_string())
            });
        self.visual_script = Some(Editor::open(id, source, text));
    }

    /// Closing the window with unsaved changes asks first.
    pub(super) fn defer_visual_script_close(&mut self, ctx: &egui::Context) -> bool {
        let Some(editor) = &mut self.visual_script else {
            return false;
        };
        if editor.request_close(ctx).is_some() {
            self.visual_script = None;
            return false;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        true
    }

    pub(super) fn show_visual_script(&mut self, ctx: &egui::Context) {
        let Some(mut editor) = self.visual_script.take() else {
            return;
        };
        if !editor.saving {
            editor.apply_history_shortcut(&self.workspace, ctx);
        }
        editor.inputs = InputNames::of(&self.input_action_map);
        editor.games.clone_from(&self.game_variables.list);
        editor.owners = Owner::of(self.session.scene(), &editor.id);
        let assets = self.assets.as_ref();
        editor.offers.refresh(
            (
                self.session.revision(),
                assets.map(rot_assets::AssetStore::revision),
            ),
            self.session.scene(),
            &editor.id,
            |id| {
                let (info, text) = assets?.ready_script(id)?;
                (!rot_assets::visual_script::is_visual_script(&info.source))
                    .then_some(text.as_ref())
            },
        );
        if let Some(hash) = editor.debug.hash.clone() {
            let marks = self.action_marks(&editor.id, &hash);
            editor.debug.set_marks(&marks);
        }
        if let Ok(draft) = &editor.draft {
            editor.debug.find_early(draft);
        }
        editor.debug.set_stop(self.visual_script_stop(&editor));
        editor.debug.shortcuts =
            debug::STEPS.map(|(action, ..)| self.workspace.shortcut_hint(action));
        let running = self.runtime.is_playing() || self.runtime.play_transition_pending();
        if editor.debug.runs_on(ctx, running) && editor.debug.from_stop && editor.can_switch() {
            // The creator goes back to the game the stop interrupted.
            ctx.request_repaint();
            return;
        }
        let window_close = editor.close_after_edit;
        let step = editor
            .debug
            .stop
            .as_ref()
            .and_then(|_| self.workspace.debug_shortcut(ctx))
            .map(Outcome::Debug);
        let outcome = editor.show(ctx).or(step);
        self.click_action_mark(&mut editor, ctx);
        match outcome {
            Some(Outcome::Debug(action)) => {
                self.command(action);
                editor.debug.resumed(action != Action::DebugContinue);
                self.visual_script = Some(editor);
            }
            None => self.visual_script = Some(editor),
            Some(Outcome::Close) => {
                if window_close {
                    // The field didn't change. Let the normal window-close path run again.
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Some(Outcome::Reload) => {
                let latest = self
                    .assets
                    .as_ref()
                    .ok_or_else(|| Text::AssetProjectUnavailable.plain().to_owned())
                    .and_then(|store| {
                        rot_assets::visual_script::read_project_visual_script(
                            store.root(),
                            &editor.source,
                        )
                        .map_err(|error| error.to_string())
                    });
                match latest {
                    Ok(text) => {
                        self.visual_script = Some(Editor::open(editor.id, editor.source, Ok(text)))
                    }
                    Err(error) => {
                        editor.save_failed(error);
                        self.visual_script = Some(editor);
                    }
                }
            }
            Some(Outcome::Save(text)) => {
                match self.save_visual_script(&editor.source, &editor.opened_digest, text) {
                    Err(error) => {
                        editor.save_failed(error);
                        self.visual_script = Some(editor);
                    }
                    Ok(()) => {
                        #[cfg(target_os = "linux")]
                        {
                            editor.saving = true;
                            self.visual_script = Some(editor);
                        }
                        #[cfg(not(target_os = "linux"))]
                        self.save_dialog_marks(&editor);
                    }
                }
            }
            Some(Outcome::OpenInCodeEditor) => {
                #[cfg(target_os = "linux")]
                if let Some(catalog) = self.asset_browser.catalog.clone() {
                    self.submit_asset_action(
                        catalog,
                        super::super::project_assets::FileAction::OpenScript {
                            id: editor.id.clone(),
                            source: editor.source.clone().into(),
                            launch: self.workspace.prefs.external_editor.clone(),
                            diagnostic: None,
                        },
                    );
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn finish_native_visual_script_save(&mut self, errors: &[String]) {
        if let Some(editor) = &mut self.visual_script {
            if editor.saving {
                if let Some(error) = errors.first() {
                    editor.saving = false;
                    editor.save_failed(error.clone());
                } else if let Some(editor) = self.visual_script.take() {
                    self.save_dialog_marks(&editor);
                }
            }
        }
    }

    /// The saved file's marks follow its actions to their new places.
    fn save_dialog_marks(&mut self, editor: &Editor) {
        if let Ok(draft) = &editor.draft {
            let marks = editor.debug.marks_of(draft);
            let opened = editor.debug.hash.clone();
            self.save_action_marks(&editor.id, opened, draft, marks);
        }
    }

    /// Write the file through the asset worker, which then reimports it, so
    /// a running Play session reloads the script.
    #[cfg(target_os = "linux")]
    fn save_visual_script(
        &mut self,
        source: &str,
        expected_digest: &str,
        text: String,
    ) -> Result<(), String> {
        if self.asset_worker_busy() || self.ai_asset_write.is_some() {
            return Err(Text::AssetOperationBusy.plain().into());
        }
        let catalog = self
            .asset_browser
            .catalog
            .clone()
            .ok_or_else(|| Text::AssetProjectUnavailable.plain().to_owned())?;
        self.submit_asset_action(
            catalog,
            super::super::project_assets::FileAction::WriteVisualScript {
                source: source.into(),
                expected_digest: expected_digest.to_owned(),
                text,
            },
        );
        match self.asset_import {
            Some(_) => Ok(()),
            None => Err(Text::VisualScriptSaveFailed.plain().replace(
                "{error}",
                &self.asset_import_error.take().unwrap_or_default(),
            )),
        }
    }

    /// Elsewhere the asset watcher reimports the written file.
    #[cfg(not(target_os = "linux"))]
    fn save_visual_script(
        &mut self,
        source: &str,
        expected_digest: &str,
        text: String,
    ) -> Result<(), String> {
        let store = self
            .assets
            .as_ref()
            .ok_or_else(|| Text::AssetProjectUnavailable.plain().to_owned())?;
        rot_assets::visual_script::replace_catalog_visual_script(
            store,
            source,
            expected_digest,
            &text,
            || true,
        )
        .map_err(|error| {
            Text::VisualScriptSaveFailed
                .plain()
                .replace("{error}", &error.to_string())
        })
    }
}

// ---------------------------------------------------------------------------
// The lists
// ---------------------------------------------------------------------------

/// Move Up, Move Down or Remove for one row.
#[derive(Clone, Copy, Debug, PartialEq)]
enum RowAction {
    MoveUp,
    MoveDown,
    Remove,
}

fn apply<T>(list: &mut Vec<T>, change: Option<(usize, RowAction)>) {
    match change {
        Some((index, RowAction::MoveUp)) if index > 0 => list.swap(index, index - 1),
        Some((index, RowAction::MoveDown)) if index + 1 < list.len() => list.swap(index, index + 1),
        Some((index, RowAction::Remove)) => {
            list.remove(index);
        }
        _ => {}
    }
}

/// The `⋮` options button of an event or action, like a component's.
fn row_menu(ui: &mut egui::Ui, path: &str, name: Text, up: bool, down: bool) -> Option<RowAction> {
    let button = ui_kit::icon_button(ui, "", name.plain(), None, false);
    #[cfg(test)]
    remember(ui, &format!("{path}:"), button.id);
    let _ = path;
    let color = ui.style().interact(&button).fg_stroke.color;
    for offset in [-4.0, 0.0, 4.0] {
        ui.painter()
            .circle_filled(button.rect.center() + egui::vec2(0.0, offset), 1.25, color);
    }
    egui::Popup::menu(&button)
        .show(|ui| {
            let mut chosen = None;
            for (action, label, enabled) in [
                (RowAction::MoveUp, Text::ComponentMoveUp, up),
                (RowAction::MoveDown, Text::ComponentMoveDown, down),
                (RowAction::Remove, Text::Remove, true),
            ] {
                if ui
                    .add_enabled(enabled, egui::Button::new(label.plain()))
                    .clicked()
                {
                    chosen = Some(action);
                    ui.close();
                }
            }
            chosen
        })
        .and_then(|response| response.inner)
}

/// A tooltip without the reference's Markdown.
fn about(spec_about: &str) -> String {
    spec_about.replace('`', "")
}

fn event_title(event: &Node) -> String {
    let name = match event
        .arg("name")
        .or_else(|| event.arg("action"))
        .or_else(|| event.arg("game"))
    {
        Some(Arg::Name(name)) if !name.is_empty() => Some(name.as_str()),
        _ => None,
    };
    match name {
        Some(name) => Text::VisualScriptOnNamedEvent
            .plain()
            .replace("{event}", event.spec.title)
            .replace("{name}", name),
        None => Text::VisualScriptOnEvent
            .plain()
            .replace("{event}", event.spec.title),
    }
}

fn type_text(ty: VariableType) -> Text {
    match ty {
        VariableType::Number => Text::VisualScriptNumberType,
        VariableType::Boolean => Text::VisualScriptBooleanType,
        VariableType::Text => Text::VisualScriptTextType,
        VariableType::Vector => Text::VisualScriptVectorType,
        VariableType::Object => Text::VisualScriptObjectType,
        VariableType::Sound => Text::VisualScriptSoundType,
        VariableType::Prefab => Text::VisualScriptPrefabType,
    }
}

fn op_text(op: Option<Op>) -> Text {
    match op {
        None => Text::VisualScriptIsTrue,
        Some(Op::Eq) => Text::VisualScriptOpEqual,
        Some(Op::Ne) => Text::VisualScriptOpNotEqual,
        Some(Op::Lt) => Text::VisualScriptOpLess,
        Some(Op::Le) => Text::VisualScriptOpLessOrEqual,
        Some(Op::Gt) => Text::VisualScriptOpGreater,
        Some(Op::Ge) => Text::VisualScriptOpGreaterOrEqual,
    }
}

/// The open scene's Input action names, offered by the Input Action menus.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct InputNames {
    pub(super) buttons: Vec<String>,
    pub(super) axes: Vec<String>,
}

impl InputNames {
    pub(super) fn of(actions: &rot_scene::input::ActionMap) -> Self {
        use rot_scene::input::ActionKind;
        let mut names = Self::default();
        for (id, definition) in actions {
            match definition.kind {
                ActionKind::Button { .. } => names.buttons.push(id.clone()),
                ActionKind::Axis1d { .. } => names.axes.push(id.clone()),
                ActionKind::Axis2d { .. } => {}
            }
        }
        names
    }
}

/// What the lists offer in their menus besides the field itself.
#[derive(Clone, Copy)]
struct Cx<'a> {
    variables: &'a [Variable],
    inputs: &'a InputNames,
    /// The project's Game Variables.
    games: &'a [GameVariable],
    /// Inside a Repeat's actions, where Index is a value.
    repeat: bool,
    /// The objects the script is on.
    owners: &'a [Owner],
    /// The functions the known targets' Lua scripts offer.
    offers: &'a call::Offers,
    /// The breakpoints and where the game is stopped.
    debug: &'a debug::Debug,
    /// Whether Other and Current Object exist for the node being drawn.
    scope: ActionScope,
    /// The node's `component`, for its Property menu.
    component: Option<&'a str>,
    /// The file's functions, for Run Function.
    functions: &'a [Signature],
    /// The inputs of the function being drawn; `None` in an event.
    function_inputs: Option<&'a [FunctionInput]>,
    form_right: f32,
}

/// A function's name and inputs, as Run Function sees them this frame.
#[derive(Clone, Debug, PartialEq)]
struct Signature {
    name: String,
    inputs: Vec<FunctionInput>,
}

/// A change to a function's name or inputs, applied after the lists are
/// drawn to every Run Function and Function Input that uses it, so the
/// change and its uses are one Undo step.
#[derive(Clone, Debug, PartialEq)]
enum SignatureEdit {
    Renamed {
        from: String,
        to: String,
    },
    InputRenamed {
        function: String,
        from: String,
        to: String,
    },
    InputAdded {
        function: String,
        input: FunctionInput,
    },
    InputRemoved {
        function: String,
        name: String,
    },
    InputRetyped {
        function: String,
        input: FunctionInput,
    },
}

/// The Visual Script type a Game Variable's values have.
fn game_value_type(ty: GameVariableType) -> VariableType {
    match ty {
        GameVariableType::Number => VariableType::Number,
        GameVariableType::Boolean => VariableType::Boolean,
        GameVariableType::Text => VariableType::Text,
    }
}

/// Why a script's use of the Game Variable `name` as `used` (any type when
/// `None`) will stop when it runs, if it will.
fn game_warning(name: &str, used: Option<VariableType>, games: &[GameVariable]) -> Option<String> {
    let Some(game) = games.iter().find(|game| game.name == name) else {
        return Some(
            Text::VisualScriptGameMissing
                .plain()
                .replace("{name}", name),
        );
    };
    let ty = game_value_type(game.ty);
    let used = used.filter(|used| *used != ty)?;
    let described = |ty: VariableType| match ty {
        VariableType::Number => "a number",
        VariableType::Boolean => "a Boolean",
        _ => "text",
    };
    Some(
        Text::VisualScriptGameType
            .plain()
            .replace("{name}", name)
            .replace("{type}", described(ty))
            .replace("{used}", described(used)),
    )
}

const GAME_TYPES: &[VariableType] = &[
    VariableType::Number,
    VariableType::Boolean,
    VariableType::Text,
];

fn expression_combo_width(ui: &egui::Ui) -> f32 {
    (ui.available_width() - ui_kit::tokens::MIN_HIT - SPACE_XS)
        .max(80.0)
        .min(ui.spacing().combo_width)
}

/// The project's Game Variables of the given types, by name.
fn game_combo(
    ui: &mut egui::Ui,
    path: &str,
    name: &mut String,
    types: &[VariableType],
    games: &[GameVariable],
    label: egui::Id,
) {
    let selected = if name.is_empty() {
        Text::VisualScriptNone.plain()
    } else {
        name.as_str()
    };
    let mut chosen = name.clone();
    let response = egui::ComboBox::from_id_salt("game")
        .width(expression_combo_width(ui))
        .selected_text(selected)
        .show_ui(ui, |ui| {
            if games.is_empty() {
                ui.weak(Text::VisualScriptNoGameVariables.plain());
            }
            for game in games
                .iter()
                .filter(|game| types.contains(&game_value_type(game.ty)))
            {
                let item = ui.selectable_value(&mut chosen, game.name.clone(), &game.name);
                #[cfg(test)]
                remember(ui, &format!("{path}={}", game.name), item.id);
                let _ = item;
            }
        })
        .response
        .labelled_by(label);
    #[cfg(test)]
    remember(ui, path, response.id);
    let _ = (response, path);
    if chosen != *name {
        *name = chosen;
    }
}

// A wide expression can extend the scrollable content. Give each following
// row its usual width so that expression doesn't also stretch unrelated fields.
fn form_column<R>(ui: &mut egui::Ui, right: f32, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let mut column = ui.available_rect_before_wrap();
    column.max.x = right.max(column.min.x);
    ui.scope_builder(egui::UiBuilder::new().max_rect(column), contents)
        .inner
}

#[allow(clippy::too_many_arguments)]
fn script_ui(
    ui: &mut egui::Ui,
    draft: &mut VisualScript,
    first_frame: bool,
    inputs: &InputNames,
    games: &[GameVariable],
    owners: &[Owner],
    offers: &call::Offers,
    debug: &debug::Debug,
) {
    let form_right = ui.max_rect().right();
    let VisualScript {
        variables,
        functions,
        events,
    } = draft;
    ui_kit::section(ui, Text::VisualScriptVariables.plain(), true, |ui| {
        variables_ui(ui, variables, first_frame)
    });
    let signatures: Vec<Signature> = functions
        .iter()
        .map(|function| Signature {
            name: function.name.clone(),
            inputs: function.inputs.clone(),
        })
        .collect();
    let cx = Cx {
        variables,
        inputs,
        games,
        repeat: false,
        owners,
        offers,
        debug,
        scope: ActionScope::default(),
        component: None,
        functions: &signatures,
        function_inputs: None,
        form_right,
    };
    let mut edits = Vec::new();
    form_column(ui, form_right, |ui| {
        ui_kit::section(ui, Text::VisualScriptFunctions.plain(), true, |ui| {
            functions_ui(ui, functions, &cx, &mut edits)
        });
    });
    form_column(ui, form_right, |ui| {
        ui_kit::section(ui, Text::VisualScriptEvents.plain(), true, |ui| {
            events_ui(ui, events, &cx)
        });
    });
    for edit in edits {
        apply_signature_edit(draft, &edit);
    }
}

fn function_title(function: &Function, index: usize) -> String {
    if function.name.is_empty() {
        Text::VisualScriptFunctionRow
            .plain()
            .replace("{number}", &(index + 1).to_string())
    } else {
        function.name.clone()
    }
}

/// Each function: its name, its inputs and its actions.
fn functions_ui(
    ui: &mut egui::Ui,
    functions: &mut Vec<Function>,
    cx: &Cx,
    edits: &mut Vec<SignatureEdit>,
) {
    let count = functions.len();
    let mut change = None;
    for (index, function) in functions.iter_mut().enumerate() {
        let path = format!("functions[{index}]");
        let id = ui.make_persistent_id(&path);
        let title = function_title(function, index);
        form_column(ui, cx.form_right, |ui| {
            let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
                ui.ctx(),
                id,
                true,
            );
            if cx.debug.opens(&function.actions) {
                state.set_open(true);
            }
            let header = state.show_header(ui, |ui| {
                ui.label(egui::RichText::new(&title).font(ui_kit::semibold(TEXT_TITLE)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(action) = row_menu(
                        ui,
                        &format!("functions[{index}]"),
                        Text::VisualScriptFunctionOptions,
                        index > 0,
                        index + 1 < count,
                    ) {
                        change = Some((index, action));
                    }
                });
            });
            let (toggle, _, _) = header.body(|ui| {
                let Function {
                    name,
                    inputs,
                    actions,
                } = function;
                ui_kit::property_row_with_label(ui, Text::VisualScriptName.plain(), |ui, label| {
                    let before = name.clone();
                    let width = ui.available_width();
                    let field = component_field::text_with_id(ui, id.with("name"), name, |edit| {
                        edit.desired_width(width).char_limit(64)
                    })
                    .labelled_by(label);
                    #[cfg(test)]
                    remember(ui, &format!("{path}.name"), field.id);
                    let _ = field;
                    if *name != before {
                        edits.push(SignatureEdit::Renamed {
                            from: before,
                            to: name.clone(),
                        });
                    }
                });
                inputs_ui(ui, &path, name, inputs, edits);
                ui.label(
                    egui::RichText::new(Text::VisualScriptActions.plain())
                        .color(ui_kit::colors(ui).secondary),
                );
                let here = Cx {
                    function_inputs: Some(inputs),
                    ..*cx
                };
                actions_ui(
                    ui,
                    &format!("{path}.actions"),
                    actions,
                    &here,
                    ActionScope::default(),
                );
            });
            toggle.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::DisclosureTriangle, toggle.enabled(), &title)
            });
        });
    }
    apply(functions, change);
    ui.add_space(SPACE_XS);
    let add = ui
        .add_enabled_ui(functions.len() < MAX_FUNCTIONS, |ui| {
            ui_kit::button(ui, Text::VisualScriptAddFunction.plain())
        })
        .inner;
    #[cfg(test)]
    remember(ui, "add-function", add.id);
    if add.clicked() {
        let taken = |name: &str| functions.iter().any(|function| function.name == name);
        let name = (1..)
            .map(|number| format!("function{number}"))
            .find(|name| !taken(name))
            .unwrap_or_default();
        functions.push(Function {
            name,
            inputs: Vec::new(),
            actions: Vec::new(),
        });
    }
}

/// A function's inputs: a name and a type each.
fn inputs_ui(
    ui: &mut egui::Ui,
    path: &str,
    function: &str,
    inputs: &mut Vec<FunctionInput>,
    edits: &mut Vec<SignatureEdit>,
) {
    let mut remove = None;
    let width = ui.available_width();
    let (name_width, type_width) = (width * 0.4, width * 0.25);
    let header = ui
        .horizontal(|ui| {
            let label = |ui: &mut egui::Ui, text: Text, width: f32| {
                ui.allocate_ui_with_layout(
                    egui::vec2(width, ui_kit::tokens::ROW_HEIGHT),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(width);
                        ui.label(
                            egui::RichText::new(text.plain()).color(ui_kit::colors(ui).secondary),
                        )
                        .id
                    },
                )
                .inner
            };
            if inputs.is_empty() {
                [label(ui, Text::VisualScriptInputs, width), egui::Id::NULL]
            } else {
                [
                    label(ui, Text::VisualScriptInputs, name_width - SPACE_S),
                    label(ui, Text::VisualScriptType, type_width - SPACE_S),
                ]
            }
        })
        .inner;
    for (index, input) in inputs.iter_mut().enumerate() {
        let id = ui.make_persistent_id((path, "input", index));
        ui.horizontal(|ui| {
            ui.set_min_height(ui_kit::tokens::ROW_HEIGHT);
            let before = input.name.clone();
            let name =
                component_field::text_with_id(ui, id.with("name"), &mut input.name, |edit| {
                    edit.desired_width(name_width - SPACE_S).char_limit(64)
                })
                .labelled_by(header[0]);
            #[cfg(test)]
            remember(ui, &format!("{path}.inputs[{index}].name"), name.id);
            let _ = name;
            if input.name != before {
                edits.push(SignatureEdit::InputRenamed {
                    function: function.to_owned(),
                    from: before,
                    to: input.name.clone(),
                });
            }
            let mut chosen = input.ty;
            let combo = egui::ComboBox::from_id_salt(id.with("type"))
                .width(type_width - SPACE_S)
                .selected_text(type_text(input.ty).plain())
                .show_ui(ui, |ui| {
                    for option in VariableType::INPUTS {
                        let item =
                            ui.selectable_value(&mut chosen, *option, type_text(*option).plain());
                        #[cfg(test)]
                        remember(
                            ui,
                            &format!("{path}.inputs[{index}].type={}", option.file_name()),
                            item.id,
                        );
                        let _ = item;
                    }
                })
                .response
                .labelled_by(header[1]);
            #[cfg(test)]
            remember(ui, &format!("{path}.inputs[{index}].type"), combo.id);
            let _ = combo;
            if chosen != input.ty {
                input.ty = chosen;
                edits.push(SignatureEdit::InputRetyped {
                    function: function.to_owned(),
                    input: input.clone(),
                });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui_kit::icon_button(ui, "×", Text::VisualScriptRemoveInput.plain(), None, false)
                    .clicked()
                {
                    remove = Some(index);
                }
            });
        });
    }
    if let Some(index) = remove {
        let input = inputs.remove(index);
        edits.push(SignatureEdit::InputRemoved {
            function: function.to_owned(),
            name: input.name,
        });
    }
    let add = ui
        .add_enabled_ui(inputs.len() < MAX_INPUTS, |ui| {
            ui_kit::button(ui, Text::VisualScriptAddInput.plain())
        })
        .inner;
    #[cfg(test)]
    remember(ui, &format!("{path}.inputs+"), add.id);
    if add.clicked() {
        let taken = |name: &str| inputs.iter().any(|input| input.name == name);
        let name = (1..)
            .map(|number| format!("input{number}"))
            .find(|name| !taken(name))
            .unwrap_or_default();
        let input = FunctionInput {
            name,
            ty: VariableType::Number,
        };
        inputs.push(input.clone());
        edits.push(SignatureEdit::InputAdded {
            function: function.to_owned(),
            input,
        });
    }
}

/// Every action in the lists and inside them.
fn each_node(nodes: &mut [Node], visit: &mut dyn FnMut(&mut Node)) {
    for node in nodes {
        visit(node);
        for arg in node.args.iter_mut().flatten() {
            if let Arg::Actions(children) = arg {
                each_node(children, visit);
            }
        }
    }
}

/// Every value a node holds, and the values inside them.
fn each_expr(node: &mut Node, visit: &mut dyn FnMut(&mut Expr)) {
    fn walk(expr: &mut Expr, visit: &mut dyn FnMut(&mut Expr)) {
        visit(expr);
        match expr {
            Expr::Vector(items) => items.iter_mut().for_each(|item| walk(item, visit)),
            Expr::Calc(calc) => calc.args.iter_mut().for_each(|arg| walk(arg, visit)),
            _ => {}
        }
    }
    for arg in node.args.iter_mut().flatten() {
        match arg {
            Arg::Value(expr) | Arg::Condition(Condition::Value(expr)) => walk(expr, visit),
            Arg::Condition(Condition::Compare { left, right, .. }) => {
                walk(left, visit);
                walk(right, visit);
            }
            Arg::Inputs(list) => list
                .iter_mut()
                .for_each(|given| walk(&mut given.value, visit)),
            Arg::Values(list) => list.iter_mut().for_each(|value| walk(value, visit)),
            Arg::Name(_) | Arg::Actions(_) => {}
        }
    }
}

/// The `inputs` of a Run Function action of `function`, if it is one.
fn call_inputs<'a>(node: &'a mut Node, function: &str) -> Option<&'a mut Option<Arg>> {
    if node.spec.name != "run_function"
        || !matches!(node.arg("function"), Some(Arg::Name(name)) if name == function)
    {
        return None;
    }
    let index = node
        .spec
        .fields
        .iter()
        .position(|field| field.key == "inputs")?;
    node.args.get_mut(index)
}

/// Make every use of a function or input follow a change to it.
fn apply_signature_edit(script: &mut VisualScript, edit: &SignatureEdit) {
    let mut every_node = |visit: &mut dyn FnMut(&mut Node)| {
        each_node(&mut script.events, visit);
        for function in &mut script.functions {
            each_node(&mut function.actions, visit);
        }
    };
    match edit {
        SignatureEdit::Renamed { from, to } => every_node(&mut |node| {
            if node.spec.name != "run_function" {
                return;
            }
            let index = node
                .spec
                .fields
                .iter()
                .position(|field| field.key == "function");
            if let Some(Some(Arg::Name(name))) = index.and_then(|index| node.args.get_mut(index)) {
                if name == from {
                    name.clone_from(to);
                }
            }
        }),
        SignatureEdit::InputRenamed { function, from, to } => {
            every_node(&mut |node| {
                if let Some(Some(Arg::Inputs(list))) = call_inputs(node, function) {
                    for given in list.iter_mut().filter(|given| given.name == *from) {
                        given.name.clone_from(to);
                    }
                }
            });
            if let Some(owner) = script
                .functions
                .iter_mut()
                .find(|known| known.name == *function)
            {
                each_node(&mut owner.actions, &mut |node| {
                    each_expr(node, &mut |expr| {
                        if matches!(expr, Expr::Input(name) if name == from) {
                            *expr = Expr::Input(to.clone());
                        }
                    })
                });
            }
        }
        SignatureEdit::InputAdded { function, input } => every_node(&mut |node| {
            if let Some(arg) = call_inputs(node, function) {
                if !matches!(arg, Some(Arg::Inputs(_))) {
                    *arg = Some(Arg::Inputs(Vec::new()));
                }
                let Some(Arg::Inputs(list)) = arg else {
                    return;
                };
                if !list.iter().any(|given| given.name == input.name) {
                    list.push(InputValue {
                        name: input.name.clone(),
                        value: input_default(input.ty),
                    });
                }
            }
        }),
        SignatureEdit::InputRemoved { function, name } => every_node(&mut |node| {
            if let Some(Some(Arg::Inputs(list))) = call_inputs(node, function) {
                list.retain(|given| given.name != *name);
            }
        }),
        SignatureEdit::InputRetyped { function, input } => every_node(&mut |node| {
            if let Some(Some(Arg::Inputs(list))) = call_inputs(node, function) {
                for given in list.iter_mut().filter(|given| given.name == input.name) {
                    given.value = input_default(input.ty);
                }
            }
        }),
    }
}

/// A new value for an input of this type.
fn input_default(ty: VariableType) -> Expr {
    ty.default_expr().unwrap_or(Expr::Number(0.0))
}

/// The control kind for a value of this type.
fn type_kind(ty: VariableType) -> FieldKind {
    match ty {
        VariableType::Number => FieldKind::Number,
        VariableType::Boolean => FieldKind::Bool,
        VariableType::Text => FieldKind::Text,
        VariableType::Vector => FieldKind::Vector,
        _ => FieldKind::Value,
    }
}

fn variables_ui(ui: &mut egui::Ui, variables: &mut Vec<Variable>, first_frame: bool) {
    let mut remove = None;
    if !variables.is_empty() {
        let width = ui.available_width();
        let (name_width, type_width) = (width * 0.3, width * 0.2);
        let header = ui
            .horizontal(|ui| {
                // Column headings, left-aligned over their controls.
                let label = |ui: &mut egui::Ui, text: Text, width: f32| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, ui_kit::tokens::ROW_HEIGHT),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(width);
                            ui.label(
                                egui::RichText::new(text.plain())
                                    .color(ui_kit::colors(ui).secondary),
                            )
                            .id
                        },
                    )
                    .inner
                };
                [
                    label(ui, Text::VisualScriptName, name_width - SPACE_S),
                    label(ui, Text::VisualScriptType, type_width - SPACE_S),
                    ui.label(
                        egui::RichText::new(Text::VisualScriptDefault.plain())
                            .color(ui_kit::colors(ui).secondary),
                    )
                    .id,
                ]
            })
            .inner;
        for (index, variable) in variables.iter_mut().enumerate() {
            let id = ui.make_persistent_id(("variable", index));
            ui.horizontal(|ui| {
                ui.set_min_height(ui_kit::tokens::ROW_HEIGHT);
                let name = component_field::text_with_id(
                    ui,
                    id.with("name"),
                    &mut variable.name,
                    |edit| edit.desired_width(name_width - SPACE_S).char_limit(64),
                )
                .labelled_by(header[0]);
                #[cfg(test)]
                remember(ui, &format!("variables[{index}].name"), name.id);
                if first_frame && index == 0 {
                    name.request_focus();
                }
                let ty = variable.value.ty();
                let mut chosen = ty;
                egui::ComboBox::from_id_salt(id.with("type"))
                    .width(type_width - SPACE_S)
                    .selected_text(type_text(ty).plain())
                    .show_ui(ui, |ui| {
                        for option in VariableType::ALL {
                            ui.selectable_value(&mut chosen, *option, type_text(*option).plain());
                        }
                    })
                    .response
                    .labelled_by(header[1]);
                if chosen != ty {
                    variable.value = chosen.default_value();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui_kit::icon_button(
                        ui,
                        "×",
                        Text::VisualScriptRemoveVariable.plain(),
                        None,
                        false,
                    )
                    .clicked()
                    {
                        remove = Some((index, RowAction::Remove));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        default_ui(ui, id, &mut variable.value, header[2]);
                    });
                });
            });
        }
    }
    apply(variables, remove);
    if ui_kit::button(ui, Text::VisualScriptAddVariable.plain()).clicked() {
        let taken = |name: &str| variables.iter().any(|variable| variable.name == name);
        let name = (1..)
            .map(|number| format!("variable{number}"))
            .find(|name| !taken(name))
            .unwrap_or_default();
        variables.push(Variable {
            name,
            value: VariableValue::Number(0.0),
        });
    }
}

fn default_ui(ui: &mut egui::Ui, id: egui::Id, value: &mut VariableValue, label: egui::Id) {
    match value {
        VariableValue::Number(number) => {
            number_field(ui, number, label);
        }
        VariableValue::Bool(flag) => {
            ui.checkbox(flag, "").labelled_by(label);
        }
        VariableValue::Text(text) => {
            let width = ui.available_width();
            component_field::text_with_id(ui, id.with("default"), text, |edit| {
                edit.desired_width(width)
            })
            .labelled_by(label);
        }
        VariableValue::Vector(values) => {
            for (axis, value) in values.iter_mut().enumerate() {
                let letter = axis_letter(ui, axis);
                number_field(ui, value, letter);
            }
        }
        VariableValue::Object | VariableValue::Sound | VariableValue::Prefab => {
            ui.label(
                egui::RichText::new(Text::VisualScriptReferenceDefault.plain())
                    .color(ui_kit::colors(ui).secondary),
            );
        }
    }
}

fn axis_letter(ui: &mut egui::Ui, axis: usize) -> egui::Id {
    let title = [
        Text::ComponentAxisX,
        Text::ComponentAxisY,
        Text::ComponentAxisZ,
    ][axis];
    ui.label(egui::RichText::new(title.plain()).color(ui_kit::colors(ui).axis[axis]))
        .id
}

fn number_field(ui: &mut egui::Ui, value: &mut f64, label: egui::Id) -> egui::Response {
    component_field::number(ui, value, Text::Value, 0.1, -f64::MAX..=f64::MAX).labelled_by(label)
}

#[derive(Clone, Copy, Default)]
struct ActionScope {
    other: bool,
    current: bool,
}

fn events_ui(ui: &mut egui::Ui, events: &mut Vec<Node>, cx: &Cx) {
    let count = events.len();
    let mut change = None;
    for (index, event) in events.iter_mut().enumerate() {
        let path = format!("events[{index}]");
        let id = ui.make_persistent_id(&path);
        let title = event_title(event);
        form_column(ui, cx.form_right, |ui| {
            let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
                ui.ctx(),
                id,
                true,
            );
            if cx.debug.opens(std::slice::from_ref(event)) {
                state.set_open(true);
            }
            let header = state.show_header(ui, |ui| {
                ui.label(egui::RichText::new(&title).font(ui_kit::semibold(TEXT_TITLE)))
                    .on_hover_text(about(event.spec.about));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(action) = row_menu(
                        ui,
                        &format!("events[{index}]"),
                        Text::VisualScriptEventOptions,
                        index > 0,
                        index + 1 < count,
                    ) {
                        change = Some((index, action));
                    }
                });
            });
            let (toggle, _, _) = header.body(|ui| {
                let other = matches!(
                    event.spec.name,
                    "trigger_enter" | "trigger_exit" | "collision_enter"
                );
                fields_ui(
                    ui,
                    &path,
                    event,
                    cx,
                    ActionScope {
                        other,
                        ..Default::default()
                    },
                );
            });
            // The open/close arrow is named by its event.
            toggle.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::DisclosureTriangle, toggle.enabled(), &title)
            });
        });
    }
    apply(events, change);
    ui.add_space(SPACE_XS);
    let add = ui.menu_button(Text::VisualScriptAddEvent.plain(), |ui| {
        for spec in EVENTS {
            let title = Text::VisualScriptOnEvent
                .plain()
                .replace("{event}", spec.title);
            let item = ui.button(title).on_hover_text(about(spec.about));
            #[cfg(test)]
            remember(ui, &format!("add-event:{}", spec.name), item.id);
            if item.clicked() {
                events.push(Node::new(spec));
                ui.close();
            }
        }
    });
    #[cfg(test)]
    remember(ui, "add-event", add.response.id);
    let _ = add;
}

/// One control per key, then the key's action lists.
fn fields_ui(ui: &mut egui::Ui, path: &str, node: &mut Node, cx: &Cx, scope: ActionScope) {
    let spec = node.spec;
    let before = variable_type(node, cx.variables, cx.games);
    let component = node_name(node, "component");
    let own_object = matches!(node_name(node, "target").as_deref(), None | Some("self"));
    let here = Cx {
        scope,
        component: component.as_deref(),
        ..*cx
    };
    let cx = &here;
    let called_before = node_name(node, "function");
    for (index, field) in spec.fields.iter().enumerate() {
        if field.kind == FieldKind::Actions {
            continue;
        }
        let path = format!("{path}.{}", field.key);
        if field.kind == FieldKind::Inputs {
            let called = node_name(node, "function");
            let signature = cx
                .functions
                .iter()
                .find(|signature| Some(&signature.name) == called.as_ref());
            let arg = &mut node.args[index];
            // Choosing another function gives its inputs, each at its type's default.
            if called != called_before {
                *arg = signature
                    .filter(|signature| !signature.inputs.is_empty())
                    .map(|signature| {
                        Arg::Inputs(
                            signature
                                .inputs
                                .iter()
                                .map(|input| InputValue {
                                    name: input.name.clone(),
                                    value: input_default(input.ty),
                                })
                                .collect(),
                        )
                    });
            }
            call_inputs_ui(ui, &path, arg, signature, cx);
            continue;
        }
        let target = node_name(node, "target");
        if call::field_ui(
            ui,
            &path,
            field,
            &mut node.args[index],
            target.as_deref(),
            cx,
        ) {
            continue;
        }
        let arg = &mut node.args[index];
        let value_type = match field.kind {
            // Text takes any value, as the Log action does.
            FieldKind::Value if before == Some(VariableType::Text) && component.is_some() => None,
            FieldKind::Value => before,
            FieldKind::GameVariable => {
                (spec.name == "add_game_variable").then_some(VariableType::Number)
            }
            _ => None,
        };
        form_column(ui, cx.form_right, |ui| {
            ui_kit::property_row_with_label(ui, field.label, |ui, label| {
                ui.push_id(&path, |ui| {
                    if field.kind == FieldKind::Component && own_object {
                        ui.vertical(|ui| {
                            arg_ui(
                                ui,
                                &path,
                                arg,
                                field.kind,
                                field.required,
                                value_type,
                                cx,
                                scope,
                                label,
                            );
                            if let Some(Arg::Name(name)) = arg {
                                if let Some(warning) = component_warning(name, cx.owners) {
                                    let shown = ui_kit::status_warning(ui, &warning);
                                    #[cfg(test)]
                                    remember(ui, &format!("{path}!"), shown.id);
                                    let _ = shown;
                                }
                            }
                        });
                    } else {
                        arg_ui(
                            ui,
                            &path,
                            arg,
                            field.kind,
                            field.required,
                            value_type,
                            cx,
                            scope,
                            label,
                        );
                    }
                });
            });
        });
    }
    // Choosing another component chooses its first property of the type
    // the value had, so the value stays, or else its first property.
    if let Some(component) = node_name(node, "component") {
        let field = node_name(node, "field").unwrap_or_default();
        if runtime_field(&component, &field).is_none() {
            let first = fields_of(&component)
                .find(|row| Some(row.ty()) == before)
                .or_else(|| fields_of(&component).next());
            if let Some(first) = first {
                for (field, arg) in spec.fields.iter().zip(&mut node.args) {
                    if field.kind == FieldKind::Property {
                        *arg = Some(Arg::Name(first.field.into()));
                    }
                }
            }
        }
    }
    // Choosing another variable gives the value its type.
    let after = variable_type(node, cx.variables, cx.games);
    if after != before {
        if let Some(expr) = after.and_then(VariableType::default_expr) {
            for (field, arg) in spec.fields.iter().zip(&mut node.args) {
                if field.kind == FieldKind::Value {
                    *arg = Some(Arg::Value(expr.clone()));
                }
            }
        }
    }
    let cx = &Cx {
        component: None,
        ..*cx
    };
    let event = rot_assets::visual_script::event_spec(spec.name) == Some(spec);
    let repeated = Cx {
        repeat: cx.repeat || spec.name == "repeat",
        ..*cx
    };
    let cx = &repeated;
    let inner = ActionScope {
        current: scope.current || spec.name == "for_each_tagged",
        ..scope
    };
    for (index, field) in spec.fields.iter().enumerate() {
        if field.kind != FieldKind::Actions {
            continue;
        }
        let path = format!("{path}.{}", field.key);
        let arg = &mut node.args[index];
        let present = arg.is_some();
        let mut list = match arg.take() {
            Some(Arg::Actions(list)) => list,
            _ => Vec::new(),
        };
        if event {
            actions_ui(ui, &path, &mut list, cx, inner);
        } else {
            ui.label(egui::RichText::new(field.label).color(ui_kit::colors(ui).secondary));
            ui.indent(&path, |ui| actions_ui(ui, &path, &mut list, cx, inner));
        }
        // An optional list stays absent until it has an action.
        if present || field.required || !list.is_empty() {
            *arg = Some(Arg::Actions(list));
        }
    }
}

/// The name a node's key holds, if it is a name.
fn node_name(node: &Node, key: &str) -> Option<String> {
    match node.arg(key) {
        Some(Arg::Name(name)) => Some(name.clone()),
        _ => None,
    }
}

/// The type of the variable a node's Variable key names, or of the
/// component property it sets, if any.
fn variable_type(
    node: &Node,
    variables: &[Variable],
    games: &[GameVariable],
) -> Option<VariableType> {
    if let (Some(component), Some(field)) = (node_name(node, "component"), node_name(node, "field"))
    {
        return runtime_field(&component, &field).map(|row| row.ty());
    }
    node.spec
        .fields
        .iter()
        .zip(&node.args)
        .find_map(|(field, arg)| match (field.kind, arg) {
            (FieldKind::Variable(_), Some(Arg::Name(name))) => variables
                .iter()
                .find(|variable| variable.name == *name)
                .map(|variable| variable.value.ty()),
            (FieldKind::GameVariable, Some(Arg::Name(name))) => games
                .iter()
                .find(|game| game.name == *name)
                .map(|game| game_value_type(game.ty)),
            _ => None,
        })
}

fn actions_ui(ui: &mut egui::Ui, path: &str, list: &mut Vec<Node>, cx: &Cx, scope: ActionScope) {
    let count = list.len();
    let mut change = None;
    let p = ui_kit::colors(ui);
    for (index, action) in list.iter_mut().enumerate() {
        let path = format!("{path}[{index}]");
        let current = cx.debug.is_current(action);
        let edge = if current {
            egui::Stroke::new(2.0, p.accent)
        } else {
            egui::Stroke::new(1.0, p.divider)
        };
        form_column(ui, cx.form_right, |ui| {
            let card = egui::Frame::new()
                .fill(p.raised)
                .stroke(edge)
                .corner_radius(ui_kit::tokens::RADIUS_CONTROL)
                .inner_margin(egui::Margin::same(SPACE_XS as i8))
                .show(ui, |ui| {
                    let cx = &Cx {
                        form_right: ui.max_rect().right(),
                        ..*cx
                    };
                    ui.set_width(ui.available_width());
                    ui.push_id(&path, |ui| {
                        let row = ui.horizontal(|ui| {
                            cx.debug.mark_ui(ui, &path, action);
                            ui.label(
                                egui::RichText::new(action.spec.title)
                                    .font(ui_kit::semibold(TEXT_TITLE)),
                            )
                            .on_hover_text(about(action.spec.about));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if let Some(chosen) = row_menu(
                                        ui,
                                        &path,
                                        Text::VisualScriptActionOptions,
                                        index > 0,
                                        index + 1 < count,
                                    ) {
                                        change = Some((index, chosen));
                                    }
                                },
                            );
                        });
                        // Its title stays in view when the action is tall.
                        if current {
                            cx.debug.revealed(ui, row.response.rect);
                        }
                        fields_ui(ui, &path, action, cx, scope);
                    });
                });
            #[cfg(test)]
            if current {
                remember(ui, "stopped", card.response.id);
            }
            let _ = card;
        });
        ui.add_space(SPACE_XS);
    }
    apply(list, change);
    let add = ui.menu_button(Text::VisualScriptAddAction.plain(), |ui| {
        for spec in ACTIONS {
            let item = ui.button(spec.title).on_hover_text(about(spec.about));
            #[cfg(test)]
            remember(ui, &format!("{path}+{}", spec.name), item.id);
            if item.clicked() {
                list.push(new_action(spec, cx.variables, cx.games, cx.functions));
                ui.close();
            }
        }
    });
    #[cfg(test)]
    remember(ui, &format!("{path}+"), add.response.id);
    let _ = add;
}

/// A new action naming the first variable, Game Variable or function it
/// can use; Run Function gives each input its type's default.
fn new_action(
    spec: &'static Spec,
    variables: &[Variable],
    games: &[GameVariable],
    functions: &[Signature],
) -> Node {
    let mut node = Node::new(spec);
    for (field, arg) in spec.fields.iter().zip(&mut node.args) {
        if let (FieldKind::Function, Some(Arg::Name(name)), Some(first)) =
            (field.kind, arg.as_mut(), functions.first())
        {
            name.clone_from(&first.name);
        }
        if let (FieldKind::Inputs, Some(first)) = (field.kind, functions.first()) {
            if !first.inputs.is_empty() {
                *arg = Some(Arg::Inputs(
                    first
                        .inputs
                        .iter()
                        .map(|input| InputValue {
                            name: input.name.clone(),
                            value: input_default(input.ty),
                        })
                        .collect(),
                ));
            }
        }
        if let (FieldKind::Variable(types), Some(Arg::Name(name))) = (field.kind, arg.as_mut()) {
            if let Some(variable) = variables
                .iter()
                .find(|variable| types.contains(&variable.value.ty()))
            {
                name.clone_from(&variable.name);
            }
        }
        if let (FieldKind::GameVariable, Some(Arg::Name(name))) = (field.kind, arg.as_mut()) {
            let number = spec.name == "add_game_variable";
            if let Some(game) = games
                .iter()
                .find(|game| !number || game.ty == GameVariableType::Number)
            {
                name.clone_from(&game.name);
            }
        }
    }
    if let Some(expr) = variable_type(&node, variables, games).and_then(VariableType::default_expr)
    {
        for (field, arg) in spec.fields.iter().zip(&mut node.args) {
            if field.kind == FieldKind::Value {
                *arg = Some(Arg::Value(expr.clone()));
            }
        }
    }
    node
}

/// Run Function's inputs: one row per input of the function, named by the
/// input. A value the function has no input for can be removed.
fn call_inputs_ui(
    ui: &mut egui::Ui,
    path: &str,
    arg: &mut Option<Arg>,
    signature: Option<&Signature>,
    cx: &Cx,
) {
    let Some(signature) = signature else {
        return;
    };
    let present = arg.is_some();
    let mut list = match arg.take() {
        Some(Arg::Inputs(list)) => list,
        _ => Vec::new(),
    };
    // An input the call lacks shows at its type's default.
    for input in &signature.inputs {
        if !list.iter().any(|given| given.name == input.name) {
            list.push(InputValue {
                name: input.name.clone(),
                value: input_default(input.ty),
            });
        }
    }
    let mut remove = None;
    for (index, given) in list.iter_mut().enumerate() {
        let value_path = format!("{path}[{index}].value");
        let input = signature
            .inputs
            .iter()
            .find(|input| input.name == given.name);
        form_column(ui, cx.form_right, |ui| {
            ui_kit::property_row_with_label(ui, &given.name, |ui, label| {
                ui.push_id(&value_path, |ui| match input {
                    Some(input) => {
                        value_ui(
                            ui,
                            &value_path,
                            &mut given.value,
                            type_kind(input.ty),
                            cx,
                            label,
                        );
                    }
                    None => {
                        ui.label(
                            egui::RichText::new(Text::VisualScriptNotAnInput.plain())
                                .color(ui_kit::colors(ui).secondary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui_kit::icon_button(
                                ui,
                                "×",
                                Text::VisualScriptRemoveValue.plain(),
                                None,
                                false,
                            )
                            .clicked()
                            {
                                remove = Some(index);
                            }
                        });
                    }
                });
            });
        });
    }
    if let Some(index) = remove {
        list.remove(index);
    }
    if present || !list.is_empty() {
        *arg = Some(Arg::Inputs(list));
    }
}

/// The file's functions, by name.
fn function_combo(ui: &mut egui::Ui, path: &str, name: &mut String, cx: &Cx, label: egui::Id) {
    let selected = if name.is_empty() {
        Text::VisualScriptNone.plain()
    } else {
        name.as_str()
    };
    let mut chosen = name.clone();
    let response = egui::ComboBox::from_id_salt("function")
        .width(ui.available_width())
        .selected_text(selected)
        .show_ui(ui, |ui| {
            if cx.functions.is_empty() {
                ui.weak(Text::VisualScriptNoFunctions.plain());
            }
            for function in cx.functions {
                let item = ui.selectable_value(&mut chosen, function.name.clone(), &function.name);
                #[cfg(test)]
                remember(ui, &format!("{path}={}", function.name), item.id);
                let _ = item;
            }
        })
        .response
        .labelled_by(label);
    #[cfg(test)]
    remember(ui, path, response.id);
    let _ = (response, path);
    if chosen != *name {
        *name = chosen;
    }
}

#[allow(clippy::too_many_arguments)]
fn arg_ui(
    ui: &mut egui::Ui,
    path: &str,
    arg: &mut Option<Arg>,
    kind: FieldKind,
    required: bool,
    value_type: Option<VariableType>,
    cx: &Cx,
    scope: ActionScope,
    label: egui::Id,
) {
    match kind {
        FieldKind::Vector
        | FieldKind::Number
        | FieldKind::Bool
        | FieldKind::Text
        | FieldKind::Value => {
            // An absent optional Boolean is true (Per Second); another absent
            // optional value is switched on with its checkbox.
            if arg.is_none() && kind == FieldKind::Bool {
                let mut flag = true;
                if ui.checkbox(&mut flag, "").labelled_by(label).changed() {
                    *arg = Some(Arg::Value(Expr::Bool(flag)));
                }
                return;
            }
            if !required && kind != FieldKind::Bool {
                let mut on = arg.is_some();
                let toggle = ui.checkbox(&mut on, "").labelled_by(label);
                if toggle.changed() {
                    *arg = on.then(|| kind.default_arg());
                }
            }
            if let Some(Arg::Value(expr)) = arg {
                let kind = match (kind, value_type) {
                    (FieldKind::Value, Some(VariableType::Number)) => FieldKind::Number,
                    (FieldKind::Value, Some(VariableType::Boolean)) => FieldKind::Bool,
                    (FieldKind::Value, Some(VariableType::Text)) => FieldKind::Text,
                    (FieldKind::Value, Some(VariableType::Vector)) => FieldKind::Vector,
                    _ => kind,
                };
                value_ui(ui, path, expr, kind, cx, label);
            }
        }
        FieldKind::Target => {
            let current = match arg {
                Some(Arg::Name(name)) => name.clone(),
                _ => "self".to_owned(),
            };
            let shown = |name: &str| match name {
                "self" => Text::VisualScriptSelf.plain().to_owned(),
                "other" => Text::VisualScriptOther.plain().to_owned(),
                CURRENT_OBJECT_TARGET => Text::VisualScriptCurrentObject.plain().to_owned(),
                name => name.to_owned(),
            };
            let mut chosen = current.clone();
            let response = egui::ComboBox::from_id_salt("target")
                .width(ui.available_width())
                .selected_text(shown(&current))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, "self".into(), shown("self"));
                    if scope.other || current == "other" {
                        ui.selectable_value(&mut chosen, "other".into(), shown("other"));
                    }
                    if scope.current {
                        let item = ui.selectable_value(
                            &mut chosen,
                            CURRENT_OBJECT_TARGET.into(),
                            Text::VisualScriptCurrentObject.plain(),
                        );
                        #[cfg(test)]
                        remember(ui, &format!("{path}={CURRENT_OBJECT_TARGET}"), item.id);
                        let _ = item;
                    }
                    for variable in cx
                        .variables
                        .iter()
                        .filter(|variable| variable.value.ty() == VariableType::Object)
                    {
                        ui.selectable_value(&mut chosen, variable.name.clone(), &variable.name);
                    }
                })
                .response
                .labelled_by(label);
            #[cfg(test)]
            remember(ui, path, response.id);
            let _ = response;
            if chosen != current {
                *arg = Some(Arg::Name(chosen));
            }
        }
        FieldKind::Variable(types) => {
            let Some(Arg::Name(name)) = arg else {
                *arg = Some(kind.default_arg());
                return;
            };
            variable_combo(ui, "variable", name, types, cx.variables, label);
        }
        FieldKind::GameVariable => {
            let Some(Arg::Name(name)) = arg else {
                *arg = Some(kind.default_arg());
                return;
            };
            ui.vertical(|ui| {
                let types: &[VariableType] = match &value_type {
                    Some(ty) => std::slice::from_ref(ty),
                    None => GAME_TYPES,
                };
                game_combo(ui, path, name, types, cx.games, label);
                if let Some(warning) = game_warning(name, value_type, cx.games) {
                    ui_kit::status_warning(ui, &warning);
                }
            });
        }
        FieldKind::Component => {
            let Some(Arg::Name(name)) = arg else {
                *arg = Some(kind.default_arg());
                return;
            };
            component_combo(ui, path, name, None, label);
        }
        FieldKind::Property => {
            let Some(Arg::Name(name)) = arg else {
                *arg = Some(kind.default_arg());
                return;
            };
            property_combo(
                ui,
                path,
                name,
                cx.component.unwrap_or_default(),
                None,
                None,
                label,
            );
        }
        FieldKind::Name if path.ends_with(".action") => {
            let Some(Arg::Name(name)) = arg else {
                *arg = Some(kind.default_arg());
                return;
            };
            input_action_ui(ui, path, name, &cx.inputs.buttons, label);
        }
        FieldKind::Name => {
            let Some(Arg::Name(name)) = arg else {
                *arg = Some(kind.default_arg());
                return;
            };
            let width = ui.available_width();
            let id = ui.make_persistent_id("name");
            let field = component_field::text_with_id(ui, id, name, |edit| {
                edit.desired_width(width).char_limit(128)
            })
            .labelled_by(label);
            #[cfg(test)]
            remember(ui, path, field.id);
            let _ = field;
        }
        FieldKind::Condition => {
            let Some(Arg::Condition(condition)) = arg else {
                *arg = Some(kind.default_arg());
                return;
            };
            condition_ui(ui, path, condition, cx, label);
        }
        FieldKind::Function => {
            let Some(Arg::Name(name)) = arg else {
                *arg = Some(kind.default_arg());
                return;
            };
            function_combo(ui, path, name, cx, label);
        }
        // Drawn by `fields_ui`, which knows the function or the target.
        FieldKind::Actions | FieldKind::Inputs | FieldKind::ScriptFunction | FieldKind::Values => {}
    }
}

/// A list longer than this gets a search box above it.
const SEARCH_FROM: usize = 8;

/// A search box above a list of more than [`SEARCH_FROM`] items, keeping its
/// text while the list is open; the lowercase text to filter by.
fn list_search(ui: &mut egui::Ui, count: usize) -> String {
    if count <= SEARCH_FROM {
        return String::new();
    }
    let id = ui.make_persistent_id("list search");
    let mut query = ui.data_mut(|data| data.get_temp::<String>(id).unwrap_or_default());
    ui_kit::search_field(ui, &mut query, Text::VisualScriptSearchList.plain())
        .on_hover_text(Text::VisualScriptSearchListTip.plain());
    ui.data_mut(|data| data.insert_temp(id, query.clone()));
    query.to_lowercase()
}

/// A field as a list shows it: its label and, when it has one, its range.
fn field_label(row: &RuntimeField) -> String {
    match row.range {
        Some((low, high)) => format!("{}  {low}..{high}", row.label),
        None => row.label.to_owned(),
    }
}

/// What a field holds, for its hover tip.
fn field_tip(row: &RuntimeField) -> &'static str {
    match row.kind {
        ValueKind::Number => Text::VisualScriptFieldNumber,
        ValueKind::Whole => Text::VisualScriptFieldWhole,
        ValueKind::Toggle => Text::VisualScriptFieldToggle,
        ValueKind::Color => Text::VisualScriptFieldColor,
        ValueKind::Text => Text::VisualScriptFieldWords,
    }
    .plain()
}

/// The components with properties, by title.
fn component_combo(
    ui: &mut egui::Ui,
    path: &str,
    name: &mut String,
    width: Option<f32>,
    label: egui::Id,
) {
    let components = field_components();
    let shown = components
        .iter()
        .find(|(known, _)| *known == name.as_str())
        .map_or(name.as_str(), |(_, title)| *title)
        .to_owned();
    let mut chosen = name.clone();
    let response = egui::ComboBox::from_id_salt("component")
        .width(width.unwrap_or_else(|| ui.available_width()))
        .selected_text(shown)
        // Tall enough for every component; the search box narrows the list,
        // and clicking into it keeps the list open.
        .height(560.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            let query = list_search(ui, components.len());
            for (component, title) in components
                .iter()
                .filter(|(_, title)| title.to_lowercase().contains(&query))
            {
                let item = ui.selectable_value(&mut chosen, (*component).to_owned(), *title);
                if item.clicked() {
                    ui.close();
                }
                #[cfg(test)]
                remember(ui, &format!("{path}={component}"), item.id);
                let _ = item;
            }
        })
        .response
        .labelled_by(label);
    #[cfg(test)]
    remember(ui, path, response.id);
    let _ = (response, path);
    if chosen != *name {
        *name = chosen;
    }
}

/// A component's properties, by label; only those of `types` when given.
fn property_combo(
    ui: &mut egui::Ui,
    path: &str,
    name: &mut String,
    component: &str,
    types: Option<&[VariableType]>,
    width: Option<f32>,
    label: egui::Id,
) {
    let shown = runtime_field(component, name)
        .map_or(name.as_str(), |row| row.label)
        .to_owned();
    let mut chosen = name.clone();
    let response = egui::ComboBox::from_id_salt("property")
        .width(width.unwrap_or_else(|| ui.available_width()))
        .selected_text(shown)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            let rows: Vec<_> = fields_of(component)
                .filter(|row| types.is_none_or(|types| types.contains(&row.ty())))
                .collect();
            let query = list_search(ui, rows.len());
            for row in rows
                .into_iter()
                .filter(|row| row.label.to_lowercase().contains(&query))
            {
                let item = ui
                    .selectable_value(&mut chosen, row.field.to_owned(), field_label(row))
                    .on_hover_text(field_tip(row));
                if item.clicked() {
                    ui.close();
                }
                #[cfg(test)]
                remember(ui, &format!("{path}={}", row.field), item.id);
                let _ = item;
            }
        })
        .response
        .labelled_by(label);
    #[cfg(test)]
    remember(ui, path, response.id);
    let _ = (response, path);
    if chosen != *name {
        *name = chosen;
    }
}

/// A Component Property value's target: Self, Other and Current Object where
/// they exist, and the Object variables.
fn read_target_combo(ui: &mut egui::Ui, path: &str, target: &mut Option<String>, cx: &Cx) {
    let current = target.clone().unwrap_or_else(|| "self".into());
    let shown = |name: &str| match name {
        "self" => Text::VisualScriptSelf.plain().to_owned(),
        "other" => Text::VisualScriptOther.plain().to_owned(),
        CURRENT_OBJECT_TARGET => Text::VisualScriptCurrentObject.plain().to_owned(),
        name => name.to_owned(),
    };
    let mut chosen = current.clone();
    let response = egui::ComboBox::from_id_salt("of")
        .width(ui.available_width().min(140.0))
        .selected_text(shown(&current))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut chosen, "self".into(), shown("self"));
            if cx.scope.other || current == "other" {
                ui.selectable_value(&mut chosen, "other".into(), shown("other"));
            }
            if cx.scope.current || current == CURRENT_OBJECT_TARGET {
                ui.selectable_value(
                    &mut chosen,
                    CURRENT_OBJECT_TARGET.into(),
                    shown(CURRENT_OBJECT_TARGET),
                );
            }
            for variable in cx
                .variables
                .iter()
                .filter(|variable| variable.value.ty() == VariableType::Object)
            {
                ui.selectable_value(&mut chosen, variable.name.clone(), &variable.name);
            }
        })
        .response
        .on_hover_text(Text::VisualScriptReadFrom.plain());
    #[cfg(test)]
    remember(ui, path, response.id);
    let _ = (response, path);
    if chosen != current {
        *target = (chosen != "self").then_some(chosen);
    }
}

fn variable_combo(
    ui: &mut egui::Ui,
    salt: &str,
    name: &mut String,
    types: &[VariableType],
    variables: &[Variable],
    label: egui::Id,
) {
    let selected = if name.is_empty() {
        Text::VisualScriptNone.plain()
    } else {
        name.as_str()
    };
    let mut chosen = name.clone();
    egui::ComboBox::from_id_salt(salt)
        .width(expression_combo_width(ui))
        .selected_text(selected)
        .show_ui(ui, |ui| {
            for variable in variables
                .iter()
                .filter(|variable| types.contains(&variable.value.ty()))
            {
                ui.selectable_value(&mut chosen, variable.name.clone(), &variable.name);
            }
        })
        .response
        .labelled_by(label);
    if chosen != *name {
        *name = chosen;
    }
}

/// The variable types a value of this kind may read.
fn value_types(kind: FieldKind) -> &'static [VariableType] {
    match kind {
        FieldKind::Number => &[VariableType::Number],
        FieldKind::Bool => &[VariableType::Boolean],
        FieldKind::Text => &[VariableType::Text],
        FieldKind::Vector => &[VariableType::Vector],
        _ => VariableType::ALL,
    }
}

/// A number, checkbox, text or three numbers, with a menu that switches it
/// to a variable or to Time, Tick Length, Axis or Button.
fn value_ui(
    ui: &mut egui::Ui,
    path: &str,
    expr: &mut Expr,
    kind: FieldKind,
    cx: &Cx,
    label: egui::Id,
) {
    if matches!(expr, Expr::Game(..) | Expr::Property(..)) {
        // A Game Variable's or component's warning goes under its row.
        ui.vertical(|ui| {
            if let Some(warning) = value_row(ui, path, expr, kind, cx, label) {
                let shown = ui_kit::status_warning(ui, &warning);
                #[cfg(test)]
                remember(ui, &format!("{path}!"), shown.id);
                let _ = shown;
            }
        });
    } else {
        value_row(ui, path, expr, kind, cx, label);
    }
}

/// `value_ui`'s row, and the warning for a Game Variable it reads.
fn value_row(
    ui: &mut egui::Ui,
    path: &str,
    expr: &mut Expr,
    kind: FieldKind,
    cx: &Cx,
    label: egui::Id,
) -> Option<String> {
    ui.push_id(path, |ui| {
        let mut warning = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = SPACE_XS;
            let menu_width = ui_kit::tokens::MIN_HIT + SPACE_XS;
            match expr {
                Expr::Game(name, ty) => {
                    let types: Vec<VariableType> = GAME_TYPES
                        .iter()
                        .copied()
                        .filter(|ty| value_types(kind).contains(ty))
                        .collect();
                    let before = name.clone();
                    game_combo(ui, &format!("{path}.game"), name, &types, cx.games, label);
                    if *name != before {
                        if let Some(game) = cx.games.iter().find(|game| game.name == *name) {
                            *ty = game_value_type(game.ty);
                        }
                    }
                    warning = game_warning(name, Some(*ty), cx.games);
                }
                Expr::Property(read) => {
                    let PropertyRead {
                        component,
                        field,
                        target,
                    } = read.as_mut();
                    let width = Some((ui.available_width() / 3.0).clamp(80.0, 140.0));
                    component_combo(ui, &format!("{path}.component"), component, width, label);
                    if runtime_field(component, field).is_none() {
                        if let Some(first) =
                            fields_of(component).find(|row| value_types(kind).contains(&row.ty()))
                        {
                            *field = first.field.into();
                        }
                    }
                    let types = (kind != FieldKind::Value).then(|| value_types(kind));
                    property_combo(
                        ui,
                        &format!("{path}.field"),
                        field,
                        component,
                        types,
                        width,
                        label,
                    );
                    read_target_combo(ui, &format!("{path}.target"), target, cx);
                    if matches!(target.as_deref(), None | Some("self")) {
                        warning = component_warning(component, cx.owners);
                    }
                }
                Expr::Number(number) => {
                    let field = number_field(ui, number, label);
                    #[cfg(test)]
                    remember(ui, path, field.id);
                    let _ = field;
                }
                Expr::Bool(flag) => {
                    ui.checkbox(flag, "").labelled_by(label);
                }
                Expr::Text(text) => {
                    let width = (ui.available_width() - menu_width).max(60.0);
                    let id = ui.make_persistent_id("text");
                    let field = component_field::text_with_id(ui, id, text, |edit| {
                        edit.desired_width(width).char_limit(1024)
                    })
                    .labelled_by(label);
                    #[cfg(test)]
                    remember(ui, path, field.id);
                    let _ = field;
                }
                Expr::Vector(items) => {
                    for (axis, item) in items.iter_mut().enumerate() {
                        let letter = axis_letter(ui, axis);
                        value_ui(
                            ui,
                            &format!("{path}[{axis}]"),
                            item,
                            FieldKind::Number,
                            cx,
                            letter,
                        );
                    }
                }
                Expr::Var(name) => {
                    variable_combo(ui, "var", name, value_types(kind), cx.variables, label);
                }
                Expr::Input(name) => {
                    let types = value_types(kind);
                    let selected = if name.is_empty() {
                        Text::VisualScriptNone.plain().to_owned()
                    } else {
                        name.clone()
                    };
                    let mut chosen = name.clone();
                    let response = egui::ComboBox::from_id_salt("input")
                        .width(expression_combo_width(ui))
                        .selected_text(selected)
                        .show_ui(ui, |ui| {
                            for input in cx
                                .function_inputs
                                .unwrap_or_default()
                                .iter()
                                .filter(|input| types.contains(&input.ty))
                            {
                                ui.selectable_value(&mut chosen, input.name.clone(), &input.name);
                            }
                        })
                        .response
                        .labelled_by(label)
                        .on_hover_text(Text::VisualScriptFunctionInput.plain());
                    #[cfg(test)]
                    remember(ui, &format!("{path}.input"), response.id);
                    let _ = response;
                    if chosen != *name {
                        *name = chosen;
                    }
                }
                Expr::Get(Get::TickLength) => {
                    ui.label(Text::VisualScriptTickLength.plain());
                }
                Expr::Get(Get::Time) => {
                    ui.label(Text::VisualScriptTime.plain());
                }
                Expr::Get(Get::Index) => {
                    ui.label(Text::VisualScriptIndex.plain());
                }
                Expr::Calc(calc) => calc_ui(ui, path, calc, cx, label),
                Expr::Get(Get::Axis(action)) => {
                    input_action_ui(ui, path, action, &cx.inputs.axes, label);
                }
                Expr::Get(Get::Button(action)) => {
                    input_action_ui(ui, path, action, &cx.inputs.buttons, label);
                }
            }
            if let Some(next) = value_menu(ui, path, expr, kind, cx) {
                *expr = next;
            }
        });
        warning
    })
    .inner
}

/// The `⌄` menu button's chevron.
fn chevron(ui: &egui::Ui, button: &egui::Response) {
    let color = ui.style().interact(button).fg_stroke.color;
    let center = button.rect.center();
    ui.painter().line(
        vec![
            center + egui::vec2(-4.0, -2.0),
            center + egui::vec2(0.0, 2.0),
            center + egui::vec2(4.0, -2.0),
        ],
        egui::Stroke::new(1.5, color),
    );
}

/// An Input action's name: typed, or chosen from the open scene's actions
/// of the right kind with the `⌄` menu beside it.
fn input_action_ui(
    ui: &mut egui::Ui,
    path: &str,
    name: &mut String,
    names: &[String],
    label: egui::Id,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = SPACE_XS;
        let menu_width = ui_kit::tokens::MIN_HIT + SPACE_XS;
        let width = (ui.available_width() - menu_width).clamp(60.0, 160.0);
        let id = ui.make_persistent_id("action");
        let field = component_field::text_with_id(ui, id, name, |edit| {
            edit.desired_width(width)
                .char_limit(128)
                .hint_text(Text::VisualScriptInputAction.plain())
        })
        .labelled_by(label);
        #[cfg(test)]
        remember(ui, path, field.id);
        let _ = (field, path);
        let button = ui_kit::icon_button(
            ui,
            "",
            Text::VisualScriptChooseInputAction.plain(),
            None,
            false,
        );
        chevron(ui, &button);
        #[cfg(test)]
        remember(ui, &format!("{path}?"), button.id);
        egui::Popup::menu(&button).show(|ui| {
            if names.is_empty() {
                ui.weak(Text::VisualScriptNoInputActions.plain());
            }
            for option in names {
                let item = ui.selectable_label(option == name, option);
                #[cfg(test)]
                remember(ui, &format!("{path}?{option}"), item.id);
                if item.clicked() {
                    name.clone_from(option);
                    ui.close();
                }
            }
        });
    });
}

fn value_menu(
    ui: &mut egui::Ui,
    path: &str,
    expr: &Expr,
    kind: FieldKind,
    cx: &Cx,
) -> Option<Expr> {
    let button = ui_kit::icon_button(ui, "", Text::VisualScriptChangeValue.plain(), None, false);
    #[cfg(test)]
    remember(ui, &format!("{path}~"), button.id);
    let _ = path;
    let color = ui.style().interact(&button).fg_stroke.color;
    let center = button.rect.center();
    ui.painter().line(
        vec![
            center + egui::vec2(-4.0, -2.0),
            center + egui::vec2(0.0, 2.0),
            center + egui::vec2(4.0, -2.0),
        ],
        egui::Stroke::new(1.5, color),
    );
    let literals: &[(Text, Expr)] = &[
        (Text::VisualScriptNumberType, Expr::Number(0.0)),
        (Text::VisualScriptBooleanType, Expr::Bool(false)),
        (Text::VisualScriptTextType, Expr::Text(String::new())),
        (Text::VisualScriptVectorType, Expr::vector([0.0; 3])),
    ];
    let index: &[(Text, Expr)] = if cx.repeat || matches!(expr, Expr::Get(Get::Index)) {
        &[(Text::VisualScriptIndex, Expr::Get(Get::Index))]
    } else {
        &[]
    };
    let gets: &[(Text, Expr)] = &[
        (Text::VisualScriptTime, Expr::Get(Get::Time)),
        (Text::VisualScriptTickLength, Expr::Get(Get::TickLength)),
        (Text::VisualScriptAxis, Expr::Get(Get::Axis(String::new()))),
        (
            Text::VisualScriptButton,
            Expr::Get(Get::Button(String::new())),
        ),
    ];
    let fits = |candidate: &Expr| {
        matches!(
            (kind, candidate),
            (FieldKind::Value, _)
                | (
                    FieldKind::Number,
                    Expr::Number(_)
                        | Expr::Get(Get::Time | Get::TickLength | Get::Axis(_) | Get::Index),
                )
                | (FieldKind::Bool, Expr::Bool(_) | Expr::Get(Get::Button(_)))
                | (FieldKind::Text, Expr::Text(_))
                | (FieldKind::Vector, Expr::Vector(_))
        )
    };
    // Choosing the form the value already has keeps it as it is.
    let form = |value: &Expr| match value {
        Expr::Number(_) => 0,
        Expr::Bool(_) => 1,
        Expr::Text(_) => 2,
        Expr::Vector(_) => 3,
        Expr::Var(_) => 4,
        Expr::Game(..) => 11,
        Expr::Get(Get::Time) => 5,
        Expr::Get(Get::TickLength) => 6,
        Expr::Get(Get::Axis(_)) => 7,
        Expr::Get(Get::Button(_)) => 8,
        Expr::Get(Get::Index) => 9,
        Expr::Calc(_) => 10,
        Expr::Property(_) => 12,
        Expr::Input(_) => 13,
    };
    let same = |candidate: &Expr| form(candidate) == form(expr);
    let types = value_types(kind);
    egui::Popup::menu(&button)
        .show(|ui| {
            let mut chosen = None;
            for (text, candidate) in literals.iter().filter(|(_, candidate)| fits(candidate)) {
                if ui.selectable_label(same(candidate), text.plain()).clicked() && !same(candidate)
                {
                    chosen = Some(candidate.clone());
                }
            }
            let usable: Vec<&Variable> = cx
                .variables
                .iter()
                .filter(|variable| types.contains(&variable.value.ty()))
                .collect();
            ui.add_enabled_ui(!usable.is_empty(), |ui| {
                let menu = ui.menu_button(Text::VisualScriptVariable.plain(), |ui| {
                    for variable in &usable {
                        let selected = matches!(expr, Expr::Var(name) if *name == variable.name);
                        let item = ui.selectable_label(selected, &variable.name);
                        #[cfg(test)]
                        remember(ui, &format!("{path}~var:{}", variable.name), item.id);
                        if item.clicked() && !selected {
                            chosen = Some(Expr::Var(variable.name.clone()));
                        }
                    }
                });
                #[cfg(test)]
                remember(ui, &format!("{path}~Variable"), menu.response.id);
                let _ = menu;
            });
            // Inside a function only: the value of one of its inputs.
            if let Some(inputs) = cx.function_inputs {
                let usable: Vec<&FunctionInput> = inputs
                    .iter()
                    .filter(|input| types.contains(&input.ty))
                    .collect();
                ui.add_enabled_ui(!usable.is_empty(), |ui| {
                    let menu = ui.menu_button(Text::VisualScriptFunctionInput.plain(), |ui| {
                        for input in &usable {
                            let selected = matches!(expr, Expr::Input(name) if *name == input.name);
                            let item = ui.selectable_label(selected, &input.name);
                            #[cfg(test)]
                            remember(ui, &format!("{path}~input:{}", input.name), item.id);
                            if item.clicked() && !selected {
                                chosen = Some(Expr::Input(input.name.clone()));
                            }
                        }
                    });
                    #[cfg(test)]
                    remember(ui, &format!("{path}~Function Input"), menu.response.id);
                    let _ = menu;
                });
            }
            let games: Vec<&GameVariable> = cx
                .games
                .iter()
                .filter(|game| types.contains(&game_value_type(game.ty)))
                .collect();
            ui.add_enabled_ui(!games.is_empty(), |ui| {
                let menu = ui.menu_button(Text::VisualScriptGameVariable.plain(), |ui| {
                    for game in &games {
                        let selected = matches!(expr, Expr::Game(name, _) if *name == game.name);
                        let item = ui.selectable_label(selected, &game.name);
                        #[cfg(test)]
                        remember(ui, &format!("{path}~game:{}", game.name), item.id);
                        if item.clicked() && !selected {
                            chosen = Some(Expr::Game(game.name.clone(), game_value_type(game.ty)));
                        }
                    }
                });
                #[cfg(test)]
                remember(ui, &format!("{path}~Game Variable"), menu.response.id);
                let _ = menu;
            });
            let components: Vec<(&str, &str)> = field_components()
                .into_iter()
                .filter(|(component, _)| fields_of(component).any(|row| types.contains(&row.ty())))
                .collect();
            let menu = ui.menu_button(Text::VisualScriptComponentProperty.plain(), |ui| {
                for (component, title) in &components {
                    let menu = ui.menu_button(*title, |ui| {
                        for row in fields_of(component).filter(|row| types.contains(&row.ty())) {
                            let selected = matches!(expr, Expr::Property(read)
                                if read.component == row.component && read.field == row.field);
                            let item = ui
                                .selectable_label(selected, field_label(row))
                                .on_hover_text(field_tip(row));
                            #[cfg(test)]
                            remember(
                                ui,
                                &format!("{path}~property:{component}.{}", row.field),
                                item.id,
                            );
                            if item.clicked() && !selected {
                                let target = match expr {
                                    Expr::Property(read) => read.target.clone(),
                                    _ => None,
                                };
                                chosen = Some(Expr::Property(Box::new(PropertyRead {
                                    component: row.component.into(),
                                    field: row.field.into(),
                                    target,
                                })));
                            }
                        }
                    });
                    #[cfg(test)]
                    remember(
                        ui,
                        &format!("{path}~component:{component}"),
                        menu.response.id,
                    );
                    let _ = menu;
                }
            });
            #[cfg(test)]
            remember(ui, &format!("{path}~Component Property"), menu.response.id);
            let _ = menu;
            for (text, candidate) in gets
                .iter()
                .chain(index)
                .filter(|(_, candidate)| fits(candidate))
            {
                let item = ui.selectable_label(same(candidate), text.plain());
                #[cfg(test)]
                remember(ui, &format!("{path}~{}", text.plain()), item.id);
                if item.clicked() && !same(candidate) {
                    chosen = Some(candidate.clone());
                }
            }
            if let Some(op) = calculate_menu(ui, path, kind) {
                chosen = Some(new_calc(op, expr, kind, cx));
            }
            if chosen.is_some() {
                ui.close();
            }
            chosen
        })
        .and_then(|response| response.inner)
}

/// The result a value of this kind needs, if a calculation can give it.
fn calc_result(kind: FieldKind) -> Option<Option<Shape>> {
    match kind {
        FieldKind::Number => Some(Some(Shape::Number)),
        FieldKind::Vector => Some(Some(Shape::Vector)),
        FieldKind::Value => Some(None),
        _ => None,
    }
}

/// The ⌄ menu's Calculate submenu: the operations that give this kind.
fn calculate_menu(ui: &mut egui::Ui, path: &str, kind: FieldKind) -> Option<CalcOp> {
    let result = calc_result(kind)?;
    let mut chosen = None;
    let menu = ui.menu_button(Text::VisualScriptCalculate.plain(), |ui| {
        for op in CalcOp::ALL
            .into_iter()
            .filter(|op| result.is_none_or(|result| op.gives(result)))
        {
            let item = ui.button(op.title()).on_hover_text(about(op.about()));
            #[cfg(test)]
            remember(ui, &format!("{path}~calc:{}", op.name()), item.id);
            if item.clicked() {
                chosen = Some(op);
            }
        }
    });
    #[cfg(test)]
    remember(ui, &format!("{path}~Calculate"), menu.response.id);
    let _ = (menu, path);
    chosen
}

/// Whether a value is a number or a vector, as far as the editor can tell.
fn shape(expr: &Expr, cx: &Cx) -> Shape {
    match expr {
        Expr::Vector(_) => Shape::Vector,
        Expr::Var(name) => match cx.variables.iter().find(|variable| variable.name == *name) {
            Some(variable) if variable.value.ty() == VariableType::Vector => Shape::Vector,
            _ => Shape::Number,
        },
        Expr::Input(name) => match cx
            .function_inputs
            .unwrap_or_default()
            .iter()
            .find(|input| input.name == *name)
        {
            Some(input) if input.ty == VariableType::Vector => Shape::Vector,
            _ => Shape::Number,
        },
        Expr::Calc(calc) => {
            let first = calc
                .args
                .first()
                .map_or(Shape::Number, |arg| shape(arg, cx));
            calc.op.operands(first).1
        }
        Expr::Property(read)
            if read
                .row()
                .is_some_and(|row| row.ty() == VariableType::Vector) =>
        {
            Shape::Vector
        }
        _ => Shape::Number,
    }
}

/// A starting operand: 1 where it multiplies, divides or is an upper end.
fn operand(op: CalcOp, index: usize, shape: Shape) -> Expr {
    match shape {
        Shape::Vector => Expr::vector([0.0; 3]),
        Shape::Number => Expr::Number(match (op, index) {
            (CalcOp::Multiply | CalcOp::Divide | CalcOp::Scale | CalcOp::Random, 1)
            | (CalcOp::Clamp, 2) => 1.0,
            _ => 0.0,
        }),
    }
}

/// The first operand's shape for an operation giving `result`.
fn first_shape(op: CalcOp, result: Option<Shape>) -> Shape {
    if matches!(op, CalcOp::Add | CalcOp::Subtract) && result == Some(Shape::Vector) {
        Shape::Vector
    } else {
        op.operands(Shape::Number).0[0]
    }
}

/// A new calculation that keeps the value as its first operand when it fits.
fn new_calc(op: CalcOp, expr: &Expr, kind: FieldKind, cx: &Cx) -> Expr {
    let first = first_shape(op, calc_result(kind).flatten());
    let takes = op.operands(first).0;
    let keep = !matches!(
        expr,
        Expr::Bool(_) | Expr::Text(_) | Expr::Get(Get::Button(_))
    ) && !matches!(expr, Expr::Game(_, ty) if *ty != VariableType::Number)
        && !matches!(expr, Expr::Property(read) if read.row().is_none_or(|row| {
            !matches!(row.ty(), VariableType::Number | VariableType::Vector)
        }))
        && !matches!(expr, Expr::Input(name) if !cx.function_inputs.unwrap_or_default().iter().any(|input| {
            input.name == *name && matches!(input.ty, VariableType::Number | VariableType::Vector)
        }))
        && shape(expr, cx) == first;
    let args = takes
        .iter()
        .enumerate()
        .map(|(index, &want)| {
            if index == 0 && keep {
                expr.clone()
            } else {
                operand(op, index, want)
            }
        })
        .collect();
    Expr::Calc(Box::new(Calc { op, args }))
}

/// How an operation reads between its operands, or before them.
fn op_label(op: CalcOp) -> &'static str {
    match op {
        CalcOp::Add => "+",
        CalcOp::Subtract => "\u{2212}",
        CalcOp::Multiply | CalcOp::Scale => "\u{00d7}",
        CalcOp::Divide => "\u{00f7}",
        CalcOp::Remainder => "mod",
        op => op.title(),
    }
}

/// A calculation drawn as it reads, such as `speed × 2 + 1`: each operand
/// in place, with the operation as a menu between or before them.
fn calc_ui(ui: &mut egui::Ui, path: &str, calc: &mut Calc, cx: &Cx, label: egui::Id) {
    let first = calc
        .args
        .first()
        .map_or(Shape::Number, |arg| shape(arg, cx));
    let (takes, result) = calc.op.operands(first);
    let infix = takes.len() == 2
        && matches!(
            calc.op,
            CalcOp::Add
                | CalcOp::Subtract
                | CalcOp::Multiply
                | CalcOp::Divide
                | CalcOp::Remainder
                | CalcOp::Scale
        );
    let mut chosen = calc.op;
    let sentence = rot_assets::visual_script::sentence(&Expr::Calc(Box::new(calc.clone())));
    let op_menu = |ui: &mut egui::Ui, chosen: &mut CalcOp| {
        let combo = egui::ComboBox::from_id_salt("calc")
            .width(if infix { 48.0 } else { 96.0 })
            .selected_text(op_label(*chosen))
            .show_ui(ui, |ui| {
                for op in CalcOp::ALL.into_iter().filter(|op| op.gives(result)) {
                    let item = ui.selectable_value(chosen, op, op.title());
                    #[cfg(test)]
                    remember(ui, &format!("{path}.calc={}", op.name()), item.id);
                    let _ = item;
                }
            })
            .response
            .on_hover_text(&sentence);
        combo.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::ComboBox,
                true,
                Text::VisualScriptOperation.plain(),
            )
        });
        #[cfg(test)]
        remember(ui, &format!("{path}.calc"), combo.id);
        let _ = combo;
    };
    let kind = |shape: Shape| match shape {
        Shape::Number => FieldKind::Number,
        Shape::Vector => FieldKind::Vector,
    };
    let count = calc.args.len();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = SPACE_XS;
        ui.label("(");
        if !infix {
            op_menu(ui, &mut chosen);
        }
        for (index, arg) in calc.args.iter_mut().enumerate() {
            let want = takes.get(index).copied().unwrap_or(Shape::Number);
            value_ui(
                ui,
                &format!("{path}.args[{index}]"),
                arg,
                kind(want),
                cx,
                label,
            );
            if infix && index == 0 {
                op_menu(ui, &mut chosen);
            } else if !infix && index + 1 < count {
                ui.label(",");
            }
        }
        ui.label(")");
    });
    if chosen != calc.op {
        // Keep the operands the new operation can still use.
        let first = first_shape(chosen, Some(result));
        let takes = chosen.operands(first).0;
        let old = std::mem::take(&mut calc.args);
        calc.args = takes
            .iter()
            .enumerate()
            .map(|(index, &want)| match old.get(index) {
                Some(arg) if shape(arg, cx) == want => arg.clone(),
                _ => operand(chosen, index, want),
            })
            .collect();
        calc.op = chosen;
    }
}

fn condition_ui(
    ui: &mut egui::Ui,
    path: &str,
    condition: &mut Condition,
    cx: &Cx,
    label: egui::Id,
) {
    let op = match condition {
        Condition::Compare { op, .. } => Some(*op),
        Condition::Value(_) => None,
    };
    let side = (ui.available_width() - 72.0) / 2.0;
    let mut chosen = op;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = SPACE_XS;
        match condition {
            Condition::Compare { left, right, .. } => {
                ui.allocate_ui(egui::vec2(side, ui_kit::tokens::ROW_HEIGHT), |ui| {
                    value_ui(
                        ui,
                        &format!("{path}.left"),
                        left,
                        FieldKind::Value,
                        cx,
                        label,
                    )
                });
                op_combo(ui, &mut chosen);
                ui.allocate_ui(egui::vec2(side, ui_kit::tokens::ROW_HEIGHT), |ui| {
                    value_ui(
                        ui,
                        &format!("{path}.right"),
                        right,
                        FieldKind::Value,
                        cx,
                        label,
                    )
                });
            }
            Condition::Value(value) => {
                ui.allocate_ui(egui::vec2(side, ui_kit::tokens::ROW_HEIGHT), |ui| {
                    value_ui(ui, path, value, FieldKind::Bool, cx, label)
                });
                op_combo(ui, &mut chosen);
            }
        }
    });
    if chosen == op {
        return;
    }
    *condition = match (
        std::mem::replace(condition, Condition::Value(Expr::Bool(true))),
        chosen,
    ) {
        (Condition::Compare { left, right, .. }, Some(op)) => {
            Condition::Compare { left, op, right }
        }
        (Condition::Compare { left, .. }, None) => Condition::Value(left),
        (Condition::Value(left), Some(op)) => {
            let right = match &left {
                Expr::Bool(_) | Expr::Get(Get::Button(_)) => Expr::Bool(true),
                Expr::Text(_) => Expr::Text(String::new()),
                _ => Expr::Number(0.0),
            };
            Condition::Compare { left, op, right }
        }
        (value @ Condition::Value(_), None) => value,
    };
}

fn op_combo(ui: &mut egui::Ui, chosen: &mut Option<Op>) {
    egui::ComboBox::from_id_salt("op")
        .width(56.0)
        .selected_text(op_text(*chosen).plain())
        .show_ui(ui, |ui| {
            ui.selectable_value(chosen, None, op_text(None).plain());
            for op in Op::ALL {
                ui.selectable_value(chosen, Some(op), op_text(Some(op)).plain());
            }
        })
        .response
        .on_hover_text(Text::VisualScriptOperator.plain())
        .widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::ComboBox,
                true,
                Text::VisualScriptOperator.plain(),
            )
        });
}

/// The compiler's message with its place in words: `On Start › Wait ›
/// Seconds: …` instead of `events[0].actions[1].seconds: …`, and
/// `Function show_presses › Wait › Seconds: …` inside a function.
fn describe(script: &VisualScript, message: &str) -> String {
    let Some((path, rest)) = message.split_once(": ") else {
        return message.to_owned();
    };
    let place = place(script, path);
    if place.is_empty() {
        return message.to_owned();
    }
    format!("{place}: {rest}")
}

/// A path in words, or nothing when it is not one of the script's.
pub(super) fn place(script: &VisualScript, path: &str) -> String {
    if !["events[", "variables[", "functions["]
        .iter()
        .any(|start| path.starts_with(start))
    {
        return String::new();
    }
    let mut words: Vec<String> = Vec::new();
    let mut node: Option<&Node> = None;
    let mut function: Option<&Function> = None;
    for part in path.split('.') {
        let (key, index) = match part.split_once('[') {
            Some((key, rest)) => (
                key,
                rest.split(']')
                    .next()
                    .and_then(|index| index.parse::<usize>().ok()),
            ),
            None => (part, None),
        };
        match (key, index, node) {
            ("variables", Some(index), _) => {
                let number = (index + 1).to_string();
                words.push(match script.variables.get(index) {
                    Some(variable) if !variable.name.is_empty() => variable.name.clone(),
                    _ => Text::VisualScriptVariableRow
                        .plain()
                        .replace("{number}", &number),
                });
            }
            ("functions", Some(index), _) => {
                function = script.functions.get(index);
                words.push(match function {
                    Some(function) if !function.name.is_empty() => Text::VisualScriptFunctionNamed
                        .plain()
                        .replace("{name}", &function.name),
                    _ => Text::VisualScriptFunctionRow
                        .plain()
                        .replace("{number}", &(index + 1).to_string()),
                });
            }
            ("events", Some(index), _) => {
                node = script.events.get(index);
                words.push(node.map_or_else(String::new, event_title));
            }
            ("actions", Some(index), None) if function.is_some() => {
                node = function.and_then(|function| function.actions.get(index));
                words.extend(node.map(|node| node.spec.title.to_owned()));
            }
            ("inputs", Some(index), None) if function.is_some() => {
                words.push(
                    match function.and_then(|function| function.inputs.get(index)) {
                        Some(input) if !input.name.is_empty() => input.name.clone(),
                        _ => Text::VisualScriptInputRow
                            .plain()
                            .replace("{number}", &(index + 1).to_string()),
                    },
                );
            }
            (key, index, Some(current)) => {
                let field = current.spec.fields.iter().find(|field| field.key == key);
                match (current.arg(key), index) {
                    (Some(Arg::Actions(list)), Some(index)) => {
                        if key != "actions" {
                            words.extend(field.map(|field| field.label.to_owned()));
                        }
                        node = list.get(index);
                        words.extend(node.map(|node| node.spec.title.to_owned()));
                    }
                    // A Run Function value is named by its input.
                    (Some(Arg::Inputs(list)), Some(index)) => {
                        words.extend(list.get(index).map(|given| given.name.clone()));
                        break;
                    }
                    (Some(Arg::Values(_)), Some(index)) => {
                        words.push(call::argument_title(index));
                        break;
                    }
                    _ => {
                        words.extend(field.map(|field| field.label.to_owned()));
                        break;
                    }
                }
            }
            ("name", _, None) => words.push(Text::VisualScriptName.plain().into()),
            ("value", _, None) => words.push(Text::VisualScriptDefault.plain().into()),
            ("type", _, None) => words.push(Text::VisualScriptType.plain().into()),
            _ => break,
        }
    }
    words.retain(|word| !word.is_empty());
    words.join(" › ")
}

#[cfg(test)]
fn remember(ui: &egui::Ui, key: &str, id: egui::Id) {
    ui.data_mut(|data| data.insert_temp(egui::Id::unique("visual-script-test").with(key), id));
}

#[cfg(test)]
#[path = "component_visual_script_tests.rs"]
mod tests;
