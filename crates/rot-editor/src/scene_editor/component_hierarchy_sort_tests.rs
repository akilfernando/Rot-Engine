//! The Hierarchy's Name order (P5B-260) through the real editor paths.
use super::*;
use crate::workspace::Workspace;
use rot_scene::component_scene::ComponentScene;
use rot_scene::{Scene, Session};

/// Roots and one parent's children in an order no sort would give.
fn mixed(path: &std::path::Path) {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("mixed")).unwrap()).unwrap();
    for (id, name, parent) in [
        ("c10", "crate 10", None),
        ("c2", "Crate 2", None),
        ("box", "Box", None),
        ("b2", "b2", Some("box")),
        ("b10", "B10", Some("box")),
        ("b1", "b1", Some("box")),
        ("apple", "apple", None),
        ("c1", "Crate 1", None),
    ] {
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: id.into(),
            name: name.into(),
            parent: parent.map(str::to_owned),
            transform: Default::default(),
            enabled: true,
            components: Vec::new(),
        });
    }
    scene.save_new(path).unwrap();
}

struct Rig {
    directory: tempfile::TempDir,
    path: std::path::PathBuf,
    ctx: egui::Context,
}

impl Rig {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        mixed(&path);
        Self {
            directory,
            path,
            ctx: egui::Context::default(),
        }
    }

    fn editor(&self) -> ComponentWorkspace {
        let mut editor = ComponentWorkspace::new(
            self.path.clone(),
            ComponentSession::open(&self.path).unwrap(),
        );
        editor.adopt_workspace(Workspace::at_for_test(
            self.directory.path().join("editor.json"),
        ));
        editor
    }

    fn frame(&self, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) -> egui::FullOutput {
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, true);
            },
        );
        output.textures_delta.clear();
        output
    }

    /// Drag the Hierarchy row named `from` onto the row named `to`, `dy`
    /// from the middle of its text.
    fn drag(&self, editor: &mut ComponentWorkspace, from: &str, to: &str, dy: f32) {
        let output = self.frame(editor, vec![]);
        let locate = |label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::epaint::Shape::Text(text) if text.galley.job.text == label => {
                        Some(text.pos + text.galley.size() / 2.0)
                    }
                    _ => None,
                })
                .expect("visible Hierarchy row")
        };
        let start = locate(from);
        let end = locate(to) + egui::vec2(0.0, dy);
        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(editor, vec![egui::Event::PointerMoved(start)]);
        self.frame(editor, vec![pointer(start, true)]);
        self.frame(editor, vec![egui::Event::PointerMoved(end)]);
        self.frame(editor, vec![pointer(end, false)]);
    }
}

fn shown(editor: &ComponentWorkspace) -> Vec<&str> {
    let objects = &editor.session.scene().objects;
    (0..editor.visible_row_count())
        .map(|row| objects[editor.row_at(row).0].id.as_str())
        .collect()
}

const SCENE_ORDER: [&str; 8] = ["c10", "c2", "box", "b2", "b10", "b1", "apple", "c1"];
const NAME_ORDER: [&str; 8] = ["apple", "box", "b1", "b2", "b10", "c1", "c2", "c10"];

/// Name order lists each parent's children A to Z, ignoring case, numbers
/// as numbers; the scene file, revision and Undo history are untouched;
/// the choice comes back after a restart; a rename re-sorts.
#[test]
fn name_order_sorts_under_each_parent_and_leaves_the_scene_alone() {
    let rig = Rig::new();
    let disk = std::fs::read(&rig.path).unwrap();
    let mut editor = rig.editor();
    rig.frame(&mut editor, vec![]);
    assert_eq!(shown(&editor), SCENE_ORDER);
    let (revision, scene) = (editor.session.revision(), editor.session.scene().clone());

    editor.set_hierarchy_by_name(true);
    rig.frame(&mut editor, vec![]);
    assert_eq!(shown(&editor), NAME_ORDER);
    assert_eq!(editor.session.revision(), revision);
    assert_eq!(editor.session.scene(), &scene);
    assert!(!editor.session.is_dirty());
    assert_eq!(std::fs::read(&rig.path).unwrap(), disk);

    // Collapsing a parent hides its children in Name order too.
    let boxed = editor
        .session
        .scene()
        .objects
        .iter()
        .position(|o| o.id == "box");
    editor.toggle_disclosure(boxed.unwrap());
    assert_eq!(shown(&editor), ["apple", "box", "c1", "c2", "c10"]);
    editor.toggle_disclosure(boxed.unwrap());

    // The choice is the editor's, kept across a restart.
    drop(editor);
    let mut restarted = rig.editor();
    rig.frame(&mut restarted, vec![]);
    assert_eq!(shown(&restarted), NAME_ORDER);

    // A rename moves the object to its new place.
    let revision = restarted.session.revision();
    restarted
        .rename_object(revision, "apple", "zebra".into())
        .unwrap();
    restarted.refresh();
    rig.frame(&mut restarted, vec![]);
    assert_eq!(
        shown(&restarted),
        ["box", "b1", "b2", "b10", "c1", "c2", "c10", "apple"]
    );

    restarted.set_hierarchy_by_name(false);
    rig.frame(&mut restarted, vec![]);
    assert_eq!(shown(&restarted), SCENE_ORDER);
}

