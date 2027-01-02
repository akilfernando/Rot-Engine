use super::super::ComponentWorkspace;
use crate::workspace::Action;
use eframe::egui;
use glam::{DVec3, Mat4, Vec3};
use rot_render::{CameraMatrices, ViewportInteraction};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ComponentSession, Geometry, ObjectNode,
};
use rot_scene::{Scene, Session, Transform};

fn node(
    id: &str,
    parent: Option<&str>,
    transform: Transform,
    geometry: Option<Geometry>,
) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        parent: parent.map(str::to_owned),
        enabled: true,
        transform,
        components: geometry
            .into_iter()
            .map(|geometry| ComponentInstance {
                id: format!("{id}-mesh"),
                enabled: true,
                kind: Component::MeshRenderer {
                    geometry,
                    tint: [1.; 4],
                    material: None,
                    lod_levels: Vec::new(),
                    cross_fade: false,
                    shapes: Default::default(),
                    cast_shadows: Default::default(),
                    is_static: false,
                },
            })
            .collect(),
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
    }
}

/// A child cube under a rotated, non-uniformly scaled parent, a second
/// root cube that can move with it, and a fixed anchor cube.
fn scene() -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("vertex")).unwrap()).unwrap();
    scene.objects = vec![
        node(
            "base",
            None,
            Transform {
                translation: [-1.5, 0.4, 0.3],
                rotation: [0.3, -0.45, 0.2],
                scale: [1.4, 0.8, 1.1],
            },
            None,
        ),
        node(
            "moving",
            Some("base"),
            Transform {
                translation: [0.2, -0.3, 0.1],
                rotation: [0.1, 0.25, -0.15],
                scale: [0.6, 0.7, 0.5],
            },
            Some(Geometry::Cube),
        ),
        node(
            "second",
            None,
            Transform {
                translation: [-2.5, -2., 0.],
                scale: [0.4; 3],
                ..Default::default()
            },
            Some(Geometry::Cube),
        ),
        node(
            "anchor",
            None,
            Transform {
                translation: [1.8, 1.1, -0.6],
                rotation: [0.0, 0.6, 0.0],
                scale: [0.9, 0.5, 0.7],
            },
            Some(Geometry::Cube),
        ),
    ];
    scene
}

const RECT: egui::Rect = egui::Rect {
    min: egui::Pos2::ZERO,
    max: egui::pos2(800., 800.),
};

/// An orthographic view from above and to the side, so no two corners of
/// the test cubes share a spot on screen; or the 2D front view.
fn matrices(flat: bool) -> CameraMatrices {
    let eye = if flat {
        Vec3::new(0., 0., 8.)
    } else {
        Vec3::new(4., 3., 7.)
    };
    let view = Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Y);
    let projection = Mat4::orthographic_rh(-4., 4., -4., 4., 0.01, 30.);
    (view.to_cols_array_2d(), projection.to_cols_array_2d())
}

fn on_screen(flat: bool, point: DVec3) -> egui::Pos2 {
    let (view, projection) = matrices(flat);
    let clip = Mat4::from_cols_array_2d(&projection)
        * Mat4::from_cols_array_2d(&view)
        * point.as_vec3().extend(1.0);
    egui::pos2((clip.x / clip.w + 1.) * 400., (1. - clip.y / clip.w) * 400.)
}

