//! Component > Create Pieces from the command to the prefab on disk.
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::*;
use crate::scene_editor::component_inspector::AddComponent;
use crate::workspace::{Action, Workspace};
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{Primitive, Scene, Session};

const WAIT: Duration = Duration::from_secs(60);

/// A 4 kg crate two units wide, and an editor whose Assets are ready.
fn editor(folder: &tempfile::TempDir, shape: Option<Primitive>) -> (ComponentWorkspace, PathBuf) {
    let project = folder.path().canonicalize().unwrap();
    let path = project.join("scene.json");
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("pieces")).unwrap()).unwrap();
    let mut object = ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: "crate".into(),
        name: "Crate: old".into(),
        enabled: true,
        parent: None,
        transform: Transform::default(),
        components: [
            AddComponent::MeshRenderer,
            AddComponent::Collider,
            AddComponent::RigidBody,
        ]
        .into_iter()
        .enumerate()
        .map(|(index, kind)| kind.instance(format!("part{index}")))
        .collect(),
    };
    object.transform.scale = [2.0, 1.0, 1.0];
    for component in &mut object.components {
        match &mut component.kind {
            Component::RigidBody { mass, .. } => *mass = 4.0,
            Component::MeshRenderer { geometry, .. } => {
                if let Some(shape) = shape {
                    *geometry = Geometry::Primitive { shape };
                }
            }
            _ => {}
        }
    }
    scene.objects.push(object);
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(path.with_extension("editor.json")));
    editor.select(Some("crate".into()));
    (editor, project)
}

fn draw(editor: &mut ComponentWorkspace, ctx: &egui::Context, key: Option<egui::Key>) {
    let events = key
        .into_iter()
        .flat_map(|key| {
            [true, false].map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
        })
        .collect();
    let input = egui::RawInput {
        events,
        ..Default::default()
    };
    ctx.run_ui(input, |ui| {
        editor.show_workspace(ui, false);
    })
    .textures_delta
    .clear();
}

