//! Runtime rows in the Hierarchy (P5B-226): what the running game created,
//! placed under its parents, rebuilt only when the running scene changes.
use super::*;
use rot_scene::component_scene::{
    scene_part, scene_part_key, Component, ComponentInstance, ComponentScene, RuntimePrefab,
    ScriptFile,
};
use rot_scene::{BehaviorBinding, BindingTarget, PropertyValue, Scene, Session, Transform};
use std::collections::BTreeMap;

pub(in crate::scene_editor) fn node(id: &str, name: &str, parent: Option<&str>) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: name.into(),
        enabled: true,
        parent: parent.map(str::to_owned),
        transform: Transform::default(),
        components: Vec::new(),
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
    }
}

fn empty(id: &str) -> ComponentScene {
    ComponentScene::from_legacy(&Session::new(Scene::empty(id)).unwrap()).unwrap()
}

/// Attach `text` to `owner` as an inline script with `properties`.
pub(in crate::scene_editor) fn attach_script(
    scene: &mut ComponentScene,
    owner: &str,
    text: &str,
    properties: BTreeMap<String, PropertyValue>,
) {
    let source = format!("{owner}-source");
    scene.script_files.insert(
        source.clone(),
        ScriptFile {
            asset_id: source.clone(),
            path: format!("Assets/{owner}.lua"),
            text: text.into(),
        },
    );
    let object = scene
        .objects
        .iter_mut()
        .find(|object| object.id == owner)
        .unwrap();
    object.components.push(ComponentInstance {
        id: format!("{owner}-script"),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(owner.into()),
                source_id: source,
                enabled: true,
                properties,
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: Default::default(),
        },
    });
}

/// On frame 1 the loader spawns a Cart prefab (with a Wheel) under itself
/// and loads the room scene at the top level; on frame 3 it destroys the
/// cart.
const LOADER: &str = r#"local cart
return {
    properties = { cart = "prefab", room = "scene" },
    on_update = function(_, props, _, host)
        if host.frame() == 1 then
            cart = host.spawn(props.cart, {
                translation = {7.25, 0, 11.75}, rotation = {0, 0, 0}, scale = {1, 1, 1},
            }, host.self)
            host.load_additive(props.room)
        elseif host.frame() == 3 then
            host.destroy(cart)
        end
    end,
}"#;

/// A scene whose Loader spawns a two-object prefab and loads a two-object
/// room, with an ordinary object after it.
pub(in crate::scene_editor) fn spawning_scene() -> ComponentScene {
    let mut cart = empty("cart");
    cart.objects = vec![
        node("cart-root", "Cart", None),
        node("cart-wheel", "Wheel", Some("cart-root")),
    ];
    let mut room = empty("room");
    room.objects = vec![
        node("floor", "Room Floor", None),
        node("lamp", "Lamp", Some("floor")),
    ];
    let mut scene = empty("yard");
    scene.objects = vec![
        node("loader", "Loader", None),
        node("post", "Post", Some("loader")),
        node("fence", "Fence", None),
    ];
    attach_script(
        &mut scene,
        "loader",
        LOADER,
        BTreeMap::from([
            ("cart".into(), PropertyValue::PrefabRef(Some("cart".into()))),
            (
                "room".into(),
                PropertyValue::SceneRef(Some("room.scene.json".into())),
            ),
        ]),
    );
    scene
        .runtime_prefabs
        .insert("cart".into(), RuntimePrefab::new("cart", cart).unwrap());
    scene.runtime_prefabs.insert(
        scene_part_key("room.scene.json"),
        scene_part("room.scene.json", room).unwrap(),
    );
    scene
}

struct Authored {
    objects: Vec<ObjectNode>,
    rows: Vec<(usize, usize)>,
    collapsed: HashSet<String>,
    layout: u64,
}

impl Authored {
    fn new(objects: Vec<ObjectNode>) -> Self {
        let (rows, _) = super::super::hierarchy_rows(&objects);
        Self {
            objects,
            rows,
            collapsed: HashSet::new(),
            layout: 1,
        }
    }

    fn layout(&self) -> Layout<'_> {
        Layout {
            objects: &self.objects,
            rows: &self.rows,
            visible: None,
            collapsed: &self.collapsed,
            folders: &[],
            deeper: &[],
            revision: 0,
            layout: self.layout,
        }
    }
}

