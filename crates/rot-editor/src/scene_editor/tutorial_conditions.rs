//! When a tutorial's step is done: each condition is a pure function of a
//! [`Snapshot`] of what the editor knows.
use super::{Condition, Control, Field, Object, Pane, Part, Starter, Step};
use crate::{
    behavior_worker::RunKey, scene_editor::component_workspace::ComponentWorkspace, strings::Text,
};
use rot_assets::{AssetStateIdentity, AssetStore};
use rot_scene::{
    component_scene::{Component, ComponentScene, ObjectNode},
    input::{ActionKind, ActionMap},
    ColliderRole, Transform,
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
};

/// What a script made from the Walk Controller starter has, also once its
/// creator has changed it.
pub(super) const WALK_MARK: &str = r#"host.axis("move_x"), host.axis("move_z")"#;

/// Objects that steps have found, by the name the tutorial gives them.
pub(super) type Found = BTreeMap<String, String>;

/// The editor at one moment.
#[derive(Clone, Copy)]
pub(super) struct Snapshot<'a> {
    /// The file of the scene that is edited.
    pub file: &'a Path,
    pub path: Option<&'a Path>,
    pub scene: &'a ComponentScene,
    pub revision: u64,
    pub dirty: bool,
    pub selection: &'a HashSet<String>,
    pub assets: Option<&'a AssetStore>,
    pub actions: &'a ActionMap,
    pub playing: bool,
    /// Play has ended: no restart is to come and no Stop is on its way.
    pub stopped: bool,
    pub run: Option<Run<'a>>,
}

/// The running game at its last shown tick.
#[derive(Clone, Copy)]
pub(super) struct Run<'a> {
    pub key: RunKey,
    pub tick: u64,
    /// The scene as the run started, and where its objects are now.
    pub scene: &'a ComponentScene,
    pub transforms: &'a [Transform],
}

impl ComponentWorkspace {
    pub(super) fn tutorial_snapshot(&self) -> Snapshot<'_> {
        let run = self.live_inspector_frame().and_then(|frame| {
            Some(Run {
                key: frame.key,
                tick: frame.tick,
                scene: frame.component_scene.as_deref()?,
                transforms: frame.component_transforms.as_deref()?,
            })
        });
        Snapshot {
            file: &self.path,
            path: self.session.path(),
            scene: self.session.scene(),
            revision: self.session.revision(),
            dirty: self.session.is_dirty(),
            selection: &self.selection,
            assets: self.assets.as_ref(),
            actions: &self.input_action_map,
            playing: self.runtime.in_play_mode(),
            stopped: self.play_has_ended(),
            run,
        }
    }

    /// An edit in Play restarts it, with a moment in which nothing runs.
    pub(super) fn play_has_ended(&self) -> bool {
        !self.runtime.play_view_continues() && self.runtime.play_save_data_idle()
    }
}

/// The name of a scene's file in its project, as the tutorial remembers it.
pub(super) fn scene_name(file: &Path) -> Cow<'_, str> {
    file.file_name().unwrap_or_default().to_string_lossy()
}

/// The objects `object` can mean: several may have the same name.
pub(super) fn objects<'s>(
    scene: &'s ComponentScene,
    object: &'s Object,
    found: &'s Found,
) -> impl Iterator<Item = &'s ObjectNode> {
    let nodes = scene.objects.iter();
    let kept = match object {
        Object::Named(_) => None,
        Object::Found(name) => found.get(name),
        Object::FoundOr { found: name, .. } => found
            .get(name)
            .filter(|id| nodes.clone().any(|node| node.id == **id)),
    };
    nodes.filter(move |node| match kept {
        Some(id) => node.id == *id,
        None => object.template_name() == Some(&node.name),
    })
}

