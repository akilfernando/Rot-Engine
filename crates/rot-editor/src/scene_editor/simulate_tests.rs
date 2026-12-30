//! Simulate and Apply to Scene for several objects (P5B-298): the workspace
//! as egui draws it, with the Play worker running.
use super::open_scenes::tests::project;
use super::*;
use crate::behavior_worker::Frame;
use rot_render::CameraState;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ComponentSession, ObjectNode, ScriptFile,
};
use rot_scene::{Scene, Session};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const VIEW: CameraState = CameraState {
    target: [0.0, 2.0, 0.0],
    yaw: 0.4,
    pitch: 0.4,
    distance: 14.0,
    orthographic: false,
};

fn part(value: Value) -> ComponentInstance {
    serde_json::from_value(value).unwrap()
}

fn node(id: &str, parent: Option<&str>, at: [f32; 3], parts: Vec<Value>) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: parent.map(Into::into),
        transform: Transform {
            translation: at,
            ..Transform::default()
        },
        components: parts.into_iter().map(part).collect(),
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
    }
}

fn collider(id: &str) -> Value {
    json!({"id": format!("{id}-collider"), "enabled": true, "type": "collider",
        "role": "blocker", "offset": [0.0, 0.0, 0.0],
        "shape": {"type": "box", "half_extents": [0.5, 0.5, 0.5]}})
}

/// A cube that falls.
fn crate_at(id: &str, parent: Option<&str>, at: [f32; 3]) -> ObjectNode {
    let mut object = node(
        id,
        parent,
        at,
        vec![
            collider(id),
            json!({"id": format!("{id}-body"), "enabled": true, "type": "rigid_body",
                "body_type": "dynamic", "mass": 1.0}),
        ],
    );
    object.components.push(ComponentInstance {
        id: format!("{id}-mesh"),
        enabled: true,
        kind: Component::MeshRenderer {
            geometry: rot_scene::component_scene::Geometry::Cube,
            tint: [1.0; 4],
            material: None,
            lod_levels: Vec::new(),
            cross_fade: false,
            shapes: Default::default(),
            cast_shadows: Default::default(),
            is_static: false,
        },
    });
    object
}

fn floor() -> ObjectNode {
    let mut floor = node("floor", None, [0.0, -0.5, 0.0], vec![collider("floor")]);
    floor.transform.scale = [40.0, 1.0, 40.0];
    floor
}

fn script(id: &str) -> Value {
    json!({"id": format!("{id}-script"), "enabled": true, "type": "script",
        "binding": {"object_id": id, "enabled": true, "source_id": "script", "properties": {}}})
}

/// An editor on `objects`, where `text` is the Script asset `script`.
struct Rig {
    folder: tempfile::TempDir,
    editor: ComponentWorkspace,
    ctx: egui::Context,
    time: f64,
}