/// Shift-click takes the rows as shown, not as the scene stores them.
#[test]
fn sorted_shift_click_selects_the_range_as_shown() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    editor.set_hierarchy_by_name(true);
    rig.frame(&mut editor, vec![]);
    editor.select_row(1, egui::Modifiers::NONE);
    editor.select_row(4, egui::Modifiers::SHIFT);
    let mut selected: Vec<_> = editor.selection.iter().map(String::as_str).collect();
    selected.sort_unstable();
    assert_eq!(selected, ["b1", "b10", "b2", "box"]);
}

/// Sorted, a drop at a row's edge parents to that row instead of placing
/// beside it; in Scene Order the same drop places beside it.
#[test]
fn sorted_drop_between_rows_parents_instead_of_reordering() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    // Scene Order: just above "apple" puts Crate 1 before it, at the top.
    rig.drag(&mut editor, "Crate 1", "apple", -7.0);
    let objects = &editor.session.scene().objects;
    let moved = objects.iter().find(|o| o.id == "c1").unwrap();
    assert_eq!(moved.parent, None);
    let position = |id: &str| {
        editor
            .session
            .scene()
            .objects
            .iter()
            .position(|o| o.id == id)
    };
    assert_eq!(position("c1").unwrap() + 1, position("apple").unwrap());
    editor.command(Action::Undo);
    let before = editor.session.scene().clone();

    editor.set_hierarchy_by_name(true);
    rig.drag(&mut editor, "Crate 1", "apple", -7.0);
    let scene = editor.session.scene();
    assert_eq!(
        scene
            .objects
            .iter()
            .find(|o| o.id == "c1")
            .unwrap()
            .parent
            .as_deref(),
        Some("apple")
    );
    assert_ne!(scene, &before);
    // Dragging onto the middle of a row still parents.
    rig.drag(&mut editor, "Crate 2", "Box", 0.0);
    assert_eq!(
        editor
            .session
            .scene()
            .objects
            .iter()
            .find(|o| o.id == "c2")
            .unwrap()
            .parent
            .as_deref(),
        Some("box")
    );
}

/// Sorted, Move Up and Move Down are there but off.
#[test]
fn sorted_move_up_and_down_are_off() {
    let rig = Rig::new();
    let editor = rig.editor();
    let scene = editor.session.scene().clone();
    let objects = &scene.objects;
    let middle = objects.iter().position(|o| o.id == "b10").unwrap();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let state = |by_name: bool| {
        let mut output = ctx.run_ui(Default::default(), |ui| {
            assert!(sibling_move_items(ui, &scene, middle, &HashSet::new(), by_name).is_none());
        });
        output.textures_delta.clear();
        let nodes = output.platform_output.accesskit_update.unwrap().nodes;
        [Text::ComponentMoveUp, Text::ComponentMoveDown].map(|label| {
            nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label.plain()))
                .map(|(_, node)| !node.is_disabled())
                .expect("Move button")
        })
    };
    assert_eq!(state(false), [true, true]);
    assert_eq!(state(true), [false, false]);
}

