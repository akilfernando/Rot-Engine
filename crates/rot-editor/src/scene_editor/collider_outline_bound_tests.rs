//! How many lines the outline of a selected Mesh Collider costs: a frame
//! paints each one on the CPU, so a dense mesh shows only some of its own.
use super::*;
use crate::workspace::Workspace;
use glam::{Mat4, Vec3};
use rot_assets::{Terrain, MAX_TERRAIN_SAMPLES};
use rot_render::ViewportInteraction;
use rot_scene::component_scene::ComponentSession;
use rot_scene::{Scene, Session};
use serde_json::json;

const RECT: egui::Rect = egui::Rect {
    min: egui::Pos2::ZERO,
    max: egui::pos2(800., 800.),
};

/// A selected object at the origin that shows `mesh` and collides with it.
fn selected(mesh: Mesh) -> (tempfile::TempDir, ComponentWorkspace) {
    let folder = tempfile::tempdir().unwrap();
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    let node = json!({
        "id":"ground","name":"Ground","enabled":true,"parent":null,
        "transform":{"translation":[0,0,0],"rotation":[0,0,0],"scale":[1,1,1]},
        "components":[
            {"id":"shown","enabled":true,"type":"mesh_renderer",
             "geometry":{"type":"imported","asset":"dense"},"tint":[1,1,1,1]},
            {"id":"solid","enabled":true,"type":"collider","role":"blocker",
             "offset":[0,0,0],"shape":{"type":"mesh","convex":false}}
        ]
    });
    scene.objects = vec![serde_json::from_value(node).unwrap()];
    let path = folder.path().join("scene.scene.json");
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    editor.meshes.insert("dense".into(), Arc::new(mesh));
    editor.preview_world = vec![DMat4::IDENTITY];
    editor.select(Some("ground".into()));
    (folder, editor)
}

/// The lines one frame paints with the camera over the ground at `eye`.
fn lines(editor: &mut ComponentWorkspace, eye: Vec3, to: Vec3) -> Vec<[egui::Pos2; 2]> {
    let output = frame(&egui::Context::default(), editor, eye, to);
    let shapes = output.shapes.into_iter();
    shapes
        .filter_map(|shape| match shape.shape {
            egui::Shape::LineSegment { points, .. } => Some(points),
            _ => None,
        })
        .collect()
}

/// One frame with nothing in it but the outlines.
pub(in super::super) fn frame(
    ctx: &egui::Context,
    editor: &mut ComponentWorkspace,
    eye: Vec3,
    to: Vec3,
) -> egui::FullOutput {
    let view = Mat4::look_at_rh(eye, to, Vec3::NEG_Z);
    let projection = Mat4::orthographic_rh(-300., 300., -300., 300., 0.01, 1000.);
    let (view, projection) = (view.to_cols_array_2d(), projection.to_cols_array_2d());
    let input = egui::RawInput {
        screen_rect: Some(RECT),
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        let interaction = ViewportInteraction {
            receipt: Default::default(),
            rect: RECT,
            player_content: None,
            response: ui.interact(RECT, egui::Id::unique("surface"), egui::Sense::HOVER),
            picked: None,
            box_selection: None,
            fit_attempted: false,
            fit_error: None,
            view,
            projection,
            gizmo_projection: projection,
        };
        editor.draw_collider_outlines(ui, &interaction, None);
    });
    output.textures_delta.clear();
    output
}

/// The largest terrain, with hills, 512 units a side.
fn hills() -> Terrain {
    let side = MAX_TERRAIN_SAMPLES;
    let mut ground = Terrain::flat([512.0; 2], 60.0, side, side).unwrap();
    for (index, height) in ground.heights.iter_mut().enumerate() {
        let (x, z) = ((index % side) as f32, (index / side) as f32);
        *height = (((x * 0.05).sin() + (z * 0.04).cos()) * 8_000.0 + 30_000.0) as u16;
    }
    ground
}

const ABOVE: Vec3 = Vec3::new(0.0, 500.0, 0.0);

