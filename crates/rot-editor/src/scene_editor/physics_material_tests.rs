//! Physics Material files in the editor, on a copy of the Debug Draw sample
//! whose two balls share `Assets/Bouncy.physmat.json`.
use super::*;
use crate::workspace::{Action, Workspace};
use rot_scene::component_scene::{Component, ComponentSession};
use serde_json::json;
use std::path::Path;
use std::time::{Duration, Instant};

const FILE: &str = "Assets/Bouncy.physmat.json";
const ID: &str = "physmat-debug-draw-bouncy";

fn scratch() -> tempfile::TempDir {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    tempfile::Builder::new()
        .prefix("physics-material-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap()
}

/// Copy the Debug Draw sample into `root` and open it with its Assets read.
fn debug_draw(root: &Path) -> ComponentWorkspace {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/debug-draw")
        .canonicalize()
        .unwrap();
    std::fs::create_dir(root.join("Assets")).unwrap();
    std::fs::copy(
        sample.join("scanner.scene.json"),
        root.join("scanner.scene.json"),
    )
    .unwrap();
    for entry in std::fs::read_dir(sample.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), root.join("Assets").join(entry.file_name())).unwrap();
    }
    let path = root.join("scanner.scene.json");
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(root.join("editor.json")));
    let ctx = egui::Context::default();
    let deadline = Instant::now() + Duration::from_secs(30);
    while editor.assets.is_none() || editor.physics_material_files.is_empty() {
        assert!(Instant::now() < deadline, "Assets were never read");
        editor.poll_assets(&ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
    editor.reconcile_opened();
    editor
}

fn users(editor: &ComponentWorkspace) -> Vec<String> {
    editor
        .session
        .scene()
        .objects
        .iter()
        .filter(|object| {
            object.components.iter().any(|component| {
                matches!(&component.kind,
                    Component::Collider { material: Some(id), .. } if id == ID)
            })
        })
        .map(|object| object.name.clone())
        .collect()
}

#[test]
fn one_file_edit_is_one_undo_step_and_undo_restores_the_file() {
    let dir = scratch();
    let root = dir.path();
    let mut editor = debug_draw(root);
    assert_eq!(users(&editor), ["Bouncy Ball A", "Bouncy Ball B"]);
    let original = std::fs::read(root.join(FILE)).unwrap();
    let scene = editor.session.scene().clone();
    let history = editor.session.history_position().0;
    let mut material = PhysicsMaterial::read_json(&original).unwrap();
    assert_eq!(material.bounciness, 0.8);
    material.bounciness = 0.1;
    material.bounce_combine = Some(CombineRule::Multiply);
    editor.write_physics_material(ID, &material).unwrap();
    let written = std::fs::read(root.join(FILE)).unwrap();
    assert_eq!(written, material.to_json().as_bytes());
    assert_eq!(*editor.physics_material_files[ID].bytes, written[..]);
    assert_eq!(editor.session.history_position().0, history + 1, "one step");
    assert_eq!(
        editor.session.history_label(true),
        Some("Edit Physics Material Bouncy")
    );
    // The scene itself is unchanged: both balls still name the one file.
    assert_eq!(editor.session.scene().objects, scene.objects);

    editor.command(Action::Undo);
    assert_eq!(std::fs::read(root.join(FILE)).unwrap(), original);
    assert_eq!(*editor.physics_material_files[ID].bytes, original[..]);
    editor.command(Action::Redo);
    assert_eq!(std::fs::read(root.join(FILE)).unwrap(), written);
    editor.command(Action::Undo);
    assert_eq!(std::fs::read(root.join(FILE)).unwrap(), original);
}

#[test]
fn ai_tools_read_create_and_edit_a_file_and_an_edit_reaches_play() {
    let dir = scratch();
    let root = dir.path();
    let mut editor = debug_draw(root);
    let listed = editor.ai_command("scene", "project_physics_material_inspect", &json!({}));
    let files = listed["result"]["physics_materials"].as_array().unwrap();
    assert_eq!(files.len(), 1, "{listed}");
    assert_eq!(files[0]["name"], "Bouncy");
    let one = editor.ai_command(
        "scene",
        "project_physics_material_inspect",
        &json!({"material_id": ID}),
    );
    let read = &one["result"];
    assert_eq!(read["effective"]["friction_combine"], "minimum", "{one}");
    assert_eq!(read["effective"]["bounce_combine"], "maximum");
    assert_eq!(read["scene_objects"], json!(["ball-a", "ball-b"]));
    let guards = &read["guards"];

    let created = editor.ai_command(
        "scene",
        "project_physics_material_create",
        &json!({
            "expected_session_token": guards["session_token"],
            "expected_revision": guards["revision"],
            "name": "Ice",
            "material": {"friction": 0.02, "friction_combine": "minimum"},
        }),
    );
    let id = created["result"]["material_id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(id.starts_with("physmat-"), "{created}");
    assert!(root.join("Assets/Ice.physmat.json").is_file());
    assert!(root.join("Assets/Ice.physmat.json.rotmeta").is_file());
    let refused = editor.ai_command(
        "scene",
        "project_physics_material_create",
        &json!({
            "expected_session_token": guards["session_token"],
            "expected_revision": guards["revision"],
            "name": "Ice",
        }),
    );
    assert!(refused["error"].is_object(), "{refused}");

    // During Play an edit reaches the running session without a restart.
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let mut time = 0.0;
    let mut frame = |editor: &mut ComponentWorkspace| {
        time += 1.0 / 60.0;
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1000.0),
                )),
                time: Some(time),
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, true);
            },
        );
        output.textures_delta.clear();
    };
    editor.command(Action::Play);
    let deadline = Instant::now() + Duration::from_secs(60);
    let key = loop {
        frame(&mut editor);
        if let Some(live) = editor.live_inspector_frame() {
            if editor.runtime.in_play_mode() && editor.runtime.is_playing() {
                break live.key;
            }
        }
        assert!(Instant::now() < deadline, "{}", editor.runtime.status);
        std::thread::sleep(Duration::from_millis(2));
    };
    let edited = editor.ai_command(
        "scene",
        "project_physics_material_edit",
        &json!({
            "expected_session_token": guards["session_token"],
            "expected_revision": editor.session.revision().to_string(),
            "material_id": ID,
            "expected_digest": read["digest"],
            "material": {"bounciness": 0.0, "bounce_combine": "minimum"},
        }),
    );
    assert_eq!(edited["result"]["play_updated"], true, "{edited}");
    for _ in 0..30 {
        frame(&mut editor);
        std::thread::sleep(Duration::from_millis(2));
    }
    // The same run: Play did not restart.
    assert!(editor.runtime.in_play_mode());
    assert_eq!(
        editor.live_inspector_frame().map(|live| live.key),
        Some(key)
    );
    editor.command(Action::Play);
    frame(&mut editor);
}
