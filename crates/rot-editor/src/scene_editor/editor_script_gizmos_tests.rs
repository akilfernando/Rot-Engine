use super::super::super::ComponentWorkspace;
use super::super::tests::{errors, TallWorkspace};
use crate::console::Level;
use crate::workspace::{Action, Workspace};
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::debug_draw::DebugShapeKind;
use rot_scene::{Scene, Session};
use serde_json::json;
use std::path::Path;

const LABELS: &str = r#"
return {
    name = "Door Labels",
    gizmos = {
        script = "door.lua",
        draw = function(draw, object)
            draw.line(object.position, { 0, 0, 0 })
            draw.text(object.position, object.name .. (":%g"):format(object.properties.reach)
                .. (object.selected and "*" or ""))
        end,
    },
}
"#;

const SELECTED_ONLY: &str = r#"
return {
    name = "Selected Door",
    gizmos = {
        script = "door.lua",
        selected_only = true,
        draw = function(draw, object)
            draw.text(object.position, "selected " .. object.name)
        end,
    },
}
"#;

const BROKEN: &str = r#"
return {
    name = "Broken",
    gizmos = { script = "door.lua", draw = function(draw, object) error("broken on purpose") end },
}
"#;

/// A project whose first object has a Script using `door.lua` (its
/// `reach` set to 5 over a default of 2), whose second uses `other.lua`,
/// and whose `Editor/` holds `scripts`. Returns the two objects' ids.
fn project(
    scripts: &[(&str, &str)],
    door_source: (&str, &str),
) -> (tempfile::TempDir, ComponentWorkspace, String, String) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("Editor")).unwrap();
    for (file, text) in scripts {
        std::fs::write(folder.path().join("Editor").join(file), text).unwrap();
    }
    std::fs::write(
        folder.path().join(door_source.0),
        "return { properties = { reach = 2, open = false }, on_update = function() end }",
    )
    .unwrap();
    std::fs::write(
        folder.path().join("other.lua"),
        "return { on_update = function() end }",
    )
    .unwrap();
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    let door = scene.objects[0].id.clone();
    let other = scene.objects[1].id.clone();
    if let Ok(x) = door_source.1.parse::<f32>() {
        scene.objects[0].transform.translation = [x, 0.0, 0.0];
    }
    for (index, (id, source, properties)) in [
        (
            "door-script",
            "door",
            json!({"reach":{"type":"number","value":5.0}}),
        ),
        ("other-script", "other", json!({})),
    ]
    .into_iter()
    .enumerate()
    {
        let owner = scene.objects[index].id.clone();
        scene.objects[index].components.push(
            serde_json::from_value(json!({
                "id":id,"enabled":true,"type":"script","source_kind":"asset",
                "binding":{"object_id":owner,"enabled":true,"source_id":source,"properties":properties}
            }))
            .unwrap(),
        );
    }
    let path = folder.path().join("scene.scene.json");
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    let mut store = rot_assets::AssetStore::open(folder.path()).unwrap();
    store.import("door", door_source.0).unwrap();
    store.import("other", "other.lua").unwrap();
    editor.assets = Some(store);
    (folder, editor, door, other)
}

fn door_project(
    scripts: &[(&str, &str)],
) -> (tempfile::TempDir, ComponentWorkspace, String, String) {
    project(scripts, ("door.lua", ""))
}

fn labels(editor: &ComponentWorkspace) -> Vec<String> {
    editor
        .script_gizmo_shapes()
        .iter()
        .filter_map(|shape| match &shape.kind {
            DebugShapeKind::Text { text, .. } => Some(text.to_string()),
            _ => None,
        })
        .collect()
}

fn passes(editor: &ComponentWorkspace) -> usize {
    editor.editor_scripts.gizmos.passes
}

fn rename(editor: &mut ComponentWorkspace, id: &str, name: &str) {
    let result = editor.ai_command(
        "session",
        "scene_rename",
        &json!({
            "expected_session_token": "session",
            "expected_revision": editor.session.revision().to_string(),
            "object_id": id,
            "name": name,
        }),
    );
    assert_eq!(result["ok"], true, "{result}");
}