/// Each Hierarchy row as (name, depth, runtime).
fn listed(rows: &RuntimeRows, authored: &Authored) -> Vec<(String, usize, bool)> {
    (0..rows.count(authored.rows.len()))
        .map(|display| match rows.row(display) {
            Row::Authored(row) => {
                let (index, depth) = authored.rows[row];
                (authored.objects[index].name.clone(), depth, false)
            }
            Row::Runtime(shown) => (
                display_name(rows.object(shown).unwrap()).to_owned(),
                rows.shown[shown].depth,
                true,
            ),
            Row::More => (format!("{} more", rows.hidden), 0, false),
            Row::Folder(_) => unreachable!("no folders here"),
        })
        .collect()
}

fn row(name: &str, depth: usize, runtime: bool) -> (String, usize, bool) {
    (name.into(), depth, runtime)
}

#[test]
fn spawned_prefab_and_loaded_scene_rows_sit_under_their_parents_and_go() {
    let scene = spawning_scene();
    let authored = Authored::new(scene.objects.clone());
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    let mut run = engine.reset_component(&scene, 0).unwrap();
    let mut rows = RuntimeRows::default();

    // Before anything is spawned the Hierarchy is the authored list.
    let start = run.component_scene_snapshot().unwrap();
    assert!(rows.update(Some(&start), true, &authored.layout()));
    assert!(!rows.active());
    assert_eq!(rows.count(3), 3);

    engine.step(&mut run).unwrap();
    engine.step(&mut run).unwrap();
    let spawned = run.component_scene_snapshot().unwrap();
    assert!(rows.update(Some(&spawned), true, &authored.layout()));
    assert!(rows.active());
    assert_eq!(
        listed(&rows, &authored),
        [
            row("Loader", 0, false),
            row("Post", 1, false),
            // The cart goes after the Loader's own children.
            row("Cart", 1, true),
            row("Wheel", 2, true),
            row("Fence", 0, false),
            // The loaded room: one root named after its file.
            row("room", 0, true),
            row("Room Floor", 1, true),
            row("Lamp", 2, true),
        ]
    );
    let cart = rows.object(0).unwrap().id.clone();
    assert!(rows.is_runtime(&cart));
    assert!(!rows.is_runtime("loader"));

    // A quiet frame shares the running scene: nothing is rebuilt.
    let rebuilds = rows.rebuilds;
    assert!(!rows.update(Some(&spawned), true, &authored.layout()));
    assert_eq!(rows.rebuilds, rebuilds);

    // Frame 3 destroys the cart: its rows and IDs go.
    engine.step(&mut run).unwrap();
    engine.step(&mut run).unwrap();
    let destroyed = run.component_scene_snapshot().unwrap();
    assert!(rows.update(Some(&destroyed), true, &authored.layout()));
    assert!(!rows.is_runtime(&cart));
    // The scene before it still names the cart, for its on_destroy log.
    let before = rows.previous_scene().expect("the scene before the destroy");
    assert!(before.objects.iter().any(|object| object.id == cart));
    assert_eq!(
        listed(&rows, &authored)
            .into_iter()
            .filter(|(_, _, runtime)| *runtime)
            .map(|(name, _, _)| name)
            .collect::<Vec<_>>(),
        ["room", "Room Floor", "Lamp"]
    );

    // Scene Values lists the authored objects alone; the IDs stay known.
    assert!(rows.update(Some(&destroyed), false, &authored.layout()));
    assert!(!rows.active());
    assert_eq!(rows.count(3), 3);
    assert_eq!(rows.all().len(), 3);

    // Stop: every runtime row goes.
    assert!(rows.update(None, true, &authored.layout()));
    assert!(!rows.active());
    assert!(rows.all().is_empty());
    assert!(!rows.update(None, true, &authored.layout()));
    // The last running scene is kept for the logs Stop writes.
    assert!(Arc::ptr_eq(rows.previous_scene().unwrap(), &destroyed));
}

