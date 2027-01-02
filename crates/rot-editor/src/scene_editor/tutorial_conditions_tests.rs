use super::conditions::*;
use super::*;
use crate::scene_editor::{
    component_workspace::ComponentWorkspace, project_picker::templates::Template,
};
use crate::workspace::Action;
use rot_assets::AssetStore;
use rot_scene::{
    component_scene::{ComponentInstance, ComponentScene, ComponentSession, ObjectNode},
    input::ActionMap,
    Transform,
};
use serde_json::{json, Value};
use std::path::PathBuf;

const STARTER: &str = include_str!("../../assets/walk_controller.lua");

/// What a snapshot borrows, on a new Basic 3D project.
pub(super) struct Desk {
    folder: tempfile::TempDir,
    /// The scene that is open.
    pub(super) file: PathBuf,
    pub(super) scene: ComponentScene,
    pub(super) selection: HashSet<String>,
    assets: AssetStore,
    assets_loaded: bool,
    revision: u64,
    actions: ActionMap,
    pub(super) dirty: bool,
    /// Where the objects of a running game are.
    pub(super) run: Option<Vec<Transform>>,
    /// Play is about to restart, or a Stop is on its way.
    between_runs: bool,
}

impl Desk {
    pub(super) fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("main.scene.json");
        Template::Basic3d.save_new(&path).unwrap();
        let scene = ComponentSession::open(&path).unwrap().into_scene();
        let assets = AssetStore::open(folder.path()).unwrap();
        Self {
            folder,
            file: path,
            scene,
            selection: HashSet::new(),
            assets,
            assets_loaded: true,
            revision: 0,
            actions: ActionMap::new(),
            dirty: false,
            run: None,
            between_runs: false,
        }
    }

    pub(super) fn snapshot(&self) -> Snapshot<'_> {
        Snapshot {
            file: &self.file,
            path: Some(&self.file),
            scene: &self.scene,
            revision: self.revision,
            dirty: self.dirty,
            selection: &self.selection,
            assets: self.assets_loaded.then_some(&self.assets),
            actions: &self.actions,
            playing: self.run.is_some(),
            stopped: self.run.is_none() && !self.between_runs,
            run: self.run.as_deref().map(|transforms| Run {
                key: Default::default(),
                tick: 0,
                scene: &self.scene,
                transforms,
            }),
        }
    }

    pub(super) fn object(&mut self, name: &str) -> &mut ObjectNode {
        let mut objects = self.scene.objects.iter_mut();
        objects.find(|object| object.name == name).unwrap()
    }

    /// Count on as the editor does after an edit of `scene`.
    pub(super) fn edited(&mut self) {
        self.revision += 1;
    }

    pub(super) fn unload_assets(&mut self) {
        self.assets_loaded = false;
    }

    pub(super) fn load_assets_with_walk(&mut self) {
        self.script("walk", STARTER);
        self.assets_loaded = true;
    }

    fn holds(&self, condition: Value) -> bool {
        self.holds_for(condition, &Found::new())
    }

    fn holds_for(&self, condition: Value, found: &Found) -> bool {
        let condition: Condition = serde_json::from_value(condition).unwrap();
        condition.holds(&self.snapshot(), found)
    }

    fn script(&mut self, id: &str, text: &str) {
        let file = format!("{id}.lua");
        std::fs::write(self.folder.path().join(&file), text).unwrap();
        self.assets.import(id, &file).unwrap();
    }
}

pub(super) fn component(value: Value) -> ComponentInstance {
    serde_json::from_value(value).unwrap()
}

fn cube() -> Value {
    json!({"named": "Cube"})
}

#[test]
fn a_selected_object_is_the_only_one_selected() {
    let mut desk = Desk::new();
    let selected = || json!({"selected": {"object": cube()}});
    assert!(!desk.holds(selected()));
    let ground = desk.object("Ground").id.clone();
    let cube = desk.object("Cube").id.clone();
    desk.selection = HashSet::from([ground.clone()]);
    assert!(!desk.holds(selected()));
    desk.selection = HashSet::from([cube.clone()]);
    assert!(desk.holds(selected()));
    desk.selection.insert(ground);
    assert!(!desk.holds(selected()));
}

