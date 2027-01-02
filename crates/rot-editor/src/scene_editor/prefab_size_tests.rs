//! Save as Prefab keeps the object's scale, and a copy placed without a pose
//! of its own takes it (P5B-321).

use super::*;
use crate::scene_editor::component_workspace::asset_panel::AssetDrag;
use crate::scene_editor::component_workspace::scene_drop::ViewDrop;
use crate::workspace::Action;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ComponentSession, Geometry,
};
use serde_json::{json, Value};
use std::fs;

const SIZE: [f32; 3] = [2.0, 0.5, 3.0];
/// The child's own scale.
const LID: [f32; 3] = [0.5, 4.0, 1.0];

fn cube(id: &str, parent: Option<&str>, transform: Transform) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: parent.map(str::to_owned),
        transform,
        components: vec![ComponentInstance {
            id: format!("{id}-mesh"),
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

fn crate_pose() -> Transform {
    Transform {
        translation: [7.0, 1.0, -2.0],
        rotation: [0.0, 0.4, 0.0],
        scale: SIZE,
    }
}

/// A scene with a crate of `SIZE` and its lid, and a holder at scale 2. The
/// crate is saved as a prefab; returns its asset ID.
fn project() -> (tempfile::TempDir, ComponentWorkspace, String) {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("scene.scene.json");
    let mut scene = ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::empty("size")).unwrap(),
    )
    .unwrap();
    let lid = Transform {
        translation: [0.0, 1.0, 0.0],
        scale: LID,
        ..Transform::default()
    };
    let holder = Transform {
        scale: [2.0; 3],
        ..Transform::default()
    };
    scene.objects = vec![
        cube("crate", None, crate_pose()),
        cube("lid", Some("crate"), lid),
        cube("holder", None, holder),
    ];
    scene.save_new(&path).unwrap();
    fs::create_dir_all(project.path().join("Assets")).unwrap();
    let (store, diagnostics) = rot_assets::AssetStore::open_project(project.path()).unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.assets = Some(store);
    editor.refresh();
    let asset = editor.save_prefab("crate", None).unwrap();
    (project, editor, asset)
}

fn drag(editor: &ComponentWorkspace, asset: &str) -> AssetDrag {
    AssetDrag::for_test(asset, editor.assets.as_ref().unwrap(), true)
}

fn object<'a>(editor: &'a ComponentWorkspace, id: &str) -> &'a ObjectNode {
    let objects = &editor.session.scene().objects;
    objects.iter().find(|object| object.id == id).unwrap()
}

/// The size in the world of the object `id`, along its own axes.
fn world_size(editor: &ComponentWorkspace, id: &str) -> [f64; 3] {
    let objects = &editor.session.scene().objects;
    let index = objects.iter().position(|object| object.id == id).unwrap();
    let world = editor.preview_world[index];
    [world.x_axis, world.y_axis, world.z_axis].map(|axis| axis.truncate().length())
}

/// The instance `root` has the authored size, and so has its lid, when its
/// parent's scale is `parent`.
fn assert_size(editor: &ComponentWorkspace, root: &str, parent: f64) {
    assert_eq!(object(editor, root).transform.scale, SIZE);
    let objects = &editor.session.scene().objects;
    let lid = objects
        .iter()
        .find(|object| object.parent.as_deref() == Some(root))
        .unwrap();
    assert_eq!(lid.transform.scale, LID);
    for axis in 0..3 {
        let size = f64::from(SIZE[axis]) * parent;
        let lid_size = size * f64::from(LID[axis]);
        assert!((world_size(editor, root)[axis] - size).abs() < 1e-5);
        assert!((world_size(editor, &lid.id)[axis] - lid_size).abs() < 1e-5);
    }
}

fn selected(editor: &ComponentWorkspace) -> String {
    assert_eq!(editor.selection.len(), 1);
    editor.selection.iter().next().unwrap().clone()
}