fn until(
    editor: &mut ComponentWorkspace,
    ctx: &egui::Context,
    done: impl Fn(&ComponentWorkspace) -> bool,
) {
    let deadline = Instant::now() + WAIT;
    while !done(editor) {
        assert!(
            Instant::now() < deadline,
            "{:?}, {:?}, {:?}",
            editor.asset_error,
            editor.asset_import_error,
            editor
                .pieces_dialog
                .as_ref()
                .map(|dialog| (&dialog.error, dialog.work.is_some())),
        );
        draw(editor, ctx, None);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Open the dialog and press Create, which has the focus.
fn create(editor: &mut ComponentWorkspace, ctx: &egui::Context) {
    until(editor, ctx, |editor| editor.assets.is_some());
    editor.command(Action::CreatePieces);
    until(editor, ctx, |_| {
        ctx.memory(|memory| memory.focused().is_some())
    });
    draw(editor, ctx, Some(egui::Key::Enter));
}

#[test]
fn a_box_becomes_a_prefab_of_bodies_in_one_undo_step() {
    let folder = tempfile::tempdir().unwrap();
    let (mut editor, project) = editor(&folder, None);
    let ctx = egui::Context::default();
    let before = editor.session.scene().clone();
    create(&mut editor, &ctx);
    until(&mut editor, &ctx, |editor| {
        editor
            .pieces_dialog
            .as_ref()
            .is_none_or(|dialog| dialog.error.is_some())
    });
    assert!(editor.pieces_dialog.is_none());
    let note = &editor.console.latest().unwrap().text;
    assert!(
        note.contains("8 pieces") && note.contains("Assets/Crate_ old Pieces.prefab"),
        "{note}"
    );

    let after = editor.session.scene().clone();
    let object = &after.objects[0];
    let Component::Breakable(breakable) = &object.components.last().unwrap().kind else {
        panic!("{object:?}");
    };
    let id = breakable.pieces.clone().unwrap();
    let prefab = project.join("Assets/Crate_ old Pieces.prefab");
    let model = project.join("Assets/Crate_ old Pieces.glb");
    let saved = PrefabSource::read_json(&fs::read(&prefab).unwrap()).unwrap();
    let pieces = &saved.scene().objects;
    assert_eq!(pieces.len(), 9);
    let store = editor.assets.as_ref().unwrap();
    let mut mass_sum = 0.0;
    for piece in &pieces[1..] {
        assert_eq!(piece.parent.as_ref(), Some(&pieces[0].id));
        let mut renderers = Vec::new();
        for part in &piece.components {
            match &part.kind {
                Component::MeshRenderer {
                    geometry: Geometry::Imported { asset },
                    ..
                } => {
                    assert!(store.mesh(asset).is_some());
                    renderers.push(part.enabled);
                }
                Component::RigidBody { mass, .. } => mass_sum += mass,
                Component::Collider { shape, .. } => {
                    assert_eq!(*shape, ColliderShape::Mesh { convex: true });
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(renderers, [false, true, true], "shape, outside and inside");
    }
    assert!((mass_sum - 4.0).abs() < 1.0e-3, "{mass_sum}");

    // Play and builds carry the prefab.
    let carried = crate::scene_editor::script_prefab_assets::ScriptPrefabs::capture(
        &after,
        editor.assets.as_ref(),
    )
    .unwrap();
    assert!(carried
        .authored(&after)
        .unwrap()
        .runtime_prefabs
        .contains_key(&id));

    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &before, "one Undo step");
    assert!(!prefab.exists());
    assert!(model.exists(), "an imported mesh file stays");
    editor.command(Action::Redo);
    assert_eq!(editor.session.scene(), &after);
    assert!(prefab.exists());
}

#[test]
fn a_mesh_that_cannot_be_cut_says_why_and_changes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let (mut editor, project) = editor(&folder, Some(Primitive::Plane));
    let ctx = egui::Context::default();
    let before = editor.session.scene().clone();
    create(&mut editor, &ctx);
    until(&mut editor, &ctx, |editor| {
        editor
            .pieces_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.error.is_some())
    });
    let error = editor
        .pieces_dialog
        .as_ref()
        .unwrap()
        .error
        .clone()
        .unwrap();
    assert!(error.contains("The mesh is open"), "{error}");
    draw(&mut editor, &ctx, Some(egui::Key::Escape));
    assert!(editor.pieces_dialog.is_none());
    assert_eq!(editor.session.scene(), &before);
    assert!(!project.join("Assets/Crate_ old Pieces.glb").exists());
}

#[test]
fn escape_stops_the_cut_and_only_a_mesh_can_be_cut() {
    let folder = tempfile::tempdir().unwrap();
    let (mut editor, _) = editor(&folder, None);
    let ctx = egui::Context::default();
    let before = editor.session.scene().clone();
    create(&mut editor, &ctx);
    let cancel = Arc::clone(&editor.pieces_dialog.as_ref().unwrap().cancel);
    draw(&mut editor, &ctx, Some(egui::Key::Escape));
    assert!(editor.pieces_dialog.is_none());
    assert!(cancel.load(Ordering::Relaxed));
    assert_eq!(editor.session.scene(), &before);
    editor.select(None);
    assert!(editor.pieces_target().is_none());
}

/// Every built-in solid is closed and convex enough to cut.
#[test]
fn every_built_in_solid_can_be_cut() {
    let solids = [
        rot_scene::builtin_cube(),
        rot_scene::builtin_mesh(Primitive::Cylinder),
        rot_scene::builtin_mesh(Primitive::Sphere),
        rot_scene::builtin_mesh(Primitive::Capsule),
        rot_scene::builtin_mesh(Primitive::TriangularPrism),
    ];
    for (index, mesh) in solids.into_iter().enumerate() {
        for seed in 0..4 {
            let pieces = fracture(mesh, [1.0, 2.0, 1.0], 12, seed, &|| false)
                .unwrap_or_else(|error| panic!("solid {index}, seed {seed}: {error}"));
            let sum: f64 = pieces.iter().map(|piece| piece.share).sum();
            assert!(
                (sum - 1.0).abs() < 1.0e-5,
                "solid {index}, seed {seed}: {sum}"
            );
        }
    }
}