/// Group takes the selection in scene order: the result is the same when
/// the Hierarchy is sorted.
#[test]
fn group_gives_the_same_scene_in_either_order() {
    let rig = Rig::new();
    let mut results = Vec::new();
    for by_name in [false, true] {
        let mut editor = rig.editor();
        editor.set_hierarchy_by_name(by_name);
        rig.frame(&mut editor, vec![]);
        editor.selection = ["c10", "apple", "c1"].map(str::to_owned).into();
        editor.group_selection_from_ui(None);
        assert!(editor.error.is_none(), "{:?}", editor.error);
        // The new group's ID is fresh each time: compare without it.
        let mut scene = editor.session.scene().clone();
        let group = scene.objects[0].id.clone();
        for object in &mut scene.objects {
            if object.id == group {
                object.id = "group".into();
            }
            if object.parent.as_deref() == Some(group.as_str()) {
                object.parent = Some("group".into());
            }
        }
        results.push(scene);
        editor.set_hierarchy_by_name(false);
    }
    assert_eq!(results[0], results[1]);
    assert_ne!(results[0].objects.len(), 8);
}

/// Hierarchy search results come in the order the Hierarchy shows.
#[test]
fn search_results_follow_the_order() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    let ids = |editor: &ComponentWorkspace| -> Vec<String> {
        let objects = &editor.session.scene().objects;
        editor
            .hierarchy_search
            .results
            .iter()
            .map(|&index| objects[index].id.clone())
            .collect()
    };
    editor.hierarchy_search.query = "crate".into();
    rig.frame(&mut editor, vec![]);
    assert_eq!(ids(&editor), ["c10", "c2", "c1"]);
    editor.set_hierarchy_by_name(true);
    rig.frame(&mut editor, vec![]);
    assert_eq!(ids(&editor), ["c1", "c2", "c10"]);
}

/// Frame time of the Hierarchy with 10,000 objects in each order, and the
/// cost of building the Name order. Debug or release, as run; not asserted.
#[test]
#[ignore = "benchmark: cargo test -p rot-editor benchmark_hierarchy_name_order -- --ignored --nocapture"]
fn benchmark_hierarchy_name_order() {
    use std::time::Instant;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("10000.scene.json");
    // The benchmark's smallest scene past 10,000, cut to 10,000 objects.
    let mut scene = rot_render::benchmark::scene(50_000).unwrap();
    scene.objects.truncate(10_000);
    let kept: std::collections::HashSet<_> = scene
        .objects
        .iter()
        .map(|object| object.id.clone())
        .collect();
    for object in &mut scene.objects {
        if object
            .parent
            .as_ref()
            .is_some_and(|parent| !kept.contains(parent))
        {
            object.parent = None;
        }
    }
    // Names that need sorting: numbers out of order, mixed case.
    let count = scene.objects.len();
    for (index, object) in scene.objects.iter_mut().enumerate() {
        let n = (index * 7_919) % count;
        object.name = if index % 2 == 0 {
            format!("crate {n}")
        } else {
            format!("Crate {n}")
        };
    }
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(directory.path().join("editor.json")));
    let ctx = egui::Context::default();
    let mut samples = Vec::new();
    for by_name in [false, true] {
        editor.set_hierarchy_by_name(by_name);
        samples.clear();
        for frame in 0..130 {
            let start = Instant::now();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1920.0, 1080.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    editor.show_workspace(ui, false);
                },
            );
            std::hint::black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
            output.textures_delta.clear();
            if frame >= 10 {
                samples.push(start.elapsed().as_secs_f64() * 1_000.0);
            }
        }
        samples.sort_by(f64::total_cmp);
        println!(
            "{count} objects · {} · editor panels through tessellation · p50 {:.3} ms · p95 {:.3} ms · n={}",
            if by_name { "Name" } else { "Scene Order" },
            samples[60],
            samples[113],
            samples.len()
        );
    }
    let mut builds = Vec::new();
    for _ in 0..20 {
        let start = Instant::now();
        std::hint::black_box(component_hierarchy_sort::NameOrder::build(
            0,
            &editor.session.scene().objects,
            &editor.rows,
            &editor.parents,
        ));
        builds.push(start.elapsed().as_secs_f64() * 1_000.0);
    }
    builds.sort_by(f64::total_cmp);
    println!(
        "{count} objects · Name order rebuild · p50 {:.3} ms · max {:.3} ms",
        builds[10], builds[19]
    );
}
