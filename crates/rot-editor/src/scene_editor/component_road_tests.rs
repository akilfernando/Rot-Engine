//! Create > Road Along Path, how it lies on a terrain in the Scene view, and
//! Flatten Along Path.
use super::super::component_terrain::tests::{create, editor, wait};
use super::super::ComponentWorkspace;
use crate::workspace::Action;
use rot_scene::component_scene::Component;
use rot_scene::ColliderShape;
use std::sync::Arc;

fn row(editor: &ComponentWorkspace, name: &str) -> usize {
    let objects = &editor.session.scene().objects;
    objects
        .iter()
        .position(|object| object.name == name)
        .unwrap()
}

fn road(editor: &ComponentWorkspace) -> Arc<rot_scene::path_mesh::MadeMesh> {
    let preview = editor.preview.as_ref().unwrap();
    preview.path_mesh(row(editor, "Road")).unwrap()
}

/// Lowest and highest place of the road in its own space, which the road
/// made here shares with the world.
fn heights(editor: &ComponentWorkspace) -> [f32; 2] {
    let heights = road(editor)
        .mesh
        .vertices
        .iter()
        .fold([f32::INFINITY, f32::NEG_INFINITY], |[low, high], vertex| {
            [low.min(vertex.position[1]), high.max(vertex.position[1])]
        });
    heights
}

/// Raise the middle of the terrain with one stamp and wait for it to land.
fn raise(editor: &mut ComponentWorkspace, ctx: &eframe::egui::Context, height: f32) {
    let catalog = editor.assets.as_ref().unwrap().state_identity();
    let brush = rot_assets::TerrainBrush {
        mode: rot_assets::TerrainBrushMode::Raise,
        center: [0.0, 0.0],
        radius: 8.0,
        strength: height,
        height: 0.0,
    };
    editor.submit_terrain_edit(
        catalog,
        crate::scene_editor::project_assets::TerrainEdit::Sculpt {
            source: "Assets/Terrain.terrain".into(),
            brushes: vec![brush],
            picture: None,
        },
    );
    wait(editor, ctx, "the stroke never landed", &|editor| {
        editor.asset_import.is_none()
    });
}

#[test]
fn a_new_road_is_one_undo_step_and_lies_on_the_terrain_as_it_is_sculpted() {
    let dir = tempfile::tempdir().unwrap();
    let mut editor = editor(dir.path());
    let ctx = eframe::egui::Context::default();
    create(&mut editor, &ctx);
    let before = editor.session.scene().clone();
    editor.command(Action::CreateRoad);
    assert_eq!(editor.error, None);
    let made = editor.session.scene().clone();
    assert_eq!(made.objects.len(), before.objects.len() + 4);
    let object = &made.objects[row(&editor, "Road")];
    assert_eq!(editor.selection.iter().next(), Some(&object.id));
    let has = |wanted: fn(&Component) -> bool| object.components.iter().any(|c| wanted(&c.kind));
    assert!(has(
        |kind| matches!(kind, Component::Path(path) if path.smooth)
    ));
    assert!(has(
        |kind| matches!(kind, Component::PathMesh(mesh) if mesh.follow_ground)
    ));
    assert!(has(|kind| matches!(kind, Component::MeshRenderer { .. })));
    assert!(has(|kind| matches!(
        kind,
        Component::Collider {
            shape: ColliderShape::Mesh { convex: false },
            ..
        }
    )));
    for number in 1..=3 {
        let point = &made.objects[row(&editor, &format!("Point {number}"))];
        assert_eq!(point.parent.as_ref(), Some(&object.id));
    }
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &before, "one Undo step");
    editor.command(Action::Redo);

    // It lies 0.05 above flat ground, and 0.3 thick.
    let first = road(&editor);
    assert!(first.on_ground && !first.is_empty());
    let near = |[low, high]: [f32; 2], wanted: [f32; 2]| {
        assert!(
            (low - wanted[0]).abs() < 1e-3 && (high - wanted[1]).abs() < 1e-3,
            "{low} to {high}, not {wanted:?}"
        );
    };
    near(heights(&editor), [-0.25, 0.05]);

    // Ground raised under it lifts it, and Undo lets it down again.
    raise(&mut editor, &ctx, 2.0);
    wait(&mut editor, &ctx, "the road never rose", &|editor| {
        heights(editor)[1] > 1.0
    });
    editor.command(Action::Undo);
    wait(&mut editor, &ctx, "the road never came down", &|editor| {
        heights(editor)[1] < 0.06
    });

    // An untouched scene gives the same mesh, not an equal one.
    let kept = road(&editor);
    editor.refresh();
    assert!(Arc::ptr_eq(&kept.mesh, &road(&editor).mesh));

    // Moving a point moves the road.
    let index = row(&editor, "Point 3");
    let mut point = editor.session.scene().objects[index].clone();
    point.transform.translation[2] = 20.0;
    let revision = editor.session.revision();
    editor.session.put_object(revision, point).unwrap();
    editor.refresh();
    assert!(road(&editor).length > kept.length + 9.0);
}

