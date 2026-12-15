//! Script handles through the Scene view's pointer tools, in their real
//! priority order, with a synthetic orthographic view: 100 points to a
//! unit, world origin at (400, 400), looking down -Z.
use super::super::super::ComponentWorkspace;
use crate::workspace::{Action, Workspace};
use eframe::egui;
use glam::{Mat4, Vec3};
use rot_render::ViewportInteraction;
use rot_scene::component_scene::{ComponentScene, ComponentSession, HistoryOrigin};
use rot_scene::{PropertyValue, Scene, Session};
use serde_json::json;

const RECT: egui::Rect = egui::Rect {
    min: egui::Pos2::ZERO,
    max: egui::pos2(800., 800.),
};

/// A slider along X for `reach`, a tenth of a unit per step; releasing it
/// sets `reach` through `editor.call`.
const REACH: &str = r#"
return {
    name = "Reach Handle",
    gizmos = {
        script = "door.lua",
        draw = function(draw, object)
            draw.handle_slider("reach", object.position, { 1, 0, 0 }, object.properties.reach / 10)
        end,
        on_handle = function(editor, object, id, value)
            editor.call("scene_components_edit", { edits = { {
                operation = "set_script_number", object_id = object.id,
                component_id = object.component, name = id, value = value * 10,
            } } })
        end,
    },
}
"#;

/// A project whose first object, at the origin, has a Script using
/// `door.lua` with `reach` 5 over a default of 2.
fn project() -> (tempfile::TempDir, ComponentWorkspace, String) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("Editor")).unwrap();
    std::fs::write(folder.path().join("Editor/reach.lua"), REACH).unwrap();
    std::fs::write(
        folder.path().join("door.lua"),
        "return { properties = { reach = 2 }, on_update = function() end }",
    )
    .unwrap();
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    let door = scene.objects[0].id.clone();
    scene.objects[0].transform.translation = [0.0; 3];
    scene.objects[0].components.push(
        serde_json::from_value(json!({
            "id":"door-script","enabled":true,"type":"script","source_kind":"asset",
            "binding":{"object_id":door,"enabled":true,"source_id":"door",
                "properties":{"reach":{"type":"number","value":5.0}}}
        }))
        .unwrap(),
    );
    let path = folder.path().join("scene.scene.json");
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    let mut store = rot_assets::AssetStore::open(folder.path()).unwrap();
    store.import("door", "door.lua").unwrap();
    editor.assets = Some(store);
    editor.load_editor_scripts();
    (folder, editor, door)
}

fn errors(editor: &ComponentWorkspace) -> Vec<String> {
    editor
        .console
        .entries()
        .filter(|entry| entry.level == crate::console::Level::Error)
        .map(|entry| entry.text.clone())
        .collect()
}

fn reach(editor: &ComponentWorkspace) -> Option<f64> {
    let object = &editor.session.scene().objects[0];
    object.components.iter().find_map(|component| {
        let rot_scene::component_scene::Component::Script { binding, .. } = &component.kind else {
            return None;
        };
        match binding.properties.get("reach") {
            Some(PropertyValue::Number(value)) => Some(*value),
            _ => None,
        }
    })
}

/// One Scene view frame through the pointer tools. Returns whether a tool
/// owned the pointer.
fn frame(ctx: &egui::Context, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) -> bool {
    editor.run_queued_editor_script();
    let view = Mat4::look_at_rh(Vec3::new(0., 0., 8.), Vec3::ZERO, Vec3::Y).to_cols_array_2d();
    let projection = Mat4::orthographic_rh(-4., 4., -4., 4., 0.01, 20.).to_cols_array_2d();
    let mut moving = false;
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(RECT),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| {
            let response = ui.interact(
                RECT,
                egui::Id::unique("handle-surface"),
                egui::Sense::CLICK | egui::Sense::DRAG,
            );
            let interaction = ViewportInteraction {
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
            };
            let shown = editor.script_gizmos_frame();
            moving = editor
                .scene_pointer_tools(ui, &interaction, false, shown, true, None)
                .0;
        },
    )
    .drop_without_applying_deltas();
    moving
}

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn escape() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: Some(egui::Key::Escape),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