#[test]
fn gizmos_draw_only_for_objects_using_the_named_script_and_selected_only_follows_selection() {
    let (_folder, mut editor, door, other) =
        door_project(&[("labels.lua", LABELS), ("selected.lua", SELECTED_ONLY)]);
    // A gizmo-only file is not a Tools command.
    assert!(editor.editor_scripts.names().is_empty());
    let name = editor.session.scene().objects[0].name.clone();
    editor.select(Some(other));
    assert!(editor.script_gizmos_frame());
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    // The Script's value over its declared default; the other object and
    // the selected-only script draw nothing.
    assert_eq!(labels(&editor), [format!("{name}:5")]);
    assert_eq!(editor.script_gizmo_shapes().len(), 2);

    editor.select(Some(door));
    assert!(editor.script_gizmos_frame());
    assert_eq!(
        labels(&editor),
        [format!("{name}:5*"), format!("selected {name}")]
    );
    editor.select(None);
    assert!(editor.script_gizmos_frame());
    assert_eq!(labels(&editor), [format!("{name}:5")]);
}

#[test]
fn a_pass_runs_once_per_change_and_never_without_gizmo_scripts() {
    // A project with only a command: no pass, nothing drawn.
    let command = r#"return { name = "Command", run = function() end }"#;
    let (_folder, mut editor, door, _) = door_project(&[("command.lua", command)]);
    for _ in 0..3 {
        assert!(!editor.script_gizmos_frame());
    }
    assert_eq!(passes(&editor), 0);

    let (_folder, mut editor, door_two, other) = door_project(&[("labels.lua", LABELS)]);
    let _ = door;
    for _ in 0..3 {
        assert!(editor.script_gizmos_frame());
    }
    assert_eq!(passes(&editor), 1, "frames without a change reuse the pass");
    editor.select(Some(other.clone()));
    editor.script_gizmos_frame();
    editor.script_gizmos_frame();
    assert_eq!(passes(&editor), 2, "selection");
    rename(&mut editor, &door_two, "Renamed Door");
    editor.script_gizmos_frame();
    editor.script_gizmos_frame();
    assert_eq!(passes(&editor), 3, "scene");
    assert_eq!(labels(&editor), ["Renamed Door:5"]);
    // Rescanning unchanged files is not a change; an edited file is.
    editor.load_editor_scripts();
    editor.script_gizmos_frame();
    assert_eq!(passes(&editor), 3);
    let folder = super::super::super::project_directory(&editor.path).join("Editor");
    std::fs::write(
        folder.join("labels.lua"),
        LABELS.replace("\":%g\"", "\"=%g\""),
    )
    .unwrap();
    editor.load_editor_scripts();
    editor.script_gizmos_frame();
    assert_eq!(passes(&editor), 4, "script set");
    assert_eq!(labels(&editor), ["Renamed Door=5"]);
}

/// A component number dragged in the Inspector is in no scene yet, so the
/// gizmos of the saved one stay and no script runs for each movement.
#[test]
fn gizmos_stay_while_a_component_number_is_dragged() {
    let (_folder, mut editor, _, _) = door_project(&[("labels.lua", LABELS)]);
    assert!(editor.script_gizmos_frame());
    let drawn = labels(&editor);
    let mut dragged = editor.session.scene().objects[0].clone();
    dragged.components.clear();
    editor.stage_value_preview(
        &eframe::egui::Context::default(),
        vec![(0, dragged)],
        std::time::Instant::now(),
    );
    assert!(editor.authored_edit_pending());
    assert!(editor.script_gizmos_frame());
    assert_eq!((labels(&editor), passes(&editor)), (drawn, 1));
}