impl Snapshot<'_> {
    pub(super) fn is_walk_script(&self, id: &str) -> bool {
        self.assets
            .and_then(|assets| assets.ready_script(id))
            .is_some_and(|(_, text)| text.contains(WALK_MARK))
    }

    fn has(&self, node: &ObjectNode, part: Part) -> bool {
        let mut components = node.components.iter().filter(|part| part.enabled);
        components.any(|component| match (&component.kind, part) {
            (Component::CharacterController { .. }, Part::CharacterController) => true,
            (Component::Collider { role, .. }, Part::SolidCollider) => {
                *role == ColliderRole::Blocker
            }
            (Component::Script { binding, .. }, Part::WalkScript) => {
                binding.enabled && self.is_walk_script(&binding.source_id)
            }
            _ => false,
        })
    }

    /// How far along the ground the run has moved the object.
    fn walked(&self, id: &str) -> Option<f32> {
        let run = self.run?;
        let index = run.scene.objects.iter().position(|node| node.id == id)?;
        let [x, _, z] = run.scene.objects[index].transform.translation;
        let [now_x, _, now_z] = run.transforms.get(index)?.translation;
        Some((now_x - x).hypot(now_z - z))
    }
}

fn field(node: &ObjectNode, field: Field) -> Option<f32> {
    let controller = || {
        node.components.iter().find_map(|part| match &part.kind {
            Component::CharacterController { radius, height, .. } => Some((*radius, *height)),
            _ => None,
        })
    };
    Some(match field {
        Field::PositionY => node.transform.translation[1],
        Field::ScaleX => node.transform.scale[0],
        Field::ScaleZ => node.transform.scale[2],
        Field::ControllerRadius => controller()?.0,
        Field::ControllerHeight => controller()?.1,
    })
}

/// Equal as far as a field shows it.
fn same(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

impl Condition {
    /// What makes the condition true, for one about an object or an asset.
    fn finds<'s>(&'s self, now: &'s Snapshot, found: &'s Found) -> Option<&'s str> {
        if let Self::AssetExists {
            starter: Starter::Walk,
        } = self
        {
            let mut infos = now.assets?.infos();
            return infos
                .find(|info| now.is_walk_script(&info.id))
                .map(|info| info.id.as_str());
        }
        objects(now.scene, self.object()?, found)
            .find(|node| match self {
                Self::Selected { .. } => {
                    now.selection.len() == 1 && now.selection.contains(&node.id)
                }
                Self::HasComponent { component, .. } => now.has(node, *component),
                Self::FieldEquals {
                    field: of, value, ..
                } => field(node, *of).is_some_and(|is| same(is, *value)),
                Self::FieldDiffers {
                    field: of, value, ..
                } => field(node, *of).is_some_and(|is| !same(is, *value)),
                Self::Moved { distance, .. } => now
                    .walked(&node.id)
                    .is_some_and(|walked| walked >= *distance),
                Self::AssetExists { .. }
                | Self::InputAxisExists { .. }
                | Self::Playing
                | Self::Stopped
                | Self::Saved => false,
            })
            .map(|node| node.id.as_str())
    }

    pub(super) fn holds(&self, now: &Snapshot, found: &Found) -> bool {
        match self {
            Self::Selected { .. }
            | Self::HasComponent { .. }
            | Self::FieldEquals { .. }
            | Self::FieldDiffers { .. }
            | Self::Moved { .. }
            | Self::AssetExists { .. } => self.finds(now, found).is_some(),
            Self::InputAxisExists {
                id,
                negative,
                positive,
            } => now.actions.get(id).is_some_and(|action| {
                let (less, more) = (negative, positive);
                matches!(&action.kind, ActionKind::Axis1d { negative, positive, .. }
                    if negative.contains(less) && positive.contains(more))
            }),
            Self::Playing => now.playing,
            Self::Stopped => now.stopped,
            Self::Saved => now.path.is_some() && !now.dirty,
        }
    }
}

impl Step {
    /// The Input Action it waits for.
    pub(super) fn action(&self) -> Option<&str> {
        self.done.iter().find_map(|condition| match condition {
            Condition::InputAxisExists { id, .. } => Some(id.as_str()),
            _ => None,
        })
    }