#[test]
fn flatten_along_path_levels_the_ground_under_a_road_in_one_undo_step() {
    let dir = tempfile::tempdir().unwrap();
    let mut editor = editor(dir.path());
    let ctx = eframe::egui::Context::default();
    create(&mut editor, &ctx);
    raise(&mut editor, &ctx, 3.0);
    let file = dir.path().join("Assets/Terrain.terrain");
    let hill = std::fs::read(&file).unwrap();
    assert_eq!(editor.flatten_target(), None, "the terrain is selected");

    // A straight road level at 1 metre, through the hill.
    editor.command(Action::CreateRoad);
    let index = row(&editor, "Road");
    let mut object = editor.session.scene().objects[index].clone();
    object.transform.translation[1] = 1.0;
    for component in &mut object.components {
        if let Component::PathMesh(mesh) = &mut component.kind {
            mesh.follow_ground = false;
        }
    }
    let mut bend = editor.session.scene().objects[row(&editor, "Point 2")].clone();
    bend.transform.translation = [0.0; 3];
    let revision = editor.session.revision();
    editor
        .session
        .put_objects(revision, vec![object, bend])
        .unwrap();
    editor.refresh();
    assert_eq!(editor.flatten_target(), Some(index));
    let steps = editor.session.history_position().0;
    editor.command(Action::FlattenAlongPath);
    assert_eq!(editor.error, None);
    assert!(
        editor.asset_import.is_some(),
        "{:?}",
        editor.asset_import_error
    );
    wait(
        &mut editor,
        &ctx,
        "the ground was never leveled",
        &|editor| editor.asset_import.is_none(),
    );
    assert_eq!(editor.session.history_position().0, steps + 1);
    assert_eq!(
        editor.session.history_label(true),
        Some("Flatten Along Path")
    );
    let level = rot_assets::Terrain::parse(&std::fs::read(&file).unwrap()).unwrap();
    let was = rot_assets::Terrain::parse(&hill).unwrap();
    // World height 1 in the terrain's own heights: its object stands low, so
    // that new ground is at 0. It is 64 across with 129 samples: two to a
    // metre.
    let wanted = 1.0 + rot_assets::Terrain::flat_level(level.height);
    let at = |terrain: &rot_assets::Terrain, x: f32, z: f32| {
        terrain.height_at((x * 2.0) as usize + 64, (z * 2.0) as usize + 64)
    };
    for z in [0.0, 4.0, 9.0] {
        for x in [0.0, 1.0, 2.0] {
            assert!(
                (at(&level, x, z) - wanted).abs() < 1e-3,
                "{x} {z}: {} {wanted}",
                at(&level, x, z)
            );
        }
        assert_eq!(at(&level, 6.0, z), at(&was, 6.0, z), "past the soft edge");
    }
    editor.command(Action::Undo);
    assert_eq!(std::fs::read(&file).unwrap(), hill, "one Undo step");

    // Where there is no terrain it says so and writes nothing.
    let mut away = editor.session.scene().objects[index].clone();
    away.transform.translation[0] = 500.0;
    let revision = editor.session.revision();
    editor.session.put_object(revision, away).unwrap();
    editor.refresh();
    editor.command(Action::FlattenAlongPath);
    assert_eq!(
        editor.error.as_deref(),
        Some("There is no terrain under this path.")
    );
    assert_eq!(std::fs::read(&file).unwrap(), hill);
}