fn frame(ctx: &egui::Context, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) -> bool {
    let (view, projection) = matrices(editor.view.navigation.flat_view);
    let mut owned = false;
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(RECT),
            events,
            ..Default::default()
        },
        |ui| {
            let response = ui.interact(
                RECT,
                egui::Id::unique("vertex-surface"),
                egui::Sense::CLICK | egui::Sense::DRAG,
            );
            owned = editor.draw_vertex_snap(
                ui,
                &ViewportInteraction {
                    receipt: Default::default(),
                    rect: RECT,
                    player_content: None,
                    response,
                    picked: None,
                    box_selection: None,
                    fit_attempted: false,
                    fit_error: None,
                    view,
                    projection,
                    gizmo_projection: projection,
                },
                false,
            );
        },
    )
    .drop_without_applying_deltas();
    owned
}

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn editor(dir: &tempfile::TempDir, selected: &[&str]) -> ComponentWorkspace {
    let mut editor = ComponentWorkspace::new(
        dir.path().join("vertex.scene.json"),
        ComponentSession::new(scene()).unwrap(),
    );
    editor.selection = selected.iter().map(|id| (*id).to_owned()).collect();
    editor.rebuild_draft();
    editor.command(Action::SnapVertexToVertex);
    assert!(editor.transform_tool.vertex_armed);
    assert!(!editor.transform_tool.surface_armed);
    editor
}

/// World corners of an object's draw row in the editor's current preview.
fn corners(editor: &ComponentWorkspace, id: &str) -> Vec<DVec3> {
    let preview = editor.preview.as_ref().unwrap();
    let row = preview
        .scene()
        .objects
        .iter()
        .position(|object| object.id == id)
        .unwrap();
    preview
        .snap_vertices(
            &editor.meshes,
            matrices(editor.view.navigation.flat_view),
            [row].into_iter(),
            &mut rot_render::VertexCache::default(),
        )
        .into_iter()
        .map(|(_, point)| point)
        .collect()
}

fn world(editor: &ComponentWorkspace, id: &str) -> DVec3 {
    let index = editor
        .session
        .scene()
        .objects
        .iter()
        .position(|object| object.id == id)
        .unwrap();
    editor.preview_world[index].w_axis.truncate()
}

/// A front corner of `id` as the tool sees it, and where it shows.
fn front_corner(editor: &ComponentWorkspace, id: &str) -> (DVec3, egui::Pos2) {
    let flat = editor.view.navigation.flat_view;
    let (view, _) = matrices(flat);
    let view = Mat4::from_cols_array_2d(&view).as_dmat4();
    let corner = corners(editor, id)
        .into_iter()
        .max_by(|a, b| {
            view.transform_point3(*a)
                .z
                .total_cmp(&view.transform_point3(*b).z)
        })
        .unwrap();
    (corner, on_screen(flat, corner))
}

/// Drag from `from` to `to` and release, returning the drag's source and
/// target as the tool chose them.
fn drag(
    ctx: &egui::Context,
    editor: &mut ComponentWorkspace,
    from: egui::Pos2,
    to: egui::Pos2,
) -> (DVec3, Option<DVec3>) {
    // egui finds the hovered widget from the previous frame's layout.
    assert!(!frame(ctx, editor, vec![egui::Event::PointerMoved(from)]));
    assert!(!frame(ctx, editor, vec![]));
    assert!(
        editor.transform_tool.vertex_owns_press(),
        "no handle at {from:?}"
    );
    assert!(frame(ctx, editor, vec![button(from, true)]));
    assert!(frame(ctx, editor, vec![egui::Event::PointerMoved(to)]));
    let drag = editor.transform_tool.vertex.drag.as_ref().unwrap();
    let chosen = (drag.source, drag.target);
    assert!(frame(ctx, editor, vec![button(to, false)]));
    chosen
}