#[test]
fn the_largest_terrain_paints_a_bounded_number_of_lines() {
    let (_folder, mut editor) = selected(hills().to_mesh().unwrap());
    let painted = lines(&mut editor, ABOVE, Vec3::ZERO);
    // 32 lines each way would be 64 lines of at most 64 pieces.
    assert!(painted.len() <= 64 * 64, "{} lines", painted.len());
    // The border is whole, and some of the ground is between its sides.
    let size = 512.0 / 600.0 * 800.0;
    let border = egui::Rect::from_center_size(RECT.center(), egui::vec2(size, size));
    for corner in [
        border.left_top(),
        border.right_top(),
        border.left_bottom(),
        border.right_bottom(),
    ] {
        let near = |at: &egui::Pos2| at.distance(corner) < 1.0;
        assert!(painted.iter().flatten().any(near), "{corner:?}");
    }
    let inside = border.shrink(4.0);
    let within = painted.iter().filter(|line| inside.contains(line[0]));
    assert!(within.count() > 500, "lines follow the ground");
    // Nothing is painted for ground that is out of view.
    let away = lines(&mut editor, ABOVE + Vec3::X * 900.0, Vec3::X * 900.0);
    assert_eq!(away.len(), 0);
    // Half of it in view paints about half.
    let half = lines(&mut editor, ABOVE + Vec3::X * 300.0, Vec3::X * 300.0);
    assert!(half.len() < painted.len() * 2 / 3, "{}", half.len());
}

#[test]
fn a_terrain_s_lines_follow_its_heights_and_leave_out_its_holes() {
    let mut ground = hills();
    let cells = MAX_TERRAIN_SAMPLES - 1;
    let mut holes = vec![false; cells * cells];
    // The whole quarter at -X and -Z is open.
    for row in 0..cells / 2 {
        holes[row * cells..][..cells / 2].fill(true);
    }
    ground.holes = Some(holes);
    let mesh = Arc::new(ground.to_mesh().unwrap());
    let grid = rot_scene::height_grid(&mesh).unwrap();
    let wire = ground_lines(&mesh, &grid);
    let edges = || wire.edges.iter().chain(&wire.inner);
    assert!(!wire.inner.is_empty());
    let bits = |at: DVec3| at.to_array().map(f64::to_bits);
    let samples: HashSet<_> = (mesh.vertices.iter())
        .map(|one| bits(DVec3::from(one.position.map(f64::from))))
        .collect();
    for &vertex in &wire.vertices {
        assert!(samples.contains(&bits(vertex)), "{vertex} is a sample");
    }
    for &[a, b] in edges() {
        let middle = (wire.vertices[a] + wire.vertices[b]) / 2.0;
        assert!(
            middle.x > -0.01 || middle.z > -0.01,
            "{middle} is over the hole"
        );
    }
    let quarter = |x: f64, z: f64| {
        edges()
            .filter(|edge| {
                let middle = (wire.vertices[edge[0]] + wire.vertices[edge[1]]) / 2.0;
                middle.x * x > 1.0 && middle.z * z > 1.0
            })
            .count()
    };
    assert_eq!(quarter(-1.0, -1.0), 0);
    assert!(quarter(1.0, 1.0) > 200 && quarter(1.0, 1.0) == quarter(1.0, -1.0));
}