fn mcp(editor: &mut ComponentWorkspace, mut args: Value) -> Value {
    args["expected_session_token"] = json!("scene");
    args["expected_revision"] = json!(editor.session.revision().to_string());
    editor.ai_command("scene", "scene_prefab", &args)
}

/// What an AI app reads back for the object.
fn read_pose(editor: &mut ComponentWorkspace, id: &str) -> Value {
    let reply = editor.ai_command("scene", "scene_inspect", &json!({}));
    assert_eq!(reply["ok"], true, "{reply}");
    let objects = reply["result"]["objects"].as_array().unwrap();
    let object = objects.iter().find(|object| object["id"] == id).unwrap();
    object["transform"].clone()
}

#[test]
fn save_as_prefab_keeps_the_scale_in_one_undo_step() {
    let (folder, mut editor, asset) = project();
    let file = editor.prefab_files[&asset].clone();
    let source = PrefabSource::read_json(&file.bytes).unwrap();
    let root = source
        .scene()
        .objects
        .iter()
        .find(|object| object.id == source.root())
        .unwrap();
    assert_eq!(
        root.transform,
        Transform {
            scale: SIZE,
            ..Transform::default()
        }
    );
    // The original stays where it was.
    assert_eq!(object(&editor, "crate").transform, crate_pose());
    assert_eq!(editor.session.history_position(), (1, 1));
    editor.command(Action::Undo);
    assert!(editor.session.scene().prefabs.is_empty());
    assert!(!folder.path().join(&file.source).exists());
    editor.command(Action::Redo);
    assert!(editor.session.scene().prefabs.contains_key("crate"));
    assert!(folder.path().join(&file.source).exists());
}

#[test]
fn placed_and_dropped_copies_have_the_saved_size_through_undo_and_reopen() {
    let (_folder, mut editor, asset) = project();
    let history = editor.session.history_position().0;

    // Place in Scene, and a drop on the Hierarchy's empty part.
    let asset_drag = drag(&editor, &asset);
    editor.place_asset(&asset_drag, None);
    let placed = selected(&editor);
    assert_size(&editor, &placed, 1.0);
    assert_eq!(object(&editor, &placed).transform.translation, [0.0; 3]);
    assert_eq!(editor.session.history_position().0, history + 1);
    let with_copy = editor.session.scene().clone();
    editor.command(Action::Undo);
    assert!(!editor.session.scene().prefabs.contains_key(&placed));
    editor.command(Action::Redo);
    assert_eq!(editor.session.scene(), &with_copy);

    // A drop on an object in the Hierarchy: its scale counts once.
    editor.place_asset(&asset_drag, Some("holder".into()));
    let held = selected(&editor);
    assert_eq!(object(&editor, &held).parent.as_deref(), Some("holder"));
    assert_size(&editor, &held, 2.0);

    // A drop in the Scene view rests on the ground by its scaled height.
    let camera = rot_render::CameraState {
        target: [40.0, 0.0, 40.0],
        yaw: 0.4,
        pitch: 0.9,
        distance: 12.0,
        orthographic: false,
    };
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let history = editor.session.history_position().0;
    editor.place_asset_in_view(
        &asset_drag,
        ViewDrop {
            matrices: camera.matrices(rect.aspect_ratio()).unwrap(),
            rect,
            pointer: rect.center(),
            pivot: Some(camera.target),
            snap: false,
        },
    );
    assert_eq!(editor.error, None);
    let dropped = selected(&editor);
    assert_size(&editor, &dropped, 1.0);
    assert_eq!(editor.session.history_position().0, history + 1);
    // The lid reaches from -0.5 to 1.5 around the root: 1 up at half height,
    // and half its height of 2 below that.
    let height = object(&editor, &dropped).transform.translation[1];
    assert!((height - 0.5).abs() < 1e-3, "{height}");

    assert!(editor.save());
    let reopened = ComponentSession::open(&editor.path).unwrap();
    assert_eq!(reopened.scene(), editor.session.scene());
}

