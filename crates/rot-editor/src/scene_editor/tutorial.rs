//! **Help → Tutorials**: steps a creator follows in the open project.
//!
//! A tutorial is a file in `assets/tutorials/`, embedded in the editor. Its
//! sentences live in that file. A label of the editor in a sentence is its
//! key in the string table, as in `Choose {ComponentAdd}.`, so a label that
//! is renamed changes in the tutorial too.

use super::component_dock::Pane;
use crate::strings::Text;
use rot_scene::input::InputKey;
use serde::{de::Error, Deserialize, Deserializer};
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

#[path = "tutorial_conditions.rs"]
mod conditions;
#[cfg(test)]
#[path = "tutorial_conditions_tests.rs"]
mod conditions_tests;
#[cfg(test)]
#[path = "tutorial_finish_tests.rs"]
mod finish_tests;
#[path = "tutorial_pane.rs"]
mod pane;
#[cfg(test)]
#[path = "tutorial_pane_tests.rs"]
mod pane_tests;
#[path = "tutorial_pointing.rs"]
mod pointing;
#[cfg(test)]
#[path = "tutorial_pointing_tests.rs"]
mod pointing_tests;
#[path = "tutorial_progress.rs"]
mod progress;
pub(crate) use pointing::{
    mark, mark_action, mark_choice, mark_field, mark_form, mark_script, wanted_axis, WantedAxis,
};
pub(super) use pointing::{mark_lock, mark_pane, mark_row, mark_tab};
pub(super) use progress::Progress;
#[cfg(test)]
#[path = "tutorial_progress_tests.rs"]
mod progress_tests;
#[cfg(test)]
#[path = "tutorial_scene_tests.rs"]
mod scene_tests;
#[cfg(test)]
#[path = "tutorial_tests.rs"]
mod tests;

/// How a text names a found asset, before its name and a `}`.
const ASSET: &str = "{asset:";
/// As [`ASSET`], for the object of a step that keeps what it found.
const OBJECT: &str = "{object:";

/// Longest text of a step as the panel shows it, in characters.
const TEXT_LIMIT: usize = 240;

/// **Make a Cube Walk**, for a new Basic 3D project.
static WALK: LazyLock<Tutorial> = LazyLock::new(|| {
    Tutorial::read(include_str!("../../assets/tutorials/walk.json"))
        .expect("the embedded walk tutorial is valid")
});

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Tutorial {
    id: String,
    title: String,
    steps: Vec<Step>,
    /// Where to go on at the end.
    next: Vec<Lead>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lead {
    title: String,
    /// A page of the documentation and a heading of it, or another file of
    /// the repository, which opens in the browser.
    guide: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    id: String,
    title: String,
    /// What to do, with the editor's labels filled in. `{asset:NAME}` stands
    /// for a found asset as the editor lists it now, and `{object:NAME}` for
    /// the name this step's object has now.
    #[serde(deserialize_with = "sentences")]
    text: String,
    /// The controls on the way, in order. The last one on screen is outlined.
    target: Vec<Control>,
    /// What to do instead once the project has the step's Input Action.
    existing: Option<Way>,
    /// The step is done when all of these hold.
    done: Vec<Condition>,
    /// What later steps call the object or asset its first condition found.
    finds: Option<String>,
    /// A guide page and a heading of it, as in `docs/guide/physics.md#joints`.
    guide: Option<String>,
}

/// Another way to do a step.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Way {
    #[serde(deserialize_with = "sentences")]
    text: String,
    target: Vec<Control>,
}

/// A place on the way to what a step asks for.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Control {
    Panel(Pane),
    /// The button, menu or field with this label.
    Label(#[serde(deserialize_with = "label")] Text),
    /// The object's row in the Hierarchy.
    Row(Object),
    /// The found asset in the list of Choose Script.
    Asset(String),
    /// **Edit** of the Input Action with this ID.
    EditAction(String),
    /// What the form of the step's Input Action lacks, and then Apply Action.
    ActionForm,
    /// The first number the step sets that is not right yet.
    OpenField,
}