#[test]
fn a_child_corner_under_a_rotated_scaled_parent_meets_another_corner_in_one_undo_step() {
    let dir = tempfile::tempdir().unwrap();
    let mut editor = editor(&dir, &["moving"]);
    let original = editor.session.scene().clone();
    let ctx = egui::Context::default();
    let (source, from) = front_corner(&editor, "moving");
    let (target, to) = front_corner(&editor, "anchor");
    let (chosen_source, chosen_target) = drag(&ctx, &mut editor, from, to);
    assert!(chosen_source.abs_diff_eq(source, 1e-5));
    assert!(chosen_target.unwrap().abs_diff_eq(target, 1e-5));
    assert_eq!(editor.session.revision(), 1);
    assert!(!editor.transform_tool.vertex_armed);
    assert!(!editor.transform_tool.active());
    let gap = corners(&editor, "moving")
        .into_iter()
        .map(|corner| corner.distance(target))
        .fold(f64::INFINITY, f64::min);
    assert!(gap < 1e-5, "nearest corner is {gap} away");
    let after = editor.session.scene();
    let moving = &after.objects[1];
    assert_eq!(
        moving.transform.rotation,
        original.objects[1].transform.rotation
    );
    assert_eq!(moving.transform.scale, original.objects[1].transform.scale);
    assert_eq!(after.objects[0], original.objects[0]);
    assert_eq!(after.objects[3], original.objects[3]);
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &original);
}

#[test]
fn two_selected_objects_move_by_the_same_offset() {
    let dir = tempfile::tempdir().unwrap();
    let mut editor = editor(&dir, &["moving", "second"]);
    let before = [world(&editor, "moving"), world(&editor, "second")];
    let ctx = egui::Context::default();
    let (source, from) = front_corner(&editor, "second");
    let (target, to) = front_corner(&editor, "anchor");
    let (chosen, _) = drag(&ctx, &mut editor, from, to);
    assert!(chosen.abs_diff_eq(source, 1e-5));
    assert_eq!(editor.session.revision(), 1);
    let offset = target - source;
    for (id, before) in ["moving", "second"].into_iter().zip(before) {
        let moved = world(&editor, id) - before;
        assert!(
            moved.abs_diff_eq(offset, 1e-5),
            "{id} moved {moved}, not {offset}"
        );
    }
}

#[test]
fn in_2d_the_move_keeps_each_objects_depth() {
    let dir = tempfile::tempdir().unwrap();
    let mut editor = editor(&dir, &["second"]);
    editor.view.navigation.flat_view = true;
    let before = world(&editor, "second");
    let ctx = egui::Context::default();
    let (source, from) = front_corner(&editor, "second");
    let (target, to) = front_corner(&editor, "anchor");
    assert!(
        (source.z - target.z).abs() > 0.1,
        "the test needs a depth gap"
    );
    drag(&ctx, &mut editor, from, to);
    assert_eq!(editor.session.revision(), 1);
    let moved = world(&editor, "second") - before;
    assert!(moved.z.abs() < 1e-6, "depth changed by {}", moved.z);
    assert!(moved
        .truncate()
        .abs_diff_eq((target - source).truncate(), 1e-5));
}

#[test]
fn escape_a_miss_and_lost_focus_leave_the_scene_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    for failure in ["miss", "escape", "focus", "interrupted"] {
        let mut editor = editor(&dir, &["moving"]);
        let original = editor.session.scene().clone();
        let ctx = egui::Context::default();
        let (_, from) = front_corner(&editor, "moving");
        let (_, to) = front_corner(&editor, "anchor");
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(from)]);
        assert!(frame(&ctx, &mut editor, vec![button(from, true)]));
        assert!(frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(to)]
        ));
        assert!(editor
            .transform_tool
            .vertex
            .drag
            .as_ref()
            .unwrap()
            .target
            .is_some());
        let mut release = to;
        match failure {
            "miss" => {
                release = egui::pos2(780., 20.);
                frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(release)]);
                assert!(editor
                    .transform_tool
                    .vertex
                    .drag
                    .as_ref()
                    .unwrap()
                    .target
                    .is_none());
            }
            "escape" => {
                frame(
                    &ctx,
                    &mut editor,
                    vec![egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
            "focus" => {
                frame(&ctx, &mut editor, vec![egui::Event::WindowFocused(false)]);
            }
            // The editor cancels transforms when a frame is interrupted
            // (an unfocused window, Play, a dialog): it ends the drag.
            "interrupted" => editor.transform_tool.cancel(),
            _ => unreachable!(),
        }
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(release), button(release, false)],
        );
        assert_eq!(editor.session.scene(), &original, "{failure}");
        assert_eq!(editor.session.revision(), 0, "{failure}");
        assert!(editor.transform_tool.preview().is_none(), "{failure}");
        assert!(!editor.transform_tool.active(), "{failure}");
        // A miss stays armed for another try; Escape and focus loss disarm.
        assert_eq!(
            editor.transform_tool.vertex_armed,
            failure == "miss",
            "{failure}"
        );
    }
}