impl Rig {
    fn new(objects: Vec<ObjectNode>, text: &str) -> Self {
        let (folder, editor) = project(&["level.scene.json"]);
        let mut rig = Self {
            folder,
            editor,
            ctx: egui::Context::default(),
            time: 0.0,
        };
        crate::editor_theme::configure(&rig.ctx);
        let path = rig.editor.path.clone();
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("level")).unwrap()).unwrap();
        scene.objects = objects;
        scene.script_files.insert(
            "script".into(),
            ScriptFile {
                asset_id: "script".into(),
                path: "Assets/Script.lua".into(),
                text: text.into(),
            },
        );
        std::fs::remove_file(&path).unwrap();
        scene.save_new(&path).unwrap();
        rig.editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        rig.editor
            .adopt_workspace(crate::workspace::Workspace::at_for_test(
                rig.folder.path().join("editor.json"),
            ));
        rig.editor.refresh();
        rig.frame(vec![]);
        rig.editor.view.navigation.camera = Some(VIEW);
        rig.frame(vec![]);
        rig
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 1.0 / 60.0;
        let editor = &mut self.editor;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1000.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, true);
            },
        );
        output.textures_delta.clear();
    }

    fn until(&mut self, what: &str, ready: impl Fn(&ComponentWorkspace) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.frame(vec![]);
            if ready(&self.editor) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "waiting for {what}: {} {:?} {:?}",
                self.editor.runtime.status,
                self.editor.error,
                lines(&self.editor)
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn start(&mut self, action: Action) {
        self.editor.command(action);
        self.until("the run", |editor| {
            editor.runtime.is_playing() && editor.live_inspector_frame().is_some()
        });
    }

    fn stop(&mut self) {
        self.editor.command(Action::Play);
        self.until("Stop", |editor| !editor.runtime.play_view_continues());
    }

    /// The run has gone on by some ticks since now.
    fn run_on(&mut self) {
        let tick = tick(&self.editor);
        self.until("ten more ticks", move |editor| {
            editor.live_inspector_frame().is_some() && self::tick(editor) >= tick + 10
        });
    }

    fn click(&mut self, at: egui::Pos2) {
        self.frame(vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.frame(vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        self.frame(vec![]);
    }

    fn select(&mut self, ids: &[&str]) {
        self.editor.select(None);
        self.editor
            .selection
            .extend(ids.iter().map(|id| (*id).to_owned()));
        self.frame(vec![]);
    }
}

fn tick(editor: &ComponentWorkspace) -> u64 {
    editor
        .runtime
        .displayed_frame()
        .map_or(0, |frame| frame.tick)
}

fn lines(editor: &ComponentWorkspace) -> Vec<String> {
    let entries = editor.console.entries();
    entries.map(|entry| entry.text.clone()).collect()
}

fn said(editor: &ComponentWorkspace, text: &str) -> bool {
    lines(editor).iter().any(|line| line.contains(text))
}

/// Where the running game has `id`, within its parent.
fn live(frame: &Frame, id: &str) -> Option<[f32; 3]> {
    let objects = &frame.component_scene.as_ref()?.objects;
    let index = objects.iter().position(|object| object.id == id)?;
    Some(frame.component_transforms.as_ref()?.get(index)?.translation)
}

fn live_now(editor: &ComponentWorkspace, id: &str) -> Option<[f32; 3]> {
    live(editor.live_inspector_frame()?, id)
}

fn saved(editor: &ComponentWorkspace, id: &str) -> [f32; 3] {
    let objects = &editor.session.scene().objects;
    let object = objects.iter().find(|object| object.id == id).unwrap();
    object.transform.translation
}

/// Says what the game sees of a player.
const PROBE: &str = r#"
return {
    on_start = function(_, _, h)
        h.log("players " .. h.net.play_players .. " pad " .. tostring(h.gamepad_connected()))
        h.save.set("coins", 7)
    end,
    on_update = function(_, _, _, h)
        if h.key_pressed("k") then h.log("a key") end
    end,
    on_click = function(_, _, h) h.log("clicked") end,
}
"#;

/// A key the game's Button does not take, as it takes Space.
fn a_key() -> Vec<egui::Event> {
    [true, false]
        .map(|pressed| egui::Event::Key {
            key: egui::Key::K,
            physical_key: Some(egui::Key::K),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        })
        .into()
}

/// The keyboard, and a click on a Canvas Button, reach the game in Play and
/// not in Simulate, from the same Game view and with the same events.
#[test]
fn keys_and_clicks_reach_the_game_in_play_and_not_in_simulate() {
    let mut rig = Rig::new(
        vec![
            floor(),
            node("probe", None, [0.0; 3], vec![script("probe")]),
        ],
        PROBE,
    );
    rig.editor.command(Action::GameCamera);
    rig.frame(vec![]);
    rig.editor.command(Action::CreateUiButton);
    rig.frame(vec![]);
    let mut button = {
        let objects = &rig.editor.session.scene().objects;
        let found = objects.iter().find(|object| {
            let parts = &object.components;
            parts
                .iter()
                .any(|part| matches!(part.kind, Component::UiButton(_)))
        });
        found.expect("a Canvas Button").clone()
    };
    button.components.push(part(script(&button.id)));
    let revision = rig.editor.session.revision();
    rig.editor.session.put_object(revision, button).unwrap();
    rig.editor.refresh();
    rig.editor.command(Action::SplitSceneAndGame);
    rig.frame(vec![]);

    for (action, reaches) in [(Action::Simulate, false), (Action::Play, true)] {
        rig.editor.console.clear();
        rig.start(action);
        assert_eq!(rig.editor.runtime.simulating(), !reaches);
        rig.run_on();
        let picture = rig.editor.game_view.picture.expect("a Game picture");
        // A Canvas's new Button is in its middle.
        rig.click(picture.center());
        rig.run_on();
        assert_eq!(rig.editor.runtime.input_owned(), reaches, "{action:?}");
        rig.frame(a_key());
        rig.run_on();
        assert_eq!(said(&rig.editor, "clicked"), reaches, "{action:?}");
        assert_eq!(said(&rig.editor, "a key"), reaches, "{action:?}");
        rig.stop();
    }
}

#[test]
fn simulate_stays_in_the_scene_view_where_objects_are_picked_and_watched() {
    let mut rig = Rig::new(vec![floor(), crate_at("box", None, [0.0, 4.0, 0.0])], PROBE);
    let revision = rig.editor.session.revision();
    let bytes = std::fs::read(&rig.editor.path).unwrap();
    // The Game view covers the Scene view when Simulate starts.
    rig.editor.show_pane(Pane::Game, true);
    rig.frame(vec![]);
    let game = rig.editor.live_views.clone();
    rig.start(Action::Simulate);
    rig.frame(vec![]);
    assert!(rig.editor.live_views.contains(&rot_render::ViewKey::Scene));
    assert!(!rig.editor.runtime.input_owned());
    assert!(!rig.editor.runtime.native_play_view());
    rig.until("the box on the floor", |editor| {
        live_now(editor, "box").is_some_and(|at| at[1] < 0.6)
    });

    // The camera is the Scene view's own, and a click picks the box where
    // it has fallen to, not where the scene has it.
    let mut camera = VIEW;
    camera.target = [0.0, 0.5, 0.0];
    camera.distance = 8.0;
    rig.editor.view.navigation.camera = Some(camera);
    rig.frame(vec![]);
    rig.frame(vec![]);
    assert_eq!(rig.editor.view.navigation.camera, Some(camera));
    let tiles = &rig.editor.dock.as_ref().unwrap().tiles;
    let pane = tiles.find_pane(&Pane::Scene).unwrap();
    let center = tiles.rect(pane).unwrap().center();
    rig.click(center);
    assert!(rig.editor.selection.contains("box"));
    assert!(live_now(&rig.editor, "box").unwrap()[1] < 0.6);

    // Nothing is kept unless it is asked for, and the panes go back.
    rig.stop();
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), revision);
    assert_eq!(std::fs::read(&rig.editor.path).unwrap(), bytes);
    assert_eq!(rig.editor.live_views, game);
}