/// The grip of reach 5: half a unit right of the origin, on the transform
/// gizmo's X arrow.
const GRIP: egui::Pos2 = egui::pos2(450., 400.);

/// Press on the grip and drag to `to` without releasing.
fn press_and_drag(ctx: &egui::Context, editor: &mut ComponentWorkspace, to: egui::Pos2) {
    frame(ctx, editor, vec![egui::Event::PointerMoved(GRIP)]);
    assert!(frame(ctx, editor, vec![button(GRIP, true)]));
    assert!(editor.script_handles.active(), "the press took the handle");
    assert!(!editor.transform_tool.active());
    for step in 1..=4 {
        let at = GRIP + (to - GRIP) * (step as f32 / 4.0);
        frame(ctx, editor, vec![egui::Event::PointerMoved(at)]);
    }
}

#[test]
fn a_handle_drag_changes_a_script_property_through_on_handle_in_one_undo_step() {
    let (_folder, mut editor, door) = project();
    editor.select(Some(door));
    editor.transform_tool.enabled = true;
    let ctx = egui::Context::default();
    assert_eq!(reach(&editor), Some(5.0));
    let history = editor.session.history_position();

    // Drag the grip 0.3 units right: reach 5 becomes 8 on release.
    press_and_drag(&ctx, &mut editor, egui::pos2(480., 400.));
    assert_eq!(reach(&editor), Some(5.0), "nothing changes during the drag");
    assert!(frame(
        &ctx,
        &mut editor,
        vec![button(egui::pos2(480., 400.), false)]
    ));
    assert!(!editor.script_handles.active());
    // on_handle runs at the start of the next frame.
    frame(&ctx, &mut editor, vec![]);
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    let after = reach(&editor).unwrap();
    assert!((after - 8.0).abs() < 1e-4, "{after}");
    assert!(!editor.transform_tool.active());
    let (cursor, _) = editor.session.history_position();
    assert_eq!(cursor, history.0 + 1, "one Undo step");
    let action = editor.session.history_action(history.0).unwrap();
    assert_eq!(action.label, Some("Reach Handle"));
    assert_eq!(action.origin, HistoryOrigin::Script);
    // The object did not move: the transform gizmo never took the press.
    assert_eq!(
        editor.session.scene().objects[0].transform.translation,
        [0.0; 3]
    );

    editor.command(Action::Undo);
    assert_eq!(reach(&editor), Some(5.0));
    editor.command(Action::Redo);
    assert!((reach(&editor).unwrap() - 8.0).abs() < 1e-4);
}

#[test]
fn the_same_press_without_the_handle_moves_the_object_with_the_transform_gizmo() {
    // The control for the test above: the grip sits on the gizmo's X arrow.
    let (_folder, mut editor, door) = project();
    editor.select(Some(door));
    editor.transform_tool.enabled = true;
    editor.workspace.prefs.script_gizmos = false;
    let ctx = egui::Context::default();
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(GRIP)]);
    frame(&ctx, &mut editor, vec![button(GRIP, true)]);
    assert!(!editor.script_handles.active());
    assert!(
        editor.transform_tool.active(),
        "the transform gizmo took it"
    );
}

