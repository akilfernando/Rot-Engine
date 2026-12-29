use super::super::asset_panel::AssetDrag;
use super::*;
use rot_render::CameraState;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ComponentSession, Geometry, ObjectNode,
};
use rot_scene::{Scene, Session, Transform};
use std::fs;

const RECT: egui::Rect = egui::Rect {
    min: egui::pos2(0.0, 0.0),
    max: egui::pos2(800.0, 600.0),
};
const CENTER: egui::Pos2 = egui::pos2(400.0, 300.0);

/// A box from -0.5 to 0.5 on X and Z and from -`half` to `half` on Y.
fn box_obj(half: f32) -> String {
    let mut text = String::new();
    for x in [-0.5, 0.5] {
        for y in [-half, half] {
            for z in [-0.5, 0.5] {
                text += &format!("v {x} {y} {z}\n");
            }
        }
    }
    for face in [
        [1, 2, 4, 3],
        [5, 7, 8, 6],
        [1, 5, 6, 2],
        [3, 4, 8, 7],
        [1, 3, 7, 5],
        [2, 6, 8, 4],
    ] {
        text += &format!("f {} {} {}\n", face[0], face[1], face[2]);
        text += &format!("f {} {} {}\n", face[0], face[2], face[3]);
    }
    text
}

fn floor(rotation: [f32; 3]) -> ObjectNode {
    ObjectNode {
        id: "floor".into(),
        name: "Floor".into(),
        enabled: true,
        parent: None,
        transform: Transform {
            translation: [0.0, 1.5, 0.0],
            rotation,
            scale: [20.0, 1.0, 20.0],
        },
        components: vec![ComponentInstance {
            id: "floor-mesh".into(),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Cube,
                tint: [1.0; 4],
                material: None,
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        }],
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
    }
}

struct Fixture {
    _project: tempfile::TempDir,
    editor: ComponentWorkspace,
    asset: AssetDrag,
}

fn fixture(objects: Vec<ObjectNode>, half: f32) -> Fixture {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("scene.scene.json");
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("drop")).unwrap()).unwrap();
    scene.objects = objects;
    scene.save_new(&path).unwrap();
    fs::create_dir_all(project.path().join("Assets")).unwrap();
    fs::write(project.path().join("Assets/Crate.obj"), box_obj(half)).unwrap();
    let (store, diagnostics) = rot_assets::AssetStore::open_project(project.path()).unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let id = store.infos().next().unwrap().id.clone();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor
        .asset_browser
        .refresh(&store, Vec::new(), &[], &[], &[]);
    editor.meshes = store.mesh_snapshots();
    let asset = AssetDrag::for_test(&id, &store, false);
    editor.assets = Some(store);
    editor.refresh();
    Fixture {
        _project: project,
        editor,
        asset,
    }
}

fn view(camera: CameraState, pointer: egui::Pos2) -> ViewDrop {
    ViewDrop {
        matrices: camera.matrices(RECT.aspect_ratio()).unwrap(),
        rect: RECT,
        pointer,
        pivot: Some(camera.target),
        snap: false,
    }
}

fn looking_down(target: [f32; 3]) -> CameraState {
    CameraState {
        target,
        yaw: 0.4,
        pitch: 0.9,
        distance: 12.0,
        orthographic: false,
    }
}

fn placed(editor: &ComponentWorkspace) -> &ObjectNode {
    editor.session.scene().objects.last().unwrap()
}

fn close(a: [f32; 3], b: [f64; 3]) -> bool {
    a.iter()
        .zip(b)
        .all(|(a, b)| (f64::from(*a) - b).abs() < 1e-3)
}

#[test]
fn a_drop_rests_on_the_first_surface_under_the_pointer_in_one_undo_step() {
    let Fixture {
        mut editor, asset, ..
    } = fixture(vec![floor([0.0; 3])], 0.5);
    let camera = looking_down([3.0, 2.0, -1.0]);
    let point = drop_point(
        editor.preview.as_ref().unwrap(),
        &editor.meshes,
        &view(camera, CENTER),
    )
    .unwrap();
    assert_eq!(point.on, DropOn::Surface);
    assert!((point.position - DVec3::new(3.0, 2.0, -1.0)).length() < 1e-4);
    assert!((point.normal - DVec3::Y).length() < 1e-6);

    let before = editor.session.scene().clone();
    let (history, _) = editor.session.history_position();
    editor.place_asset_in_view(&asset, view(camera, CENTER));
    assert_eq!(editor.error, None);
    // The crate's lowest point (half height 0.5) rests on the top at y = 2.
    assert!(
        close(placed(&editor).transform.translation, [3.0, 2.5, -1.0]),
        "{:?}",
        placed(&editor).transform
    );
    assert_eq!(placed(&editor).transform.rotation, [0.0; 3]);
    assert_eq!(editor.session.history_position().0, history + 1);
    let dropped = editor.session.scene().clone();

    // The step reads as a placement at the origin does.
    let Fixture {
        editor: mut plain,
        asset: plain_asset,
        ..
    } = fixture(vec![floor([0.0; 3])], 0.5);
    plain.place_asset(&plain_asset, None);
    assert_eq!(
        editor.session.history_label(true),
        plain.session.history_label(true)
    );

    editor.command(crate::workspace::Action::Undo);
    assert_eq!(editor.session.scene(), &before);
    editor.command(crate::workspace::Action::Redo);
    assert_eq!(editor.session.scene(), &dropped);
}