#[test]
fn a_collapsed_parent_hides_its_runtime_children() {
    let mut authored = Authored::new(vec![
        node("rack", "Rack", None),
        node("shelf", "Shelf", Some("rack")),
    ]);
    let mut running = empty("running");
    running.objects = authored.objects.clone();
    running
        .objects
        .push(node("rot-spawn-1-o0", "Box", Some("rack")));
    let running = Arc::new(running);
    let mut rows = RuntimeRows::default();
    rows.update(Some(&running), true, &authored.layout());
    assert_eq!(
        listed(&rows, &authored),
        [
            row("Rack", 0, false),
            row("Shelf", 1, false),
            row("Box", 1, true)
        ]
    );
    authored.collapsed.insert("rack".into());
    authored.layout += 1;
    let visible = vec![0];
    let layout = Layout {
        visible: Some(&visible),
        ..authored.layout()
    };
    assert!(rows.update(Some(&running), true, &layout));
    assert_eq!(rows.count(1), 1);
    assert_eq!(rows.row(0), Row::Authored(0));
}

#[test]
fn rows_past_two_thousand_are_counted_in_one_row() {
    let authored = Authored::new(vec![node("spawner", "Spawner", None)]);
    let mut running = empty("running");
    running.objects = authored.objects.clone();
    running
        .objects
        .extend((0..2_500).map(|number| node(&format!("rot-spawn-{number}-o0"), "Shot", None)));
    let running = Arc::new(running);
    let mut rows = RuntimeRows::default();
    rows.update(Some(&running), true, &authored.layout());
    assert_eq!(rows.shown.len(), MAX_SHOWN);
    assert_eq!(rows.hidden, 500);
    assert_eq!(rows.count(1), 1 + MAX_SHOWN + 1);
    assert_eq!(rows.row(MAX_SHOWN + 1), Row::More);
    assert_eq!(rows.row(MAX_SHOWN), Row::Runtime(MAX_SHOWN - 1));
    // Every one is still known, for search and selection.
    assert_eq!(rows.all().len(), 2_500);
    assert!(rows.is_runtime("rot-spawn-2499-o0"));
}

/// A Console error from an inline script inside a placed prefab names the
/// object that runs it, not the source ID the placement generated.
#[test]
fn a_placed_prefabs_inline_script_is_named_in_the_console() {
    use rot_scene::component_scene::{ComponentSession, PrefabSource};
    let mut prefab = empty("lamp");
    prefab.objects = vec![
        node("lamp", "Lamp", None),
        node("bulb", "Bulb", Some("lamp")),
    ];
    // An inline script: no file, a generated ID once the prefab is placed.
    prefab.sources.insert(
        "flicker".into(),
        rot_scene::BehaviorSource {
            label: None,
            language_id: rot_behavior::LANGUAGE_ID.into(),
            host_api_version: rot_behavior::HOST_API_VERSION,
            text: "return {update = function(o, p, dt)\n if dt > 0 then local blown = nil + 1 end\n return o\nend}".into(),
        },
    );
    prefab.objects[1].components.push(ComponentInstance {
        id: "bulb-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("bulb".into()),
                source_id: "flicker".into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: Default::default(),
        },
    });
    let source = PrefabSource::from_selection(&prefab, "lamp").unwrap();
    let temporary = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&temporary).unwrap();
    let folder = tempfile::Builder::new()
        .prefix("prefab-console-")
        .tempdir_in(temporary.canonicalize().unwrap())
        .unwrap();
    let path = folder.path().join("street.scene.json");
    empty("street").save_new(&path).unwrap();
    let mut session = ComponentSession::open(&path).unwrap();
    session
        .place_prefab(
            session.revision(),
            "lamp-asset".into(),
            source.content_hash().unwrap(),
            &source,
            "street-lamp",
            Transform::default(),
            None,
        )
        .unwrap();
    let bulb = session
        .scene()
        .objects
        .iter()
        .find(|object| object.name == "Bulb")
        .unwrap()
        .id
        .clone();
    assert_ne!(bulb, "bulb", "the placed part has a generated ID");
    let mut editor = ComponentWorkspace::new(path, session);
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let mut time = 0.0;
    let mut frame = |editor: &mut ComponentWorkspace| {
        time += 0.1;
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                time: Some(time),
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
    };
    frame(&mut editor);
    editor.command(Action::Play);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while editor.console.count(crate::console::Level::Error) == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "the script did not fail"
        );
        frame(&mut editor);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let entries: Vec<_> = editor.console.entries().collect();
    let error = entries
        .iter()
        .find(|entry| entry.level == crate::console::Level::Error)
        .unwrap();
    assert!(!error.text.contains("prefab-"), "{}", error.text);
    assert!(error.text.contains(" Bulb:2: "), "{}", error.text);
    let location = error.location.as_ref().expect("the error has a line");
    assert_eq!(location.path, "Bulb");
    // A log line from the placed Bulb starts with its name too; other IDs
    // stay as they are.
    assert_eq!(editor.console_object_label(&bulb), "Bulb");
    assert_eq!(
        editor.console_object_label("rot-spawn-1-o0"),
        "rot-spawn-1-o0"
    );
    assert_eq!(editor.console_object_label("prefab-gone"), "prefab-gone");
}