#[test]
fn an_app_gets_the_saved_size_unless_it_gives_a_transform() {
    let (_folder, mut editor, asset) = project();
    let placed = mcp(
        &mut editor,
        json!({"action":"place","asset_id":asset,"object_id":"plain"}),
    );
    assert_eq!(placed["ok"], true, "{placed}");
    assert_size(&editor, "plain", 1.0);
    assert_eq!(
        read_pose(&mut editor, "plain"),
        json!({"translation":[0.0,0.0,0.0],"rotation":[0.0,0.0,0.0],"scale":SIZE})
    );

    // Under a scaled parent, whose scale counts once.
    let held = mcp(
        &mut editor,
        json!({"action":"place","asset_id":asset,"object_id":"held","parent_id":"holder"}),
    );
    assert_eq!(held["ok"], true, "{held}");
    assert_size(&editor, "held", 2.0);

    // All three vectors are used as given, unit scale too.
    let given = json!({"translation":[1.0,2.0,3.0],"rotation":[0.0,0.5,0.0],"scale":[1.0,1.0,1.0]});
    let unit = mcp(
        &mut editor,
        json!({"action":"place","asset_id":asset,"object_id":"unit","transform":given}),
    );
    assert_eq!(unit["ok"], true, "{unit}");
    assert_eq!(read_pose(&mut editor, "unit"), given);

    // A transform without one of them is refused and places nothing.
    let before = editor.session.scene().clone();
    let partial = mcp(
        &mut editor,
        json!({"action":"place","asset_id":asset,"object_id":"partial",
            "transform":{"translation":[1.0,2.0,3.0],"rotation":[0.0,0.0,0.0]}}),
    );
    assert_eq!(partial["ok"], false, "{partial}");
    assert_eq!(editor.session.scene(), &before);
}

#[test]
fn a_unit_scale_prefab_and_a_new_variant_place_at_their_own_size() {
    let (_folder, mut editor, asset) = project();
    let holder = editor.session.scene().objects[2].clone();
    let mut unit = holder;
    unit.transform = Transform::default();
    editor
        .session
        .put_object(editor.session.revision(), unit)
        .unwrap();
    editor.refresh();
    let plain = editor.save_prefab("holder", None).unwrap();
    let copy = editor.place_prefab(&plain, None, None, None).unwrap();
    assert_eq!(object(&editor, &copy).transform, Transform::default());

    let (variant, _) = editor.create_prefab_variant(&asset, Some("Box")).unwrap();
    let copy = editor.place_prefab(&variant, None, None, None).unwrap();
    assert_size(&editor, &copy, 1.0);
}

#[test]
fn a_scale_changed_in_prefab_mode_is_for_later_copies_only() {
    let (_folder, mut editor, asset) = project();
    let early = editor.place_prefab(&asset, None, None, None).unwrap();
    editor.open_prefab_stage(&asset).unwrap();
    editor.select(None);
    let root = editor.session.prefab_root().unwrap().to_owned();
    let mut wider = object(&editor, &root).clone();
    wider.transform.scale = [4.0, 1.0, 1.0];
    let mut moved = wider.clone();
    moved.transform.translation[0] = 1.0;
    let mut turned = wider.clone();
    turned.transform.rotation[1] = 1.0;
    let mut flat = wider.clone();
    flat.transform.scale[1] = 0.0;
    for refused in [moved, turned, flat] {
        let revision = editor.session.revision();
        assert!(editor.session.put_object(revision, refused).is_err());
    }
    editor
        .session
        .put_object(editor.session.revision(), wider)
        .unwrap();
    assert!(editor.save());
    editor.leave_prefab_stage().unwrap();
    assert_eq!(object(&editor, "crate").transform, crate_pose());
    assert_eq!(object(&editor, &early).transform.scale, SIZE);
    let late = editor.place_prefab(&asset, None, None, None).unwrap();
    assert_eq!(object(&editor, &late).transform.scale, [4.0, 1.0, 1.0]);
}