#[test]
fn nothing_runs_with_the_switch_off_or_in_play() {
    let (_folder, mut editor, door, _) = door_project(&[("labels.lua", LABELS)]);
    editor.workspace.prefs.script_gizmos = false;
    assert!(!editor.script_gizmos_frame());
    assert_eq!(passes(&editor), 0);
    editor.workspace.prefs.script_gizmos = true;
    assert!(editor.script_gizmos_frame());
    assert_eq!(passes(&editor), 1);
    // Switching off and on again draws afresh.
    editor.workspace.prefs.script_gizmos = false;
    assert!(!editor.script_gizmos_frame());
    editor.workspace.prefs.script_gizmos = true;
    assert!(editor.script_gizmos_frame());
    assert_eq!(passes(&editor), 2);

    let mut workspace = TallWorkspace::new();
    editor.select(Some(door));
    editor.workspace.prefs.switch_to_game_on_play = false;
    editor.command(Action::Play);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !editor.runtime.in_play_mode() {
        assert!(
            std::time::Instant::now() < deadline,
            "{}",
            editor.runtime.status
        );
        workspace.frame(&mut editor, vec![]);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    for _ in 0..3 {
        workspace.frame(&mut editor, vec![]);
        assert!(!editor.script_gizmos_frame());
    }
    assert_eq!(passes(&editor), 2, "no pass in Play");
}

#[test]
fn after_an_error_a_script_stays_off_until_its_file_changes() {
    let (_folder, mut editor, door, other) =
        door_project(&[("broken.lua", BROKEN), ("labels.lua", LABELS)]);
    assert!(editor.script_gizmos_frame());
    let failed = errors(&editor);
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(failed[0].contains("Editor/broken.lua"), "{failed:?}");
    assert!(failed[0].contains("broken on purpose"), "{failed:?}");
    // The other script still draws.
    assert_eq!(labels(&editor).len(), 1);

    // Later passes skip it without another error.
    editor.select(Some(other));
    editor.script_gizmos_frame();
    editor.select(Some(door.clone()));
    editor.script_gizmos_frame();
    assert_eq!(passes(&editor), 3);
    assert_eq!(errors(&editor).len(), 1);

    // A changed file is tried again.
    let folder = super::super::super::project_directory(&editor.path).join("Editor");
    std::fs::write(
        folder.join("broken.lua"),
        BROKEN.replace(
            r#"error("broken on purpose")"#,
            r#"draw.text({0, 0, 0}, "fixed")"#,
        ),
    )
    .unwrap();
    editor.load_editor_scripts();
    editor.script_gizmos_frame();
    assert_eq!(errors(&editor).len(), 1);
    assert!(labels(&editor).contains(&"fixed".to_owned()));
}

#[test]
fn limits_warn_once_per_file_text() {
    let looping = r#"return { name = "Loop", gizmos = { script = "door.lua",
        draw = function(draw, object) while true do end end } }"#;
    let (_folder, mut editor, _, other) = door_project(&[("loop.lua", looping)]);
    editor.script_gizmos_frame();
    editor.select(Some(other));
    editor.script_gizmos_frame();
    assert_eq!(passes(&editor), 2);
    let warnings: Vec<_> = editor
        .console
        .entries()
        .filter(|entry| entry.level == Level::Warning && entry.text.contains("Editor/loop.lua"))
        .collect();
    assert_eq!(warnings.len(), 1);
    assert!(
        warnings[0].text.contains("instructions"),
        "{}",
        warnings[0].text
    );
    assert!(errors(&editor).is_empty());
}

#[test]
fn the_sample_gate_gizmos_draw_a_line_to_the_beacon_and_its_label() {
    let sample = super::super::tests::sample_script("gate_gizmos.lua");
    let (folder, mut editor, _, _) = project(
        &[("gate_gizmos.lua", &sample)],
        ("Sliding Gate Motion.lua", "5"),
    );
    // The sample's own gameplay script declares open_x = 3.
    let gameplay = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/rot-yard/Assets/Sliding Gate Motion.lua")
        .canonicalize()
        .unwrap();
    std::fs::copy(gameplay, folder.path().join("Sliding Gate Motion.lua")).unwrap();
    let store = editor.assets.as_mut().unwrap();
    store.refresh("door").unwrap();
    assert!(editor.script_gizmos_frame());
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    let shapes = editor.script_gizmo_shapes();
    let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4);
    assert!(
        shapes.iter().any(|shape| matches!(shape.kind,
            DebugShapeKind::Line { from, to } if close(from, [5.0, 0.0, 0.0]) && close(to, [8.0, 1.2, 2.0]))),
        "{shapes:?}"
    );
    assert_eq!(labels(&editor), ["Gate Beacon"]);
    // The Open handle slides along local X from the closed panel.
    let handles = editor.script_gizmo_handles();
    assert_eq!(handles.len(), 1);
    assert_eq!(handles[0].1.id, "open");
    match &handles[0].1.kind {
        rot_behavior::EditorHandleKind::Slider {
            origin,
            axis,
            value,
        } => {
            assert!((origin[0] - 6.0).abs() < 1e-6 && (origin[1] - 1.2).abs() < 1e-6);
            assert!((axis[0] - 1.0).abs() < 1e-9);
            assert!((value - 2.0).abs() < 1e-9, "{value}");
        }
        kind => panic!("{kind:?}"),
    }
}