impl Control {
    /// The ID of the Input Action whose Edit button it is.
    fn action(&self) -> Option<&str> {
        match self {
            Self::EditAction(id) => Some(id),
            _ => None,
        }
    }

    fn row(&self) -> Option<&Object> {
        match self {
            Self::Row(object) => Some(object),
            Self::Panel(_)
            | Self::Label(_)
            | Self::Asset(_)
            | Self::EditAction(_)
            | Self::ActionForm
            | Self::OpenField => None,
        }
    }
}

/// An object of the open scene.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Object {
    /// The object with this name.
    Named(String),
    /// The object an earlier step found, whatever its name is now.
    Found(String),
    /// The object this step found before, while the scene has it, or else the
    /// one with this name.
    FoundOr { found: String, named: String },
}

impl Object {
    /// The name it has in the template, if that can be what is meant.
    fn template_name(&self) -> Option<&str> {
        match self {
            Self::Named(name) | Self::FoundOr { named: name, .. } => Some(name),
            Self::Found(_) => None,
        }
    }
}

/// What a step waits for.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Condition {
    Selected {
        object: Object,
    },
    HasComponent {
        object: Object,
        component: Part,
    },
    FieldEquals {
        object: Object,
        field: Field,
        value: f32,
    },
    FieldDiffers {
        object: Object,
        field: Field,
        value: f32,
    },
    AssetExists {
        starter: Starter,
    },
    /// An Input Action of kind Axis with these keys among its own.
    InputAxisExists {
        id: String,
        negative: InputKey,
        positive: InputKey,
    },
    Playing,
    Stopped,
    /// The object is this far along the ground, in metres, from where Play
    /// started it. A fall does not count.
    Moved {
        object: Object,
        distance: f32,
    },
    Saved,
}

/// A component as a tutorial needs it: one that is switched off does not count.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Part {
    CharacterController,
    /// A Collider with the role Blocker.
    SolidCollider,
    /// A Script that runs a file made from the Walk Controller starter.
    WalkScript,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Field {
    PositionY,
    ScaleX,
    ScaleZ,
    ControllerRadius,
    ControllerHeight,
}

impl Field {
    /// Its label in the Inspector, and which of X, Y and Z it is.
    fn control(self) -> (Text, Option<usize>) {
        match self {
            Self::PositionY => (Text::ComponentPosition, Some(1)),
            Self::ScaleX => (Text::ComponentScale, Some(0)),
            Self::ScaleZ => (Text::ComponentScale, Some(2)),
            Self::ControllerRadius => (Text::ComponentRadius, None),
            Self::ControllerHeight => (Text::ComponentHeight, None),
        }
    }
}

/// A file the Assets menu creates.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Starter {
    Walk,
}

impl Condition {
    /// The object the condition is about.
    fn object(&self) -> Option<&Object> {
        match self {
            Self::Selected { object }
            | Self::HasComponent { object, .. }
            | Self::FieldEquals { object, .. }
            | Self::FieldDiffers { object, .. }
            | Self::Moved { object, .. } => Some(object),
            Self::AssetExists { .. }
            | Self::InputAxisExists { .. }
            | Self::Playing
            | Self::Stopped
            | Self::Saved => None,
        }
    }
}