#[test]
fn escape_and_a_changed_scene_cancel_a_drag_with_no_change() {
    let (_folder, mut editor, door) = project();
    let ctx = egui::Context::default();
    let before = editor.session.history_position();

    // Escape.
    press_and_drag(&ctx, &mut editor, egui::pos2(480., 400.));
    assert!(frame(&ctx, &mut editor, vec![escape()]));
    assert!(!editor.script_handles.active());
    frame(
        &ctx,
        &mut editor,
        vec![button(egui::pos2(480., 400.), false)],
    );
    frame(&ctx, &mut editor, vec![]);
    assert_eq!(reach(&editor), Some(5.0));
    assert_eq!(editor.session.history_position(), before);

    // An AI app's edit waits while the drag is held.
    press_and_drag(&ctx, &mut editor, egui::pos2(480., 400.));
    let refused = editor.ai_command(
        "session",
        "scene_rename",
        &json!({
            "expected_session_token": "session",
            "expected_revision": editor.session.revision().to_string(),
            "object_id": door,
            "name": "Renamed",
        }),
    );
    assert_eq!(refused["error"]["code"], "drafts_pending", "{refused}");
    // Any other change to the scene during the drag cancels it.
    let mut object = editor.session.scene().objects[0].clone();
    object.name = "Renamed".into();
    editor
        .session
        .put_object(editor.session.revision(), object)
        .unwrap();
    frame(
        &ctx,
        &mut editor,
        vec![egui::Event::PointerMoved(egui::pos2(490., 400.))],
    );
    assert!(!editor.script_handles.active(), "the scene changed");
    frame(
        &ctx,
        &mut editor,
        vec![button(egui::pos2(490., 400.), false)],
    );
    frame(&ctx, &mut editor, vec![]);
    assert_eq!(reach(&editor), Some(5.0));
    assert_eq!(
        editor.session.history_position().0,
        before.0 + 1,
        "only the rename"
    );
}

#[test]
fn a_click_on_a_handle_without_a_drag_changes_nothing_and_selects_nothing() {
    let (_folder, mut editor, _) = project();
    let ctx = egui::Context::default();
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(GRIP)]);
    assert!(frame(&ctx, &mut editor, vec![button(GRIP, true)]));
    assert!(frame(&ctx, &mut editor, vec![button(GRIP, false)]));
    frame(&ctx, &mut editor, vec![]);
    assert_eq!(reach(&editor), Some(5.0));
    assert_eq!(editor.session.history_position(), (0, 0));
}

/// Rot Yard's lift scene with its gate gizmo: releasing the Open handle
/// 4.5 units from the closed panel sets open_x to 5.5 and moves Gate
/// Beacon there, as one Undo step.
#[test]
fn the_sample_gate_handle_sets_open_x_and_moves_the_beacon() {
    let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/rot-yard")
        .canonicalize()
        .unwrap();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    std::fs::create_dir_all(root.join("Editor")).unwrap();
    std::fs::create_dir_all(root.join("Assets")).unwrap();
    for file in [
        "lift.scene.json",
        "Editor/gate_gizmos.lua",
        "Assets/Sliding Gate Motion.lua",
        "Assets/Sliding Gate Motion.lua.rotmeta",
    ] {
        std::fs::copy(sample.join(file), root.join(file)).unwrap();
    }
    let path = root.join("lift.scene.json");
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(root.join("editor.json")));
    editor.assets = Some(rot_assets::AssetStore::open_project(root).unwrap().0);
    editor.load_editor_scripts();
    assert!(editor.script_gizmos_frame());
    let gate = "model-18eb37ac6676856a-0";
    let handles = editor.script_gizmo_handles();
    assert_eq!(handles.len(), 1, "{handles:?}");
    assert_eq!(handles[0].1.object, gate);
    let beacon_x = |editor: &ComponentWorkspace| {
        editor
            .session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == "gate-beacon")
            .unwrap()
            .transform
            .translation[0]
    };
    assert_eq!(beacon_x(&editor), 3.0);

    editor.queue_editor_handle(
        handles[0].0.clone(),
        gate.into(),
        "open".into(),
        rot_behavior::EditorHandleValue::Number(4.5),
        &egui::Context::default(),
    );
    editor.run_queued_editor_script();
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    assert_eq!(beacon_x(&editor), 5.5);
    let gate_script = editor
        .session
        .scene()
        .objects
        .iter()
        .find(|object| object.id == gate)
        .unwrap()
        .components
        .iter()
        .find_map(|component| match &component.kind {
            rot_scene::component_scene::Component::Script { binding, .. } => {
                binding.properties.get("open_x").cloned()
            }
            _ => None,
        });
    assert_eq!(gate_script, Some(PropertyValue::Number(5.5)));
    assert_eq!(editor.session.history_position().0, 1, "one Undo step");
    editor.command(Action::Undo);
    assert_eq!(beacon_x(&editor), 3.0);
}