#[test]
fn an_imported_grid_shows_every_edge_of_its_hole() {
    // Level, 8 units a square, with one square open between the lines that a
    // terrain would show.
    let (side, open) = (65, 5);
    let mut ground = Terrain::flat([512.0; 2], 8.0, side, side).unwrap();
    let cells = side - 1;
    let hole = |index: usize| index == open * cells + open;
    ground.holes = Some((0..cells * cells).map(hole).collect());
    let terrain = ground.to_mesh().unwrap();
    let mut model = terrain.clone();
    model.terrain = false;
    assert!(rot_scene::height_grid(&Arc::new(model.clone())).is_some());
    let (_folder, mut editor) = selected(model);
    let painted = lines(&mut editor, ABOVE, Vec3::ZERO);
    let at = |column: usize, row: usize| {
        let place = [column, row].map(|sample| sample as f32 * 8.0 - 256.0);
        RECT.center() + egui::vec2(place[0], place[1]) / 300.0 * 400.0
    };
    let end = open + 1;
    for [a, b] in [
        [at(open, open), at(end, open)],
        [at(end, open), at(end, end)],
        [at(end, end), at(open, end)],
        [at(open, end), at(open, open)],
    ] {
        let near = |one: egui::Pos2, other: egui::Pos2| one.distance(other) < 0.1;
        assert!(
            painted
                .iter()
                .any(|[p, q]| near(*p, a) && near(*q, b) || near(*p, b) && near(*q, a)),
            "{a} to {b}"
        );
    }
    // Ground of that layout still shows lines between its borders.
    let (_folder, mut editor) = selected(terrain);
    let ground = lines(&mut editor, ABOVE, Vec3::ZERO);
    assert!(ground.len() > painted.len(), "{}", ground.len());
}

#[test]
fn another_dense_mesh_is_bounded_and_keeps_its_extent() {
    // A bumpy ground that is no terrain: its triangles run the other way.
    let mut mesh = hills().to_mesh().unwrap();
    mesh.indices.reverse();
    let (_folder, mut editor) = selected(mesh);
    let painted = lines(&mut editor, ABOVE, Vec3::ZERO);
    assert!(painted.len() > 200, "{} lines", painted.len());
    assert!(painted.len() <= 2 * MAX_EDGES, "{} lines", painted.len());
    let bounds = painted
        .iter()
        .flatten()
        .fold(egui::Rect::NOTHING, |all, at| {
            all.union(egui::Rect::from_pos(*at))
        });
    let size = 512.0 / 600.0 * 800.0;
    assert!(bounds.width() > size * 0.9 && bounds.height() > size * 0.9);
}

#[test]
fn a_mesh_under_the_limit_keeps_every_edge() {
    let mut ground = Terrain::flat([8.0; 2], 4.0, 9, 9).unwrap();
    for (index, height) in ground.heights.iter_mut().enumerate() {
        *height = (index * index * 7 % 60_000) as u16;
    }
    let mut mesh = ground.to_mesh().unwrap();
    mesh.indices.reverse();
    let (vertices, faces) =
        rot_behavior::mesh_collider_outline(&mesh, DMat4::IDENTITY, false).unwrap();
    let all = feature_edges(&vertices, &faces, None).edges.len();
    assert!(all > 100);
    assert_eq!(outline(&vertices, &faces, None).edges.len(), all);
}

#[test]
fn no_piece_of_a_line_runs_over_a_hole() {
    let side = MAX_TERRAIN_SAMPLES;
    let cells = side - 1;
    let middle = cells / 2;
    // The pieces that pass `holes`, among all there are along the middle row.
    let passing = |open: &[[usize; 2]]| {
        let mut ground = hills();
        let mut holes = vec![false; cells * cells];
        for [column, row] in open {
            holes[row * cells + column] = true;
        }
        ground.holes = Some(holes);
        let mesh = Arc::new(ground.to_mesh().unwrap());
        let wire = ground_lines(&mesh, &rot_scene::height_grid(&mesh).unwrap());
        let (x, z) = (4.5, 0.0);
        let along = (wire.inner.iter())
            .map(|edge| edge.map(|at| wire.vertices[at]))
            .filter(|[a, b]| a.z == z && b.z == z)
            .collect::<Vec<_>>();
        let over = along.iter().filter(|[a, b]| a.x < x && x < b.x).count();
        (over, along.len())
    };
    // Column `middle + 4` lies within a piece of eight squares.
    let [above, below] = [[middle + 4, middle - 1], [middle + 4, middle]];
    let (over, all) = passing(&[[0, 0]]);
    assert_eq!((over, all), (1, 64));
    // Ground on one side still holds the line; a hole across it does not.
    assert_eq!(passing(&[above]), (1, all));
    assert_eq!(passing(&[below]), (1, all));
    assert_eq!(passing(&[above, below]), (0, all - 1));
}