    /// The text and the controls of the way there is now: an Input Action
    /// that the project has is edited, as its ID cannot be given again.
    pub(super) fn way(&self, actions: &ActionMap) -> (&str, &[Control]) {
        let taken = self.action().is_some_and(|id| actions.contains_key(id));
        match &self.existing {
            Some(way) if taken => (&way.text, &way.target),
            _ => (&self.text, &self.target),
        }
    }

    /// The object of this step that is kept as `name`.
    pub(super) fn kept(&self, name: &str) -> Option<&Object> {
        let mut objects = self.done.iter().filter_map(Condition::object);
        objects.find(|object| matches!(object, Object::FoundOr { found, .. } if found == name))
    }

    pub(super) fn is_done(&self, now: &Snapshot, found: &Found) -> bool {
        self.done
            .iter()
            .all(|condition| condition.holds(now, found))
    }

    /// Project Settings is on the way to what the step asks for, or to close.
    pub(super) fn uses_settings(&self) -> bool {
        [Text::LabelProjectSettings, Text::ProjectSettingsClose]
            .map(Control::Label)
            .iter()
            .any(|label| self.target.contains(label))
    }

    /// The Inspector is on the way to what the step asks for.
    pub(super) fn uses_inspector(&self) -> bool {
        self.target.contains(&Control::Panel(Pane::Inspector))
    }

    /// The first number that is not what the step asks for.
    pub(super) fn open_field(&self, now: &Snapshot, found: &Found) -> Option<Field> {
        self.done.iter().find_map(|condition| match condition {
            Condition::FieldEquals { field, .. } | Condition::FieldDiffers { field, .. } => {
                (!condition.holds(now, found)).then_some(*field)
            }
            _ => None,
        })
    }

    /// The name and ID of what this step found, once it has.
    pub(super) fn found(&self, now: &Snapshot, found: &Found) -> Option<(String, String)> {
        let id = self.done[0].finds(now, found)?;
        Some((self.finds.clone()?, id.to_owned()))
    }
}

/// What is new since the last look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    None,
    Edit,
    /// Another scene is open, or the project's assets have just loaded.
    Elsewhere,
}

/// Tells when the editor has changed in a way a condition can see, so a step
/// is not looked at again on every frame.
#[derive(Default)]
pub(super) struct Watch {
    seen: Option<Seen>,
}

struct Seen {
    path: Option<PathBuf>,
    revision: u64,
    dirty: bool,
    selection: HashSet<String>,
    assets: Option<AssetStateIdentity>,
    actions: ActionMap,
    playing: bool,
    stopped: bool,
    tick: Option<(RunKey, u64)>,
}

impl Watch {
    /// What is new since the last call. The first call says another scene.
    pub(super) fn changed(&mut self, now: &Snapshot) -> Change {
        let assets = now.assets.map(AssetStore::state_identity);
        let tick = now.run.map(|run| (run.key, run.tick));
        if self.seen.as_ref().is_some_and(|seen| {
            seen.path.as_deref() == now.path
                && seen.revision == now.revision
                && seen.dirty == now.dirty
                && seen.assets == assets
                && seen.playing == now.playing
                && seen.stopped == now.stopped
                && seen.tick == tick
                && seen.selection == *now.selection
                && seen.actions == *now.actions
        }) {
            return Change::None;
        }
        let same_place = self.seen.as_ref().is_some_and(|seen| {
            seen.path.as_deref() == now.path && seen.assets.is_some() == assets.is_some()
        });
        self.seen = Some(Seen {
            path: now.path.map(Path::to_owned),
            revision: now.revision,
            dirty: now.dirty,
            selection: now.selection.clone(),
            assets,
            actions: now.actions.clone(),
            playing: now.playing,
            stopped: now.stopped,
            tick,
        });
        if same_place {
            Change::Edit
        } else {
            Change::Elsewhere
        }
    }
}