#[test]
fn a_component_counts_while_it_is_on_and_of_the_right_kind() {
    let mut desk = Desk::new();
    let has = |part: &str| json!({"has_component": {"object": cube(), "component": part}});
    for (part, value, off) in [
        (
            "character_controller",
            json!({"id": "a", "enabled": true, "type": "character_controller"}),
            json!({"id": "a", "enabled": false, "type": "character_controller"}),
        ),
        (
            "solid_collider",
            json!({"id": "b", "enabled": true, "type": "collider", "role": "blocker",
                "offset": [0.0, 0.0, 0.0],
                "shape": {"type": "box", "half_extents": [0.5, 0.5, 0.5]}}),
            json!({"id": "b", "enabled": true, "type": "collider", "role": "sensor",
                "offset": [0.0, 0.0, 0.0],
                "shape": {"type": "box", "half_extents": [0.5, 0.5, 0.5]}}),
        ),
    ] {
        assert!(!desk.holds(has(part)), "{part}");
        desk.object("Cube").components.push(component(off));
        assert!(!desk.holds(has(part)), "{part}");
        desk.object("Cube").components.pop();
        desk.object("Cube").components.push(component(value));
        assert!(desk.holds(has(part)), "{part}");
    }
}

#[test]
fn a_script_counts_when_it_came_from_the_starter() {
    assert!(STARTER.contains(WALK_MARK));
    let mut desk = Desk::new();
    let exists = || json!({"asset_exists": {"starter": "walk"}});
    let attached = || json!({"has_component": {"object": cube(), "component": "walk_script"}});
    let attach = |desk: &mut Desk, source: &str| {
        let object = desk.object("Cube");
        object.components.retain(|part| part.id != "script");
        let id = object.id.clone();
        object.components.push(component(json!({
            "id": "script", "enabled": true, "type": "script", "source_kind": "asset",
            "binding": {"object_id": id, "enabled": true, "source_id": source, "properties": {}}
        })));
    };
    desk.script("other", "return {}\n");
    assert!(!desk.holds(exists()));
    attach(&mut desk, "other");
    assert!(!desk.holds(attached()));
    // Its creator has changed the speed.
    desk.script("walk", &STARTER.replace("speed = 3.0", "speed = 5.0"));
    assert!(desk.holds(exists()));
    assert!(!desk.holds(attached()));
    attach(&mut desk, "walk");
    assert!(desk.holds(attached()));
}

#[test]
fn a_field_equals_or_differs() {
    let mut desk = Desk::new();
    let object = desk.object("Cube");
    object.transform.translation = [9.0, 0.55, 9.0];
    object.transform.scale = [0.4, 9.0, 0.3];
    object.components.push(component(json!({
        "id": "controller", "enabled": true, "type": "character_controller",
        "radius": 0.25, "height": 1.2
    })));
    for (field, value) in [
        ("position_y", 0.55),
        ("scale_x", 0.4),
        ("scale_z", 0.3),
        ("controller_radius", 0.25),
        ("controller_height", 1.2),
    ] {
        let of = |value: f64| json!({"object": cube(), "field": field, "value": value});
        assert!(desk.holds(json!({"field_equals": of(value)})), "{field}");
        assert!(!desk.holds(json!({"field_differs": of(value)})), "{field}");
        assert!(
            !desk.holds(json!({"field_equals": of(value + 0.01)})),
            "{field}"
        );
        assert!(
            desk.holds(json!({"field_differs": of(value + 0.01)})),
            "{field}"
        );
    }
    // Without the component there is no value to compare.
    desk.object("Cube").components.pop();
    let of = json!({"object": cube(), "field": "controller_radius", "value": 0.25});
    assert!(!desk.holds(json!({"field_equals": of})));
    assert!(!desk.holds(json!({"field_differs": of})));
}

#[test]
fn an_input_axis_needs_the_keys_the_step_names() {
    let mut desk = Desk::new();
    let exists =
        || json!({"input_axis_exists": {"id": "move_x", "negative": "a", "positive": "d"}});
    assert!(!desk.holds(exists()));
    for (kind, counts) in [
        (json!({"type": "button", "keys": ["a"]}), false),
        (
            json!({"type": "axis1d", "negative": ["a"], "positive": []}),
            false,
        ),
        (
            json!({"type": "axis1d", "negative": ["a"], "positive": ["d"]}),
            true,
        ),
        // The keys that Add Key offers, and the right ones turned round.
        (
            json!({"type": "axis1d", "negative": ["a"], "positive": ["b"]}),
            false,
        ),
        (
            json!({"type": "axis1d", "negative": ["d"], "positive": ["a"]}),
            false,
        ),
        (
            json!({"type": "axis1d", "negative": ["arrow_left", "a"], "positive": ["arrow_right", "d"]}),
            true,
        ),
    ] {
        let action = json!({"move_x": {"kind": kind}});
        desk.actions = serde_json::from_value(action.clone()).unwrap();
        assert_eq!(desk.holds(exists()), counts, "{action}");
    }
}