#[test]
fn pause_and_step_work_in_simulate() {
    let mut rig = Rig::new(
        vec![floor(), crate_at("box", None, [0.0, 60.0, 0.0])],
        "return {}",
    );
    rig.start(Action::Simulate);
    rig.run_on();
    rig.editor.command(Action::Pause);
    rig.until("Pause", |editor| {
        editor.runtime.in_play_mode() && !editor.runtime.is_playing()
    });
    // A frame on its way when Pause was taken may still arrive.
    for _ in 0..5 {
        rig.frame(vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    let paused = tick(&rig.editor);
    let height = live_now(&rig.editor, "box").unwrap()[1];
    assert!(rig.editor.runtime.simulating());
    rig.editor.command(Action::Step);
    rig.until("one tick", |editor| tick(editor) == paused + 1);
    assert!(live_now(&rig.editor, "box").unwrap()[1] < height);
    assert!(rig.editor.runtime.simulating());
    rig.editor.command(Action::Pause);
    rig.run_on();
    assert!(rig.editor.runtime.simulating());
    // The command that started it stops it.
    rig.editor.command(Action::Simulate);
    rig.until("Stop", |editor| !editor.runtime.play_view_continues());
    assert!(!rig.editor.runtime.simulating());
}

#[test]
fn a_script_error_ends_simulate_as_it_ends_play() {
    let fails = "local ticks = 0 return {on_update=function() ticks = ticks + 1 \
                 if ticks > 5 then error('The lamp broke') end end}";
    let mut rig = Rig::new(
        vec![node("lamp", None, [0.0; 3], vec![script("lamp")])],
        fails,
    );
    let mut seen = Vec::new();
    for action in [Action::Play, Action::Simulate] {
        rig.editor.command(action);
        rig.until("the error", |editor| editor.runtime.diagnostic.is_some());
        rig.until("the run to end", |editor| !editor.runtime.is_playing());
        let runtime = &rig.editor.runtime;
        let diagnostic = runtime.diagnostic.as_ref().unwrap();
        assert!(diagnostic.message.contains("The lamp broke"));
        seen.push((
            diagnostic.line,
            runtime.in_play_mode(),
            runtime.is_playing(),
            tick(&rig.editor),
        ));
        if rig.editor.runtime.play_view_continues() {
            rig.stop();
        }
        rig.editor.runtime.diagnostic = None;
        rig.frame(vec![]);
    }
    assert_eq!(seen[0], seen[1]);
}

#[test]
fn an_edit_goes_on_in_simulate_and_play_and_simulate_do_not_mix() {
    let mut rig = Rig::new(
        vec![
            floor(),
            node("probe", None, [0.0; 3], vec![script("probe")]),
        ],
        PROBE,
    );
    rig.start(Action::Simulate);
    let run = rig.editor.live_inspector_frame().unwrap().key;
    rig.editor.command(Action::CreateCube);
    rig.until("the restarted run", |editor| {
        editor.runtime.is_playing()
            && editor.live_inspector_frame().is_some_and(|frame| {
                frame.key != run && frame.component_scene.as_ref().unwrap().objects.len() == 3
            })
    });
    assert!(rig.editor.runtime.simulating());
    // An agent's input is refused with its reason.
    let inspect = super::loading_screen_play_tests::runtime(
        &mut rig.editor,
        "behavior_runtime_inspect",
        json!({}),
    );
    assert_eq!(inspect["simulating"], true);
    rig.stop();

    rig.start(Action::Play);
    assert!(!rig.editor.runtime.simulating());
    let run = rig.editor.live_inspector_frame().unwrap().key;
    rig.editor.command(Action::Simulate);
    assert_eq!(
        rig.editor.error.as_deref(),
        Some(Text::SimulateStopPlay.plain())
    );
    rig.run_on();
    assert_eq!(rig.editor.live_inspector_frame().unwrap().key, run);
    rig.stop();
}

/// Sound follows Mute Audio and saves go to the project's Play saves.
#[test]
fn sound_and_saves_go_where_play_sends_them() {
    let mut rig = Rig::new(
        vec![node("probe", None, [0.0; 3], vec![script("probe")])],
        PROBE,
    );
    rig.editor.command(Action::MuteGameAudio);
    rig.start(Action::Simulate);
    assert_eq!(rig.editor.runtime.game_audio_muted_in_play(), Some(true));
    rig.editor.command(Action::MuteGameAudio);
    rig.until("the sound", |editor| {
        editor.runtime.game_audio_muted_in_play() == Some(false)
    });
    rig.run_on();
    rig.stop();
    rig.until("the save", |editor| editor.runtime.play_save_data_idle());
    let folder = rig
        .editor
        .path
        .parent()
        .unwrap()
        .join(".rot-cache/play-saves");
    let save = std::fs::read_to_string(folder.join("default.json")).unwrap();
    assert!(save.contains("coins"), "{save}");
}

/// A cart that falls with a box on it, a box a script destroys and one it
/// makes: Apply to Scene keeps the places of the two that both sides have.
#[test]
fn apply_to_scene_keeps_several_objects_in_one_undo_step() {
    let text = r#"
local ticks = 0
return {on_update = function(_, _, _, h)
    ticks = ticks + 1
    if ticks == 2 then
        h.destroy(h.find("gone"))
        h.spawn(h.find("box"), {translation = {5, 5, 5}, rotation = {0, 0, 0}, scale = {1, 1, 1}})
    end
end}
"#;
    let mut rig = Rig::new(
        vec![
            floor(),
            // Before the others, so that the game's list moves up by one.
            crate_at("gone", None, [9.0, 1.0, 0.0]),
            node("cart", None, [0.0, 0.0, 2.0], vec![script("cart")]),
            crate_at("box", Some("cart"), [0.0, 3.0, 0.0]),
            crate_at("other", None, [-4.0, 3.0, 0.0]),
            crate_at("second", None, [-8.0, 3.0, 0.0]),
        ],
        text,
    );
    let before = rig.editor.session.scene().clone();
    let disabled = |editor: &ComponentWorkspace| editor.apply_play_values_refusal();
    rig.select(&["box"]);
    assert_eq!(disabled(&rig.editor), Some(Text::ApplyPlayValuesNoPlay));
    rig.start(Action::Simulate);
    rig.until("the boxes on the floor", |editor| {
        let low = |id| live_now(editor, id).is_some_and(|at| at[1] < 0.6);
        low("box") && low("other") && low("second") && live_now(editor, "gone").is_none()
    });
    rig.editor.command(Action::Pause);
    rig.until("Pause", |editor| !editor.runtime.is_playing());
    for _ in 0..5 {
        rig.frame(vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    let frame = rig.editor.live_inspector_frame().unwrap().clone();
    let known: Vec<_> = before.objects.iter().map(|object| &object.id).collect();
    let spawned = {
        let objects = &frame.component_scene.as_ref().unwrap().objects;
        let new = objects.iter().find(|object| !known.contains(&&object.id));
        new.expect("a spawned box").id.clone()
    };

    // One selected object is the button in Play Values: the game's list no
    // longer has it at the same place.
    rig.select(&["other"]);
    let ids = rig.editor.inspected().clone();
    assert!(rig.editor.apply_play_values_of(&ids));
    assert_eq!(saved(&rig.editor, "other"), live(&frame, "other").unwrap());
    let one = rig.editor.session.scene().objects.clone();

    rig.select(&["cart", "box", "second", "gone", &spawned]);
    let revision = rig.editor.session.revision();
    let warnings = rig.editor.console.count(crate::console::Level::Warning);
    rig.editor.command(Action::ApplyPlayValues);
    assert_eq!(rig.editor.error, None);
    assert_ne!(rig.editor.session.revision(), revision);
    assert_eq!(
        rig.editor.console.count(crate::console::Level::Warning),
        warnings + 1
    );
    assert!(said(&rig.editor, "Objects left out: 2."));
    // The place within the parent, as Play Values shows it.
    assert_eq!(saved(&rig.editor, "box"), live(&frame, "box").unwrap());
    assert_eq!(
        saved(&rig.editor, "second"),
        live(&frame, "second").unwrap()
    );
    assert_eq!(saved(&rig.editor, "gone"), [9.0, 1.0, 0.0]);
    let objects = &rig.editor.session.scene().objects;
    assert_eq!(objects.len(), before.objects.len(), "no object was added");
    // The same run goes on: nothing restarted it.
    rig.frame(vec![]);
    assert_eq!(rig.editor.live_inspector_frame().unwrap().key, frame.key);

    let kept = rig.editor.session.scene().objects.clone();
    rig.stop();
    assert_eq!(rig.editor.session.scene().objects, kept, "after Stop");
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene().objects, one, "one step");
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene().objects, before.objects);
    rig.editor.command(Action::Redo);
    rig.editor.command(Action::Redo);
    assert_eq!(rig.editor.session.scene().objects, kept);
}

/// A part of a prefab instance keeps its new place as an override of its
/// own, as an edit in the Inspector makes; the prefab file stays as it is.
#[test]
fn apply_to_scene_makes_an_override_of_a_prefab_part() {
    let mut rig = Rig::new(
        vec![
            floor(),
            node("stack", None, [0.0; 3], vec![]),
            crate_at("top", Some("stack"), [0.0, 3.0, 0.0]),
        ],
        "return {}",
    );
    rig.editor.select(Some("stack".into()));
    rig.editor.save_selection_as_prefab();
    let link = |editor: &ComponentWorkspace| {
        let link = editor.session.scene().prefabs.get("stack");
        serde_json::to_value(link.expect("an instance")).unwrap()
    };
    let linked = link(&rig.editor);
    let asset = linked["asset"].as_str().unwrap().to_owned();
    let file = rig.editor.prefab_files[&asset].bytes.clone();
    rig.start(Action::Simulate);
    rig.until("the box on the floor", |editor| {
        live_now(editor, "top").is_some_and(|at| at[1] < 0.6)
    });
    rig.select(&["top"]);
    rig.editor.command(Action::ApplyPlayValues);
    assert_eq!(rig.editor.error, None);
    assert!(saved(&rig.editor, "top")[1] < 0.6);
    let changed = link(&rig.editor);
    assert_ne!(changed, linked);
    assert!(
        changed["parts"]["top"]["transform_overrides"][0] == "position",
        "an override of the place: {changed}"
    );
    assert_eq!(rig.editor.prefab_files[&asset].bytes.clone(), file);
    rig.stop();
    rig.editor.command(Action::Undo);
    assert_eq!(link(&rig.editor), linked);
}

#[test]
fn a_script_logs_as_in_play_and_the_commands_have_names() {
    // A script's own log still reaches the Console as in Play.
    let mut rig = Rig::new(
        vec![node("probe", None, [0.0; 3], vec![script("probe")])],
        PROBE,
    );
    rig.start(Action::Simulate);
    rig.until("the log", |editor| said(editor, "players 1 pad false"));
    rig.stop();
    assert_eq!(Action::Simulate.label(), "Simulate");
    assert_eq!(Action::ApplyPlayValues.label(), "Apply to Scene");
}