#[test]
fn away_from_a_vertex_or_unarmed_the_pointer_is_left_to_the_gizmo_and_box_select() {
    let dir = tempfile::tempdir().unwrap();
    let mut editor = editor(&dir, &["moving"]);
    let ctx = egui::Context::default();
    let empty = egui::pos2(780., 20.);
    // An idle armed mode survives the editor's per-frame cancel.
    editor.transform_tool.cancel();
    assert!(editor.transform_tool.vertex_armed);
    assert!(!frame(
        &ctx,
        &mut editor,
        vec![egui::Event::PointerMoved(empty)]
    ));
    assert!(!editor.transform_tool.vertex_owns_press());
    assert!(!frame(&ctx, &mut editor, vec![button(empty, true)]));
    assert!(!editor.transform_tool.active());
    frame(&ctx, &mut editor, vec![button(empty, false)]);
    assert_eq!(editor.session.revision(), 0);
    // Unarmed, a press on a corner does nothing here.
    editor.command(Action::SnapVertexToVertex);
    assert!(!editor.transform_tool.vertex_armed);
    let (_, corner) = front_corner(&editor, "moving");
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(corner)]);
    assert!(!frame(&ctx, &mut editor, vec![button(corner, true)]));
    assert!(!editor.transform_tool.vertex_owns_press());
    assert!(!editor.transform_tool.active());
}

#[test]
fn shift_v_arms_vertex_snap_and_v_still_arms_surface_snap() {
    let dir = tempfile::tempdir().unwrap();
    let mut editor = editor(&dir, &["moving"]);
    editor.command(Action::SnapVertexToVertex);
    let ctx = egui::Context::default();
    let key = |shift| egui::Event::Key {
        key: egui::Key::V,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: if shift {
            egui::Modifiers::SHIFT
        } else {
            egui::Modifiers::NONE
        },
    };
    let pressed = |editor: &mut ComponentWorkspace, shift| {
        let mut action = None;
        ctx.run_ui(
            egui::RawInput {
                events: vec![key(shift)],
                ..Default::default()
            },
            |ui| {
                action = editor.workspace.component_shortcuts(
                    ui.ctx(),
                    false,
                    false,
                    crate::workspace::AssetKeys::None,
                )
            },
        )
        .drop_without_applying_deltas();
        action
    };
    assert_eq!(pressed(&mut editor, true), Some(Action::SnapVertexToVertex));
    assert_eq!(
        pressed(&mut editor, false),
        Some(Action::SnapSelectionToSurface)
    );
    editor.command(Action::SnapVertexToVertex);
    assert!(editor.transform_tool.vertex_armed);
    assert!(!editor.transform_tool.surface_armed);
    editor.command(Action::SnapSelectionToSurface);
    assert!(editor.transform_tool.surface_armed);
    assert!(!editor.transform_tool.vertex_armed);
    editor.command(Action::SnapVertexToVertex);
    assert!(editor.transform_tool.vertex_armed);
    assert!(!editor.transform_tool.surface_armed);
}