#[test]
fn with_nothing_under_the_pointer_a_drop_lands_on_the_ground_not_on_itself() {
    let Fixture {
        mut editor, asset, ..
    } = fixture(Vec::new(), 0.5);
    let camera = looking_down([0.0, 0.0, 0.0]);
    let point = drop_point(
        editor.preview.as_ref().unwrap(),
        &editor.meshes,
        &view(camera, CENTER),
    )
    .unwrap();
    assert_eq!(point.on, DropOn::Ground);
    assert!(point.position.length() < 1e-4);
    editor.place_asset_in_view(&asset, view(camera, CENTER));
    // Had the crate (placed first at the origin) been its own surface it
    // would stand on its own top, at y = 1.
    assert!(close(
        placed(&editor).transform.translation,
        [0.0, 0.5, 0.0]
    ));
}

#[test]
fn the_ground_counts_only_within_its_distance_then_the_drop_is_at_the_pivot_depth() {
    let Fixture { editor, .. } = fixture(Vec::new(), 0.5);
    let preview = editor.preview.as_ref().unwrap();
    let level = |height: f32| CameraState {
        target: [0.0, height, 0.0],
        yaw: 0.0,
        pitch: 0.0001,
        distance: 20.0,
        orthographic: false,
    };
    // The ray falls 1 in 10,000: it meets y = 0 about 500 units away.
    let near = drop_point(preview, &editor.meshes, &view(level(0.05), CENTER)).unwrap();
    assert_eq!(near.on, DropOn::Ground);
    assert!(near.position.y == 0.0 && near.position.length() > 400.0);
    // About 5,000 units away: past the ground distance, so the drop lands at
    // the pivot's depth, which is the pivot itself under the view's centre.
    let far = drop_point(preview, &editor.meshes, &view(level(0.5), CENTER)).unwrap();
    assert_eq!(far.on, DropOn::Air);
    assert!((far.position - DVec3::new(0.0, 0.5, 0.0)).length() < 1e-3);
    // Looking up, away from the ground.
    let up = CameraState {
        target: [2.0, 10.0, 0.0],
        pitch: -0.3,
        ..level(0.0)
    };
    let air = drop_point(preview, &editor.meshes, &view(up, CENTER)).unwrap();
    assert_eq!(air.on, DropOn::Air);
    assert!((air.position - DVec3::new(2.0, 10.0, 0.0)).length() < 1e-3);
    // With no pivot the drop is a stated distance along the ray.
    let mut lost = view(up, CENTER);
    lost.pivot = None;
    let point = drop_point(preview, &editor.meshes, &lost).unwrap();
    let eye = Mat4::from_cols_array_2d(&lost.matrices.0)
        .inverse()
        .w_axis
        .truncate()
        .as_dvec3();
    assert!(((point.position - eye).length() - AIR_DISTANCE).abs() < 0.05);
    // Outside the view there is no drop point.
    assert!(drop_point(preview, &editor.meshes, &view(up, egui::pos2(900.0, 10.0))).is_none());
}

#[test]
fn snapping_rounds_x_and_z_and_keeps_the_resting_height() {
    let Fixture {
        mut editor, asset, ..
    } = fixture(Vec::new(), 0.3);
    editor.transform_tool.snap_distance = 0.5;
    let camera = looking_down([1.3, 0.0, -0.8]);
    let mut drop = view(camera, CENTER);
    drop.snap = true;
    editor.place_asset_in_view(&asset, drop);
    assert!(
        close(placed(&editor).transform.translation, [1.5, 0.3, -1.0]),
        "{:?}",
        placed(&editor).transform
    );
    // Off, the same drop keeps the exact point.
    let Fixture {
        mut editor, asset, ..
    } = fixture(Vec::new(), 0.3);
    editor.place_asset_in_view(&asset, view(camera, CENTER));
    assert!(close(
        placed(&editor).transform.translation,
        [1.3, 0.3, -0.8]
    ));
}

#[test]
fn on_a_slope_the_lowest_point_along_the_normal_touches_without_tilting() {
    let angle = 20f32.to_radians();
    let slope = [0.0, 0.0, angle];
    let Fixture {
        mut editor, asset, ..
    } = fixture(vec![floor(slope)], 0.5);
    let camera = looking_down([0.0, 2.0, 0.0]);
    let point = drop_point(
        editor.preview.as_ref().unwrap(),
        &editor.meshes,
        &view(camera, CENTER),
    )
    .unwrap();
    assert_eq!(point.on, DropOn::Surface);
    let expected = glam::DQuat::from_rotation_z(f64::from(angle)) * DVec3::Y;
    assert!((point.normal - expected).length() < 1e-5);
    editor.place_asset_in_view(&asset, view(camera, CENTER));
    let transform = &placed(&editor).transform;
    assert_eq!(transform.rotation, [0.0; 3]);
    let pivot = DVec3::from_array(transform.translation.map(f64::from));
    let lowest = [-0.5, 0.5]
        .into_iter()
        .flat_map(|x| [-0.5, 0.5].map(|y| (x, y)))
        .flat_map(|(x, y)| [-0.5, 0.5].map(|z| DVec3::new(x, y, z)))
        .map(|corner| (pivot + corner - point.position).dot(point.normal))
        .fold(f64::INFINITY, f64::min);
    assert!(lowest.abs() < 1e-4, "{lowest}");
}