impl Tutorial {
    /// Read a tutorial file, or say what is wrong with it.
    fn read(file: &str) -> Result<Self, String> {
        let tutorial: Self = serde_json::from_str(file).map_err(|error| error.to_string())?;
        if tutorial.steps.is_empty() {
            return Err("a tutorial needs a step".into());
        }
        let mut ids = HashSet::new();
        // Whether each name is that of an asset.
        let mut found = HashMap::new();
        for step in &tutorial.steps {
            let refuse = |what: &str| Err(format!("step {}: {what}", step.id));
            if !ids.insert(&step.id) {
                return refuse("another step has this id");
            }
            if step.target.is_empty() {
                return refuse("it has no target");
            }
            if step.done.is_empty() {
                return refuse("nothing says when it is done");
            }
            let other = step.existing.as_ref();
            let texts = [Some(&step.text), other.map(|way| &way.text)];
            for text in texts.into_iter().flatten() {
                let length = text.chars().count();
                if length > TEXT_LIMIT {
                    return refuse(&format!("its text has {length} characters"));
                }
            }
            if let Some(way) = other {
                if way.target.is_empty() {
                    return refuse("it has no target");
                }
                if step.action().is_none() {
                    return refuse("it waits for no Input Action that can exist");
                }
            }
            let controls = step
                .target
                .iter()
                .chain(other.iter().flat_map(|way| &way.target));
            let mut forms = controls.clone();
            if forms.any(|control| *control == Control::ActionForm) && step.action().is_none() {
                return refuse("it points at a form and waits for no Input Action");
            }
            for id in controls.filter_map(Control::action) {
                if step.action() != Some(id) {
                    return refuse(&format!("it edits {id} and does not wait for it"));
                }
            }
            let fields = |done: &Condition| {
                matches!(
                    done,
                    Condition::FieldEquals { .. } | Condition::FieldDiffers { .. }
                )
            };
            if step.target.contains(&Control::OpenField) && !step.done.iter().any(fields) {
                return refuse("it points at a field and sets none");
            }
            let rows = step.target.iter().filter_map(Control::row);
            for object in step.done.iter().filter_map(Condition::object).chain(rows) {
                if let Object::Found(name) = object {
                    if found.get(name.as_str()) != Some(&false) {
                        return refuse(&format!("no earlier step finds {name}"));
                    }
                }
                if let Object::FoundOr { found: name, .. } = object {
                    if step.finds.as_ref() != Some(name) {
                        return refuse(&format!("it does not find {name} itself"));
                    }
                }
            }
            for rest in step.text.split(OBJECT).skip(1) {
                let name = rest.split('}').next().unwrap_or_default();
                if step.kept(name).is_none() {
                    return refuse(&format!("it has no object {name}"));
                }
            }
            let listed = step.target.iter().filter_map(|control| match control {
                Control::Asset(name) => Some(name.as_str()),
                _ => None,
            });
            let named = step.text.split(ASSET).skip(1);
            let named = named.map(|rest| rest.split('}').next().unwrap_or_default());
            for name in listed.chain(named) {
                if found.get(name) != Some(&true) {
                    return refuse(&format!("no earlier step finds the asset {name}"));
                }
            }
            if let Some(name) = &step.finds {
                let asset = matches!(step.done[0], Condition::AssetExists { .. });
                if step.done[0].object().is_none() && !asset {
                    return refuse("its first condition has no object to find");
                }
                if found.insert(name.as_str(), asset).is_some() {
                    return refuse(&format!("an earlier step finds {name}"));
                }
            }
        }
        Ok(tutorial)
    }
}

/// The string table's key of this name.
fn text_key(name: &str) -> Option<Text> {
    static KEYS: LazyLock<HashMap<String, Text>> = LazyLock::new(|| {
        let keys = Text::ALL.iter();
        keys.map(|key| (format!("{key:?}"), *key)).collect()
    });
    KEYS.get(name).copied()
}

fn label<'de, D: Deserializer<'de>>(from: D) -> Result<Text, D::Error> {
    let name = String::deserialize(from)?;
    text_key(&name).ok_or_else(|| D::Error::custom(format!("no label {name}")))
}

fn sentences<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    fill_labels(&String::deserialize(from)?).map_err(D::Error::custom)
}

/// `text` with each `{Key}` replaced by that label. A label's own `…` is left
/// out, as it would end up inside a sentence.
fn fill_labels(text: &str) -> Result<String, String> {
    let mut filled = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        let (name, after) = after.split_once('}').ok_or("a { has no }")?;
        if name.starts_with(&ASSET[1..]) || name.starts_with(&OBJECT[1..]) {
            filled.push_str(before);
            filled.push_str(&format!("{{{name}}}"));
            rest = after;
            continue;
        }
        let key = text_key(name).ok_or_else(|| format!("no label {name}"))?;
        filled.push_str(before);
        filled.push_str(key.plain().trim_end_matches('…'));
        rest = after;
    }
    filled.push_str(rest);
    Ok(filled)
}