#[test]
#[ignore = "explicit release benchmark; vertex queries over a 100,000-vertex mesh"]
fn benchmark_vertex_snap_100k() {
    use std::{hint::black_box, sync::Arc, time::Instant};
    let side = 317_u32;
    let mut mesh = rot_assets::Mesh {
        vertices: Vec::with_capacity((side * side) as usize),
        indices: Vec::new(),
        texcoords: None,
        tangents: None,
        skin_joints: None,
        skin_weights: None,
        colors: None,
        shapes: Vec::new(),
        terrain: false,
    };
    for y in 0..side {
        for x in 0..side {
            mesh.vertices.push(rot_assets::Vertex {
                position: [
                    x as f32 / (side - 1) as f32 - 0.5,
                    y as f32 / (side - 1) as f32 - 0.5,
                    ((x + y) % 7) as f32 * 0.01,
                ],
                normal: [0., 0., 1.],
            });
            if x + 1 < side && y + 1 < side {
                let i = y * side + x;
                mesh.indices
                    .extend([i, i + 1, i + side, i + 1, i + side + 1, i + side]);
            }
        }
    }
    assert!(mesh.vertices.len() >= 100_000);
    let dir = tempfile::tempdir().unwrap();
    let mut scene = scene();
    scene.objects[3] = node(
        "anchor",
        None,
        Transform {
            translation: [1., 1., 0.],
            scale: [3.; 3],
            ..Default::default()
        },
        Some(Geometry::Imported {
            asset: "grid".into(),
        }),
    );
    let mut editor = ComponentWorkspace::new(
        dir.path().join("benchmark.scene.json"),
        ComponentSession::new(scene).unwrap(),
    );
    editor.meshes.insert("grid".into(), Arc::new(mesh));
    editor.selection = ["second".to_owned()].into_iter().collect();
    editor.rebuild_draft();
    editor.command(Action::SnapVertexToVertex);
    let ctx = egui::Context::default();
    let (_, from) = front_corner(&editor, "second");
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(from)]);
    assert!(frame(&ctx, &mut editor, vec![button(from, true)]));
    let centre = on_screen(false, DVec3::new(1., 1., 0.));
    let cursor = |index: usize| centre + egui::vec2((index % 12) as f32 * 3., 0.);
    let preview = editor.preview.as_ref().unwrap().clone();
    let grid = preview
        .scene()
        .objects
        .iter()
        .position(|object| object.id == "anchor")
        .unwrap();
    let mut query = Vec::new();
    let mut frames = Vec::new();
    let mut found = 0;
    let mut cache = rot_render::VertexCache::default();
    for index in 0..130 {
        let point = cursor(index);
        let start = Instant::now();
        let hit = black_box(preview.vertex_at(
            &editor.meshes,
            matrices(false),
            RECT,
            point,
            super::RADIUS,
            |row| row == grid,
            &mut cache,
        ));
        let query_time = start.elapsed().as_secs_f64() * 1_000.;
        let start = Instant::now();
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(point)]);
        let frame_time = start.elapsed().as_secs_f64() * 1_000.;
        if index >= 10 {
            query.push(query_time);
            frames.push(frame_time);
        }
        found += usize::from(
            hit.is_some()
                && editor
                    .transform_tool
                    .vertex
                    .drag
                    .as_ref()
                    .is_some_and(|drag| drag.target.is_some()),
        );
    }
    assert_eq!(found, 130);
    // A pointer far from the mesh skips it by its projected bounds.
    let mut missed = Vec::new();
    for _ in 0..120 {
        let start = Instant::now();
        black_box(preview.vertex_at(
            &editor.meshes,
            matrices(false),
            RECT,
            egui::pos2(20., 780.),
            super::RADIUS,
            |row| row == grid,
            &mut cache,
        ));
        missed.push(start.elapsed().as_secs_f64() * 1_000.);
    }
    for (workload, samples) in [
        ("target query over the mesh", &mut query),
        ("drag frame (query and staged preview)", &mut frames),
        ("target query, pointer away from the mesh", &mut missed),
    ] {
        samples.sort_by(f64::total_cmp);
        println!(
            "100,489-vertex mesh · {workload} · p50 {:.3} ms · p95 {:.3} ms · n={}",
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100],
            samples.len()
        );
    }
}