/// On frame 1 the Spawner clones the disabled Crate (with its Lid) under
/// itself twice; on frame 4 it destroys the first copy.
const SPAWNER: &str = r#"local first
return {
    on_update = function(_, _, _, host)
        if host.frame() == 1 then
            local pose = {translation = {7.25, 0, 11.75}, rotation = {0, 0, 0}, scale = {1, 1, 1}}
            first = host.spawn(host.find("crate"), pose, host.self)
            host.spawn(host.find("crate"), pose, host.self)
        elseif host.frame() == 4 then
            host.destroy(first)
        end
    end,
}"#;

pub(in crate::scene_editor) struct Play {
    _folder: tempfile::TempDir,
    pub(in crate::scene_editor) editor: ComponentWorkspace,
    ctx: egui::Context,
    time: f64,
}

/// What one editor frame drew: each text with its rectangle, and each
/// accessible node's label and description.
type Drawn = (Vec<(String, egui::Rect)>, Vec<(String, Option<String>)>);

#[path = "component_added_parts_tests.rs"]
mod added_parts_tests;

impl Play {
    pub(in crate::scene_editor) fn new() -> Self {
        Self::with_script(SPAWNER)
    }

    pub(in crate::scene_editor) fn with_script(script: &str) -> Self {
        let temporary = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&temporary).unwrap();
        let folder = tempfile::Builder::new()
            .prefix("runtime-rows-")
            .tempdir_in(temporary.canonicalize().unwrap())
            .unwrap();
        let path = folder.path().join("yard.scene.json");
        let mut scene = empty("yard");
        let mut crate_object = node("crate", "Crate", None);
        crate_object.enabled = false;
        crate_object.components.push(ComponentInstance {
            id: "crate-mesh".into(),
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
        scene.objects = vec![
            node("spawner", "Spawner", None),
            crate_object,
            node("crate-lid", "Lid", Some("crate")),
            node("fence", "Fence", None),
        ];
        attach_script(&mut scene, "spawner", script, BTreeMap::new());
        scene.save_new(&path).unwrap();
        let editor = ComponentWorkspace::new(
            path.clone(),
            rot_scene::component_scene::ComponentSession::open(&path).unwrap(),
        );
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.enable_accesskit();
        let mut play = Self {
            _folder: folder,
            editor,
            ctx,
            time: 0.0,
        };
        play.frame(vec![]);
        play
    }

    pub(in crate::scene_editor) fn frame(&mut self, events: Vec<egui::Event>) -> Drawn {
        self.time += 0.1;
        let editor = &mut self.editor;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
        let texts = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.job.text.clone(),
                    egui::Rect::from_min_size(text.pos, text.galley.size()),
                )),
                _ => None,
            })
            .collect();
        let nodes = output
            .platform_output
            .accesskit_update
            .map(|tree| {
                tree.nodes
                    .into_iter()
                    .filter_map(|(_, node)| {
                        Some((
                            node.label()?.to_owned(),
                            node.description().map(str::to_owned),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        (texts, nodes)
    }

    /// Step Play (Step enters Play paused at tick 1) until the shown frame
    /// reaches `tick`.
    pub(in crate::scene_editor) fn step_to(&mut self, tick: u64) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let mut asked = 0;
        loop {
            let shown = self
                .editor
                .live_inspector_frame()
                .map_or(0, |frame| frame.tick);
            if shown >= tick {
                break;
            }
            if asked <= shown {
                self.editor.command(Action::Step);
                asked = shown + 1;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Play did not reach tick {tick}"
            );
            self.frame(vec![]);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        self.frame(vec![]);
        self.frame(vec![]);
    }

    /// The selected object's ID, when one is selected.
    fn selected(&self) -> Option<&str> {
        assert!(self.editor.selection.len() <= 1);
        self.editor.selection.iter().next().map(String::as_str)
    }

    fn key(&mut self, key: egui::Key) {
        self.frame(vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        self.frame(vec![]);
    }

    pub(in crate::scene_editor) fn click(&mut self, at: egui::Pos2) {
        self.frame(vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        self.frame(vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        self.frame(vec![]);
    }
}

/// The Hierarchy's runtime row tags, top to bottom.
pub(in crate::scene_editor) fn runtime_tags(texts: &[(String, egui::Rect)]) -> Vec<egui::Rect> {
    let mut tags: Vec<_> = texts
        .iter()
        .filter(|(text, rect)| text == Text::HierarchyRuntimeTag.plain() && rect.left() < 400.0)
        .map(|(_, rect)| *rect)
        .collect();
    tags.sort_by(|a, b| a.top().total_cmp(&b.top()));
    tags
}

#[test]
fn runtime_rows_in_play_select_inspect_refuse_edits_and_go() {
    let mut play = Play::new();
    let revision = play.editor.session.revision();
    play.step_to(2);
    assert!(play.editor.runtime_rows.active(), "the spawns are listed");
    let (texts, nodes) = play.frame(vec![]);
    let tags = runtime_tags(&texts);
    // Two copies of the Crate, each with its Lid.
    assert_eq!(tags.len(), 4, "{texts:?}");
    let described = format!(
        "{}. {}",
        Text::HierarchyRuntimeTag.plain(),
        Text::HierarchyRuntimeTip.plain()
    );
    let runtime_nodes: Vec<_> = nodes
        .iter()
        .filter(|(_, description)| description.as_deref() == Some(described.as_str()))
        .map(|(label, _)| label.as_str())
        .collect();
    assert_eq!(runtime_nodes.len(), 4, "{nodes:?}");
    assert!(runtime_nodes.contains(&"Crate") && runtime_nodes.contains(&"Lid"));

    // An agent sees the same objects, with names and parents.
    let report =
        play.editor
            .ai_command("scene", "behavior_runtime_inspect", &serde_json::json!({}))["result"]
            .clone();
    assert_eq!(report["runtime_object_count"], 4, "{report}");
    let listed = report["runtime_objects"].as_array().unwrap();
    let crates: Vec<_> = listed
        .iter()
        .filter(|object| object["name"] == "Crate")
        .collect();
    assert_eq!(crates.len(), 2, "{report}");
    assert!(crates.iter().all(|object| object["parent"] == "spawner"
        && object["id"].as_str().unwrap().starts_with("rot-spawn-")));
    assert!(listed
        .iter()
        .any(|object| object["name"] == "Lid" && object["parent"] == crates[0]["id"]));
    assert!(report["next_runtime_object_offset"].is_null());

    // Click the first copy's name, left of its tag.
    let first = tags[0];
    play.click(egui::pos2(first.left() - 30.0, first.center().y));
    let crate_id = play
        .selected()
        .expect("a runtime row is selected")
        .to_owned();
    assert!(crate_id.starts_with("rot-spawn-"), "{crate_id}");
    let shown = play.editor.runtime_rows.index_of(&crate_id).unwrap();
    let running = play.editor.runtime_rows.scene().unwrap().objects[shown].clone();
    assert_eq!(
        (running.name.as_str(), running.parent.as_deref()),
        ("Crate", Some("spawner"))
    );

    // The Inspector shows its live transform, read-only.
    let (texts, _) = play.frame(vec![]);
    for value in ["7.25", "11.75"] {
        assert!(
            texts
                .iter()
                .any(|(text, rect)| text == value && rect.left() > 640.0),
            "{value}: {texts:?}"
        );
    }

    // The arrow keys move through runtime and authored rows alike.
    play.key(egui::Key::ArrowDown);
    let lid = play.selected().unwrap().to_owned();
    assert!(lid.starts_with("rot-spawn-") && lid != crate_id, "{lid}");
    play.key(egui::Key::ArrowUp);
    assert_eq!(play.selected(), Some(crate_id.as_str()));
    play.key(egui::Key::ArrowUp);
    assert_eq!(play.selected(), Some("spawner"), "Up from the first spawn");
    play.key(egui::Key::ArrowDown);
    assert_eq!(play.selected(), Some(crate_id.as_str()));

    // Frame Selected fits the running copy.
    play.editor.view.aspect = Some(1.5);
    play.editor.command(Action::Frame);
    assert_ne!(
        play.editor.error.as_deref(),
        Some("Choose an object to frame."),
        "a runtime selection can be framed"
    );

    // Rename, duplicate and delete are refused with a message.
    for action in [Action::Rename, Action::Duplicate, Action::Delete] {
        play.editor.error = None;
        play.editor.command(action);
        play.frame(vec![]);
        assert_eq!(
            play.editor.error.as_deref(),
            Some(Text::HierarchyRuntimeRefused.plain()),
            "{action:?}"
        );
        assert!(play.editor.hierarchy_rename.is_none());
    }
    // So is a drag.
    play.editor.error = None;
    let (texts, _) = play.frame(vec![]);
    let row = runtime_tags(&texts)[0];
    let from = egui::pos2(row.left() - 30.0, row.center().y);
    play.frame(vec![
        egui::Event::PointerMoved(from),
        egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    for step in 1..=4 {
        play.frame(vec![egui::Event::PointerMoved(
            from + egui::vec2(0.0, 12.0 * step as f32),
        )]);
    }
    play.frame(vec![egui::Event::PointerButton {
        pos: from + egui::vec2(0.0, 48.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    assert_eq!(
        play.editor.error.as_deref(),
        Some(Text::HierarchyRuntimeRefused.plain())
    );
    assert_eq!(
        play.editor.session.revision(),
        revision,
        "the scene is unchanged"
    );
    assert_eq!(play.editor.session.scene().objects.len(), 4);
    play.editor.error = None;
    play.frame(vec![]);
    play.click(egui::pos2(row.left() - 30.0, row.center().y));
    assert_eq!(play.selected(), Some(crate_id.as_str()));

    // Search finds the spawned copies by name, after the authored Lid, and
    // a type filter narrows them.
    play.editor.hierarchy_search.query = "lid".into();
    play.frame(vec![]);
    let (texts, _) = play.frame(vec![]);
    assert_eq!(play.editor.hierarchy_search.results.len(), 1);
    assert_eq!(play.editor.hierarchy_search.runtime_results.len(), 2);
    let breadcrumb = format!(
        "… / Spawner / Crate · {}",
        Text::HierarchyRuntimeTag.plain()
    );
    let breadcrumb = breadcrumb.trim_start_matches("… / ");
    assert_eq!(
        texts.iter().filter(|(text, _)| text == breadcrumb).count(),
        2,
        "{texts:?}"
    );
    play.editor.hierarchy_search.query = "lid t:script".into();
    play.frame(vec![]);
    assert!(play.editor.hierarchy_search.runtime_results.is_empty());
    play.editor.hierarchy_search.query = "t:mesh".into();
    play.frame(vec![]);
    assert_eq!(play.editor.hierarchy_search.results.len(), 1);
    assert_eq!(play.editor.hierarchy_search.runtime_results.len(), 2);
    play.editor.hierarchy_search.query.clear();
    play.frame(vec![]);
    play.click(egui::pos2(row.left() - 30.0, row.center().y));

    // Frame 4 destroys the selected copy: the selection falls back to nothing.
    play.step_to(5);
    assert!(!play.editor.runtime_rows.is_runtime(&crate_id));
    assert_eq!(play.selected(), None);
    assert!(play.editor.error.is_none(), "{:?}", play.editor.error);
    let (texts, _) = play.frame(vec![]);
    assert_eq!(runtime_tags(&texts).len(), 2, "the other copy stays");

    // Scene Values lists the authored objects alone.
    play.editor.edit_scene_during_play = true;
    play.frame(vec![]);
    let (texts, _) = play.frame(vec![]);
    assert!(runtime_tags(&texts).is_empty());
    play.editor.edit_scene_during_play = false;
    play.frame(vec![]);
    let (texts, _) = play.frame(vec![]);
    let kept = runtime_tags(&texts)[0];
    play.click(egui::pos2(kept.left() - 30.0, kept.center().y));
    assert!(play
        .selected()
        .is_some_and(|id| id.starts_with("rot-spawn-")));

    // Stop: every runtime row and the runtime selection go.
    play.editor.command(Action::Play);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while play.editor.runtime.in_play_mode() {
        assert!(std::time::Instant::now() < deadline, "Play did not stop");
        play.frame(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let (texts, _) = play.frame(vec![]);
    assert!(runtime_tags(&texts).is_empty());
    assert!(!play.editor.runtime_rows.active());
    assert_eq!(play.selected(), None);
    assert!(play.editor.error.is_none(), "{:?}", play.editor.error);
}

/// A log from an object no frame shows yet waits, in order, for a frame
/// that names it; it is shown with its ID after 30 frames, or at Stop.
#[test]
fn a_log_waits_for_the_frame_that_names_its_object() {
    let mut play = Play::new();
    play.step_to(2);
    let log = |object: &str, message: &str| rot_behavior::ScriptLog {
        binding_id: "script".into(),
        object_id: object.into(),
        level: rot_behavior::ScriptLogLevel::Info,
        message: message.into(),
        location: None,
    };
    let texts = |play: &Play| {
        play.editor
            .console
            .entries()
            .map(|entry| entry.text.clone())
            .filter(|text| text.ends_with("held") || text.ends_with("after"))
            .collect::<Vec<_>>()
    };
    play.editor.held_logs.extend([
        (log("prefab-unknown", "held"), 0),
        (log("spawner", "after"), 0),
    ]);
    play.frame(vec![]);
    assert!(texts(&play).is_empty(), "the later log keeps its place");
    for _ in 0..30 {
        play.frame(vec![]);
    }
    assert_eq!(texts(&play), ["[prefab-unknown] held", "[spawner] after"]);

    play.editor
        .held_logs
        .push_back((log("prefab-unknown", "held"), 0));
    play.editor.command(Action::Play);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while play.editor.runtime.in_play_mode() {
        assert!(std::time::Instant::now() < deadline, "Play did not stop");
        play.frame(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    play.frame(vec![]);
    assert!(play.editor.held_logs.is_empty());
}

/// The editor's frame time in Play with 1,000 spawned objects listed (500
/// Crates, each with a Lid), and the cost of one rebuild of the rows.
#[test]
#[ignore = "explicit release benchmark; Hierarchy with 1,000 spawned objects in Play"]
fn benchmark_hierarchy_with_spawned_objects() {
    use std::time::Instant;
    const MANY: &str = r#"return {
        on_update = function(_, _, _, host)
            if host.frame() == 1 then
                local pose = {translation = {0, 0, 0}, rotation = {0, 0, 0}, scale = {1, 1, 1}}
                for _ = 1, 500 do host.spawn(host.find("crate"), pose, host.self) end
            end
        end,
    }"#;
    let mut play = Play::with_script(MANY);
    play.step_to(2);
    assert_eq!(play.editor.runtime_rows.all().len(), 1_000);
    assert_eq!(play.editor.runtime_rows.shown.len(), 1_000);
    let percentiles = |samples: &mut Vec<f64>| {
        samples.sort_by(f64::total_cmp);
        (
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100],
        )
    };
    let mut samples = Vec::new();
    let rebuilds = play.editor.runtime_rows.rebuilds;
    for frame in 0..130 {
        let start = Instant::now();
        play.frame(vec![]);
        if frame >= 10 {
            samples.push(start.elapsed().as_secs_f64() * 1_000.0);
        }
    }
    assert_eq!(
        play.editor.runtime_rows.rebuilds, rebuilds,
        "paused frames rebuild nothing"
    );
    let (p50, p95) = percentiles(&mut samples);
    println!(
        "Play, 1000 spawned objects listed, paused · editor panels · p50 {p50:.3} ms · p95 {p95:.3} ms · n={}",
        samples.len()
    );

    // One rebuild, as a tick that spawns or destroys pays it.
    let scene = play.editor.runtime_rows.scene().unwrap().as_ref().clone();
    let copies = [Arc::new(scene.clone()), Arc::new(scene)];
    let objects = play.editor.session.scene().objects.clone();
    let (rows, _) = super::super::hierarchy_rows(&objects);
    let collapsed = HashSet::new();
    let mut runtime = RuntimeRows::default();
    samples.clear();
    for round in 0..130 {
        let layout = Layout {
            objects: &objects,
            rows: &rows,
            visible: None,
            collapsed: &collapsed,
            folders: &[],
            deeper: &[],
            revision: 0,
            layout: 0,
        };
        let start = Instant::now();
        assert!(runtime.update(Some(&copies[round % 2]), true, &layout));
        if round >= 10 {
            samples.push(start.elapsed().as_secs_f64() * 1_000.0);
        }
    }
    let (p50, p95) = percentiles(&mut samples);
    println!(
        "1000 runtime objects · one rebuild · p50 {p50:.3} ms · p95 {p95:.3} ms · n={}",
        samples.len()
    );
}