#[test]
fn play_saving_and_walking_are_seen() {
    let mut desk = Desk::new();
    let moved = || json!({"moved": {"object": cube(), "distance": 1.0}});
    assert!(desk.holds(json!("stopped")) && !desk.holds(json!("playing")));
    let mut watch = Watch::default();
    watch.changed(&desk.snapshot());
    desk.between_runs = true;
    assert!(!desk.holds(json!("stopped")) && !desk.holds(json!("playing")));
    // The end of a Stop is seen, though nothing else changes.
    assert_eq!(watch.changed(&desk.snapshot()), Change::Edit);
    desk.between_runs = false;
    assert_eq!(watch.changed(&desk.snapshot()), Change::Edit);
    assert!(!desk.holds(moved()));
    let index = {
        let mut objects = desk.scene.objects.iter();
        objects.position(|object| object.name == "Cube").unwrap()
    };
    let start: Vec<_> = desk
        .scene
        .objects
        .iter()
        .map(|node| node.transform.clone())
        .collect();
    for (by, far) in [
        ([0.0, 0.0, 0.0], false),
        ([0.0, -5.0, 0.0], false),
        ([0.5, 0.0, -0.5], false),
        ([0.8, 0.0, -0.8], true),
    ] {
        let mut now = start.clone();
        for (at, by) in now[index].translation.iter_mut().zip(by) {
            *at += by;
        }
        desk.run = Some(now);
        assert_eq!(desk.holds(moved()), far, "{by:?}");
    }
    assert!(desk.holds(json!("playing")) && !desk.holds(json!("stopped")));

    assert!(desk.holds(json!("saved")));
    desk.dirty = true;
    assert!(!desk.holds(json!("saved")));
}

/// A step keeps the ID of its object, so a new name changes nothing. Of two
/// objects with one name, the one that meets the condition is found.
#[test]
fn a_found_object_may_be_renamed() {
    let mut desk = Desk::new();
    let mut second = desk.object("Cube").clone();
    second.id = "second".into();
    desk.scene.objects.push(second);
    desk.selection = HashSet::from(["second".to_owned()]);
    let select = &WALK.steps[0];
    let mut found = Found::new();
    found.extend(select.found(&desk.snapshot(), &found));
    assert_eq!(found["cube"], "second");

    let object = desk.scene.objects.last_mut().unwrap();
    object.name = "Hero".into();
    object.components.push(component(
        json!({"id": "a", "enabled": true, "type": "character_controller"}),
    ));
    let on = |object: Value| json!({"has_component": {"object": object, "component": "character_controller"}});
    assert!(desk.holds_for(on(json!({"found": "cube"})), &found));
    assert!(!desk.holds_for(on(cube()), &found));
    desk.scene.objects.pop();
    assert!(!desk.holds_for(on(json!({"found": "cube"})), &found));
}

/// The editor's own state, as its commands change it.
#[test]
fn a_step_is_looked_at_again_only_after_a_change() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("main.scene.json");
    Template::Basic3d.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    let mut watch = Watch::default();
    let mut changed = |editor: &ComponentWorkspace| {
        let change = watch.changed(&editor.tutorial_snapshot());
        let again = watch.changed(&editor.tutorial_snapshot());
        assert_eq!(again, Change::None);
        change != Change::None
    };
    assert!(changed(&editor));
    assert!(!changed(&editor));

    let select = &WALK.steps[0];
    let done =
        |editor: &ComponentWorkspace| select.is_done(&editor.tutorial_snapshot(), &Found::new());
    assert!(!done(&editor));
    let cube = {
        let mut objects = editor.session.scene().objects.iter();
        objects
            .find(|object| object.name == "Cube")
            .unwrap()
            .id
            .clone()
    };
    editor.select(Some(cube));
    assert!(changed(&editor) && done(&editor));

    let saved = Condition::Saved;
    let is_saved =
        |editor: &ComponentWorkspace| saved.holds(&editor.tutorial_snapshot(), &Found::new());
    assert!(is_saved(&editor));
    editor.command(Action::CreateCube);
    assert!(changed(&editor) && !is_saved(&editor));
    editor.command(Action::Undo);
    assert!(changed(&editor));
    editor.command(Action::CreateCube);
    assert!(changed(&editor));
    editor.command(Action::Save);
    assert!(changed(&editor) && is_saved(&editor));

    editor.assets = Some(AssetStore::open(folder.path()).unwrap());
    assert!(changed(&editor));
    editor.input_action_map =
        serde_json::from_value(json!({"move_x": {"kind": {"type": "button", "keys": ["a"]}}}))
            .unwrap();
    assert!(changed(&editor));
    assert!(!changed(&editor));
}
